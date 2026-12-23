use std::collections::{HashMap, VecDeque};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use bytes::{Bytes, BytesMut};
use rtc::interceptor::{
    Attribute, Gcc, Interceptor, Packet as InterceptorPacket, Registry, Slot, StreamInfo,
    TaggedPacket,
};
use rtc::media_stream::{MediaStreamTrack, MediaStreamTrackId};
use rtc::peer_connection::configuration::interceptor_registry::{
    CongestionFeedback, configure_congestion_control, register_default_interceptors,
};
use rtc::peer_connection::configuration::media_engine::{
    MIME_TYPE_H264, MIME_TYPE_OPUS, MIME_TYPE_RTX, MIME_TYPE_VP8, MediaEngine,
};
use rtc::peer_connection::event::{RTCPeerConnectionEvent, RTCTrackEvent};
use rtc::peer_connection::message::{RTCMessage, TaggedRTCMessage};
use rtc::peer_connection::sdp::RTCSessionDescription;
use rtc::peer_connection::transport::{CandidateConfig, CandidateHostConfig, RTCIceCandidate};
use rtc::peer_connection::{RTCPeerConnection, RTCPeerConnectionBuilder};
use rtc::rtcp::payload_feedbacks::full_intra_request::{FirEntry, FullIntraRequest};
use rtc::rtcp::payload_feedbacks::picture_loss_indication::PictureLossIndication;
use rtc::rtcp::transport_feedbacks::transport_layer_cc::{
    PacketStatusChunk, SymbolTypeTcc, TransportLayerCc,
};
use rtc::rtp::{header::Header, packet::Packet};
use rtc::rtp_transceiver::rtp_sender::{
    RTCPFeedback, RTCRtpCodec, RTCRtpCodecParameters, RTCRtpCodingParameters,
    RTCRtpEncodingParameters, RTCRtpRtxParameters, RtpCodecKind,
};
use rtc::rtp_transceiver::{RTCRtpReceiverId, RTCRtpSenderId};
use rtc::sansio::Protocol;
use rtc::shared::error::Error as RtcError;
use rtc::shared::{TaggedBytesMut, TransportContext, TransportProtocol};
use rtc::statistics::StatsSelector;

use super::{
    EncodedPacket, KeyframeRequest, Media, Peer, PeerEvents, Result, SendDatagram, TwccMode,
    VideoCodec, twcc,
};

const VIDEO_SSRC: u32 = 1001002;

#[derive(Default)]
struct KeyframeDelivery {
    incoming: VecDeque<TaggedPacket>,
    outgoing: VecDeque<TaggedPacket>,
}

impl Protocol<TaggedPacket, TaggedPacket, ()> for KeyframeDelivery {
    type Rout = TaggedPacket;
    type Wout = TaggedPacket;
    type Eout = ();
    type Error = RtcError;
    type Time = Instant;

    fn handle_read(&mut self, mut packet: TaggedPacket) -> std::result::Result<(), RtcError> {
        if let InterceptorPacket::Rtcp(packets) = &mut packet.message.packet {
            if packets
                .iter()
                .any(|part| keyframe_feedback(part.as_ref()).is_some())
            {
                // Internal interceptors already processed the compound packet. Send the
                // application only feedback bearing the forwarded video SSRC.
                packets.retain(|part| keyframe_feedback(part.as_ref()).is_some());
                packet.message.add(Attribute::DeliverToApplication);
            }
        }
        self.incoming.push_back(packet);
        Ok(())
    }

    fn poll_read(&mut self) -> Option<TaggedPacket> {
        self.incoming.pop_front()
    }

    fn handle_write(&mut self, packet: TaggedPacket) -> std::result::Result<(), RtcError> {
        self.outgoing.push_back(packet);
        Ok(())
    }

    fn poll_write(&mut self) -> Option<TaggedPacket> {
        self.outgoing.pop_front()
    }
}

impl Interceptor for KeyframeDelivery {
    fn bind_local_stream(&mut self, _info: &StreamInfo) {}
    fn unbind_local_stream(&mut self, _info: &StreamInfo) {}
    fn bind_remote_stream(&mut self, _info: &StreamInfo) {}
    fn unbind_remote_stream(&mut self, _info: &StreamInfo) {}
}

fn keyframe_feedback(packet: &dyn rtc::rtcp::Packet) -> Option<KeyframeRequest> {
    if packet
        .as_any()
        .downcast_ref::<PictureLossIndication>()
        .is_some_and(|pli| pli.media_ssrc == VIDEO_SSRC)
    {
        Some(KeyframeRequest::Pli)
    } else if packet
        .as_any()
        .downcast_ref::<FullIntraRequest>()
        .is_some_and(|fir| {
            fir.media_ssrc == 0 && fir.fir.iter().any(|entry| entry.ssrc == VIDEO_SSRC)
        })
    {
        Some(KeyframeRequest::Fir)
    } else {
        None
    }
}

#[derive(Default)]
struct TwccObserver {
    incoming: VecDeque<TaggedPacket>,
    outgoing: VecDeque<TaggedPacket>,
    reports: Arc<Mutex<Vec<twcc::Report>>>,
}

impl TwccObserver {
    fn observe(&self, packet: &TaggedPacket, from_browser: bool) {
        let InterceptorPacket::Rtcp(packets) = &packet.message.packet else {
            return;
        };
        for feedback in packets
            .iter()
            .filter_map(|part| part.as_any().downcast_ref::<TransportLayerCc>())
        {
            let count = usize::from(feedback.packet_status_count);
            let mut statuses = Vec::with_capacity(count);
            for chunk in &feedback.packet_chunks {
                let remaining = count - statuses.len();
                match chunk {
                    PacketStatusChunk::RunLengthChunk(run) => statuses.extend(std::iter::repeat_n(
                        run.packet_status_symbol != SymbolTypeTcc::PacketNotReceived,
                        usize::from(run.run_length).min(remaining),
                    )),
                    PacketStatusChunk::StatusVectorChunk(vector) => statuses.extend(
                        vector
                            .symbol_list
                            .iter()
                            .take(remaining)
                            .map(|symbol| *symbol != SymbolTypeTcc::PacketNotReceived),
                    ),
                }
            }
            let statuses = statuses
                .into_iter()
                .enumerate()
                .map(|(i, received)| {
                    (
                        feedback.base_sequence_number.wrapping_add(i as u16),
                        received,
                    )
                })
                .collect();
            self.reports
                .lock()
                .expect("TWCC observer lock")
                .push(twcc::Report {
                    from_browser,
                    statuses,
                });
        }
    }
}

impl Protocol<TaggedPacket, TaggedPacket, ()> for TwccObserver {
    type Rout = TaggedPacket;
    type Wout = TaggedPacket;
    type Eout = ();
    type Error = RtcError;
    type Time = Instant;

    fn handle_read(&mut self, packet: TaggedPacket) -> std::result::Result<(), RtcError> {
        self.observe(&packet, true);
        self.incoming.push_back(packet);
        Ok(())
    }

    fn poll_read(&mut self) -> Option<TaggedPacket> {
        self.incoming.pop_front()
    }

    fn handle_write(&mut self, packet: TaggedPacket) -> std::result::Result<(), RtcError> {
        self.observe(&packet, false);
        self.outgoing.push_back(packet);
        Ok(())
    }

    fn poll_write(&mut self) -> Option<TaggedPacket> {
        self.outgoing.pop_front()
    }
}

impl Interceptor for TwccObserver {
    fn bind_local_stream(&mut self, _info: &StreamInfo) {}
    fn unbind_local_stream(&mut self, _info: &StreamInfo) {}
    fn bind_remote_stream(&mut self, _info: &StreamInfo) {}
    fn unbind_remote_stream(&mut self, _info: &StreamInfo) {}
}

pub struct RtcPeer {
    rtc: RTCPeerConnection,
    local: SocketAddr,
    receivers: HashMap<MediaStreamTrackId, RTCRtpReceiverId>,
    senders: HashMap<RtpCodecKind, RTCRtpSenderId>,
    video_source: Option<(RTCRtpReceiverId, u32)>,
    video_mime: &'static str,
    feedback: Option<Arc<Mutex<Vec<twcc::Report>>>>,
    next_fir: u8,
}

impl RtcPeer {
    pub fn new(local: SocketAddr, video: VideoCodec, twcc: TwccMode) -> Result<Self> {
        let mut media = MediaEngine::default();
        let mut tracks = Vec::new();
        let (video_mime, video_pt, rtx_pt) = match video {
            VideoCodec::Vp8 => (MIME_TYPE_VP8, 96, 97),
            VideoCodec::H264 { .. } => (MIME_TYPE_H264, 102, 103),
        };
        for (id, kind, mime, clock_rate, channels, payload_type, ssrc) in [
            (
                "audio",
                RtpCodecKind::Audio,
                MIME_TYPE_OPUS,
                48000,
                2,
                111,
                1001001,
            ),
            (
                "video",
                RtpCodecKind::Video,
                video_mime,
                90000,
                0,
                video_pt,
                VIDEO_SSRC,
            ),
        ] {
            let codec = RTCRtpCodec {
                mime_type: mime.to_owned(),
                clock_rate,
                channels,
                sdp_fmtp_line: if kind == RtpCodecKind::Video {
                    video.fmtp()
                } else {
                    String::new()
                },
                ..Default::default()
            };
            media.register_codec(
                RTCRtpCodecParameters {
                    rtp_codec: codec.clone(),
                    payload_type,
                    ..Default::default()
                },
                kind,
            )?;
            let track = MediaStreamTrack::new(
                "loopback".into(),
                id.into(),
                id.into(),
                kind,
                vec![RTCRtpEncodingParameters {
                    rtp_coding_parameters: RTCRtpCodingParameters {
                        ssrc: Some(ssrc),
                        rtx: (kind == RtpCodecKind::Video)
                            .then_some(RTCRtpRtxParameters { ssrc: 1001003 }),
                        ..Default::default()
                    },
                    codec,
                    ..Default::default()
                }],
            );
            tracks.push(track);
        }
        media.register_codec(
            RTCRtpCodecParameters {
                rtp_codec: RTCRtpCodec {
                    mime_type: MIME_TYPE_RTX.to_owned(),
                    clock_rate: 90000,
                    sdp_fmtp_line: format!("apt={video_pt}"),
                    ..Default::default()
                },
                payload_type: rtx_pt,
            },
            RtpCodecKind::Video,
        )?;
        media.register_feedback(
            RTCPFeedback {
                typ: "ccm".into(),
                parameter: "fir".into(),
            },
            RtpCodecKind::Video,
        );
        let mut registry = register_default_interceptors(Registry::new(), &mut media)?.with(
            Slot::from(Slot::JitterBuffer.slot() + 1),
            KeyframeDelivery::default(),
        );
        if twcc == TwccMode::CongestionControl {
            registry = configure_congestion_control(
                registry,
                Gcc::default(),
                CongestionFeedback::Twcc,
                &mut media,
            )?;
        }
        let feedback = if twcc != TwccMode::Off {
            let observer = TwccObserver::default();
            let reports = observer.reports.clone();
            registry = registry.with(Slot::from(1), observer);
            Some(reports)
        } else {
            None
        };
        let mut rtc = RTCPeerConnectionBuilder::new()
            .with_media_engine(media)
            .with_interceptor_registry(registry)
            .build(Instant::now())?;
        let mut senders = HashMap::new();
        for track in tracks {
            senders.insert(track.kind(), rtc.add_track(track)?);
        }

        let candidate = CandidateHostConfig {
            base_config: CandidateConfig {
                network: "udp".into(),
                address: local.ip().to_string(),
                port: local.port(),
                component: 1,
                ..Default::default()
            },
            tcp_type: Default::default(),
        }
        .new_candidate_host()?;
        rtc.add_local_candidate(RTCIceCandidate::from(&candidate).to_json()?)?;
        Ok(Self {
            rtc,
            local,
            receivers: HashMap::new(),
            senders,
            video_source: None,
            video_mime,
            feedback,
            next_fir: 0,
        })
    }
}

impl Peer for RtcPeer {
    fn answer(&mut self, offer: String, now: Instant) -> Result<String> {
        self.rtc
            .set_remote_description(now, RTCSessionDescription::offer(offer)?)?;
        let answer = self.rtc.create_answer(None)?;
        self.rtc.set_local_description(now, answer)?;
        Ok(self
            .rtc
            .local_description()
            .ok_or("missing local SDP answer")?
            .sdp
            .clone())
    }

    fn receive(&mut self, packet: &[u8], from: SocketAddr, now: Instant) -> Result<()> {
        self.rtc.handle_read(TaggedBytesMut {
            now,
            transport: TransportContext {
                local_addr: self.local,
                peer_addr: from,
                ecn: None,
                transport_protocol: TransportProtocol::UDP,
            },
            message: BytesMut::from(packet),
        })?;
        Ok(())
    }

    fn drive(
        &mut self,
        send: &mut SendDatagram<'_>,
        now: Instant,
        events: &mut PeerEvents,
    ) -> Result<()> {
        if self
            .rtc
            .poll_timeout()
            .is_some_and(|timeout| timeout <= now)
        {
            self.rtc.handle_timeout(now)?;
        }
        while let Some(event) = self.rtc.poll_event() {
            if let RTCPeerConnectionEvent::OnTrack(RTCTrackEvent::OnOpen(track)) = event {
                self.receivers.insert(track.track_id, track.receiver_id);
            }
        }
        while let Some(TaggedRTCMessage { message, .. }) = self.rtc.poll_read() {
            if let RTCMessage::RtpPacket(track_id, packet) = message {
                let receiver_id = *self
                    .receivers
                    .get(&track_id)
                    .ok_or("missing inbound RTP track")?;
                let mut receiver = self
                    .rtc
                    .rtp_receiver(receiver_id)
                    .ok_or("missing inbound RTP receiver")?;
                let (kind, mime) = match receiver.track().kind() {
                    RtpCodecKind::Audio => (Media::Audio, MIME_TYPE_OPUS),
                    RtpCodecKind::Video => (Media::Video, self.video_mime),
                    _ => return Err("unexpected RTP track kind".into()),
                };
                if !receiver
                    .get_parameters()
                    .rtp_parameters
                    .codecs
                    .iter()
                    .any(|codec| {
                        codec.payload_type == packet.header.payload_type
                            && codec.rtp_codec.mime_type.eq_ignore_ascii_case(mime)
                    })
                {
                    return Err("unexpected inbound payload type".into());
                }
                if matches!(kind, Media::Video) {
                    self.video_source = Some((receiver_id, packet.header.ssrc));
                }
                events.media.push(EncodedPacket {
                    media: kind,
                    sequence: u64::from(packet.header.sequence_number),
                    timestamp: packet.header.timestamp,
                    marker: packet.header.marker,
                    payload: packet.payload.as_ref().into(),
                });
            } else if let RTCMessage::RtcpPacket(_, packets) = message {
                for feedback in packets
                    .iter()
                    .filter_map(|packet| keyframe_feedback(packet.as_ref()))
                {
                    match feedback {
                        KeyframeRequest::Pli => events.plis += 1,
                        KeyframeRequest::Fir => events.firs += 1,
                    }
                }
            }
        }
        while let Some(msg) = self.rtc.poll_write() {
            send(&msg.message, msg.transport.peer_addr)?;
        }
        if let Some(reports) = &self.feedback {
            events
                .feedback
                .append(&mut *reports.lock().expect("TWCC observer lock"));
        }
        Ok(())
    }

    fn send_media(&mut self, packet: EncodedPacket, now: Instant) -> Result<()> {
        let (kind, mime) = match packet.media {
            Media::Audio => (RtpCodecKind::Audio, MIME_TYPE_OPUS),
            Media::Video => (RtpCodecKind::Video, self.video_mime),
        };
        let sender_id = *self
            .senders
            .get(&kind)
            .ok_or("missing outbound RTP track")?;
        let mut sender = self
            .rtc
            .rtp_sender(sender_id)
            .ok_or("missing outbound RTP sender")?;
        let payload_type = sender
            .get_parameters()
            .rtp_parameters
            .codecs
            .iter()
            .find(|codec| codec.rtp_codec.mime_type.eq_ignore_ascii_case(mime))
            .ok_or("missing negotiated outbound codec")?
            .payload_type;
        let ssrc = sender
            .track()
            .ssrcs()
            .last()
            .ok_or("missing outbound SSRC")?;
        Ok(sender.write_rtp(
            now,
            Packet {
                header: Header {
                    version: 2,
                    marker: packet.marker,
                    payload_type,
                    sequence_number: packet.sequence as u16,
                    timestamp: packet.timestamp,
                    ssrc,
                    ..Default::default()
                },
                payload: Bytes::from_owner(packet.payload),
            },
        )?)
    }

    fn request_keyframe(&mut self, kind: KeyframeRequest, now: Instant) -> Result<bool> {
        let Some((id, media_ssrc)) = self.video_source else {
            return Ok(false);
        };
        let mut receiver = self
            .rtc
            .rtp_receiver(id)
            .ok_or("missing video source receiver")?;
        let request: Box<dyn rtc::rtcp::Packet> = match kind {
            KeyframeRequest::Pli => Box::new(PictureLossIndication {
                sender_ssrc: 0,
                media_ssrc,
            }),
            KeyframeRequest::Fir => {
                let sequence_number = self.next_fir;
                self.next_fir = self.next_fir.wrapping_add(1);
                Box::new(FullIntraRequest {
                    sender_ssrc: VIDEO_SSRC,
                    media_ssrc: 0,
                    fir: vec![FirEntry {
                        ssrc: media_ssrc,
                        sequence_number,
                    }],
                })
            }
        };
        receiver.write_rtcp(now, vec![request])?;
        Ok(true)
    }

    fn bitrate_estimate(&mut self) -> Option<u64> {
        self.rtc
            .get_stats(Instant::now(), StatsSelector::None)
            .outbound_rtp_streams()
            .map(|stream| stream.target_bitrate)
            .filter(|bitrate| *bitrate > 0.0)
            .next()
            .map(|bitrate| bitrate as u64)
    }

    fn retire_media(&mut self, media: Media) -> Result<()> {
        let kind = match media {
            Media::Audio => RtpCodecKind::Audio,
            Media::Video => RtpCodecKind::Video,
        };
        if let Some(sender) = self.senders.remove(&kind) {
            self.rtc.remove_track(sender)?;
        }
        Ok(())
    }
}
