use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use rtc::{
    interceptor::{
        Attribute, Interceptor, Pacer, Packet, StreamInfo, TaggedPacket, GCC_INITIAL_BITRATE,
    },
    sansio::Protocol,
    shared::{error::Error as RtcError, marshal::MarshalSize},
};

use crate::video_probe::VideoProbe;

pub(crate) const TWCC_URI: &str =
    "http://www.ietf.org/id/draft-holmer-rmcat-transport-wide-cc-extensions-01";
pub(crate) const VIDEO_REPAIR_HISTORY: u16 = 256;
const MAX_VIDEO_PACKETS: usize = 96;
const MAX_VIDEO_WAIT: Duration = Duration::from_millis(160);

#[derive(Default)]
struct PacingCounts {
    enqueued: u64,
    released: u64,
    expired: u64,
    overflow: u64,
    retired: u64,
}

pub(crate) struct VideoPacer {
    now: Instant,
    budget: Pacer,
    estimate: Arc<AtomicU64>,
    layer_switch: Arc<AtomicU64>,
    probe: Arc<VideoProbe>,
    streams: HashMap<u32, u32>,
    repair_floors: HashMap<u32, u16>,
    waiting: VecDeque<TaggedPacket>,
    // Immediate interceptor outputs are synchronously drained by the chain.
    direct: VecDeque<TaggedPacket>,
    incoming: VecDeque<TaggedPacket>,
    trace_remaining: u8,
    trace_after: Instant,
    trace_port: u16,
    trace_audio_streams: Option<HashSet<u32>>,
    trace_video_streams: Option<HashMap<u32, [PacingCounts; 2]>>,
    discarded: u64,
    obsolete_repairs: u64,
    duplicate_pending_repairs: u64,
}

impl VideoPacer {
    pub fn new(
        now: Instant,
        estimate: Arc<AtomicU64>,
        layer_switch: Arc<AtomicU64>,
        probe: Arc<VideoProbe>,
        trace_port: u16,
    ) -> Self {
        let mut budget = Pacer::new(GCC_INITIAL_BITRATE);
        budget.refill(now);
        let trace = std::env::var("SYNCWAVE_SFU_PACING_TRACE").as_deref() == Ok("1");
        Self {
            now,
            budget,
            estimate,
            layer_switch,
            probe,
            streams: HashMap::new(),
            repair_floors: HashMap::new(),
            waiting: VecDeque::new(),
            direct: VecDeque::new(),
            incoming: VecDeque::new(),
            discarded: 0,
            obsolete_repairs: 0,
            duplicate_pending_repairs: 0,
            trace_remaining: if trace { 128 } else { 0 },
            trace_after: now,
            trace_port,
            trace_audio_streams: trace.then(HashSet::new),
            trace_video_streams: trace.then(HashMap::new),
        }
    }

    fn observe_time(&mut self, now: Instant) {
        self.now = self.now.max(now);
        self.budget.refill(self.now);
        while self
            .waiting
            .front()
            .is_some_and(|packet| packet.now + MAX_VIDEO_WAIT <= self.now)
        {
            if let Some(packet) = self.waiting.pop_front() {
                self.trace_video(&packet, |counts| counts.expired += 1);
            }
            self.discarded += 1;
        }
    }

    fn should_pace(&self, packet: &TaggedPacket) -> bool {
        matches!(&packet.message.packet, Packet::Rtp(rtp) if self.streams.contains_key(&rtp.header.ssrc))
    }

    fn retire_previous_layer(&mut self, message: &TaggedPacket) {
        let Packet::Rtp(rtp) = &message.message.packet else {
            return;
        };
        let ssrc = rtp.header.ssrc;
        let key = layer_switch_key(ssrc, rtp.header.timestamp);
        if key != 0 && self.layer_switch.load(Ordering::Relaxed) == key {
            self.layer_switch.store(0, Ordering::Relaxed);
            self.remove_waiting(ssrc);
            self.repair_floors.insert(ssrc, rtp.header.sequence_number);
        }
    }

    fn obsolete_repair(&mut self, message: &TaggedPacket) -> bool {
        let Packet::Rtp(rtp) = &message.message.packet else {
            return false;
        };
        let ssrc = rtp.header.ssrc;
        let Some(&primary) = self.streams.get(&ssrc) else {
            return false;
        };
        let Some(&first) = self.repair_floors.get(&primary) else {
            return false;
        };
        if message.message.has(&Attribute::Retransmission) {
            original_sequence(rtp, primary)
                .is_none_or(|sequence| sequence.wrapping_sub(first) >= 32768)
        } else {
            let distance = rtp.header.sequence_number.wrapping_sub(first);
            if (VIDEO_REPAIR_HISTORY..32768).contains(&distance) {
                self.repair_floors.remove(&primary);
            }
            false
        }
    }

    fn repair_key(&self, message: &TaggedPacket) -> Option<(u32, u32, u16)> {
        if !message.message.has(&Attribute::Retransmission) {
            return None;
        }
        let Packet::Rtp(rtp) = &message.message.packet else {
            return None;
        };
        let primary = *self.streams.get(&rtp.header.ssrc)?;
        Some((
            primary,
            rtp.header.timestamp,
            original_sequence(rtp, primary)?,
        ))
    }

    fn pending_repair(&self, message: &TaggedPacket) -> bool {
        let Some(key) = self.repair_key(message) else {
            return false;
        };
        // Count the original packet rather than the RTX sequence allocated for each attempt.
        self.waiting
            .iter()
            .any(|queued| self.repair_key(queued) == Some(key))
    }

    fn remove_waiting(&mut self, ssrc: u32) {
        let mut retired = [0; 2];
        self.waiting.retain(|packet| {
            let keep = !matches!(&packet.message.packet, Packet::Rtp(rtp) if self.streams.get(&rtp.header.ssrc) == Some(&ssrc));
            if !keep {
                retired[repair_index(packet)] += 1;
            }
            keep
        });
        if let Some(counts) = self
            .trace_video_streams
            .as_mut()
            .and_then(|streams| streams.get_mut(&ssrc))
        {
            for (kind, packets) in counts.iter_mut().zip(retired) {
                kind.retired += packets;
            }
        }
    }

    fn trace_video(&mut self, packet: &TaggedPacket, record: impl FnOnce(&mut PacingCounts)) {
        let Some(trace) = self.trace_video_streams.as_mut() else {
            return;
        };
        let Packet::Rtp(rtp) = &packet.message.packet else {
            return;
        };
        if let Some(stream) = self
            .streams
            .get(&rtp.header.ssrc)
            .and_then(|ssrc| trace.get_mut(ssrc))
        {
            record(&mut stream[repair_index(packet)]);
        }
    }

    fn probe_deadline(&self, packet: &TaggedPacket) -> Option<Instant> {
        if packet.message.has(&Attribute::Retransmission) {
            return None;
        }
        let Packet::Rtp(rtp) = &packet.message.packet else {
            return None;
        };
        self.probe.deadline(
            rtp.header.ssrc,
            rtp.header.timestamp,
            rtp.marshal_size() + 8,
            self.now,
        )
    }
}

fn repair_index(packet: &TaggedPacket) -> usize {
    usize::from(packet.message.has(&Attribute::Retransmission))
}

fn original_sequence(packet: &rtc::rtp::packet::Packet, primary: u32) -> Option<u16> {
    if packet.header.ssrc == primary {
        Some(packet.header.sequence_number)
    } else {
        Some(u16::from_be_bytes(*packet.payload.first_chunk::<2>()?))
    }
}

pub(crate) fn layer_switch_key(ssrc: u32, timestamp: u32) -> u64 {
    u64::from(ssrc) << 32 | u64::from(timestamp)
}

pub(crate) fn trace_millis() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
}

fn rtp_bits(packet: &TaggedPacket) -> f64 {
    match &packet.message.packet {
        Packet::Rtp(packet) => (packet.marshal_size() * 8) as f64,
        _ => unreachable!("only RTP enters the video queue"),
    }
}

impl Protocol<TaggedPacket, TaggedPacket, ()> for VideoPacer {
    type Rout = TaggedPacket;
    type Wout = TaggedPacket;
    type Eout = ();
    type Error = RtcError;
    type Time = Instant;

    fn handle_read(&mut self, message: TaggedPacket) -> Result<(), RtcError> {
        self.observe_time(message.now);
        if let Some(Attribute::TargetBitrateChanged { bits_per_second }) =
            message.message.get(&Attribute::TargetBitrateChanged {
                bits_per_second: 0.0,
            })
        {
            self.budget.set_target_bitrate(*bits_per_second);
            self.estimate
                .store(*bits_per_second as u64, Ordering::Relaxed);
            if self.trace_remaining > 0 && self.now >= self.trace_after && !self.streams.is_empty()
            {
                self.trace_remaining -= 1;
                self.trace_after = self.now + Duration::from_millis(250);
                let at = trace_millis();
                eprintln!(
                    "SYNCWAVE_SFU_VIDEO_PACING target_bps={:.0} at_ms={} port={} queued={} discarded={} obsolete_repairs={} duplicate_pending_repairs={}",
                    bits_per_second,
                    at,
                    self.trace_port,
                    self.waiting.len(),
                    self.discarded,
                    self.obsolete_repairs,
                    self.duplicate_pending_repairs
                );
                if let Some(streams) = &self.trace_video_streams {
                    for (ssrc, [original, repair]) in streams {
                        for (kind, counts) in [("original", original), ("repair", repair)] {
                            eprintln!(
                                "SYNCWAVE_SFU_VIDEO_QUEUE at_ms={at} port={} ssrc={ssrc} kind={kind} enqueued={} released={} expired={} overflow={} retired={}",
                                self.trace_port, counts.enqueued, counts.released, counts.expired,
                                counts.overflow, counts.retired,
                            );
                        }
                    }
                }
            }
        }
        self.incoming.push_back(message);
        Ok(())
    }

    fn poll_read(&mut self) -> Option<TaggedPacket> {
        self.incoming.pop_front()
    }

    fn handle_write(&mut self, message: TaggedPacket) -> Result<(), RtcError> {
        self.observe_time(message.now);
        if !self.should_pace(&message) {
            self.direct.push_back(message);
        } else {
            self.retire_previous_layer(&message);
            if self.obsolete_repair(&message) {
                self.obsolete_repairs += 1;
            } else if self.pending_repair(&message) {
                self.duplicate_pending_repairs += 1;
            } else if self.waiting.len() < MAX_VIDEO_PACKETS {
                self.trace_video(&message, |counts| counts.enqueued += 1);
                self.waiting.push_back(message);
            } else {
                self.trace_video(&message, |counts| counts.overflow += 1);
                self.discarded += 1;
            }
        }
        Ok(())
    }

    fn poll_write(&mut self) -> Option<TaggedPacket> {
        if let Some(packet) = self.direct.pop_front() {
            if self.trace_audio_streams.as_ref().is_some_and(|audio_streams| {
                matches!(&packet.message.packet, Packet::Rtp(rtp) if audio_streams.contains(&rtp.header.ssrc))
            })
                && self
                    .waiting
                    .front()
                    .is_some_and(|head| !self.budget.can_release(rtp_bits(head)))
            {
                eprintln!(
                    "SYNCWAVE_SFU_VIDEO_PACING_AUDIO_BYPASS queued={}",
                    self.waiting.len()
                );
                self.trace_audio_streams = None;
            }
            return Some(packet);
        }
        let head = self.waiting.front()?;
        let bits = rtp_bits(head);
        if !self.budget.can_release(bits)
            && self
                .probe_deadline(head)
                .is_none_or(|deadline| deadline > self.now)
        {
            return None;
        }
        self.budget.consume(bits);
        let mut packet = self.waiting.pop_front()?;
        self.trace_video(&packet, |counts| counts.released += 1);
        packet.now = self.now;
        if !packet.message.has(&Attribute::Retransmission) {
            if let Packet::Rtp(rtp) = &packet.message.packet {
                let header = &rtp.header;
                self.probe.sent(
                    header.ssrc,
                    header.timestamp,
                    header.sequence_number,
                    rtp.marshal_size() + 8,
                    header.marker,
                    self.now,
                );
            }
        }
        Some(packet)
    }

    fn poll_timeout(&mut self) -> Option<Instant> {
        let head = self.waiting.front()?;
        let expires = head.now + MAX_VIDEO_WAIT;
        Some(
            self.budget
                .releasable_at(rtp_bits(head))
                .into_iter()
                .chain(self.probe_deadline(head))
                .fold(expires, Instant::min),
        )
    }

    fn handle_timeout(&mut self, now: Instant) -> Result<(), RtcError> {
        self.observe_time(now);
        Ok(())
    }
}

impl Interceptor for VideoPacer {
    fn bind_local_stream(&mut self, stream: &StreamInfo) {
        if let Some(audio_streams) = self
            .trace_audio_streams
            .as_mut()
            .filter(|_| stream.mime_type.starts_with("audio/"))
        {
            audio_streams.insert(stream.ssrc);
        }
        if stream.mime_type.starts_with("video/")
            && stream
                .rtp_header_extensions
                .iter()
                .any(|ext| ext.uri == TWCC_URI)
        {
            self.streams.insert(stream.ssrc, stream.ssrc);
            if let Some(trace) = &mut self.trace_video_streams {
                trace.entry(stream.ssrc).or_default();
            }
            if let Some(repair) = stream.ssrc_rtx {
                self.streams.insert(repair, stream.ssrc);
            }
        }
    }

    fn unbind_local_stream(&mut self, stream: &StreamInfo) {
        if let Some(audio_streams) = &mut self.trace_audio_streams {
            audio_streams.remove(&stream.ssrc);
        }
        self.remove_waiting(stream.ssrc);
        if let Some(trace) = &mut self.trace_video_streams {
            trace.remove(&stream.ssrc);
        }
        self.repair_floors.remove(&stream.ssrc);
        self.streams.remove(&stream.ssrc);
        if let Some(ssrc) = stream.ssrc_rtx {
            self.streams.remove(&ssrc);
        }
        if self.layer_switch.load(Ordering::Relaxed) >> 32 == u64::from(stream.ssrc) {
            self.layer_switch.store(0, Ordering::Relaxed);
        }
    }

    fn bind_remote_stream(&mut self, _: &StreamInfo) {}
    fn unbind_remote_stream(&mut self, _: &StreamInfo) {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use rtc::interceptor::RTPHeaderExtension;

    fn rtp(now: Instant, ssrc: u32) -> TaggedPacket {
        TaggedPacket {
            now,
            transport: Default::default(),
            message: Packet::Rtp(rtc::rtp::packet::Packet {
                header: rtc::rtp::header::Header {
                    ssrc,
                    ..Default::default()
                },
                payload: vec![7; 1200].into(),
            })
            .into(),
        }
    }

    fn bind_video(pacer: &mut VideoPacer) -> StreamInfo {
        let stream = StreamInfo {
            ssrc: 1,
            ssrc_rtx: Some(2),
            mime_type: "video/VP8".to_owned(),
            rtp_header_extensions: vec![RTPHeaderExtension {
                id: 3,
                uri: TWCC_URI.to_owned(),
            }],
            ..Default::default()
        };
        pacer.bind_local_stream(&stream);
        stream
    }

    #[test]
    fn only_one_copy_of_an_original_packet_waits_for_repair() {
        let now = Instant::now();
        let mut pacer = VideoPacer::new(
            now,
            Arc::default(),
            Arc::default(),
            Arc::new(VideoProbe::new(0)),
            0,
        );
        bind_video(&mut pacer);
        let repair = |sequence, timestamp| {
            let mut message = rtp(now, 2);
            if let Packet::Rtp(packet) = &mut message.message.packet {
                packet.header.sequence_number = sequence;
                packet.header.timestamp = timestamp;
                let mut payload = vec![7; 1202];
                payload[..2].copy_from_slice(&45u16.to_be_bytes());
                packet.payload = payload.into();
            }
            message.message.add(Attribute::Retransmission);
            message
        };
        pacer.handle_write(repair(10, 500)).unwrap();
        pacer.handle_write(repair(11, 500)).unwrap();
        assert_eq!(pacer.waiting.len(), 1);
        assert_eq!(pacer.duplicate_pending_repairs, 1);

        pacer.handle_write(repair(12, 900)).unwrap();
        assert_eq!(
            pacer.waiting.len(),
            2,
            "a reused original sequence on a new frame is distinct"
        );
        let sent = pacer.poll_write().unwrap();
        assert!(
            matches!(sent.message.packet, Packet::Rtp(packet) if packet.header.sequence_number == 10)
        );
        pacer.handle_write(repair(13, 500)).unwrap();
        assert_eq!(
            pacer.waiting.len(),
            2,
            "once the first repair leaves, a later NACK may queue a retry"
        );
        assert_eq!(pacer.duplicate_pending_repairs, 1);
    }

    #[test]
    fn audio_leaves_before_waiting_video_and_expired_video_is_discarded() {
        let now = Instant::now();
        let mut pacer = VideoPacer::new(
            now,
            Arc::default(),
            Arc::default(),
            Arc::new(VideoProbe::new(0)),
            0,
        );
        bind_video(&mut pacer);
        for _ in 0..4 {
            pacer.handle_write(rtp(now, 1)).unwrap();
        }
        pacer.handle_write(rtp(now, 9)).unwrap();
        let immediate = pacer.poll_write().unwrap();
        assert!(matches!(immediate.message.packet, Packet::Rtp(packet) if packet.header.ssrc == 9));
        while pacer.poll_write().is_some() {}
        assert!(!pacer.waiting.is_empty());
        pacer.handle_timeout(now + MAX_VIDEO_WAIT).unwrap();
        assert!(pacer.poll_write().is_none());
        assert_eq!(pacer.discarded, 1);
    }

    #[test]
    fn layer_switch_retires_queued_primary_and_repair_without_flushing_other_tracks() {
        let now = Instant::now();
        let command = Arc::new(AtomicU64::new(0));
        let mut pacer = VideoPacer::new(
            now,
            Arc::default(),
            command.clone(),
            Arc::new(VideoProbe::new(0)),
            0,
        );
        let mut stream = bind_video(&mut pacer);
        stream.ssrc = 3;
        stream.ssrc_rtx = Some(4);
        pacer.bind_local_stream(&stream);
        for ssrc in [1, 2, 3, 4] {
            pacer.handle_write(rtp(now, ssrc)).unwrap();
        }
        command.store(layer_switch_key(1, 70), Ordering::Relaxed);
        let mut target = rtp(now, 1);
        if let Packet::Rtp(ref mut packet) = target.message.packet {
            packet.header.timestamp = 70;
        }
        pacer.handle_write(target).unwrap();
        assert_eq!(command.load(Ordering::Relaxed), 0);
        let queued = pacer
            .waiting
            .iter()
            .filter_map(|queued| match &queued.message.packet {
                Packet::Rtp(packet) => Some((packet.header.ssrc, packet.header.timestamp)),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(queued, [(3, 0), (4, 0), (1, 70)]);
    }

    #[test]
    fn rebased_repair_window_filters_pre_switch_nacks_across_sequence_wrap() {
        let now = Instant::now();
        let command = Arc::new(AtomicU64::new(0));
        let mut pacer = VideoPacer::new(
            now,
            Arc::default(),
            command.clone(),
            Arc::new(VideoProbe::new(0)),
            0,
        );
        bind_video(&mut pacer);
        command.store(layer_switch_key(1, 70), Ordering::Relaxed);
        let mut target = rtp(now, 1);
        if let Packet::Rtp(ref mut packet) = target.message.packet {
            packet.header.sequence_number = u16::MAX;
            packet.header.timestamp = 70;
        }
        pacer.handle_write(target).unwrap();

        for original in [u16::MAX - 1, u16::MAX, 0] {
            let mut repair = rtp(now, 2);
            if let Packet::Rtp(ref mut packet) = repair.message.packet {
                packet.payload = original.to_be_bytes().to_vec().into();
            }
            repair.message.add(Attribute::Retransmission);
            pacer.handle_write(repair).unwrap();
        }
        assert_eq!(pacer.obsolete_repairs, 1);
        assert_eq!(pacer.waiting.len(), 3);

        let mut later = rtp(now, 1);
        if let Packet::Rtp(ref mut packet) = later.message.packet {
            packet.header.sequence_number = VIDEO_REPAIR_HISTORY - 1;
        }
        pacer.handle_write(later).unwrap();
        assert!(!pacer.repair_floors.contains_key(&1));
    }

    #[test]
    fn feedback_changes_release_deadline_and_unbind_discards_pending_rtx() {
        let now = Instant::now();
        let estimate = Arc::new(AtomicU64::new(0));
        let mut pacer = VideoPacer::new(
            now,
            estimate.clone(),
            Arc::default(),
            Arc::new(VideoProbe::new(0)),
            0,
        );
        let stream = bind_video(&mut pacer);
        for _ in 0..4 {
            pacer.handle_write(rtp(now, 2)).unwrap();
        }
        while pacer.poll_write().is_some() {}
        let before = pacer.poll_timeout().unwrap();
        let mut message = rtp(now, 9);
        message.message.add(Attribute::TargetBitrateChanged {
            bits_per_second: 100_000.0,
        });
        pacer.handle_read(message).unwrap();
        assert_eq!(estimate.load(Ordering::Relaxed), 100_000);
        assert!(pacer.poll_timeout().unwrap() > before);
        pacer.unbind_local_stream(&stream);
        assert!(pacer.waiting.is_empty() && pacer.poll_timeout().is_none());
    }
}
