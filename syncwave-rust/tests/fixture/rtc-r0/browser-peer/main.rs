use std::collections::BTreeSet;
use std::error::Error;
use std::io::{self, BufRead, ErrorKind, Write};
use std::net::{SocketAddr, UdpSocket};
use std::sync::Arc;
use std::sync::mpsc::{self, TryRecvError};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[cfg(feature = "rtc-engine")]
mod rtc_peer;
#[cfg(feature = "str0m-engine")]
mod str0m_peer;
mod twcc;
mod weak_network;

type Result<T> = std::result::Result<T, Box<dyn Error>>;
type SendDatagram<'a> = dyn FnMut(&[u8], SocketAddr) -> io::Result<()> + 'a;

trait Peer {
    fn answer(&mut self, offer: String, now: Instant) -> Result<String>;
    fn receive(&mut self, packet: &[u8], from: SocketAddr, now: Instant) -> Result<()>;
    fn drive(
        &mut self,
        send: &mut SendDatagram<'_>,
        now: Instant,
        events: &mut PeerEvents,
    ) -> Result<()>;
    fn send_media(&mut self, packet: EncodedPacket, now: Instant) -> Result<()>;
    fn request_keyframe(&mut self, kind: KeyframeRequest, now: Instant) -> Result<bool>;
    fn bitrate_estimate(&mut self) -> Option<u64>;
    fn retire_media(&mut self, media: Media) -> Result<()>;
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum TwccMode {
    #[default]
    Off,
    ObserveDefault,
    CongestionControl,
}

#[derive(Clone, Copy)]
enum Media {
    Audio,
    Video,
}

#[derive(Clone, Copy)]
enum KeyframeRequest {
    Pli,
    Fir,
}

#[derive(Clone, Copy, Default)]
enum VideoCodec {
    #[default]
    Vp8,
    H264 {
        profile: u32,
        mode: u8,
    },
}

impl VideoCodec {
    fn parse_h264(value: &str) -> Result<Self> {
        let (profile, mode) = value.split_once('/').ok_or("expected H264 profile/mode")?;
        let mode = mode.parse::<u8>()?;
        if profile.len() != 6 || mode > 1 {
            return Err("invalid H264 profile or packetization mode".into());
        }
        Ok(Self::H264 {
            profile: u32::from_str_radix(profile, 16)?,
            mode,
        })
    }

    fn fmtp(self) -> String {
        match self {
            Self::Vp8 => String::new(),
            Self::H264 { profile, mode } => format!(
                "level-asymmetry-allowed=1;packetization-mode={mode};profile-level-id={profile:06x}"
            ),
        }
    }
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct H264Packets {
    single_nal: u64,
    stap_a: u64,
    fu_a: u64,
    other: u64,
    malformed: u64,
    sps: BTreeSet<String>,
}

impl H264Packets {
    fn observe(&mut self, payload: &[u8]) {
        match payload.first().map(|byte| byte & 31) {
            Some(1..=23) => {
                self.single_nal += 1;
                self.observe_nal(payload);
            }
            Some(24) => {
                self.stap_a += 1;
                let mut entries = &payload[1..];
                while !entries.is_empty() {
                    let [hi, lo, ..] = entries else {
                        self.malformed += 1;
                        return;
                    };
                    let size = u16::from_be_bytes([*hi, *lo]) as usize;
                    let Some(nal) = entries.get(2..2 + size).filter(|nal| !nal.is_empty()) else {
                        self.malformed += 1;
                        return;
                    };
                    self.observe_nal(nal);
                    entries = &entries[2 + size..];
                }
            }
            Some(28) => {
                self.fu_a += 1;
                if payload.get(1).is_some_and(|header| header & 0x9f == 0x87) {
                    self.observe_sps(payload.get(2..));
                }
            }
            _ => self.other += 1,
        }
    }

    fn observe_nal(&mut self, nal: &[u8]) {
        if nal[0] & 31 == 7 {
            self.observe_sps(nal.get(1..));
        }
    }

    fn observe_sps(&mut self, body: Option<&[u8]>) {
        if let Some([profile, constraints, level, ..]) = body {
            self.sps
                .insert(format!("{profile:02x}{constraints:02x}{level:02x}"));
        } else {
            self.malformed += 1;
        }
    }
}

struct EncodedPacket {
    media: Media,
    sequence: u64,
    timestamp: u32,
    marker: bool,
    payload: Arc<[u8]>,
}

#[derive(Default)]
struct PeerEvents {
    media: Vec<EncodedPacket>,
    plis: u64,
    firs: u64,
    feedback: Vec<twcc::Report>,
}

#[derive(Serialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
struct WireRtp {
    payload_type: u8,
    sequence: u16,
    timestamp: u32,
    ssrc: u32,
}

impl WireRtp {
    fn parse(bytes: &[u8]) -> Option<Self> {
        let [
            first,
            second,
            seq_hi,
            seq_lo,
            ts_a,
            ts_b,
            ts_c,
            ts_d,
            ssrc_a,
            ssrc_b,
            ssrc_c,
            ssrc_d,
            ..,
        ] = bytes
        else {
            return None;
        };
        (*first >> 6 == 2 && first & 0x20 == 0).then(|| Self {
            payload_type: second & 0x7f,
            sequence: u16::from_be_bytes([*seq_hi, *seq_lo]),
            timestamp: u32::from_be_bytes([*ts_a, *ts_b, *ts_c, *ts_d]),
            ssrc: u32::from_be_bytes([*ssrc_a, *ssrc_b, *ssrc_c, *ssrc_d]),
        })
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct LossTrace {
    primary: u8,
    rtx: Option<u8>,
    dropped: Option<WireRtp>,
    primary_retransmits: u64,
    rtx_same_timestamp: u64,
    burst_ms: Option<u64>,
    #[serde(skip)]
    burst_started: Option<Instant>,
    primary_dropped: u64,
    rtx_dropped: u64,
}

impl LossTrace {
    fn drop_datagram(&mut self, bytes: &[u8]) -> bool {
        let Some(packet) = WireRtp::parse(bytes) else {
            return false;
        };
        if let Some(ms) = self.burst_ms {
            if packet.payload_type == self.primary && self.burst_started.is_none() {
                self.burst_started = Some(Instant::now());
            }
            if self
                .burst_started
                .is_some_and(|start| start.elapsed() < Duration::from_millis(ms))
            {
                if packet.payload_type == self.primary {
                    self.primary_dropped += 1;
                    self.dropped.get_or_insert(packet);
                    return true;
                }
                if Some(packet.payload_type) == self.rtx {
                    self.rtx_dropped += 1;
                    return true;
                }
            }
            return false;
        }
        if let Some(dropped) = self.dropped {
            self.primary_retransmits += u64::from(dropped == packet);
            self.rtx_same_timestamp += u64::from(
                Some(packet.payload_type) == self.rtx
                    && packet.timestamp == dropped.timestamp
                    && packet.ssrc != dropped.ssrc,
            );
        } else if packet.payload_type == self.primary {
            self.dropped = Some(packet);
            self.primary_dropped += 1;
            return true;
        }
        false
    }
}

struct Endpoint {
    socket: UdpSocket,
    peer: Box<dyn Peer>,
    negotiated: bool,
    udp_resets: u64,
    loss: Option<LossTrace>,
    twcc: Option<twcc::Trace>,
    retired: bool,
    weak_network: Option<weak_network::WeakNetwork>,
}

impl Endpoint {
    fn new(engine: &str, video: VideoCodec, twcc: TwccMode) -> Result<Self> {
        let socket = UdpSocket::bind("127.0.0.1:0")?;
        socket.set_nonblocking(true)?;
        let local = socket.local_addr()?;
        let peer: Box<dyn Peer> = match engine {
            #[cfg(feature = "str0m-engine")]
            "str0m" => Box::new(str0m_peer::Str0mPeer::new(local, video, twcc)?),
            #[cfg(feature = "rtc-engine")]
            "rtc" => Box::new(rtc_peer::RtcPeer::new(local, video, twcc)?),
            _ => return Err("candidate is not available in this fixture binary".into()),
        };
        Ok(Self {
            socket,
            peer,
            negotiated: false,
            udp_resets: 0,
            loss: None,
            twcc: (twcc != TwccMode::Off).then(twcc::Trace::default),
            retired: false,
            weak_network: None,
        })
    }

    fn receive_now(
        &mut self,
        bytes: &[u8],
        from: SocketAddr,
        events: &mut PeerEvents,
    ) -> Result<()> {
        if let Some(trace) = self.twcc.as_mut() {
            trace.observe_wire(bytes, false, false);
        }
        self.peer.receive(bytes, from, Instant::now())?;
        self.drive(events)
    }

    fn pump(&mut self, events: &mut PeerEvents) -> Result<bool> {
        if !self.negotiated {
            return Ok(false);
        }
        self.drive(events)?;
        let mut buffer = [0; 2048];
        let mut received = false;
        for _ in 0..32 {
            let datagram = self
                .weak_network
                .as_mut()
                .and_then(|network| network.inbound.pop_due(Instant::now()));
            let Some((bytes, from)) = datagram else { break };
            self.receive_now(&bytes, from, events)?;
            received = true;
        }
        for _ in 0..32 {
            match self.socket.recv_from(&mut buffer) {
                Ok((len, from)) => {
                    if let Some(network) =
                        self.weak_network.as_mut().filter(|network| network.active)
                    {
                        network.inbound.offer(&buffer[..len], from, Instant::now());
                    } else {
                        self.receive_now(&buffer[..len], from, events)?;
                    }
                    received = true;
                }
                Err(err) if err.kind() == ErrorKind::WouldBlock => break,
                // Winsock can report an ICMP port-unreachable response to a previous ICE probe.
                Err(err) if cfg!(windows) && err.raw_os_error() == Some(10054) => {
                    self.udp_resets += 1
                }
                Err(err) => return Err(err.into()),
            }
        }
        Ok(received)
    }

    fn drive(&mut self, events: &mut PeerEvents) -> Result<()> {
        if let Some(network) = self.weak_network.as_mut() {
            while let Some((bytes, to)) = network.outbound.pop_due(Instant::now()) {
                self.socket.send_to(&bytes, to)?;
            }
        }
        let mut send = |bytes: &[u8], to| {
            if let Some(network) = self.weak_network.as_mut().filter(|network| network.active) {
                network.outbound.offer(bytes, to, Instant::now());
                return Ok(());
            }
            let dropped = self
                .loss
                .as_mut()
                .is_some_and(|trace| trace.drop_datagram(bytes));
            if !dropped {
                self.socket.send_to(bytes, to)?;
            }
            if let Some(trace) = self.twcc.as_mut() {
                trace.observe_wire(bytes, true, dropped);
            }
            Ok(())
        };
        self.peer.drive(&mut send, Instant::now(), events)?;
        if let Some(trace) = self.twcc.as_mut() {
            for report in events.feedback.drain(..) {
                trace.observe_report(report);
            }
        }
        Ok(())
    }

    fn twcc_snapshot(&mut self) -> Option<Value> {
        self.twcc
            .as_ref()
            .map(|trace| trace.snapshot(self.peer.bitrate_estimate()))
    }
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Command {
    Offer {
        sdp: String,
        #[serde(default)]
        subscriber: bool,
    },
    DropVideo {
        primary: u8,
        rtx: Option<u8>,
        burst_ms: Option<u64>,
    },
    ImpairSubscriber {
        seed: u64,
    },
    RestoreSubscriber,
    Snapshot,
    RetireSubscription,
    Finish,
}

fn reply(value: Value) -> Result<()> {
    let mut stdout = io::stdout().lock();
    writeln!(stdout, "{value}")?;
    stdout.flush()?;
    Ok(())
}

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let engine = args.next().ok_or("expected candidate name")?;
    let mut bridge = false;
    let mut video = VideoCodec::default();
    let mut sender_video = None;
    let mut twcc = TwccMode::default();
    for arg in args {
        if arg == "--bridge" {
            bridge = true;
        } else if let Some(value) = arg.strip_prefix("--h264=") {
            video = VideoCodec::parse_h264(value)?;
        } else if let Some(value) = arg.strip_prefix("--h264-send=") {
            sender_video = Some(VideoCodec::parse_h264(value)?);
        } else if arg == "--twcc" {
            twcc = TwccMode::CongestionControl;
        } else if arg == "--twcc-default" {
            twcc = TwccMode::ObserveDefault;
        } else {
            return Err("unknown fixture mode".into());
        }
    }
    let mut publisher = Endpoint::new(&engine, sender_video.unwrap_or(video), twcc)?;
    let mut subscriber = bridge
        .then(|| Endpoint::new(&engine, video, twcc))
        .transpose()?;
    let mut h264_packets = matches!(video, VideoCodec::H264 { .. }).then(H264Packets::default);

    let (send, commands) = mpsc::sync_channel(1);
    std::thread::spawn(move || {
        for line in io::stdin().lock().lines() {
            let command = line.map_err(|err| err.to_string()).and_then(|line| {
                if line.len() > 65_536 {
                    return Err("command exceeds 64 KiB".into());
                }
                serde_json::from_str::<Command>(&line).map_err(|err| err.to_string())
            });
            if send.send(command).is_err() {
                break;
            }
        }
    });

    let started = Instant::now();
    let mut forwarded = [0u64; 2];
    let mut inbound = PeerEvents::default();
    let mut subscriber_events = PeerEvents::default();
    let mut write_events = PeerEvents::default();
    let mut subscriber_plis = 0u64;
    let mut upstream_pli_requests = 0u64;
    let mut subscriber_firs = 0u64;
    let mut upstream_fir_requests = 0u64;
    while started.elapsed() < Duration::from_secs(60) {
        match commands.try_recv() {
            Ok(Ok(Command::Offer {
                sdp,
                subscriber: for_subscriber,
            })) => {
                let endpoint = if for_subscriber {
                    subscriber
                        .as_mut()
                        .ok_or("subscriber offered in loopback mode")?
                } else {
                    &mut publisher
                };
                let sdp = endpoint.peer.answer(sdp, Instant::now())?;
                if let Some(trace) = endpoint.twcc.as_mut() {
                    trace.set_answer(&sdp)?;
                }
                reply(json!({ "type": "answer", "sdp": sdp }))?;
                endpoint.negotiated = true;
            }
            Ok(Ok(Command::DropVideo {
                primary,
                rtx,
                burst_ms,
            })) => {
                let endpoint = subscriber.as_mut().ok_or("loss requires a subscriber")?;
                if !endpoint.negotiated
                    || endpoint.loss.is_some()
                    || endpoint.weak_network.is_some()
                    || !(96..=127).contains(&primary)
                    || rtx.is_some_and(|pt| pt == primary || !(96..=127).contains(&pt))
                    || burst_ms.is_some_and(|ms| !(500..=3000).contains(&ms))
                {
                    return Err("invalid loss injection configuration".into());
                }
                endpoint.loss = Some(LossTrace {
                    primary,
                    rtx,
                    dropped: None,
                    primary_retransmits: 0,
                    rtx_same_timestamp: 0,
                    burst_ms,
                    burst_started: None,
                    primary_dropped: 0,
                    rtx_dropped: 0,
                });
                reply(json!({ "type": "loss_armed" }))?;
            }
            Ok(Ok(Command::ImpairSubscriber { seed })) => {
                let endpoint = subscriber
                    .as_mut()
                    .ok_or("weak network requires a subscriber")?;
                if !endpoint.negotiated
                    || endpoint.weak_network.is_some()
                    || endpoint.loss.is_some()
                    || endpoint.twcc.is_some()
                {
                    return Err("invalid subscriber network transition".into());
                }
                endpoint.weak_network = Some(weak_network::WeakNetwork::new(Instant::now(), seed));
                reply(json!({ "type": "subscriber_impaired" }))?;
            }
            Ok(Ok(Command::RestoreSubscriber)) => {
                let network = subscriber
                    .as_mut()
                    .and_then(|peer| peer.weak_network.as_mut())
                    .filter(|network| network.active)
                    .ok_or("subscriber is not impaired")?;
                network.active = false;
                reply(json!({ "type": "subscriber_restored" }))?;
            }
            Ok(Ok(Command::RetireSubscription)) => {
                let target = subscriber
                    .as_mut()
                    .ok_or("subscription retirement requires a subscriber")?;
                if !target.negotiated || target.retired {
                    return Err("invalid subscription retirement state".into());
                }
                target.retired = true;
                for media in [Media::Audio, Media::Video] {
                    target.peer.retire_media(media)?;
                    target.drive(&mut subscriber_events)?;
                }
                reply(json!({ "type": "subscription_retired" }))?;
            }
            Ok(Ok(command @ (Command::Snapshot | Command::Finish))) => {
                let resets =
                    publisher.udp_resets + subscriber.as_ref().map_or(0, |peer| peer.udp_resets);
                let finish = matches!(command, Command::Finish);
                let publisher_twcc = publisher.twcc_snapshot();
                let subscriber_twcc = subscriber.as_mut().and_then(Endpoint::twcc_snapshot);
                let loss = subscriber
                    .as_ref()
                    .and_then(|endpoint| endpoint.loss.as_ref());
                let weak_network = subscriber
                    .as_ref()
                    .and_then(|endpoint| endpoint.weak_network.as_ref())
                    .map(weak_network::WeakNetwork::snapshot);
                let burst_ended = loss
                    .and_then(|trace| trace.burst_started.zip(trace.burst_ms))
                    .is_some_and(|(start, ms)| start.elapsed() >= Duration::from_millis(ms));
                reply(
                    json!({ "type": if finish { "finished" } else { "snapshot" }, "audioPackets": forwarded[0],
                    "videoPackets": forwarded[1], "udpProbeResets": resets, "loss": loss, "burstEnded": burst_ended,
                    "subscriberPlis": subscriber_plis, "upstreamPliRequests": upstream_pli_requests,
                    "subscriberFirs": subscriber_firs, "upstreamFirRequests": upstream_fir_requests,
                    "h264Packets": h264_packets, "weakNetwork": weak_network,
                    "twcc": { "publisher": publisher_twcc, "subscriber": subscriber_twcc } }),
                )?;
                if finish {
                    return Ok(());
                }
            }
            Ok(Err(err)) => return Err(err.into()),
            Err(TryRecvError::Disconnected) => return Err("browser runner closed stdin".into()),
            Err(TryRecvError::Empty) => {}
        }
        if !publisher.negotiated && !subscriber.as_ref().is_some_and(|peer| peer.negotiated) {
            std::thread::sleep(Duration::from_millis(2));
            continue;
        }
        let mut received = publisher.pump(&mut inbound)?;
        inbound.plis = 0;
        inbound.firs = 0;
        if let Some(peer) = subscriber.as_mut() {
            received |= peer.pump(&mut subscriber_events)?;
            if !subscriber_events.media.is_empty() {
                return Err("recvonly browser published RTP".into());
            }
            let new_plis = std::mem::take(&mut subscriber_events.plis);
            subscriber_plis += new_plis;
            if new_plis > 0
                && !peer.retired
                && publisher
                    .peer
                    .request_keyframe(KeyframeRequest::Pli, Instant::now())?
            {
                upstream_pli_requests += 1;
                publisher.drive(&mut inbound)?;
            }
            let new_firs = std::mem::take(&mut subscriber_events.firs);
            subscriber_firs += new_firs;
            if new_firs > 0
                && !peer.retired
                && publisher
                    .peer
                    .request_keyframe(KeyframeRequest::Fir, Instant::now())?
            {
                upstream_fir_requests += 1;
                publisher.drive(&mut inbound)?;
            }
        }
        let target = subscriber.as_mut().unwrap_or(&mut publisher);
        for packet in inbound.media.drain(..) {
            if matches!(packet.media, Media::Video)
                && let Some(trace) = h264_packets.as_mut()
            {
                trace.observe(&packet.payload);
            }
            if target.negotiated && !target.retired {
                forwarded[match packet.media {
                    Media::Audio => 0,
                    Media::Video => 1,
                }] += 1;
                target.peer.send_media(packet, Instant::now())?;
                target.drive(&mut write_events)?;
            }
        }
        if !write_events.media.is_empty() {
            return Err("unexpected media queued while forwarding RTP".into());
        }
        subscriber_events.plis += std::mem::take(&mut write_events.plis);
        subscriber_events.firs += std::mem::take(&mut write_events.firs);
        if !received {
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    Err("browser fixture exceeded 60 seconds".into())
}
