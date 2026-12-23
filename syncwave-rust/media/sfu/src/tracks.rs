use std::{
    collections::{BTreeMap, HashMap},
    sync::Arc,
    time::{Duration, Instant},
};

use rtc::{
    rtcp::transport_feedbacks::transport_layer_nack::TransportLayerNack,
    rtp_transceiver::RTCRtpSenderId,
};
use syncwave_platform::{SafeError, id::random_correlation_id};

use crate::{
    media::{Activity, Codec, Transport},
    rooms::{MediaEvent, MediaPacket, Membership, Publication, PublicationPermit},
    signaling::livekit::{
        AddTrackRequest, MediaSectionsRequirement, ParticipantPermission, RequestResponse,
        SessionDescription, TrackInfo, TrackPublishedResponse, TrackSource, TrackType,
        UpdateSubscription, request_response, signal_response,
    },
    video_reorder::VideoReorder,
};

const MAX_RESERVATIONS: usize = 64;
const VISUAL_PENDING_TTL: Duration = Duration::from_secs(10);
const KEYFRAME_INTERVAL: Duration = Duration::from_millis(250);
const REPAIR_WAIT: Duration = Duration::from_millis(400);

struct Reservation {
    track: TrackInfo,
    visual: bool,
    expires: Option<Instant>,
    negotiated_video: bool,
    publication: Option<ActivePublication>,
}

struct ActivePublication {
    codec: Codec,
    ssrc: u32,
    permit: Arc<PublicationPermit>,
    last_pli: Option<Instant>,
    reorder: Option<VideoReorder>,
}

struct Subscription {
    sender: RTCRtpSenderId,
    ssrc: u32,
    rtx_ssrc: Option<u32>,
    permit: Arc<PublicationPermit>,
    codec: Codec,
    video_started: bool,
    numbers: Option<EgressNumbers>,
    rebase_sequence: bool,
    nack_since: Option<(u16, Instant)>,
    last_keyframe_request: Option<Instant>,
}

struct EgressNumbers {
    sequence_offset: u16,
    timestamp_offset: u32,
    last_sequence: u16,
}

impl EgressNumbers {
    fn map(&mut self, sequence: u16, timestamp: u32, rebase: bool) -> (u16, u32) {
        if rebase {
            self.sequence_offset = self.last_sequence.wrapping_add(1).wrapping_sub(sequence);
        }
        self.last_sequence = sequence.wrapping_add(self.sequence_offset);
        (
            self.last_sequence,
            timestamp.wrapping_add(self.timestamp_offset),
        )
    }
}

pub(crate) struct Tracks {
    publish_sources: Vec<i32>,
    can_subscribe: bool,
    auto_subscribe: bool,
    reservations: HashMap<String, Reservation>,
    requested: HashMap<String, bool>,
    subscriptions: BTreeMap<String, Subscription>,
    awaiting_offer: bool,
    negotiation_needed: bool,
}

impl Tracks {
    pub fn new(permission: &ParticipantPermission, auto_subscribe: bool) -> Self {
        Self {
            publish_sources: if permission.can_publish {
                permission.can_publish_sources.clone()
            } else {
                Vec::new()
            },
            can_subscribe: permission.can_subscribe,
            auto_subscribe,
            reservations: HashMap::new(),
            requested: HashMap::new(),
            subscriptions: BTreeMap::new(),
            awaiting_offer: false,
            negotiation_needed: false,
        }
    }

    pub fn reserve(
        &mut self,
        membership: &Membership,
        request: AddTrackRequest,
    ) -> signal_response::Message {
        let result = self.reserve_track(membership, &request);
        match result {
            Ok(track) => signal_response::Message::TrackPublished(TrackPublishedResponse {
                cid: request.cid,
                track: Some(track),
            }),
            Err(reason) => signal_response::Message::RequestResponse(RequestResponse {
                reason: reason as i32,
                request: Some(request_response::Request::AddTrack(request)),
                ..Default::default()
            }),
        }
    }

    fn reserve_track(
        &mut self,
        membership: &Membership,
        request: &AddTrackRequest,
    ) -> Result<TrackInfo, request_response::Reason> {
        use request_response::Reason;
        let source = TrackSource::try_from(request.source).map_err(|_| Reason::UnsupportedType)?;
        let visual = match (source, TrackType::try_from(request.r#type)) {
            (TrackSource::Microphone, Ok(TrackType::Audio)) => false,
            (TrackSource::Camera | TrackSource::ScreenShare, Ok(TrackType::Video)) => true,
            _ => return Err(Reason::UnsupportedType),
        };
        if !self.publish_sources.contains(&request.source) {
            return Err(Reason::NotAllowed);
        }
        if !request.sid.is_empty() {
            return Err(Reason::UnsupportedType);
        }
        if request.cid.is_empty() || request.cid.len() > 256 {
            return Err(Reason::InvalidRequest);
        }
        if let Some(existing) = self.reservations.get(&request.cid) {
            return if existing.track.source == request.source {
                Ok(existing.track.clone())
            } else {
                Err(Reason::InvalidRequest)
            };
        }
        let sid = format!("TR_{}", random_correlation_id());
        if self.reservations.len() >= MAX_RESERVATIONS
            || (visual && !membership.reserve_visual(&sid, source))
        {
            return Err(Reason::LimitExceeded);
        }
        let track = TrackInfo {
            sid,
            r#type: request.r#type,
            name: request.name.clone(),
            muted: request.muted,
            width: request.width,
            height: request.height,
            source: request.source,
            mime_type: if visual {
                if request
                    .simulcast_codecs
                    .first()
                    .is_some_and(|codec| codec.codec.eq_ignore_ascii_case("h264"))
                {
                    "video/H264".into()
                } else {
                    Codec::Vp8.mime().into()
                }
            } else {
                Codec::Opus.mime().into()
            },
            ..Default::default()
        };
        self.reservations.insert(
            request.cid.clone(),
            Reservation {
                track: track.clone(),
                visual,
                expires: visual.then(|| Instant::now() + VISUAL_PENDING_TTL),
                negotiated_video: false,
                publication: None,
            },
        );
        Ok(track)
    }

    pub fn set_muted(&mut self, membership: &Membership, sid: &str, muted: bool) {
        if let Some(reservation) = self
            .reservations
            .values_mut()
            .find(|entry| entry.track.sid == sid)
        {
            reservation.track.muted = muted;
            membership.mute(sid, muted);
        }
    }

    pub fn ingest(&mut self, membership: &Membership, activity: Activity) {
        if activity.connected {
            membership.set_active();
        }
        let now = Instant::now();
        let expired: Vec<_> = self
            .reservations
            .iter()
            .filter(|(_, track)| track.expires.is_some_and(|deadline| deadline <= now))
            .map(|(cid, _)| cid.clone())
            .collect();
        for cid in activity.closed_tracks.into_iter().chain(expired) {
            if let Some(track) = self.reservations.remove(&cid) {
                membership.remove_publication(&track.track.sid);
            }
        }
        for (cid, codec, packet) in activity.packets {
            let Some(reservation) = self.reservations.get_mut(&cid) else {
                continue;
            };
            if reservation.visual != codec.is_video() {
                continue;
            }
            let ssrc = packet.header.ssrc;
            if reservation.publication.is_none() {
                reservation.track.mime_type = codec.mime().into();
                if let Some(permit) = membership.publish(reservation.track.clone(), codec) {
                    reservation.expires = None;
                    reservation.publication = Some(ActivePublication {
                        codec,
                        ssrc,
                        permit,
                        last_pli: None,
                        reorder: codec.is_video().then(VideoReorder::new),
                    });
                }
            }
            if let Some(source) = &mut reservation.publication {
                if source.codec == codec
                    && source.ssrc == ssrc
                    && source.permit.allowed(Instant::now())
                {
                    if let Some(reorder) = &mut source.reorder {
                        reorder.push(packet, now);
                    } else {
                        membership.forward(MediaPacket {
                            track: reservation.track.sid.clone(),
                            permit: source.permit.clone(),
                            packet,
                        });
                    }
                }
            }
        }
        self.flush_video(membership, now);
        for ssrc in activity.picture_loss {
            if let Some((sid, subscription)) =
                self.subscriptions.iter_mut().find(|(_, subscription)| {
                    subscription.ssrc == ssrc && subscription.codec.is_video()
                })
            {
                if self.requested.get(sid) != Some(&false)
                    && subscription.request_keyframe(membership, sid, now)
                {
                    subscription.wait_for_keyframe();
                }
            }
        }
        for nack in activity.nack {
            if let Some((sid, subscription)) =
                self.subscriptions.iter_mut().find(|(_, subscription)| {
                    subscription.ssrc == nack.media_ssrc && subscription.codec.is_video()
                })
            {
                if self.requested.get(sid) != Some(&false)
                    && subscription.video_started
                    && repair_wait_elapsed(&mut subscription.nack_since, &nack, now)
                    && subscription.request_keyframe(membership, sid, now)
                {
                    subscription.wait_for_keyframe();
                }
            }
        }
    }

    fn flush_video(&mut self, membership: &Membership, now: Instant) {
        for reservation in self.reservations.values_mut() {
            let Some(source) = &mut reservation.publication else {
                continue;
            };
            let Some(reorder) = &mut source.reorder else {
                continue;
            };
            if !source.permit.allowed(now) {
                reorder.reset();
                continue;
            }
            while let Some(packet) = reorder.pop_ready(now) {
                membership.forward(MediaPacket {
                    track: reservation.track.sid.clone(),
                    permit: source.permit.clone(),
                    packet,
                });
            }
        }
    }

    pub fn deadline(&self) -> Option<Instant> {
        self.reservations
            .values()
            .filter_map(|track| track.publication.as_ref()?.reorder.as_ref()?.deadline())
            .min()
    }

    pub fn select(&mut self, membership: &Membership, request: UpdateSubscription) {
        if !self.can_subscribe {
            return;
        }
        let listed = request
            .participant_tracks
            .into_iter()
            .flat_map(|participant| participant.track_sids);
        let available = membership.publications();
        for sid in request.track_sids.into_iter().chain(listed) {
            if available
                .iter()
                .any(|publication| publication.info.sid == sid)
            {
                self.requested.insert(sid, request.subscribe);
            }
        }
    }

    fn wanted(&mut self, membership: &Membership) -> BTreeMap<String, Publication> {
        if !self.can_subscribe {
            return BTreeMap::new();
        }
        let publications = membership.publications();
        self.requested
            .retain(|sid, _| publications.iter().any(|entry| &entry.info.sid == sid));
        publications
            .into_iter()
            .filter(|entry| {
                self.requested
                    .get(&entry.info.sid)
                    .copied()
                    .unwrap_or(self.auto_subscribe)
            })
            .map(|entry| (entry.info.sid.clone(), entry))
            .collect()
    }

    fn remove_unwanted(
        &mut self,
        wanted: &BTreeMap<String, Publication>,
        media: &mut Transport,
    ) -> Result<(), SafeError> {
        let removed: Vec<_> = self
            .subscriptions
            .keys()
            .filter(|sid| !wanted.contains_key(*sid))
            .cloned()
            .collect();
        for sid in removed {
            media.remove_sender(self.subscriptions.remove(&sid).unwrap().sender)?;
            self.negotiation_needed = true;
        }
        Ok(())
    }

    pub fn reconcile(
        &mut self,
        membership: &Membership,
        media: &mut Transport,
    ) -> Result<Option<MediaSectionsRequirement>, SafeError> {
        let wanted = self.wanted(membership);
        self.remove_unwanted(&wanted, media)?;
        let mut audios: usize = 0;
        let mut videos: usize = 0;
        for (sid, publication) in wanted {
            if !self.subscriptions.contains_key(&sid) {
                match publication.codec {
                    Codec::Opus => audios += 1,
                    Codec::Vp8 | Codec::H264(_) => videos += 1,
                }
            }
        }
        if self.awaiting_offer || (audios == 0 && videos == 0 && !self.negotiation_needed) {
            return Ok(None);
        }
        self.awaiting_offer = true;
        Ok(Some(MediaSectionsRequirement {
            num_audios: audios.saturating_sub(media.free_receivers(Codec::Opus)) as u32,
            num_videos: videos.saturating_sub(media.free_video_receivers()) as u32,
        }))
    }

    pub fn signal_resumed(&mut self) {
        // The old WebSocket may have closed before the client saw the offer request.
        self.awaiting_offer = false;
    }

    fn attach_for_offer(
        &mut self,
        wanted: BTreeMap<String, Publication>,
        media: &mut Transport,
    ) -> Result<(), SafeError> {
        for (sid, publication) in wanted {
            if self.subscriptions.contains_key(&sid) {
                continue;
            }
            if media.free_receivers(publication.codec) == 0 {
                continue;
            }
            let ssrc = self.new_ssrc(None);
            let rtx_ssrc = publication
                .codec
                .is_video()
                .then(|| self.new_ssrc(Some(ssrc)));
            let stream = format!("{}|{sid}", publication.publisher);
            let sender =
                media.add_sender(stream, sid.clone(), ssrc, rtx_ssrc, publication.codec)?;
            self.subscriptions.insert(
                sid,
                Subscription {
                    sender,
                    ssrc,
                    rtx_ssrc,
                    permit: publication.permit,
                    codec: publication.codec,
                    video_started: false,
                    numbers: None,
                    rebase_sequence: false,
                    nack_since: None,
                    last_keyframe_request: None,
                },
            );
        }
        Ok(())
    }

    fn new_ssrc(&self, excluded: Option<u32>) -> u32 {
        loop {
            let candidate = random_u32();
            if candidate != 0
                && Some(candidate) != excluded
                && !self
                    .subscriptions
                    .values()
                    .any(|entry| entry.ssrc == candidate || entry.rtx_ssrc == Some(candidate))
            {
                return candidate;
            }
        }
    }

    fn mids(&self, media: &mut Transport) -> HashMap<String, String> {
        self.subscriptions
            .iter()
            .filter_map(|(track, subscription)| {
                media
                    .sender_mid(subscription.sender)
                    .map(|mid| (mid, track.clone()))
            })
            .collect()
    }

    pub fn offer_from_client(
        &mut self,
        media: &mut Transport,
        membership: &Membership,
        offer: SessionDescription,
    ) -> Result<SessionDescription, SafeError> {
        let id = offer.id;
        media.apply_offer(offer)?;
        self.reservations.retain(|cid, track| {
            if track.visual {
                let sending = media.has_video_source(cid);
                if (track.negotiated_video || track.publication.is_some()) && !sending {
                    membership.remove_publication(&track.track.sid);
                    return false;
                }
                track.negotiated_video = sending;
            }
            true
        });
        let wanted = self.wanted(membership);
        self.remove_unwanted(&wanted, media)?;
        self.attach_for_offer(wanted, media)?;
        let mut answer = media.complete_answer(id)?;
        answer.mid_to_track_id = self.mids(media);
        for (sid, subscription) in &mut self.subscriptions {
            if subscription.codec.is_video() && !subscription.video_started {
                subscription.request_keyframe(membership, sid, Instant::now());
            }
        }
        self.awaiting_offer = false;
        self.negotiation_needed = false;
        Ok(answer)
    }

    pub fn event(
        &mut self,
        media: &mut Transport,
        membership: &Membership,
        event: MediaEvent,
    ) -> Result<(), SafeError> {
        match event {
            MediaEvent::Packet(packet) => self.packet(media, membership, packet),
            MediaEvent::Keyframe { track, permit } => {
                let now = Instant::now();
                for (cid, reservation) in &mut self.reservations {
                    if reservation.track.sid != track || !reservation.visual {
                        continue;
                    }
                    if let Some(source) = &mut reservation.publication {
                        if Arc::ptr_eq(&source.permit, &permit)
                            && permit.allowed(now)
                            && interval_elapsed(source.last_pli, now)
                        {
                            media.request_keyframe(cid, source.ssrc)?;
                            source.last_pli = Some(now);
                        }
                    }
                    break;
                }
                Ok(())
            }
        }
    }

    fn packet(
        &mut self,
        media: &mut Transport,
        membership: &Membership,
        packet: MediaPacket,
    ) -> Result<(), SafeError> {
        let Some(subscription) = self.subscriptions.get_mut(&packet.track) else {
            return Ok(());
        };
        if self.requested.get(&packet.track) == Some(&false)
            || !Arc::ptr_eq(&subscription.permit, &packet.permit)
            || !packet.permit.allowed(Instant::now())
        {
            return Ok(());
        }
        if subscription.codec.is_video() && !subscription.video_started {
            let payload = &packet.packet.payload;
            match subscription.codec {
                Codec::Vp8 if vp8_keyframe_start(payload) => subscription.video_started = true,
                Codec::H264(_) => match h264_start(payload) {
                    H264Start::Idr => subscription.video_started = true,
                    H264Start::Parameters => {}
                    H264Start::Other => {
                        subscription.request_keyframe(membership, &packet.track, Instant::now());
                        return Ok(());
                    }
                },
                _ => {
                    subscription.request_keyframe(membership, &packet.track, Instant::now());
                    return Ok(());
                }
            }
        }
        let header = &packet.packet.header;
        let numbers = subscription.numbers.get_or_insert_with(|| EgressNumbers {
            sequence_offset: (random_u32() as u16).wrapping_sub(header.sequence_number),
            timestamp_offset: random_u32().wrapping_sub(header.timestamp),
            last_sequence: 0,
        });
        let (sequence, timestamp) = numbers.map(
            header.sequence_number,
            header.timestamp,
            std::mem::take(&mut subscription.rebase_sequence),
        );
        media.write_rtp(
            subscription.sender,
            packet.packet,
            subscription.ssrc,
            sequence,
            timestamp,
            subscription.codec,
        )
    }

    pub fn allowed_ssrc(&self, ssrc: u32) -> bool {
        self.subscriptions.iter().any(|(track, entry)| {
            (entry.ssrc == ssrc || entry.rtx_ssrc == Some(ssrc))
                && self.requested.get(track) != Some(&false)
                && entry.permit.allowed(Instant::now())
        })
    }
}

impl Subscription {
    fn wait_for_keyframe(&mut self) {
        if self.video_started {
            self.video_started = false;
            self.rebase_sequence = self.numbers.is_some();
        }
        self.nack_since = None;
    }

    fn request_keyframe(&mut self, membership: &Membership, sid: &str, now: Instant) -> bool {
        if self.permit.allowed(now) && interval_elapsed(self.last_keyframe_request, now) {
            membership.request_keyframe(sid.to_owned(), self.permit.clone());
            self.last_keyframe_request = Some(now);
            return true;
        }
        false
    }
}

fn repair_wait_elapsed(
    observed: &mut Option<(u16, Instant)>,
    nack: &TransportLayerNack,
    now: Instant,
) -> bool {
    if let Some((sequence, since)) = *observed {
        if nack
            .nacks
            .iter()
            .flat_map(|pair| *pair)
            .any(|missing| missing == sequence)
        {
            return now.duration_since(since) >= REPAIR_WAIT;
        }
    }
    *observed = nack.nacks.first().map(|pair| (pair.packet_id, now));
    false
}

fn interval_elapsed(last: Option<Instant>, now: Instant) -> bool {
    last.is_none_or(|sent| now.duration_since(sent) >= KEYFRAME_INTERVAL)
}

fn vp8_keyframe_start(payload: &[u8]) -> bool {
    let Some((&descriptor, mut frame)) = payload.split_first() else {
        return false;
    };
    // The S bit and partition index identify the beginning of the VP8 frame.
    if descriptor & 0x1f != 0x10 {
        return false;
    }
    if descriptor & 0x80 != 0 {
        let Some((&extensions, remainder)) = frame.split_first() else {
            return false;
        };
        let mut skip = 0;
        if extensions & 0x80 != 0 {
            let Some(&picture_id) = remainder.first() else {
                return false;
            };
            skip += if picture_id & 0x80 != 0 { 2 } else { 1 };
        }
        skip += usize::from(extensions & 0x40 != 0);
        skip += usize::from(extensions & 0x30 != 0);
        let Some(remainder) = remainder.get(skip..) else {
            return false;
        };
        frame = remainder;
    }
    frame.first().is_some_and(|tag| tag & 1 == 0) && frame.get(3..6) == Some(&[0x9d, 0x01, 0x2a])
}

#[derive(Debug, PartialEq, Eq)]
enum H264Start {
    Idr,
    Parameters,
    Other,
}

fn h264_start(payload: &[u8]) -> H264Start {
    let Some((&nal, data)) = payload.split_first() else {
        return H264Start::Other;
    };
    if nal & 0x80 != 0 || data.is_empty() {
        return H264Start::Other;
    }
    match nal & 0x1f {
        5 => H264Start::Idr,
        7 | 8 => H264Start::Parameters,
        // FU-A identifies the original NAL type in the fragment header.
        28 if data.len() > 1 && data[0] == 0x85 => H264Start::Idr,
        24 => {
            let mut nal_units = data;
            let mut idr = false;
            let mut parameters = false;
            let mut inter_picture = false;
            while !nal_units.is_empty() {
                let Some((len, remainder)) = nal_units.split_first_chunk::<2>() else {
                    return H264Start::Other;
                };
                let size = usize::from(u16::from_be_bytes(*len));
                let Some((unit, rest)) = remainder.split_at_checked(size) else {
                    return H264Start::Other;
                };
                if unit.len() < 2 || unit[0] & 0x80 != 0 {
                    return H264Start::Other;
                }
                match unit[0] & 0x1f {
                    1..=4 => inter_picture = true,
                    5 => idr = true,
                    7 | 8 => parameters = true,
                    6 | 9..=23 => {}
                    _ => return H264Start::Other,
                }
                nal_units = rest;
            }
            if idr && !inter_picture {
                H264Start::Idr
            } else if parameters && !inter_picture {
                H264Start::Parameters
            } else {
                H264Start::Other
            }
        }
        _ => H264Start::Other,
    }
}

fn random_u32() -> u32 {
    u32::from_str_radix(&random_correlation_id()[..8], 16).unwrap()
}

#[cfg(test)]
mod tests {
    use super::{EgressNumbers, H264Start, REPAIR_WAIT, h264_start, repair_wait_elapsed};
    use rtc::rtcp::transport_feedbacks::transport_layer_nack::{NackPair, TransportLayerNack};
    use std::time::{Duration, Instant};

    #[test]
    fn repeated_nack_waits_for_the_same_missing_packet() {
        let now = Instant::now();
        let nack = |packet_id| TransportLayerNack {
            nacks: vec![NackPair {
                packet_id,
                lost_packets: 0,
            }],
            ..Default::default()
        };
        let mut observed = None;
        assert!(!repair_wait_elapsed(&mut observed, &nack(17), now));
        assert!(!repair_wait_elapsed(
            &mut observed,
            &nack(17),
            now + REPAIR_WAIT - Duration::from_millis(1)
        ));
        assert!(repair_wait_elapsed(
            &mut observed,
            &nack(17),
            now + REPAIR_WAIT
        ));
        assert!(!repair_wait_elapsed(
            &mut observed,
            &nack(18),
            now + REPAIR_WAIT
        ));
        assert!(repair_wait_elapsed(
            &mut observed,
            &nack(18),
            now + REPAIR_WAIT * 2
        ));
    }

    #[test]
    fn keyframe_rebase_skips_only_intentional_gaps_and_keeps_timestamp_offset() {
        let mut numbers = EgressNumbers {
            sequence_offset: 0,
            timestamp_offset: 80,
            last_sequence: 0,
        };
        assert_eq!(numbers.map(u16::MAX, 100, false), (u16::MAX, 180));
        assert_eq!(numbers.map(20, 200, true), (0, 280));
        assert_eq!(numbers.map(22, 300, false), (2, 380));
    }

    #[test]
    fn h264_start_checks_idr_fragment_boundaries_and_aggregate_lengths() {
        assert_eq!(h264_start(&[0x65, 0x88]), H264Start::Idr);
        assert_eq!(h264_start(&[0x7c, 0x85, 0x88]), H264Start::Idr);
        assert_eq!(h264_start(&[0x7c, 0x05, 0x88]), H264Start::Other);
        assert_eq!(h264_start(&[0x7c, 0xc5, 0x88]), H264Start::Other);
        assert_eq!(
            h264_start(&[0x78, 0, 2, 0x67, 0x42, 0, 2, 0x68, 0x01]),
            H264Start::Parameters
        );
        assert_eq!(
            h264_start(&[0x78, 0, 2, 0x67, 0x42, 0, 2, 0x65, 0x88]),
            H264Start::Idr
        );
        assert_eq!(h264_start(&[0x78, 0, 4, 0x65, 0x88]), H264Start::Other);
        assert_eq!(
            h264_start(&[0x78, 0, 2, 0x67, 0x42, 0, 2, 0x61, 0x88]),
            H264Start::Other
        );
    }
}
