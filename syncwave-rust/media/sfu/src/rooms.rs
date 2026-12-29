use std::{
    collections::{BTreeMap, HashMap},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::{Instant, SystemTime, UNIX_EPOCH},
};

use serde::Serialize;
use syncwave_platform::id::random_correlation_id;
use tokio::sync::{broadcast, mpsc, watch};
use tokio_util::sync::CancellationToken;

use crate::authority::LeaseScope;
use crate::media::Codec;
use crate::session::{AdminCommand, ResumeSignal};
use crate::signaling::{
    livekit::{
        participant_info::State, ParticipantInfo, ParticipantPermission, Room, TrackInfo,
        TrackSource, UpdateParticipantRequest,
    },
    unix_seconds, Admission, MEDIA_GRANT_SECONDS,
};
use crate::video_layers::VideoEncoding;

pub(crate) mod management;
pub(crate) mod observation;

const MAX_PARTICIPANTS: usize = 16;
const PARTICIPANT_UPDATES: usize = 64;
const ROOM_MEDIA_QUEUE: usize = 256;
const MAX_CAMERAS: usize = 8;
const MAX_MEDIA_REMOVALS: usize = 4096;

fn record_cutoff(
    removals: &mut HashMap<LeaseScope, u64>,
    scope: LeaseScope,
    now: u64,
    cutoff: u64,
) -> Result<(), RemovalError> {
    removals.retain(|_, cutoff| cutoff.saturating_add(MEDIA_GRANT_SECONDS) > now);
    if cutoff.saturating_add(MEDIA_GRANT_SECONDS) <= now {
        return Ok(());
    }
    if let Some(stored) = removals.get_mut(&scope) {
        *stored = (*stored).max(cutoff);
    } else if removals.len() >= MAX_MEDIA_REMOVALS {
        return Err(RemovalError::Full);
    } else {
        removals.insert(scope, cutoff);
    }
    Ok(())
}

#[derive(Default)]
pub(crate) struct Rooms(Mutex<RoomState>);

#[derive(Default)]
struct RoomState {
    rooms: HashMap<String, LocalRoom>,
    removals: HashMap<LeaseScope, u64>,
}

impl RoomState {
    fn grant_revoked(&self, scope: LeaseScope, issued_at: u64) -> bool {
        self.removals
            .get(&scope)
            .is_some_and(|cutoff| issued_at < *cutoff)
    }

    fn accepts(&self, admission: &Admission) -> bool {
        unix_seconds().is_some_and(|now| now < admission.expires_at)
            && !self.grant_revoked(admission.scope, admission.issued_at)
    }
}

#[derive(Debug)]
pub(crate) enum RemovalError {
    NotFound,
    Full,
}

#[derive(Debug)]
pub(crate) enum ParticipantUpdateError {
    NotFound,
    InvalidAttributes,
    PermissionDenied,
    Unavailable,
}

fn within_admission(
    requested: ParticipantPermission,
    admitted: &ParticipantPermission,
) -> Option<ParticipantPermission> {
    let mut media = ParticipantPermission {
        can_publish: requested.can_publish,
        can_subscribe: requested.can_subscribe,
        can_update_metadata: requested.can_update_metadata,
        can_publish_sources: requested.can_publish_sources.clone(),
        ..Default::default()
    };
    if media != requested
        || (media.can_publish && !admitted.can_publish)
        || (media.can_subscribe && !admitted.can_subscribe)
        || (media.can_update_metadata && !admitted.can_update_metadata)
        || media
            .can_publish_sources
            .iter()
            .any(|source| !admitted.can_publish_sources.contains(source))
    {
        return None;
    }
    media.can_publish_sources = if !media.can_publish {
        Vec::new()
    } else if media.can_publish_sources.is_empty() {
        admitted.can_publish_sources.clone()
    } else {
        admitted
            .can_publish_sources
            .iter()
            .copied()
            .filter(|source| media.can_publish_sources.contains(source))
            .collect()
    };
    Some(media)
}

struct LocalRoom {
    sid: String,
    metadata: watch::Sender<Option<String>>,
    members: BTreeMap<String, Participant>,
    updates: broadcast::Sender<RoomUpdate>,
    media: broadcast::Sender<MediaEvent>,
}

impl LocalRoom {
    fn authorized_view(&self, name: &str, now: Instant) -> Option<Room> {
        let (participants, publishers) = self
            .members
            .values()
            .filter(|member| member.authorized(now))
            .fold((0, 0), |(participants, publishers), member| {
                (
                    participants + 1,
                    publishers + u32::from(!member.publications.is_empty()),
                )
            });
        (participants > 0).then(|| Room {
            sid: self.sid.clone(),
            name: name.to_owned(),
            metadata: self.metadata.borrow().clone().unwrap_or_default(),
            num_participants: participants,
            num_publishers: publishers,
            max_participants: MAX_PARTICIPANTS as u32,
            ..Default::default()
        })
    }
}

#[derive(Clone)]
pub(crate) enum RoomUpdate {
    Participant(ParticipantInfo),
    AdminMute {
        participant_sid: String,
        track_sid: String,
    },
    AdminUnpublish {
        participant_sid: String,
        track_sid: String,
    },
}

struct Participant {
    info: ParticipantInfo,
    stop: CancellationToken,
    admin_removed: Arc<AtomicBool>,
    lease: watch::Receiver<Option<Instant>>,
    signaling: mpsc::Sender<ResumeSignal>,
    admin_commands: mpsc::Sender<AdminCommand>,
    publications: BTreeMap<String, Publication>,
    camera: Option<String>,
    screen_share: Option<String>,
}

impl Participant {
    fn authorized(&self, now: Instant) -> bool {
        !self.stop.is_cancelled() && self.lease.borrow().is_some_and(|deadline| deadline > now)
    }

    fn set_muted(&mut self, sid: &str, muted: bool) -> Option<(TrackInfo, bool)> {
        let publication = self.publications.get_mut(sid)?;
        let changed = publication.info.muted != muted;
        if changed {
            publication.permit.muted.store(muted, Ordering::Release);
            publication.info.muted = muted;
            if let Some(track) = self.info.tracks.iter_mut().find(|track| track.sid == sid) {
                track.muted = muted;
            }
            self.info.version += 1;
        }
        Some((publication.info.clone(), changed))
    }
}

#[derive(Clone)]
pub(crate) struct Publication {
    pub info: TrackInfo,
    pub publisher: String,
    pub permit: Arc<PublicationPermit>,
    pub codec: Codec,
}

#[derive(Serialize)]
pub(crate) struct ObservedParticipant {
    identity: String,
    sid: String,
    joined_at_ms: i64,
}

pub(crate) struct PublicationPermit {
    stop: CancellationToken,
    lease: watch::Receiver<Option<Instant>>,
    retired: AtomicBool,
    muted: AtomicBool,
}

impl PublicationPermit {
    pub fn allowed(&self, now: Instant) -> bool {
        !self.stop.is_cancelled()
            && !self.muted.load(Ordering::Acquire)
            && !self.retired.load(Ordering::Acquire)
            && self.lease.borrow().is_some_and(|until| until > now)
    }
}

#[derive(Clone)]
pub(crate) struct MediaPacket {
    pub track: String,
    pub permit: Arc<PublicationPermit>,
    pub encoding: VideoEncoding,
    pub negotiated_layers: u8,
    pub packet: rtc::rtp::packet::Packet,
}

#[derive(Clone)]
pub(crate) enum MediaEvent {
    Packet(MediaPacket),
    Keyframe {
        track: String,
        permit: Arc<PublicationPermit>,
        encoding: Option<VideoEncoding>,
    },
}

pub(crate) struct Membership {
    rooms: Arc<Rooms>,
    room_name: String,
    pub participant: ParticipantInfo,
    pub others: Vec<ParticipantInfo>,
    pub room: Room,
    pub updates: broadcast::Receiver<RoomUpdate>,
    pub metadata: watch::Receiver<Option<String>>,
    pub stop: CancellationToken,
    admin_removed: Arc<AtomicBool>,
    pub media_events: broadcast::Receiver<MediaEvent>,
    media: broadcast::Sender<MediaEvent>,
    lease: watch::Receiver<Option<Instant>>,
}

impl Rooms {
    pub fn grant_revoked(&self, scope: LeaseScope, issued_at: u64) -> bool {
        self.0.lock().unwrap().grant_revoked(scope, issued_at)
    }

    pub fn remove_participant(
        &self,
        room: &str,
        identity: &str,
        scope: LeaseScope,
        now: u64,
        cutoff: u64,
        explicit: bool,
    ) -> Result<(), RemovalError> {
        let mut state = self.0.lock().unwrap();
        let victim = state
            .rooms
            .get(room)
            .and_then(|room| room.members.get(identity))
            .filter(|member| member.authorized(Instant::now()))
            .map(|member| (member.admin_removed.clone(), member.stop.clone()));
        if victim.is_none() && !explicit {
            return Err(RemovalError::NotFound);
        }
        record_cutoff(&mut state.removals, scope, now, cutoff)?;
        if let Some((removed, stop)) = victim {
            removed.store(true, Ordering::Release);
            stop.cancel();
        }
        Ok(())
    }

    pub fn join(
        self: &Arc<Self>,
        admission: &Admission,
        lease: watch::Receiver<Option<Instant>>,
        signaling: mpsc::Sender<ResumeSignal>,
        admin_commands: mpsc::Sender<AdminCommand>,
    ) -> Option<Membership> {
        let joined_at_ms = i64::try_from(
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .ok()?
                .as_millis(),
        )
        .ok()?;
        let mut all = self.0.lock().unwrap();
        if !all.accepts(admission) {
            return None;
        }
        let room = all
            .rooms
            .entry(admission.room.clone())
            .or_insert_with(|| LocalRoom {
                sid: format!("RM_{}", random_correlation_id()),
                metadata: watch::channel(None).0,
                members: BTreeMap::new(),
                updates: broadcast::channel(PARTICIPANT_UPDATES).0,
                media: broadcast::channel(ROOM_MEDIA_QUEUE).0,
            });
        if let Some(mut replaced) = room.members.remove(&admission.identity) {
            replaced.stop.cancel();
            replaced.info.state = State::Disconnected as i32;
            replaced.info.version += 1;
            let _ = room.updates.send(RoomUpdate::Participant(replaced.info));
        } else if room.members.len() >= MAX_PARTICIPANTS {
            return None;
        }

        let participant = ParticipantInfo {
            sid: format!("PA_{}", random_correlation_id()),
            identity: admission.identity.clone(),
            state: State::Joining as i32,
            permission: Some(admission.permission.clone()),
            version: 1,
            joined_at: joined_at_ms / 1000,
            joined_at_ms,
            ..Default::default()
        };
        let others = room
            .members
            .values()
            .map(|member| member.info.clone())
            .collect();
        let stop = CancellationToken::new();
        let admin_removed = Arc::new(AtomicBool::new(false));
        let _ = room
            .updates
            .send(RoomUpdate::Participant(participant.clone()));
        room.members.insert(
            admission.identity.clone(),
            Participant {
                info: participant.clone(),
                stop: stop.clone(),
                admin_removed: admin_removed.clone(),
                signaling,
                admin_commands,
                lease: lease.clone(),
                publications: BTreeMap::new(),
                camera: None,
                screen_share: None,
            },
        );
        let metadata = room.metadata.borrow().clone().unwrap_or_default();
        Some(Membership {
            rooms: self.clone(),
            room_name: admission.room.clone(),
            participant,
            others,
            room: Room {
                sid: room.sid.clone(),
                name: admission.room.clone(),
                metadata,
                num_participants: room.members.len() as u32,
                max_participants: MAX_PARTICIPANTS as u32,
                ..Default::default()
            },
            updates: room.updates.subscribe(),
            metadata: room.metadata.subscribe(),
            stop,
            admin_removed,
            media_events: room.media.subscribe(),
            media: room.media.clone(),
            lease,
        })
    }

    pub fn resume(&self, admission: &Admission, sid: &str) -> Option<mpsc::Sender<ResumeSignal>> {
        let all = self.0.lock().unwrap();
        if !all.accepts(admission) {
            return None;
        }
        let member = all
            .rooms
            .get(&admission.room)?
            .members
            .get(&admission.identity)?;
        if member.info.sid != sid || member.stop.is_cancelled() {
            return None;
        }
        Some(member.signaling.clone())
    }

    pub fn list(&self, names: &[String]) -> Vec<Room> {
        let all = self.0.lock().unwrap();
        let now = Instant::now();
        let mut rooms: Vec<_> = all
            .rooms
            .iter()
            .filter(|(name, _)| names.is_empty() || names.contains(name))
            .filter_map(|(name, room)| room.authorized_view(name, now))
            .collect();
        rooms.sort_unstable_by(|a, b| a.name.cmp(&b.name));
        rooms
    }

    pub fn update_metadata(&self, name: &str, metadata: String) -> Option<Room> {
        let all = self.0.lock().unwrap();
        let room = all.rooms.get(name)?;
        let mut view = room.authorized_view(name, Instant::now())?;
        if view.metadata != metadata {
            room.metadata.send_replace(Some(metadata.clone()));
            view.metadata = metadata;
        }
        Some(view)
    }

    pub fn participants(&self, name: &str) -> Vec<ParticipantInfo> {
        let all = self.0.lock().unwrap();
        let now = Instant::now();
        let Some(room) = all.rooms.get(name) else {
            return Vec::new();
        };
        room.members
            .values()
            .filter(|member| member.authorized(now))
            .map(|member| member.info.clone())
            .collect()
    }

    pub fn observed_participants(&self, room: &str) -> Vec<ObservedParticipant> {
        let all = self.0.lock().unwrap();
        let now = Instant::now();
        all.rooms
            .get(room)
            .into_iter()
            .flat_map(|room| room.members.values())
            .filter(|member| member.info.state == State::Active as i32 && member.authorized(now))
            .map(|member| ObservedParticipant {
                identity: member.info.identity.clone(),
                sid: member.info.sid.clone(),
                joined_at_ms: member.info.joined_at_ms,
            })
            .collect()
    }

    pub fn participant(&self, name: &str, identity: &str) -> Option<ParticipantInfo> {
        let all = self.0.lock().unwrap();
        let member = all.rooms.get(name)?.members.get(identity)?;
        member
            .authorized(Instant::now())
            .then(|| member.info.clone())
    }

    pub fn participant_admin(
        &self,
        name: &str,
        identity: &str,
    ) -> Option<mpsc::Sender<AdminCommand>> {
        let all = self.0.lock().unwrap();
        let member = all.rooms.get(name)?.members.get(identity)?;
        member
            .authorized(Instant::now())
            .then(|| member.admin_commands.clone())
    }

    pub fn mute_published_track(&self, name: &str, identity: &str, sid: &str) -> Option<TrackInfo> {
        let mut all = self.0.lock().unwrap();
        let room = all.rooms.get_mut(name)?;
        let member = room.members.get_mut(identity)?;
        if !member.authorized(Instant::now()) {
            return None;
        }
        let (track, changed) = member.set_muted(sid, true)?;
        if changed {
            let _ = room
                .updates
                .send(RoomUpdate::Participant(member.info.clone()));
            let _ = room.updates.send(RoomUpdate::AdminMute {
                participant_sid: member.info.sid.clone(),
                track_sid: track.sid.clone(),
            });
        }
        Some(track)
    }
}

impl Membership {
    pub fn admin_update(
        &self,
        admission: &Admission,
        request: UpdateParticipantRequest,
    ) -> Result<ParticipantInfo, ParticipantUpdateError> {
        use ParticipantUpdateError as Error;
        let mut state = self.rooms.0.lock().unwrap();
        let RoomState { rooms, removals } = &mut *state;
        let room = rooms.get_mut(&self.room_name).ok_or(Error::NotFound)?;
        let member = room
            .members
            .get_mut(&self.participant.identity)
            .filter(|member| {
                member.info.sid == self.participant.sid && member.authorized(Instant::now())
            })
            .ok_or(Error::NotFound)?;
        let mut info = member.info.clone();
        if !request.name.is_empty() {
            info.name = request.name;
        }
        if !request.metadata.is_empty() {
            info.metadata = request.metadata;
        }
        for (key, value) in request.attributes {
            if value.is_empty() {
                info.attributes.remove(&key);
            } else {
                info.attributes.insert(key, value);
            }
        }
        let mut public_bytes = 0;
        let mut system_bytes = 0;
        for (key, value) in &info.attributes {
            let bytes = if key.starts_with("lk.") {
                &mut system_bytes
            } else {
                &mut public_bytes
            };
            *bytes += key.len() + value.len();
        }
        if public_bytes > 64 * 1024 || system_bytes > 2 * 1024 {
            return Err(Error::InvalidAttributes);
        }
        if let Some(permission) = request.permission {
            info.permission = Some(
                within_admission(permission, &admission.permission)
                    .ok_or(Error::PermissionDenied)?,
            );
        }
        if info == member.info {
            return Ok(info);
        }
        let mut unpublished = Vec::new();
        if info.permission != member.info.permission {
            let now = unix_seconds().ok_or(Error::Unavailable)?;
            record_cutoff(removals, admission.scope, now, now.saturating_add(1))
                .map_err(|_| Error::Unavailable)?;
            let permission = info
                .permission
                .as_ref()
                .expect("updated participant permission");
            let allowed =
                |source| permission.can_publish && permission.can_publish_sources.contains(&source);
            member.publications.retain(|sid, publication| {
                if allowed(publication.info.source) {
                    true
                } else {
                    publication.permit.retired.store(true, Ordering::Release);
                    unpublished.push(sid.clone());
                    false
                }
            });
            info.tracks.retain(|track| allowed(track.source));
            if !allowed(TrackSource::Camera as i32) {
                member.camera = None;
            }
            if !allowed(TrackSource::ScreenShare as i32) {
                member.screen_share = None;
            }
        }
        info.version += 1;
        member.info = info.clone();
        let _ = room.updates.send(RoomUpdate::Participant(info.clone()));
        for track_sid in unpublished {
            let _ = room.updates.send(RoomUpdate::AdminUnpublish {
                participant_sid: self.participant.sid.clone(),
                track_sid,
            });
        }
        Ok(info)
    }

    pub fn removed_by_admin(&self) -> bool {
        self.admin_removed.load(Ordering::Acquire)
    }

    pub fn room_view(&self) -> Option<Room> {
        let rooms = self.rooms.0.lock().unwrap();
        let room = rooms.rooms.get(&self.room_name)?;
        let member = room.members.get(&self.participant.identity)?;
        let now = Instant::now();
        if member.info.sid != self.participant.sid || !member.authorized(now) {
            return None;
        }
        room.authorized_view(&self.room_name, now)
    }

    pub fn activate(&self) {
        let mut all = self.rooms.0.lock().unwrap();
        let Some(room) = all.rooms.get_mut(&self.room_name) else {
            return;
        };
        let Some(member) = room.members.get_mut(&self.participant.identity) else {
            return;
        };
        if member.info.sid != self.participant.sid
            || self.stop.is_cancelled()
            || member.info.state == State::Active as i32
        {
            return;
        }
        member.info.state = State::Active as i32;
        member.info.version += 1;
        let _ = room
            .updates
            .send(RoomUpdate::Participant(member.info.clone()));
    }

    pub fn reserve_visual(&self, sid: &str, source: TrackSource) -> bool {
        let limit = match source {
            TrackSource::Camera => MAX_CAMERAS,
            TrackSource::ScreenShare => 1,
            _ => return false,
        };
        let share = source == TrackSource::ScreenShare;
        let occupied = |member: &Participant| {
            if share {
                member.screen_share.is_some()
            } else {
                member.camera.is_some()
            }
        };
        let mut all = self.rooms.0.lock().unwrap();
        let Some(room) = all.rooms.get_mut(&self.room_name) else {
            return false;
        };
        let reservations = room
            .members
            .values()
            .filter(|entry| occupied(entry))
            .count();
        let Some(member) = room.members.get_mut(&self.participant.identity) else {
            return false;
        };
        if member.info.sid != self.participant.sid
            || self.stop.is_cancelled()
            || occupied(member)
            || reservations >= limit
        {
            return false;
        }
        let slot = if share {
            &mut member.screen_share
        } else {
            &mut member.camera
        };
        *slot = Some(sid.to_owned());
        true
    }

    pub fn publish(&self, track: TrackInfo, codec: Codec) -> Option<Arc<PublicationPermit>> {
        let mut all = self.rooms.0.lock().unwrap();
        let room = all.rooms.get_mut(&self.room_name)?;
        let member = room.members.get_mut(&self.participant.identity)?;
        if member.info.sid != self.participant.sid || self.stop.is_cancelled() {
            return None;
        }
        let permit = Arc::new(PublicationPermit {
            stop: self.stop.clone(),
            lease: self.lease.clone(),
            retired: AtomicBool::new(false),
            muted: AtomicBool::new(track.muted),
        });
        member.publications.insert(
            track.sid.clone(),
            Publication {
                info: track.clone(),
                publisher: member.info.sid.clone(),
                permit: permit.clone(),
                codec,
            },
        );
        member.info.tracks.push(track);
        member.info.version += 1;
        let _ = room
            .updates
            .send(RoomUpdate::Participant(member.info.clone()));
        Some(permit)
    }

    pub fn remove_publication(&self, sid: &str) {
        let mut all = self.rooms.0.lock().unwrap();
        let Some(room) = all.rooms.get_mut(&self.room_name) else {
            return;
        };
        let Some(member) = room.members.get_mut(&self.participant.identity) else {
            return;
        };
        if member.info.sid != self.participant.sid {
            return;
        }
        if member.camera.as_deref() == Some(sid) {
            member.camera = None;
        }
        if member.screen_share.as_deref() == Some(sid) {
            member.screen_share = None;
        }
        if let Some(removed) = member.publications.remove(sid) {
            removed.permit.retired.store(true, Ordering::Release);
            member.info.tracks.retain(|track| track.sid != sid);
            member.info.version += 1;
            let _ = room
                .updates
                .send(RoomUpdate::Participant(member.info.clone()));
        }
    }

    pub fn mute(&self, sid: &str, muted: bool) {
        let mut all = self.rooms.0.lock().unwrap();
        let Some(room) = all.rooms.get_mut(&self.room_name) else {
            return;
        };
        let Some(member) = room.members.get_mut(&self.participant.identity) else {
            return;
        };
        if member.info.sid != self.participant.sid {
            return;
        }
        if member
            .set_muted(sid, muted)
            .is_some_and(|(_, changed)| changed)
        {
            let _ = room
                .updates
                .send(RoomUpdate::Participant(member.info.clone()));
        }
    }

    pub fn currently_muted(&self, track: &str) -> bool {
        let all = self.rooms.0.lock().unwrap();
        all.rooms
            .get(&self.room_name)
            .and_then(|room| room.members.get(&self.participant.identity))
            .filter(|member| {
                member.info.sid == self.participant.sid && member.authorized(Instant::now())
            })
            .and_then(|member| member.publications.get(track))
            .is_some_and(|publication| publication.info.muted)
    }

    pub fn publications(&self) -> Vec<Publication> {
        let all = self.rooms.0.lock().unwrap();
        all.rooms
            .get(&self.room_name)
            .map_or_else(Vec::new, |room| {
                room.members
                    .values()
                    .filter(|member| {
                        member.info.sid != self.participant.sid && !member.stop.is_cancelled()
                    })
                    .flat_map(|member| member.publications.values().cloned())
                    .collect()
            })
    }

    pub fn forward(&self, packet: MediaPacket) {
        let _ = self.media.send(MediaEvent::Packet(packet));
    }

    pub fn request_keyframe(
        &self,
        track: String,
        permit: Arc<PublicationPermit>,
        encoding: Option<VideoEncoding>,
    ) {
        if self
            .lease
            .borrow()
            .is_some_and(|deadline| deadline > Instant::now())
            && !self.stop.is_cancelled()
        {
            let _ = self.media.send(MediaEvent::Keyframe {
                track,
                permit,
                encoding,
            });
        }
    }

    pub fn set_active(&self) {
        let mut all = self.rooms.0.lock().unwrap();
        if let Some(room) = all.rooms.get_mut(&self.room_name) {
            if let Some(member) = room.members.get_mut(&self.participant.identity) {
                if member.info.sid == self.participant.sid
                    && member.info.state != State::Active as i32
                {
                    member.info.state = State::Active as i32;
                    member.info.version += 1;
                    let _ = room
                        .updates
                        .send(RoomUpdate::Participant(member.info.clone()));
                }
            }
        }
    }
}

impl Drop for Membership {
    fn drop(&mut self) {
        self.stop.cancel();
        let mut all = self.rooms.0.lock().unwrap();
        let Some(room) = all.rooms.get_mut(&self.room_name) else {
            return;
        };
        if !room
            .members
            .get(&self.participant.identity)
            .is_some_and(|current| current.info.sid == self.participant.sid)
        {
            return;
        }
        let mut member = room.members.remove(&self.participant.identity).unwrap();
        member.info.state = State::Disconnected as i32;
        member.info.version += 1;
        let _ = room.updates.send(RoomUpdate::Participant(member.info));
        if room.members.is_empty() {
            all.rooms.remove(&self.room_name);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn participant_admin_preserves_media_admission_ceiling() {
        let microphone = TrackSource::Microphone as i32;
        let admitted = ParticipantPermission {
            can_publish: true,
            can_subscribe: true,
            can_publish_sources: vec![microphone],
            ..Default::default()
        };
        let media = ParticipantPermission {
            can_publish: true,
            ..Default::default()
        };
        let scoped = within_admission(media.clone(), &admitted).unwrap();
        assert_eq!(scoped.can_publish_sources, vec![microphone]);
        assert!(!scoped.can_subscribe);
        let camera = ParticipantPermission {
            can_publish_sources: vec![TrackSource::Camera as i32],
            ..media.clone()
        };
        assert!(within_admission(camera, &admitted).is_none());
        let data = ParticipantPermission {
            can_publish_data: true,
            ..media
        };
        assert!(within_admission(data, &admitted).is_none());
    }

    #[test]
    fn explicit_cutoff_is_strict_monotonic_and_prunes_expired_grants() {
        let rooms = Rooms::default();
        let room = "rtc_12_1";
        let identity = "p_34_1";
        let scope = LeaseScope::parse(room, identity).unwrap();
        rooms
            .remove_participant(room, identity, scope, 100, 100, true)
            .unwrap();
        rooms
            .remove_participant(room, identity, scope, 101, 90, true)
            .unwrap();
        assert!(rooms.grant_revoked(scope, 99));
        assert!(!rooms.grant_revoked(scope, 100));
        let other = "p_35_1";
        let next = LeaseScope::parse(room, other).unwrap();
        rooms
            .remove_participant(room, other, next, 130, 130, true)
            .unwrap();
        assert!(!rooms.grant_revoked(scope, 99));
        assert!(rooms.grant_revoked(next, 129));
    }
}
