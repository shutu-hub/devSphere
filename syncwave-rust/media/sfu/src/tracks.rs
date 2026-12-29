use std::{
    collections::{BTreeMap, HashMap},
    sync::Arc,
    time::{Duration, Instant},
};

use rtc::{
    rtcp::transport_feedbacks::transport_layer_nack::TransportLayerNack,
    rtp_transceiver::RTCRtpSenderId,
};
use syncwave_platform::{id::random_correlation_id, SafeError};

use crate::{
    media::{Activity, Codec, IngressPacket, Transport},
    rooms::{MediaEvent, MediaPacket, Membership, Publication, PublicationPermit},
    signaling::livekit::{
        request_response, signal_response, AddTrackRequest, MediaSectionsRequirement,
        ParticipantPermission, RequestResponse, SessionDescription, TrackInfo,
        TrackPublishedResponse, TrackSource, TrackType, UpdateSubscription, UpdateTrackSettings,
        VideoQuality,
    },
    video_layers::{allocate_encoding, MediaRate, VideoEncoding, Vp8Descriptor, Vp8Numbers},
    video_pacer::trace_millis,
    video_reorder::VideoReorder,
};

const MAX_RESERVATIONS: usize = 64;
const VISUAL_PENDING_TTL: Duration = Duration::from_secs(10);
const KEYFRAME_INTERVAL: Duration = Duration::from_millis(250);
const REPAIR_WAIT: Duration = Duration::from_millis(400);
const NACK_HISTORY: Duration = Duration::from_millis(800);
const MAX_TRACKED_NACKS: usize = 8;
const ALLOCATION_INTERVAL: Duration = Duration::from_millis(200);
const PROBE_INTERVAL: Duration = Duration::from_secs(2);
const PROBE_KEYFRAME_WAIT: Duration = Duration::from_millis(700);

struct Reservation {
    track: TrackInfo,
    visual: bool,
    expires: Option<Instant>,
    negotiated_video: bool,
    publication: Option<ActivePublication>,
}

struct ActivePublication {
    codec: Codec,
    permit: Arc<PublicationPermit>,
    negotiated_layers: u8,
    encodings: [Option<SourceEncoding>; 4],
}

struct SourceEncoding {
    ssrc: u32,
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
    active_encoding: Option<VideoEncoding>,
    allocation: Option<VideoEncoding>,
    probe_rate: Option<u64>,
    upgrade_pending: Option<(VideoEncoding, Instant)>,
    negotiated_layers: u8,
    rates: [MediaRate; 4],
    screen_share: bool,
    bandwidth_paused: bool,
    resume_queue: bool,
    vp8_numbers: Option<Vp8Numbers>,
    numbers: Option<EgressNumbers>,
    rebase_sequence: bool,
    nack_since: Vec<(u16, Instant)>,
    last_keyframe_request: [Option<Instant>; 4],
}

struct EgressNumbers {
    sequence_offset: u16,
    timestamp_offset: u32,
    last_sequence: u16,
    last_timestamp: u32,
    last_sent: Instant,
}

struct ProbeRequest {
    ssrc: u32,
    rate: u64,
    until: Instant,
}

impl EgressNumbers {
    fn map(
        &mut self,
        sequence: u16,
        timestamp: u32,
        rebase: bool,
        switch_encoding: bool,
        now: Instant,
    ) -> (u16, u32) {
        if rebase {
            self.sequence_offset = self.last_sequence.wrapping_add(1).wrapping_sub(sequence);
        }
        if switch_encoding {
            let elapsed = now.duration_since(self.last_sent).as_micros() * 90 / 1000;
            let ticks = elapsed.clamp(1, u128::from(i32::MAX as u32)) as u32;
            self.timestamp_offset = self
                .last_timestamp
                .wrapping_add(ticks)
                .wrapping_sub(timestamp);
        }
        self.last_sequence = sequence.wrapping_add(self.sequence_offset);
        self.last_timestamp = timestamp.wrapping_add(self.timestamp_offset);
        self.last_sent = now;
        (self.last_sequence, self.last_timestamp)
    }
}

pub(crate) struct Tracks {
    publish_sources: Vec<i32>,
    can_subscribe: bool,
    auto_subscribe: bool,
    reservations: HashMap<String, Reservation>,
    requested: HashMap<String, bool>,
    video_settings: HashMap<String, VideoEncoding>,
    subscriptions: BTreeMap<String, Subscription>,
    allocate_at: Option<Instant>,
    probe_after: Instant,
    probe_request: Option<ProbeRequest>,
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
            video_settings: HashMap::new(),
            subscriptions: BTreeMap::new(),
            allocate_at: None,
            probe_after: Instant::now(),
            probe_request: None,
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

    pub fn apply_permission(
        &mut self,
        permission: &ParticipantPermission,
        media: &mut Transport,
    ) -> Result<(), SafeError> {
        self.publish_sources = if permission.can_publish {
            permission.can_publish_sources.clone()
        } else {
            Vec::new()
        };
        self.reservations
            .retain(|_, entry| self.publish_sources.contains(&entry.track.source));
        self.can_subscribe = permission.can_subscribe;
        if !self.can_subscribe {
            self.remove_unwanted(&BTreeMap::new(), media)?;
        }
        Ok(())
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
        for IngressPacket {
            cid,
            codec,
            encoding,
            negotiated_layers,
            packet,
        } in activity.packets
        {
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
                        permit,
                        negotiated_layers,
                        encodings: Default::default(),
                    });
                }
            }
            if let Some(source) = &mut reservation.publication {
                if source.codec == codec
                    && source.negotiated_layers == negotiated_layers
                    && source.permit.allowed(Instant::now())
                {
                    let stream =
                        source.encodings[encoding.index()].get_or_insert_with(|| SourceEncoding {
                            ssrc,
                            last_pli: None,
                            reorder: codec.is_video().then(VideoReorder::new),
                        });
                    if stream.ssrc != ssrc {
                        continue;
                    }
                    if let Some(reorder) = &mut stream.reorder {
                        reorder.push(packet, now);
                    } else {
                        membership.forward(MediaPacket {
                            track: reservation.track.sid.clone(),
                            permit: source.permit.clone(),
                            encoding,
                            negotiated_layers,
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
                    && subscription.request_keyframe(
                        membership,
                        sid,
                        subscription.active_encoding,
                        now,
                    )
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
                    && subscription.request_keyframe(
                        membership,
                        sid,
                        subscription.active_encoding,
                        now,
                    )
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
            for (encoding, stream) in VideoEncoding::ALL.into_iter().zip(&mut source.encodings) {
                let Some(reorder) = stream.as_mut().and_then(|stream| stream.reorder.as_mut())
                else {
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
                        encoding,
                        negotiated_layers: source.negotiated_layers,
                        packet,
                    });
                }
            }
        }
    }

    pub fn deadline(&self) -> Option<Instant> {
        self.reservations
            .values()
            .filter_map(|track| track.publication.as_ref())
            .flat_map(|source| source.encodings.iter().flatten())
            .filter_map(|stream| stream.reorder.as_ref()?.deadline())
            .min()
    }

    pub fn select(&mut self, membership: &Membership, request: UpdateSubscription) -> bool {
        if !self.can_subscribe {
            return false;
        }
        let listed = request
            .participant_tracks
            .into_iter()
            .flat_map(|participant| participant.track_sids);
        let available = membership.publications();
        let mut changed = false;
        for sid in request.track_sids.into_iter().chain(listed) {
            if available
                .iter()
                .any(|publication| publication.info.sid == sid)
            {
                let previous = self.requested.insert(sid, request.subscribe);
                changed |= previous.unwrap_or(self.auto_subscribe) != request.subscribe;
            }
        }
        changed
    }

    pub fn set_video_quality(&mut self, membership: &Membership, settings: UpdateTrackSettings) {
        if !self.can_subscribe {
            return;
        }
        let maximum = match VideoQuality::try_from(settings.quality) {
            Ok(VideoQuality::Low) => VideoEncoding::Low,
            Ok(VideoQuality::Medium) => VideoEncoding::Medium,
            Ok(VideoQuality::High) => VideoEncoding::High,
            _ => return,
        };
        let publications = membership.publications();
        for sid in settings.track_sids {
            if publications
                .iter()
                .any(|entry| entry.info.sid == sid && entry.codec.is_video())
            {
                self.video_settings.insert(sid, maximum);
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
        self.video_settings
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
                    active_encoding: None,
                    allocation: None,
                    probe_rate: None,
                    upgrade_pending: None,
                    negotiated_layers: 0,
                    rates: Default::default(),
                    screen_share: publication.info.source == TrackSource::ScreenShare as i32,
                    bandwidth_paused: false,
                    resume_queue: false,
                    vp8_numbers: None,
                    numbers: None,
                    rebase_sequence: false,
                    nack_since: Vec::new(),
                    last_keyframe_request: Default::default(),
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
                subscription.request_keyframe(membership, sid, None, Instant::now());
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
            MediaEvent::Keyframe {
                track,
                permit,
                encoding,
            } => {
                let now = Instant::now();
                for (cid, reservation) in &mut self.reservations {
                    if reservation.track.sid != track || !reservation.visual {
                        continue;
                    }
                    if let Some(source) = &mut reservation.publication {
                        if Arc::ptr_eq(&source.permit, &permit) && permit.allowed(now) {
                            for (layer, stream) in
                                VideoEncoding::ALL.into_iter().zip(&mut source.encodings)
                            {
                                if encoding.is_some_and(|wanted| wanted != layer) {
                                    continue;
                                }
                                if let Some(stream) = stream
                                    .as_mut()
                                    .filter(|stream| interval_elapsed(stream.last_pli, now))
                                {
                                    media.request_keyframe(cid, stream.ssrc)?;
                                    stream.last_pli = Some(now);
                                }
                            }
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
        mut packet: MediaPacket,
    ) -> Result<(), SafeError> {
        let Some(subscription) = self.subscriptions.get_mut(&packet.track) else {
            return Ok(());
        };
        let now = Instant::now();
        if self.requested.get(&packet.track) == Some(&false)
            || !Arc::ptr_eq(&subscription.permit, &packet.permit)
            || !packet.permit.allowed(now)
        {
            return Ok(());
        }
        let encoding = packet.encoding;
        subscription.negotiated_layers = packet.negotiated_layers;
        if subscription.codec.is_video() {
            // GCC accounts for the paced downlink RTP packet after its TWCC header is written.
            subscription.rates[encoding.index()].record(now, packet.packet.payload.len() + 20);
        }
        self.allocate_video(media.video_bandwidth(), media.media_port(), now);
        let subscription = self.subscriptions.get_mut(&packet.track).unwrap();
        if subscription.bandwidth_paused {
            return Ok(());
        }
        let mut switched = false;
        let mut recovered = false;
        let mut probe = None;
        if subscription.codec == Codec::Vp8 {
            let requested = self
                .video_settings
                .get(&packet.track)
                .copied()
                .unwrap_or(VideoEncoding::High);
            let maximum = subscription
                .allocation
                .filter(|layer| layer.index() < requested.index())
                .unwrap_or(requested);
            let wanted = VideoEncoding::select(packet.negotiated_layers, maximum);
            let begins_target =
                encoding == wanted && subscription.active_encoding != Some(encoding);
            let resumes_source =
                subscription.active_encoding == Some(encoding) && !subscription.video_started;
            if !begins_target && subscription.active_encoding != Some(encoding) {
                return Ok(());
            }
            if packet.negotiated_layers != 0 || begins_target || resumes_source {
                let Some(descriptor) = Vp8Descriptor::parse(&packet.packet.payload) else {
                    return Ok(());
                };
                let keyframe = descriptor.keyframe_start();
                if begins_target || resumes_source {
                    if !keyframe {
                        subscription.request_keyframe(
                            membership,
                            &packet.track,
                            Some(encoding),
                            now,
                        );
                        return Ok(());
                    }
                    switched = subscription.active_encoding.is_some() && begins_target;
                    recovered = resumes_source && subscription.rebase_sequence;
                    subscription.active_encoding = Some(encoding);
                    subscription.video_started = true;
                    if switched {
                        subscription.nack_since.clear();
                    }
                }
                if !switched && !begins_target && !resumes_source && encoding == wanted {
                    if let Some(rate) = subscription.probe_rate {
                        if now >= self.probe_after && media.video_probe_ready(now) {
                            self.probe_after = now + PROBE_INTERVAL;
                            self.probe_request = Some(ProbeRequest {
                                ssrc: subscription.ssrc,
                                rate,
                                until: now + PROBE_KEYFRAME_WAIT,
                            });
                            if !keyframe {
                                subscription.request_keyframe(
                                    membership,
                                    &packet.track,
                                    Some(encoding),
                                    now,
                                );
                            }
                        } else if now >= self.probe_after {
                            self.probe_after = now + ALLOCATION_INTERVAL;
                        }
                        if keyframe
                            && self.probe_request.as_ref().is_some_and(|request| {
                                request.ssrc == subscription.ssrc && now < request.until
                            })
                        {
                            probe = self
                                .probe_request
                                .take()
                                .map(|request| request.rate.min(rate));
                        }
                    }
                }
                if packet.negotiated_layers != 0 {
                    let vp8 = subscription
                        .vp8_numbers
                        .get_or_insert_with(Vp8Numbers::default);
                    if switched {
                        vp8.switch_source();
                    }
                    packet.packet.payload = vp8.rewrite(descriptor, packet.packet.payload);
                }
            }
        } else if subscription.codec.is_video() && !subscription.video_started {
            let payload = &packet.packet.payload;
            match h264_start(payload) {
                H264Start::Idr => subscription.video_started = true,
                H264Start::Parameters => {}
                H264Start::Other => {
                    subscription.request_keyframe(membership, &packet.track, Some(encoding), now);
                    return Ok(());
                }
            }
            subscription.active_encoding = Some(encoding);
        }
        let header = &packet.packet.header;
        let numbers = subscription.numbers.get_or_insert_with(|| EgressNumbers {
            sequence_offset: (random_u32() as u16).wrapping_sub(header.sequence_number),
            timestamp_offset: random_u32().wrapping_sub(header.timestamp),
            last_sequence: 0,
            last_timestamp: 0,
            last_sent: now,
        });
        let (sequence, timestamp) = numbers.map(
            header.sequence_number,
            header.timestamp,
            std::mem::take(&mut subscription.rebase_sequence) || switched,
            switched,
            now,
        );
        let resume_queue = std::mem::take(&mut subscription.resume_queue);
        if switched || recovered || resume_queue {
            // The new independent frame retires queued packets and repairs from the previous chain.
            media.reset_video_queue(subscription.ssrc, timestamp);
            if recovered && std::env::var("SYNCWAVE_SFU_PACING_TRACE").as_deref() == Ok("1") {
                eprintln!("SYNCWAVE_SFU_VIDEO_RECOVERY_FENCE at_ms={} port={} ssrc={} encoding={encoding:?} sequence={sequence} timestamp={timestamp}",
                    trace_millis(), media.media_port(), subscription.ssrc);
            }
        }
        if let Some(target) = probe {
            media.probe_video(now, subscription.ssrc, timestamp, target);
        }
        media.write_rtp(
            subscription.sender,
            packet.packet,
            subscription.ssrc,
            sequence,
            timestamp,
            subscription.codec,
        )?;
        if switched && std::env::var("SYNCWAVE_SFU_PACING_TRACE").as_deref() == Ok("1") {
            eprintln!("SYNCWAVE_SFU_VIDEO_SWITCH at_ms={} port={} ssrc={} encoding={encoding:?} sequence={sequence} timestamp={timestamp}", trace_millis(), media.media_port(), subscription.ssrc);
        }
        Ok(())
    }

    fn allocate_video(&mut self, estimate: u64, port: u16, now: Instant) {
        if estimate == 0 || self.allocate_at.is_some_and(|deadline| now < deadline) {
            return;
        }
        self.allocate_at = Some(now + ALLOCATION_INTERVAL);
        let has_share = self.subscriptions.iter().any(|(track, subscription)| {
            subscription.screen_share
                && subscription.active_encoding.is_some()
                && subscription.permit.allowed(now)
                && self.requested.get(track) != Some(&false)
                && subscription.minimum_rate(now) != 0
        });
        let mut spent = 0u64;
        self.reserve_video_minimum(true, false, estimate, &mut spent, now);
        for screen_share in [true, false] {
            if !screen_share {
                self.reserve_video_minimum(false, has_share, estimate, &mut spent, now);
            }
            for (track, subscription) in &mut self.subscriptions {
                let mask = subscription.negotiated_layers;
                if mask == 0
                    || subscription.screen_share != screen_share
                    || !subscription.permit.allowed(now)
                    || subscription.bandwidth_paused
                    || self.requested.get(track) == Some(&false)
                {
                    continue;
                }
                let minimum = VideoEncoding::select(mask, VideoEncoding::Low);
                let maximum = self
                    .video_settings
                    .get(track)
                    .copied()
                    .unwrap_or(VideoEncoding::High);
                let requested = VideoEncoding::select(mask, maximum);
                let rates =
                    std::array::from_fn(|index| subscription.rates[index].bits_per_second(now));
                if rates[minimum.index()] == 0 || rates[requested.index()] == 0 {
                    continue;
                }
                let previous = subscription
                    .allocation
                    .or(subscription.active_encoding)
                    .unwrap_or(requested);
                let chosen = allocate_encoding(
                    requested,
                    previous,
                    minimum,
                    rates,
                    estimate.saturating_sub(spent),
                    &mut subscription.upgrade_pending,
                    now,
                );
                spent = spent
                    .saturating_add(rates[chosen.index()].saturating_sub(rates[minimum.index()]));
                subscription.allocation = Some(chosen);
                if chosen.index() < requested.index()
                    && subscription.active_encoding == Some(chosen)
                {
                    let demand = spent
                        .saturating_sub(rates[chosen.index()])
                        .saturating_add(rates[requested.index()].saturating_mul(11) / 10);
                    let peak = demand.saturating_mul(5) / 4;
                    if peak <= estimate.saturating_mul(4)
                        && peak <= estimate.saturating_add(360_000)
                    {
                        subscription.probe_rate = Some(peak);
                    }
                }
                if previous != chosen
                    && std::env::var("SYNCWAVE_SFU_PACING_TRACE").as_deref() == Ok("1")
                {
                    eprintln!("SYNCWAVE_SFU_VIDEO_ALLOCATION at_ms={} port={port} ssrc={} target_bps={estimate} old={previous:?} new={chosen:?} layer_bps={rates:?}", trace_millis(), subscription.ssrc);
                }
            }
        }
    }

    fn reserve_video_minimum(
        &mut self,
        screen_share: bool,
        allow_pause: bool,
        estimate: u64,
        spent: &mut u64,
        now: Instant,
    ) {
        for (track, subscription) in &mut self.subscriptions {
            if !subscription.codec.is_video() || subscription.screen_share != screen_share {
                continue;
            }
            subscription.probe_rate = None;
            if !subscription.permit.allowed(now) || self.requested.get(track) == Some(&false) {
                continue;
            }
            let base = subscription.minimum_rate(now);
            let next = spent.saturating_add(base);
            let paused = allow_pause && base != 0 && next > estimate;
            if paused && !subscription.bandwidth_paused {
                subscription.wait_for_keyframe();
                subscription.resume_queue = true;
                subscription.allocation = Some(VideoEncoding::select(
                    subscription.negotiated_layers,
                    VideoEncoding::Low,
                ));
                subscription.upgrade_pending = None;
            }
            if paused != subscription.bandwidth_paused
                && std::env::var("SYNCWAVE_SFU_PACING_TRACE").as_deref() == Ok("1")
            {
                eprintln!("SYNCWAVE_SFU_VIDEO_PAUSE at_ms={} ssrc={} paused={paused} minimum_bps={base} available_bps={}",
                    trace_millis(), subscription.ssrc, estimate.saturating_sub(*spent));
            }
            subscription.bandwidth_paused = paused;
            if !paused {
                *spent = next;
            }
        }
    }

    pub fn allowed_ssrc(&self, ssrc: u32) -> bool {
        self.can_subscribe
            && self.subscriptions.iter().any(|(track, entry)| {
                (entry.ssrc == ssrc || entry.rtx_ssrc == Some(ssrc))
                    && self.requested.get(track) != Some(&false)
                    && !entry.bandwidth_paused
                    && entry.permit.allowed(Instant::now())
            })
    }
}

impl Subscription {
    fn minimum_rate(&self, now: Instant) -> u64 {
        let base = VideoEncoding::select(self.negotiated_layers, VideoEncoding::Low);
        self.rates[base.index()].bits_per_second(now)
    }

    fn wait_for_keyframe(&mut self) {
        if self.video_started {
            self.video_started = false;
            self.rebase_sequence = self.numbers.is_some();
        }
        self.nack_since.clear();
    }

    fn request_keyframe(
        &mut self,
        membership: &Membership,
        sid: &str,
        encoding: Option<VideoEncoding>,
        now: Instant,
    ) -> bool {
        let last =
            &mut self.last_keyframe_request[encoding.unwrap_or(VideoEncoding::Single).index()];
        if !self.bandwidth_paused && self.permit.allowed(now) && interval_elapsed(*last, now) {
            membership.request_keyframe(sid.to_owned(), self.permit.clone(), encoding);
            *last = Some(now);
            return true;
        }
        false
    }
}

fn repair_wait_elapsed(
    observed: &mut Vec<(u16, Instant)>,
    nack: &TransportLayerNack,
    now: Instant,
) -> bool {
    observed.retain(|(_, since)| now.duration_since(*since) <= NACK_HISTORY);
    for missing in nack.nacks.iter().flat_map(|pair| *pair) {
        if let Some((_, since)) = observed.iter().find(|(sequence, _)| *sequence == missing) {
            if now.duration_since(*since) >= REPAIR_WAIT {
                return true;
            }
        } else if observed.len() < MAX_TRACKED_NACKS {
            observed.push((missing, now));
        }
    }
    false
}

fn interval_elapsed(last: Option<Instant>, now: Instant) -> bool {
    last.is_none_or(|sent| now.duration_since(sent) >= KEYFRAME_INTERVAL)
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
    use super::{
        h264_start, repair_wait_elapsed, EgressNumbers, H264Start, MAX_TRACKED_NACKS, NACK_HISTORY,
        REPAIR_WAIT,
    };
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
        let mut observed = Vec::new();
        assert!(!repair_wait_elapsed(&mut observed, &nack(17), now));
        assert!(!repair_wait_elapsed(
            &mut observed,
            &nack(18),
            now + REPAIR_WAIT / 2
        ));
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
            now + REPAIR_WAIT + REPAIR_WAIT / 2
        ));
        for sequence in 19..40 {
            assert!(!repair_wait_elapsed(
                &mut observed,
                &nack(sequence),
                now + REPAIR_WAIT + REPAIR_WAIT / 2
            ));
        }
        assert_eq!(observed.len(), MAX_TRACKED_NACKS);
        assert!(!repair_wait_elapsed(
            &mut observed,
            &nack(17),
            now + NACK_HISTORY + Duration::from_millis(1)
        ));
    }

    #[test]
    fn keyframe_rebase_skips_only_intentional_gaps_and_keeps_timestamp_offset() {
        let now = Instant::now();
        let mut numbers = EgressNumbers {
            sequence_offset: 0,
            timestamp_offset: 80,
            last_sequence: 0,
            last_timestamp: 0,
            last_sent: now,
        };
        assert_eq!(
            numbers.map(u16::MAX, 100, false, false, now),
            (u16::MAX, 180)
        );
        assert_eq!(numbers.map(20, 200, true, false, now), (0, 280));
        assert_eq!(numbers.map(22, 300, false, false, now), (2, 380));
        let switched_at = now + Duration::from_millis(20);
        assert_eq!(
            numbers.map(50, u32::MAX, true, true, switched_at),
            (3, 2180)
        );
        assert_eq!(
            numbers.map(51, u32::MAX, false, false, switched_at),
            (4, 2180)
        );
        assert_eq!(numbers.map(53, 999, false, false, switched_at), (6, 3180));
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
