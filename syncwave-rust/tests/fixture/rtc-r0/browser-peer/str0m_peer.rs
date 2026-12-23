use std::net::SocketAddr;
use std::time::Instant;

use str0m::bwe::{Bitrate, BweKind};
use str0m::change::SdpOffer;
use str0m::crypto::from_feature_flags;
use str0m::format::Codec;
use str0m::media::{KeyframeRequestKind, MediaKind, Mid, Pt};
use str0m::net::{Protocol, Receive};
use str0m::rtp::rtcp::Rtcp;
use str0m::rtp::{RawPacket, RtpPacket, RtpWrite, Ssrc};
use str0m::{Candidate, Event, Input, Output, Rtc};

use super::{
    EncodedPacket, KeyframeRequest, Media, Peer, PeerEvents, Result, SendDatagram, TwccMode,
    VideoCodec, twcc,
};

pub struct Str0mPeer {
    rtc: Rtc,
    local: SocketAddr,
    audio: Option<(Mid, Pt)>,
    video: Option<(Mid, Pt)>,
    video_source: Option<Ssrc>,
    video_codec: Codec,
    bitrate: Option<u64>,
}

impl Str0mPeer {
    pub fn new(local: SocketAddr, video: VideoCodec, twcc: TwccMode) -> Result<Self> {
        static CRYPTO: std::sync::Once = std::sync::Once::new();
        CRYPTO.call_once(|| {
            from_feature_flags().install_process_default();
        });
        let mut config = Rtc::builder()
            .clear_codecs()
            .enable_opus(true, false)
            .enable_vp8(matches!(video, VideoCodec::Vp8))
            .set_rtp_mode(true)
            .enable_raw_packets(twcc != TwccMode::Off);
        if twcc == TwccMode::CongestionControl {
            config = config.enable_bwe(Some(Bitrate::kbps(400)));
        }
        let video_codec = match video {
            VideoCodec::Vp8 => Codec::Vp8,
            VideoCodec::H264 { profile, mode } => {
                config
                    .codec_config()
                    .add_h264(102.into(), Some(103.into()), mode == 1, profile);
                Codec::H264
            }
        };
        let mut rtc = config.build(Instant::now());
        rtc.add_local_candidate(Candidate::host(local, "udp")?)
            .ok_or("str0m rejected loopback candidate")?;
        Ok(Self {
            rtc,
            local,
            audio: None,
            video: None,
            video_source: None,
            video_codec,
            bitrate: None,
        })
    }

    fn read_media(&mut self, packet: RtpPacket) -> Result<EncodedPacket> {
        let header = packet.header;
        let mut direct = self.rtc.direct_api();
        let mid = direct
            .stream_rx(&header.ssrc)
            .ok_or("missing inbound RTP stream")?
            .mid();
        let kind = self
            .rtc
            .media(mid)
            .ok_or("missing negotiated media")?
            .kind();
        if kind == MediaKind::Video {
            self.video_source = Some(header.ssrc);
        }
        Ok(EncodedPacket {
            media: match kind {
                MediaKind::Audio => Media::Audio,
                MediaKind::Video => Media::Video,
            },
            sequence: *packet.seq_no,
            timestamp: header.timestamp,
            marker: header.marker,
            payload: packet.payload,
        })
    }
}

impl Peer for Str0mPeer {
    fn answer(&mut self, offer: String, _now: Instant) -> Result<String> {
        let answer = self
            .rtc
            .sdp_api()
            .accept_offer(SdpOffer::from_sdp_string(&offer)?)?;
        Ok(answer.to_sdp_string())
    }

    fn receive(&mut self, packet: &[u8], from: SocketAddr, now: Instant) -> Result<()> {
        if let Ok(receive) = Receive::new(Protocol::Udp, from, self.local, packet) {
            self.rtc.handle_input(Input::Receive(now, receive))?;
        }
        Ok(())
    }

    fn drive(
        &mut self,
        send: &mut SendDatagram<'_>,
        now: Instant,
        events: &mut PeerEvents,
    ) -> Result<()> {
        let mut timer_processed = false;
        loop {
            match self.rtc.poll_output()? {
                Output::Transmit(tx) => {
                    send(&tx.contents, tx.destination)?;
                }
                Output::Event(Event::MediaAdded(added)) if added.direction.is_sending() => {
                    let track = self.rtc.media(added.mid).ok_or("missing outgoing media")?;
                    let (slot, codec) = match added.kind {
                        MediaKind::Audio => (&mut self.audio, Codec::Opus),
                        MediaKind::Video => (&mut self.video, self.video_codec),
                    };
                    let payload = self
                        .rtc
                        .codec_config()
                        .params()
                        .iter()
                        .find(|params| {
                            params.spec().codec == codec
                                && track.remote_pts().contains(&params.pt())
                        })
                        .ok_or("missing outgoing payload type")?;
                    *slot = Some((added.mid, payload.pt()));
                }
                Output::Event(Event::RtpPacket(packet)) => {
                    events.media.push(self.read_media(packet)?)
                }
                Output::Event(Event::KeyframeRequest(request))
                    if self.video.is_some_and(|(mid, _)| request.mid == mid) =>
                {
                    match request.kind {
                        KeyframeRequestKind::Pli => events.plis += 1,
                        KeyframeRequestKind::Fir => events.firs += 1,
                    }
                }
                Output::Event(Event::RawPacket(packet)) => {
                    let (from_browser, report) = match *packet {
                        RawPacket::RtcpRx(Rtcp::Twcc(report)) => (true, report),
                        RawPacket::RtcpTx(Rtcp::Twcc(report)) => (false, report),
                        _ => continue,
                    };
                    let base = report.base_seq;
                    events.feedback.push(twcc::Report {
                        from_browser,
                        statuses: report
                            .into_iter(now, u64::from(base).into())
                            .map(|(sequence, _, received)| (*sequence as u16, received.is_some()))
                            .collect(),
                    });
                }
                Output::Event(Event::EgressBitrateEstimate(BweKind::Twcc { estimate, .. })) => {
                    self.bitrate = Some(estimate.as_u64());
                }
                Output::Event(_) => {}
                Output::Timeout(timeout) if timeout <= now && !timer_processed => {
                    self.rtc.handle_input(Input::Timeout(now))?;
                    timer_processed = true;
                }
                Output::Timeout(_) => return Ok(()),
            }
        }
    }

    fn send_media(&mut self, packet: EncodedPacket, now: Instant) -> Result<()> {
        let (mid, payload) = match packet.media {
            Media::Audio => self.audio,
            Media::Video => self.video,
        }
        .ok_or("missing outbound media section")?;
        let mut direct = self.rtc.direct_api();
        let stream = direct
            .stream_tx_by_mid(mid, None)
            .ok_or("missing outbound RTP stream")?;
        stream.write_rtp(
            RtpWrite::new(
                payload,
                packet.sequence.into(),
                packet.timestamp,
                now,
                packet.payload,
            )
            .marker(packet.marker)
            .nackable(matches!(packet.media, Media::Video)),
        );
        Ok(())
    }

    fn request_keyframe(&mut self, kind: KeyframeRequest, _now: Instant) -> Result<bool> {
        let Some(ssrc) = self.video_source else {
            return Ok(false);
        };
        self.rtc
            .direct_api()
            .stream_rx(&ssrc)
            .ok_or("missing video source stream")?
            .request_keyframe(match kind {
                KeyframeRequest::Pli => KeyframeRequestKind::Pli,
                KeyframeRequest::Fir => KeyframeRequestKind::Fir,
            });
        Ok(true)
    }

    fn bitrate_estimate(&mut self) -> Option<u64> {
        self.bitrate
    }

    fn retire_media(&mut self, media: Media) -> Result<()> {
        let subscription = match media {
            Media::Audio => &mut self.audio,
            Media::Video => &mut self.video,
        };
        if let Some((mid, _)) = subscription.take() {
            self.rtc.direct_api().remove_media(mid);
        }
        Ok(())
    }
}
