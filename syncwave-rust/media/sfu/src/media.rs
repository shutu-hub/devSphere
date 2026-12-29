use std::{
    collections::{HashMap, HashSet, VecDeque},
    io,
    net::{IpAddr, SocketAddr},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
    time::Instant,
};

use bytes::BytesMut;
use rtc::{
    data_channel::RTCDataChannelInit,
    interceptor::{
        Attribute, CongestionControlBuilder, Interceptor, NackGeneratorBuilder,
        NackResponderBuilder, Packet as InterceptorPacket, Registry, Slot, StreamInfo,
        TaggedPacket, TwccReceiverBuilder, TwccSenderBuilder,
    },
    media_stream::MediaStreamTrack,
    peer_connection::{
        configuration::interceptor_registry::{
            configure_rtcp_reports, configure_simulcast_extension_headers,
        },
        configuration::media_engine::{
            MediaEngine, MIME_TYPE_H264, MIME_TYPE_OPUS, MIME_TYPE_RTX, MIME_TYPE_VP8,
        },
        event::{RTCPeerConnectionEvent, RTCTrackEvent},
        message::{RTCMessage, TaggedRTCMessage},
        sdp::RTCSessionDescription,
        state::RTCPeerConnectionState,
        transport::{CandidateConfig, CandidateHostConfig, RTCIceCandidate, RTCIceCandidateInit},
        RTCPeerConnection, RTCPeerConnectionBuilder,
    },
    rtcp::{
        payload_feedbacks::picture_loss_indication::PictureLossIndication,
        transport_feedbacks::transport_layer_nack::TransportLayerNack,
    },
    rtp::{header::Header, packet::Packet},
    rtp_transceiver::{
        rtp_sender::{
            RTCPFeedback, RTCRtpCodec, RTCRtpCodecParameters, RTCRtpCodingParameters,
            RTCRtpEncodingParameters, RTCRtpHeaderExtensionCapability, RTCRtpRtxParameters,
            RtpCodecKind,
        },
        RTCRtpReceiverId, RTCRtpSenderId,
    },
    sansio::Protocol,
    shared::{error::Error as RtcError, TaggedBytesMut, TransportContext, TransportProtocol},
};
use syncwave_platform::SafeError;
use tokio::net::UdpSocket;

use crate::signaling::livekit::SessionDescription;
use crate::video_layers::VideoEncoding;
use crate::video_pacer::{
    layer_switch_key, trace_millis, VideoPacer, TWCC_URI, VIDEO_REPAIR_HISTORY,
};
use crate::video_probe::{ProbingGcc, VideoProbe};

pub(crate) struct Transport {
    pub socket: UdpSocket,
    local: SocketAddr,
    rtc: RTCPeerConnection,
    receivers: HashMap<String, RTCRtpReceiverId>,
    video_sources: HashSet<String>,
    video_estimate: Arc<AtomicU64>,
    video_layer_switch: Arc<AtomicU64>,
    video_probe: Arc<VideoProbe>,
    egress_trace: Option<u128>,
}

#[derive(Default)]
pub(crate) struct Activity {
    pub connected: bool,
    pub packets: Vec<IngressPacket>,
    pub closed_tracks: Vec<String>,
    pub picture_loss: Vec<u32>,
    pub nack: Vec<TransportLayerNack>,
}

pub(crate) struct IngressPacket {
    pub cid: String,
    pub codec: Codec,
    pub encoding: VideoEncoding,
    pub negotiated_layers: u8,
    pub packet: Packet,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Codec {
    Opus,
    Vp8,
    H264(H264Format),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct H264Format(u32, u8);

const H264_HIGH_LEVEL_31: u32 = 0x64001f;

// The profiles and packetization modes exercised by the fixed R0 browser matrix.
const H264_FORMATS: [H264Format; 7] = [
    H264Format(0x42001f, 0),
    H264Format(0x42001f, 1),
    H264Format(0x42e01f, 0),
    H264Format(0x42e01f, 1),
    H264Format(0x4d001f, 0),
    H264Format(0x4d001f, 1),
    H264Format(H264_HIGH_LEVEL_31, 1),
];

fn fmtp_value<'a>(fmtp: &'a str, name: &str) -> Option<&'a str> {
    fmtp.split(';')
        .filter_map(|pair| pair.trim().split_once('='))
        .find_map(|(key, value)| key.eq_ignore_ascii_case(name).then_some(value.trim()))
}

fn constrain_asymmetric_high_offer(fmtp: &str) -> Option<String> {
    if fmtp_value(fmtp, "packetization-mode") != Some("1")
        || fmtp_value(fmtp, "level-asymmetry-allowed") != Some("1")
    {
        return None;
    }
    let profile = u32::from_str_radix(fmtp_value(fmtp, "profile-level-id")?, 16).ok()?;
    if profile >> 8 != H264_HIGH_LEVEL_31 >> 8
        || !matches!(
            profile & 0xff,
            32 | 40 | 41 | 42 | 50 | 51 | 52 | 60 | 61 | 62
        )
    {
        return None;
    }
    Some(
        fmtp.split(';')
            .map(|part| {
                if part
                    .trim()
                    .split_once('=')
                    .is_some_and(|(key, _)| key.eq_ignore_ascii_case("profile-level-id"))
                {
                    format!("profile-level-id={H264_HIGH_LEVEL_31:06x}")
                } else {
                    part.to_owned()
                }
            })
            .collect::<Vec<_>>()
            .join(";"),
    )
}

impl H264Format {
    fn parse(fmtp: &str) -> Option<Self> {
        let profile =
            u32::from_str_radix(fmtp_value(fmtp, "profile-level-id").unwrap_or("42e01f"), 16)
                .ok()?;
        let mode = fmtp_value(fmtp, "packetization-mode")
            .unwrap_or("0")
            .parse()
            .ok()?;
        let format = Self(profile, mode);
        H264_FORMATS.contains(&format).then_some(format)
    }
}

impl Codec {
    pub const fn mime(self) -> &'static str {
        match self {
            Self::Opus => MIME_TYPE_OPUS,
            Self::Vp8 => MIME_TYPE_VP8,
            Self::H264(_) => MIME_TYPE_H264,
        }
    }

    const fn kind(self) -> RtpCodecKind {
        match self {
            Self::Opus => RtpCodecKind::Audio,
            Self::Vp8 | Self::H264(_) => RtpCodecKind::Video,
        }
    }

    const fn media_name(self) -> &'static str {
        match self {
            Self::Opus => "audio",
            Self::Vp8 | Self::H264(_) => "video",
        }
    }

    pub const fn is_video(self) -> bool {
        !matches!(self, Self::Opus)
    }

    fn rtp_codec(self) -> RTCRtpCodec {
        match self {
            Self::Opus => RTCRtpCodec {
                mime_type: self.mime().into(),
                clock_rate: 48_000,
                channels: 2,
                sdp_fmtp_line: "minptime=10;useinbandfec=1".into(),
                ..Default::default()
            },
            Self::Vp8 | Self::H264(_) => RTCRtpCodec {
                mime_type: self.mime().into(),
                clock_rate: 90_000,
                sdp_fmtp_line: match self {
                    Self::H264(H264Format(profile, mode)) => format!(
                        "level-asymmetry-allowed=1;packetization-mode={mode};profile-level-id={profile:06x}"
                    ),
                    _ => String::new(),
                },
                rtcp_feedback: vec![
                    RTCPFeedback {
                        typ: "nack".into(),
                        parameter: String::new(),
                    },
                    RTCPFeedback {
                        typ: "nack".into(),
                        parameter: "pli".into(),
                    },
                ],
                ..Default::default()
            },
        }
    }

    fn from_negotiated(kind: RtpCodecKind, params: &RTCRtpCodec) -> Option<Self> {
        if kind == RtpCodecKind::Video && params.mime_type.eq_ignore_ascii_case(MIME_TYPE_H264) {
            return H264Format::parse(&params.sdp_fmtp_line).map(Self::H264);
        }
        [Self::Opus, Self::Vp8].into_iter().find(|codec| {
            codec.kind() == kind && codec.mime().eq_ignore_ascii_case(&params.mime_type)
        })
    }

    fn offered_in(self, section: &str) -> bool {
        let payloads = section
            .lines()
            .next()
            .map(|line| line.split_ascii_whitespace().skip(3));
        payloads.into_iter().flatten().any(|payload| {
            let field = |name| {
                section.lines().find_map(|line| {
                    let (pt, value) = line.strip_prefix(name)?.split_once(' ')?;
                    (pt == payload).then_some(value)
                })
            };
            let Some(rtpmap) = field("a=rtpmap:") else {
                return false;
            };
            let Some((name, _)) = rtpmap.split_once('/') else {
                return false;
            };
            let Some((_, codec_name)) = self.mime().split_once('/') else {
                return false;
            };
            if !name.eq_ignore_ascii_case(codec_name) {
                return false;
            }
            match self {
                Self::H264(format) => {
                    H264Format::parse(field("a=fmtp:").unwrap_or_default()) == Some(format)
                }
                _ => true,
            }
        })
    }
}

impl Transport {
    pub async fn bind(ip: IpAddr) -> Result<Self, SafeError> {
        let failed = || SafeError("sfu_transport_init_failed");
        let socket = UdpSocket::bind(SocketAddr::new(ip, 0))
            .await
            .map_err(|_| failed())?;
        let local = socket.local_addr().map_err(|_| failed())?;
        let mut engine = MediaEngine::default();
        for (codec, payload_type) in [(Codec::Opus, 111), (Codec::Vp8, 96)]
            .into_iter()
            .chain(H264_FORMATS.into_iter().map(Codec::H264).zip(102..))
        {
            engine
                .register_codec(
                    RTCRtpCodecParameters {
                        rtp_codec: codec.rtp_codec(),
                        payload_type,
                    },
                    codec.kind(),
                )
                .map_err(|_| failed())?;
            if codec.is_video() {
                engine
                    .register_codec(
                        RTCRtpCodecParameters {
                            rtp_codec: RTCRtpCodec {
                                mime_type: MIME_TYPE_RTX.to_owned(),
                                clock_rate: 90_000,
                                sdp_fmtp_line: format!("apt={payload_type}"),
                                ..Default::default()
                            },
                            payload_type: if payload_type == 96 {
                                97
                            } else {
                                payload_type + 10
                            },
                        },
                        codec.kind(),
                    )
                    .map_err(|_| failed())?;
            }
        }
        let interceptors = Registry::new()
            .with(
                Slot::NackResponder,
                NackResponderBuilder::new()
                    .with_size(VIDEO_REPAIR_HISTORY)
                    .build(),
            )
            .with(Slot::NackGenerator, NackGeneratorBuilder::new().build())
            .with(
                Slot::from(Slot::JitterBuffer.slot() + 1),
                MediaFeedbackDelivery::default(),
            );
        configure_simulcast_extension_headers(&mut engine).map_err(|_| failed())?;
        // Advertise transport feedback on the video media sections.
        engine.register_feedback(
            RTCPFeedback {
                typ: "transport-cc".into(),
                parameter: String::new(),
            },
            RtpCodecKind::Video,
        );
        engine
            .register_header_extension(
                RTCRtpHeaderExtensionCapability {
                    uri: TWCC_URI.into(),
                },
                RtpCodecKind::Video,
                None,
            )
            .map_err(|_| failed())?;
        let now = Instant::now();
        let video_estimate = Arc::new(AtomicU64::new(0));
        let video_layer_switch = Arc::new(AtomicU64::new(0));
        let video_probe = Arc::new(VideoProbe::new(local.port()));
        let interceptors = configure_rtcp_reports(interceptors)
            .with(Slot::TwccSender, TwccSenderBuilder::new().build())
            .with(Slot::TwccReceiver, TwccReceiverBuilder::new().build())
            .with(
                Slot::CongestionControl,
                CongestionControlBuilder::new(ProbingGcc::new(video_probe.clone())).build(),
            )
            .with(
                Slot::Pacer,
                VideoPacer::new(
                    now,
                    video_estimate.clone(),
                    video_layer_switch.clone(),
                    video_probe.clone(),
                    local.port(),
                ),
            );
        let mut rtc = RTCPeerConnectionBuilder::new()
            .with_media_engine(engine)
            .with_interceptor_registry(interceptors)
            .build(now)
            .map_err(|_| failed())?;
        // Negotiate the SDK's reserved channels while keeping data forwarding disabled.
        for (id, name, reliable) in [
            (100, "_reliable", true),
            (101, "_lossy", false),
            (102, "_data_track", false),
        ] {
            rtc.create_data_channel(
                name,
                Some(RTCDataChannelInit {
                    negotiated: Some(id),
                    ordered: reliable,
                    max_retransmits: (!reliable).then_some(0),
                    ..Default::default()
                }),
            )
            .map_err(|_| failed())?;
        }
        let candidate = CandidateHostConfig {
            base_config: CandidateConfig {
                network: "udp".into(),
                address: ip.to_string(),
                port: local.port(),
                component: 1,
                ..Default::default()
            },
            tcp_type: Default::default(),
        }
        .new_candidate_host()
        .map_err(|_| failed())?;
        rtc.add_local_candidate(
            RTCIceCandidate::from(&candidate)
                .to_json()
                .map_err(|_| failed())?,
        )
        .map_err(|_| failed())?;
        Ok(Self {
            socket,
            local,
            rtc,
            receivers: HashMap::new(),
            video_sources: HashSet::new(),
            video_estimate,
            video_layer_switch,
            video_probe,
            egress_trace: (std::env::var("SYNCWAVE_SFU_TRACE_EGRESS").as_deref() == Ok("1"))
                .then_some(0),
        })
    }

    pub fn answer(&mut self, offer: SessionDescription) -> Result<SessionDescription, SafeError> {
        let id = offer.id;
        self.apply_offer(offer)?;
        self.complete_answer(id)
    }

    pub fn apply_offer(&mut self, offer: SessionDescription) -> Result<(), SafeError> {
        let invalid = || SafeError("sfu_sdp_offer_invalid");
        if offer.r#type != "offer" {
            return Err(invalid());
        }
        let remote = RTCSessionDescription::offer(offer.sdp).map_err(|_| invalid())?;
        let mut description = remote.unmarshal().map_err(|_| invalid())?;
        let mut constrained = false;
        for section in description
            .media_descriptions
            .iter_mut()
            .filter(|section| section.media_name.media == "video")
        {
            let h264 = section
                .attributes
                .iter()
                .filter_map(|attribute| {
                    if attribute.key != "rtpmap" {
                        return None;
                    }
                    let (pt, codec) = attribute.value.as_deref()?.split_once(' ')?;
                    codec
                        .trim()
                        .eq_ignore_ascii_case("H264/90000")
                        .then(|| pt.to_owned())
                })
                .collect::<HashSet<_>>();
            for attribute in section
                .attributes
                .iter_mut()
                .filter(|attribute| attribute.key == "fmtp")
            {
                let Some((pt, fmtp)) = attribute
                    .value
                    .as_deref()
                    .and_then(|value| value.split_once(' '))
                else {
                    continue;
                };
                if !h264.contains(pt) {
                    continue;
                }
                if let Some(fmtp) = constrain_asymmetric_high_offer(fmtp) {
                    attribute.value = Some(format!("{pt} {fmtp}"));
                    constrained = true;
                }
            }
        }
        // Advertise the configured H.264 receive level so the answer and ingress agree.
        let remote = if constrained {
            RTCSessionDescription::offer(description.marshal()).map_err(|_| invalid())?
        } else {
            remote
        };
        let video_sources = description
            .media_descriptions
            .into_iter()
            .filter(|section| {
                section.media_name.media == "video"
                    && section.media_name.port.value != 0
                    && section.attribute("recvonly").is_none()
                    && section.attribute("inactive").is_none()
            })
            .flat_map(|section| section.attributes)
            .filter_map(|attribute| {
                let value = attribute.value.as_deref()?;
                let msid = match attribute.key.as_str() {
                    "msid" => value,
                    "ssrc" => value.split_once(" msid:")?.1,
                    _ => return None,
                };
                msid.split_ascii_whitespace().nth(1).map(str::to_owned)
            })
            .collect();
        self.rtc
            .set_remote_description(Instant::now(), remote)
            .map_err(|_| invalid())?;
        self.video_sources = video_sources;
        Ok(())
    }

    pub fn has_video_source(&self, cid: &str) -> bool {
        self.video_sources.contains(cid)
    }

    pub fn video_bandwidth(&self) -> u64 {
        self.video_estimate.load(Ordering::Relaxed)
    }

    pub fn media_port(&self) -> u16 {
        self.local.port()
    }

    pub fn reset_video_queue(&self, ssrc: u32, timestamp: u32) {
        self.video_layer_switch
            .store(layer_switch_key(ssrc, timestamp), Ordering::Relaxed);
    }

    pub fn probe_video(&self, now: Instant, ssrc: u32, timestamp: u32, target: u64) {
        if self.video_probe.ready(now) {
            self.video_probe.arm(now, ssrc, timestamp, target);
        }
    }

    pub fn video_probe_ready(&self, now: Instant) -> bool {
        self.video_probe.ready(now)
    }

    pub fn complete_answer(&mut self, id: u32) -> Result<SessionDescription, SafeError> {
        let invalid = || SafeError("sfu_sdp_offer_invalid");
        let answer = self.rtc.create_answer(None).map_err(|_| invalid())?;
        self.rtc
            .set_local_description(Instant::now(), answer)
            .map_err(|_| invalid())?;
        let sdp = self
            .rtc
            .local_description()
            .ok_or_else(invalid)?
            .sdp
            .clone();
        Ok(SessionDescription {
            r#type: "answer".into(),
            sdp,
            id,
            ..Default::default()
        })
    }

    pub fn remote_candidate(&mut self, candidate: &str) -> Result<(), SafeError> {
        let invalid = || SafeError("sfu_ice_candidate_invalid");
        let candidate: RTCIceCandidateInit =
            serde_json::from_str(candidate).map_err(|_| invalid())?;
        self.rtc
            .add_remote_candidate(candidate)
            .map_err(|_| invalid())
    }

    pub fn add_sender(
        &mut self,
        stream: String,
        sid: String,
        ssrc: u32,
        rtx_ssrc: Option<u32>,
        codec: Codec,
    ) -> Result<RTCRtpSenderId, SafeError> {
        let track = MediaStreamTrack::new(
            stream,
            sid.clone(),
            sid,
            codec.kind(),
            vec![RTCRtpEncodingParameters {
                rtp_coding_parameters: RTCRtpCodingParameters {
                    ssrc: Some(ssrc),
                    rtx: rtx_ssrc.map(|ssrc| RTCRtpRtxParameters { ssrc }),
                    ..Default::default()
                },
                codec: codec.rtp_codec(),
                ..Default::default()
            }],
        );
        self.rtc
            .add_track(track)
            .map_err(|_| SafeError("sfu_add_sender_failed"))
    }

    pub fn remove_sender(&mut self, sender: RTCRtpSenderId) -> Result<(), SafeError> {
        self.rtc
            .remove_track(sender)
            .map_err(|_| SafeError("sfu_remove_sender_failed"))
    }

    pub fn sender_mid(&mut self, sender: RTCRtpSenderId) -> Option<String> {
        let ids: Vec<_> = self.rtc.get_transceivers().collect();
        for id in ids {
            let transceiver = self.rtc.rtp_transceiver(id)?;
            if transceiver.sender() == Some(sender) {
                return transceiver.mid().clone();
            }
        }
        None
    }

    pub fn free_receivers(&mut self, codec: Codec) -> usize {
        self.receiver_slots(codec.media_name(), Some(codec))
    }

    pub fn free_video_receivers(&mut self) -> usize {
        self.receiver_slots("video", None)
    }

    fn receiver_slots(&mut self, media_name: &str, codec: Option<Codec>) -> usize {
        let Some(remote) = self.rtc.remote_description() else {
            return 0;
        };
        let mids: Vec<String> = remote
            .sdp
            .split("\nm=")
            .skip(1)
            .filter_map(|section| {
                let mut lines = section.lines();
                let mut media = lines.next()?.split_ascii_whitespace();
                if media.next()? != media_name
                    || media.next()? == "0"
                    || codec.is_some_and(|codec| !codec.offered_in(section))
                {
                    return None;
                }
                let mut mid = None;
                for line in lines {
                    if matches!(line, "a=sendonly" | "a=inactive") {
                        return None;
                    }
                    if let Some(value) = line.strip_prefix("a=mid:") {
                        mid = Some(value.to_owned());
                    }
                }
                mid
            })
            .collect();
        let ids: Vec<_> = self.rtc.get_transceivers().collect();
        ids.into_iter()
            .filter(|id| {
                self.rtc.rtp_transceiver(*id).is_some_and(|transceiver| {
                    !transceiver.stopped()
                        && transceiver.sender().is_none()
                        && transceiver
                            .mid()
                            .as_ref()
                            .is_some_and(|mid| mids.contains(mid))
                })
            })
            .count()
    }

    pub fn write_rtp(
        &mut self,
        sender: RTCRtpSenderId,
        source: Packet,
        ssrc: u32,
        sequence: u16,
        timestamp: u32,
        codec: Codec,
    ) -> Result<(), SafeError> {
        let failed = || SafeError("sfu_rtp_write_failed");
        let mut sender = self.rtc.rtp_sender(sender).ok_or_else(failed)?;
        let payload_type = sender
            .get_parameters()
            .rtp_parameters
            .codecs
            .iter()
            .find(|entry| Codec::from_negotiated(codec.kind(), &entry.rtp_codec) == Some(codec))
            .ok_or_else(failed)?
            .payload_type;
        let packet = Packet {
            header: Header {
                version: 2,
                marker: source.header.marker,
                payload_type,
                sequence_number: sequence,
                timestamp,
                ssrc,
                ..Default::default()
            },
            payload: source.payload,
        };
        sender
            .write_rtp(Instant::now(), packet)
            .map_err(|_| failed())
    }

    pub fn request_keyframe(&mut self, cid: &str, ssrc: u32) -> Result<(), SafeError> {
        if let Some(mut receiver) = self
            .receivers
            .get(cid)
            .and_then(|id| self.rtc.rtp_receiver(*id))
        {
            receiver
                .write_rtcp(
                    Instant::now(),
                    vec![Box::new(PictureLossIndication {
                        sender_ssrc: 0,
                        media_ssrc: ssrc,
                    })],
                )
                .map_err(|_| SafeError("sfu_pli_write_failed"))?;
        }
        Ok(())
    }

    pub fn receive(&mut self, payload: &[u8], peer_addr: SocketAddr) {
        let _ = self.rtc.handle_read(TaggedBytesMut {
            now: Instant::now(),
            transport: TransportContext {
                local_addr: self.local,
                peer_addr,
                ecn: None,
                transport_protocol: TransportProtocol::UDP,
            },
            message: BytesMut::from(payload),
        });
    }

    pub fn deadline(&mut self) -> Option<Instant> {
        self.rtc.poll_timeout()
    }

    pub fn advance(&mut self) -> Result<Activity, SafeError> {
        let now = Instant::now();
        if self
            .rtc
            .poll_timeout()
            .is_some_and(|deadline| deadline <= now)
        {
            self.rtc
                .handle_timeout(now)
                .map_err(|_| SafeError("sfu_transport_timeout"))?;
        }
        let mut activity = Activity::default();
        while let Some(event) = self.rtc.poll_event() {
            match event {
                RTCPeerConnectionEvent::OnTrack(RTCTrackEvent::OnOpen(track)) => {
                    self.receivers.insert(track.track_id, track.receiver_id);
                }
                RTCPeerConnectionEvent::OnTrack(RTCTrackEvent::OnClose(track)) => {
                    self.receivers.remove(&track);
                    activity.closed_tracks.push(track);
                }
                RTCPeerConnectionEvent::OnConnectionStateChangeEvent(state) => match state {
                    RTCPeerConnectionState::Connected => activity.connected = true,
                    RTCPeerConnectionState::Failed | RTCPeerConnectionState::Closed => {
                        return Err(SafeError("sfu_transport_closed"));
                    }
                    _ => {}
                },
                _ => {}
            }
        }
        while let Some(TaggedRTCMessage { message, .. }) = self.rtc.poll_read() {
            match message {
                RTCMessage::RtpPacket(track, packet) => {
                    let is_video_source = self.has_video_source(&track);
                    if let Some(mut receiver) = self
                        .receivers
                        .get(&track)
                        .and_then(|id| self.rtc.rtp_receiver(*id))
                    {
                        let kind = receiver.track().kind();
                        if let Some(codec) = receiver
                            .get_parameters()
                            .rtp_parameters
                            .codecs
                            .iter()
                            .find(|codec| codec.payload_type == packet.header.payload_type)
                            .and_then(|codec| Codec::from_negotiated(kind, &codec.rtp_codec))
                        {
                            if !codec.is_video() || is_video_source {
                                let track_info = receiver.track();
                                let mut negotiated_layers = 0;
                                let mut encoding = VideoEncoding::Single;
                                if codec == Codec::Vp8 {
                                    negotiated_layers = track_info
                                        .codings()
                                        .iter()
                                        .filter_map(|coding| {
                                            VideoEncoding::from_rid(
                                                &coding.rtp_coding_parameters.rid,
                                            )
                                        })
                                        .fold(0, |mask, layer| mask | layer.bit());
                                    if negotiated_layers.count_ones() > 1 {
                                        let Some(layer) = track_info
                                            .rid(packet.header.ssrc)
                                            .and_then(|rid| VideoEncoding::from_rid(rid))
                                        else {
                                            continue;
                                        };
                                        encoding = layer;
                                    } else {
                                        negotiated_layers = 0;
                                    }
                                }
                                activity.packets.push(IngressPacket {
                                    cid: track,
                                    codec,
                                    encoding,
                                    negotiated_layers,
                                    packet,
                                });
                            }
                        }
                    }
                }
                RTCMessage::RtcpPacket(_, packets) => {
                    for packet in packets {
                        if let Some(pli) = packet.as_any().downcast_ref::<PictureLossIndication>() {
                            activity.picture_loss.push(pli.media_ssrc);
                        } else if let Some(nack) =
                            packet.as_any().downcast_ref::<TransportLayerNack>()
                        {
                            activity.nack.push(nack.clone());
                        }
                    }
                }
                _ => {}
            }
        }
        Ok(activity)
    }

    pub fn send_pending(
        &mut self,
        authorized_until: Instant,
        media_allowed: impl Fn(u32) -> bool,
    ) -> Result<(), SafeError> {
        while let Some(outgoing) = self.rtc.poll_write() {
            if Instant::now() >= authorized_until {
                return Err(SafeError("sfu_lease_expired"));
            }
            if self.local.is_ipv4() != outgoing.transport.peer_addr.is_ipv4() {
                continue;
            }
            let ssrc = media_ssrc(&outgoing.message);
            if let Some(ssrc) = ssrc {
                if !media_allowed(ssrc) {
                    continue;
                }
            }
            match self
                .socket
                .try_send_to(&outgoing.message, outgoing.transport.peer_addr)
            {
                Ok(_) => {
                    if ssrc.is_some() && self.egress_trace.is_some() {
                        self.egress_trace = Some(trace_millis());
                    }
                }
                Err(error) if candidate_io_error(&error) => {}
                Err(error) => {
                    eprintln!(
                        "sfu_datagram_send_error kind={:?} os={:?}",
                        error.kind(),
                        error.raw_os_error()
                    );
                    return Err(SafeError("sfu_datagram_send_failed"));
                }
            }
        }
        Ok(())
    }
}

impl Drop for Transport {
    fn drop(&mut self) {
        if let Some(last) = self.egress_trace.filter(|last| *last > 0) {
            eprintln!(
                "SYNCWAVE_SFU_EGRESS_CLOSED port={} last_rtp_ms={last}",
                self.local.port()
            );
        }
    }
}

#[derive(Default)]
struct MediaFeedbackDelivery {
    incoming: VecDeque<TaggedPacket>,
    outgoing: VecDeque<TaggedPacket>,
}

impl Protocol<TaggedPacket, TaggedPacket, ()> for MediaFeedbackDelivery {
    type Rout = TaggedPacket;
    type Wout = TaggedPacket;
    type Eout = ();
    type Error = RtcError;
    type Time = Instant;

    fn handle_read(&mut self, mut packet: TaggedPacket) -> Result<(), RtcError> {
        if let InterceptorPacket::Rtcp(packets) = &mut packet.message.packet {
            // The endpoint routes RTCP by the first destination SSRC in each message.
            // Other interceptors have already consumed the original compound packet.
            for feedback in packets.extract_if(.., |part| {
                part.as_any().is::<PictureLossIndication>()
                    || part.as_any().is::<TransportLayerNack>()
            }) {
                let mut message = TaggedPacket {
                    now: packet.now,
                    transport: packet.transport,
                    message: InterceptorPacket::Rtcp(vec![feedback]).into(),
                };
                message.message.add(Attribute::DeliverToApplication);
                self.incoming.push_back(message);
            }
        }
        self.incoming.push_back(packet);
        Ok(())
    }

    fn poll_read(&mut self) -> Option<TaggedPacket> {
        self.incoming.pop_front()
    }

    fn handle_write(&mut self, packet: TaggedPacket) -> Result<(), RtcError> {
        self.outgoing.push_back(packet);
        Ok(())
    }

    fn poll_write(&mut self) -> Option<TaggedPacket> {
        self.outgoing.pop_front()
    }
}

impl Interceptor for MediaFeedbackDelivery {
    fn bind_local_stream(&mut self, _info: &StreamInfo) {}
    fn unbind_local_stream(&mut self, _info: &StreamInfo) {}
    fn bind_remote_stream(&mut self, _info: &StreamInfo) {}
    fn unbind_remote_stream(&mut self, _info: &StreamInfo) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asymmetric_high_offer_uses_the_configured_receive_level() {
        let remote = "level-asymmetry-allowed=1;packetization-mode=1;profile-level-id=640033";
        assert!(H264Format::parse(remote).is_none());
        let local = constrain_asymmetric_high_offer(remote).unwrap();
        assert_eq!(
            local,
            "level-asymmetry-allowed=1;packetization-mode=1;profile-level-id=64001f"
        );
        assert!(H264Format::parse(&local) == Some(H264Format(H264_HIGH_LEVEL_31, 1)));
    }

    #[test]
    fn asymmetric_high_offer_preserves_other_profiles_and_unpermitted_modes() {
        for fmtp in [
            "level-asymmetry-allowed=0;packetization-mode=1;profile-level-id=640033",
            "packetization-mode=1;profile-level-id=640033",
            "level-asymmetry-allowed=1;packetization-mode=0;profile-level-id=640033",
            "level-asymmetry-allowed=1;packetization-mode=1;profile-level-id=4d0033",
            "level-asymmetry-allowed=1;packetization-mode=1;profile-level-id=64001f",
            "level-asymmetry-allowed=1;packetization-mode=1;profile-level-id=6400ff",
        ] {
            assert!(constrain_asymmetric_high_offer(fmtp).is_none(), "{fmtp}");
        }
    }
    use rtc::rtcp::receiver_report::ReceiverReport;

    #[test]
    fn compound_feedback_routes_each_request_by_its_own_destination() {
        let mut delivery = MediaFeedbackDelivery::default();
        let now = Instant::now();
        let mut message = TaggedPacket {
            now,
            transport: Default::default(),
            message: InterceptorPacket::Rtcp(vec![
                Box::new(ReceiverReport::default()),
                Box::new(PictureLossIndication {
                    sender_ssrc: 1,
                    media_ssrc: 42,
                }),
                Box::new(TransportLayerNack {
                    sender_ssrc: 1,
                    media_ssrc: 43,
                    ..Default::default()
                }),
            ])
            .into(),
        };
        let target = Attribute::TargetBitrateChanged {
            bits_per_second: 300_000.0,
        };
        message.message.add(target.clone());
        delivery.handle_read(message).unwrap();

        for destination in [42, 43] {
            let routed = delivery.poll_read().unwrap();
            assert_eq!(routed.now, now);
            assert!(routed.message.has(&Attribute::DeliverToApplication));
            let InterceptorPacket::Rtcp(parts) = routed.message.packet else {
                panic!("expected RTCP feedback");
            };
            assert_eq!(parts.len(), 1, "route each feedback packet individually");
            assert_eq!(parts[0].destination_ssrc(), vec![destination]);
        }
        let remainder = delivery.poll_read().unwrap();
        assert!(remainder.message.has(&target));
        assert!(!remainder.message.has(&Attribute::DeliverToApplication));
        assert!(delivery.poll_read().is_none());
    }
}

fn media_ssrc(datagram: &[u8]) -> Option<u32> {
    // RTP/RTCP mux leaves the SRTP header visible, including its SSRC.
    if datagram.first()? >> 6 != 2 || (192..=223).contains(datagram.get(1)?) {
        return None;
    }
    Some(u32::from_be_bytes(datagram.get(8..12)?.try_into().ok()?))
}

pub(crate) fn candidate_io_error(error: &io::Error) -> bool {
    // A UDP probe can get a route or ICMP error for one candidate pair while another pair works.
    matches!(
        error.kind(),
        io::ErrorKind::WouldBlock
            | io::ErrorKind::NetworkUnreachable
            | io::ErrorKind::HostUnreachable
            | io::ErrorKind::AddrNotAvailable
            | io::ErrorKind::ConnectionRefused
            | io::ErrorKind::ConnectionReset
    )
}
