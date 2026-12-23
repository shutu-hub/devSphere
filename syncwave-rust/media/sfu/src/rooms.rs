use std::{
    collections::{BTreeMap, HashMap},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::Instant,
};

use syncwave_platform::id::random_correlation_id;
use tokio::sync::{broadcast, mpsc, watch};
use tokio_util::sync::CancellationToken;

use crate::media::Codec;
use crate::session::ResumeSignal;
use crate::signaling::{
    livekit::{participant_info::State, ParticipantInfo, Room, TrackInfo, TrackSource},
    Admission,
};
use crate::video_layers::VideoEncoding;

const MAX_PARTICIPANTS: usize = 16;
const PARTICIPANT_UPDATES: usize = 64;
const ROOM_MEDIA_QUEUE: usize = 256;
const MAX_CAMERAS: usize = 8;

#[derive(Default)]
pub(crate) struct Rooms(Mutex<HashMap<String, LocalRoom>>);

struct LocalRoom {
    sid: String,
    members: BTreeMap<String, Participant>,
    updates: broadcast::Sender<ParticipantInfo>,
    media: broadcast::Sender<MediaEvent>,
}

struct Participant {
    info: ParticipantInfo,
    stop: CancellationToken,
    lease: watch::Receiver<Option<Instant>>,
    signaling: mpsc::Sender<ResumeSignal>,
    publications: BTreeMap<String, Publication>,
    camera: Option<String>,
    screen_share: Option<String>,
}

impl Participant {
    fn authorized(&self, now: Instant) -> bool {
        !self.stop.is_cancelled() && self.lease.borrow().is_some_and(|deadline| deadline > now)
    }
}

#[derive(Clone)]
pub(crate) struct Publication {
    pub info: TrackInfo,
    pub publisher: String,
    pub permit: Arc<PublicationPermit>,
    pub codec: Codec,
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
    pub updates: broadcast::Receiver<ParticipantInfo>,
    pub stop: CancellationToken,
    pub media_events: broadcast::Receiver<MediaEvent>,
    media: broadcast::Sender<MediaEvent>,
    lease: watch::Receiver<Option<Instant>>,
}

impl Rooms {
    pub fn join(
        self: &Arc<Self>,
        admission: &Admission,
        lease: watch::Receiver<Option<Instant>>,
        signaling: mpsc::Sender<ResumeSignal>,
    ) -> Option<Membership> {
        let mut all = self.0.lock().unwrap();
        let room = all
            .entry(admission.room.clone())
            .or_insert_with(|| LocalRoom {
                sid: format!("RM_{}", random_correlation_id()),
                members: BTreeMap::new(),
                updates: broadcast::channel(PARTICIPANT_UPDATES).0,
                media: broadcast::channel(ROOM_MEDIA_QUEUE).0,
            });
        if let Some(mut replaced) = room.members.remove(&admission.identity) {
            replaced.stop.cancel();
            replaced.info.state = State::Disconnected as i32;
            replaced.info.version += 1;
            let _ = room.updates.send(replaced.info);
        } else if room.members.len() >= MAX_PARTICIPANTS {
            return None;
        }

        let participant = ParticipantInfo {
            sid: format!("PA_{}", random_correlation_id()),
            identity: admission.identity.clone(),
            state: State::Joining as i32,
            permission: Some(admission.permission.clone()),
            version: 1,
            ..Default::default()
        };
        let others = room
            .members
            .values()
            .map(|member| member.info.clone())
            .collect();
        let stop = CancellationToken::new();
        let _ = room.updates.send(participant.clone());
        room.members.insert(
            admission.identity.clone(),
            Participant {
                info: participant.clone(),
                stop: stop.clone(),
                signaling,
                lease: lease.clone(),
                publications: BTreeMap::new(),
                camera: None,
                screen_share: None,
            },
        );
        Some(Membership {
            rooms: self.clone(),
            room_name: admission.room.clone(),
            participant,
            others,
            room: Room {
                sid: room.sid.clone(),
                name: admission.room.clone(),
                num_participants: room.members.len() as u32,
                max_participants: MAX_PARTICIPANTS as u32,
                ..Default::default()
            },
            updates: room.updates.subscribe(),
            stop,
            media_events: room.media.subscribe(),
            media: room.media.clone(),
            lease,
        })
    }

    pub fn resume(&self, admission: &Admission, sid: &str) -> Option<mpsc::Sender<ResumeSignal>> {
        let all = self.0.lock().unwrap();
        let member = all.get(&admission.room)?.members.get(&admission.identity)?;
        if member.info.sid != sid || member.stop.is_cancelled() {
            return None;
        }
        Some(member.signaling.clone())
    }

    pub fn list(&self, names: &[String]) -> Vec<Room> {
        let all = self.0.lock().unwrap();
        let now = Instant::now();
        let mut rooms = Vec::new();
        for (name, room) in all
            .iter()
            .filter(|(name, _)| names.is_empty() || names.contains(name))
        {
            let (participants, publishers) = room
                .members
                .values()
                .filter(|member| member.authorized(now))
                .fold((0, 0), |(participants, publishers), member| {
                    (
                        participants + 1,
                        publishers + u32::from(!member.publications.is_empty()),
                    )
                });
            if participants > 0 {
                rooms.push(Room {
                    sid: room.sid.clone(),
                    name: name.clone(),
                    num_participants: participants,
                    num_publishers: publishers,
                    max_participants: MAX_PARTICIPANTS as u32,
                    ..Default::default()
                });
            }
        }
        rooms.sort_unstable_by(|a, b| a.name.cmp(&b.name));
        rooms
    }

    pub fn participants(&self, name: &str) -> Vec<ParticipantInfo> {
        let all = self.0.lock().unwrap();
        let now = Instant::now();
        let Some(room) = all.get(name) else {
            return Vec::new();
        };
        room.members
            .values()
            .filter(|member| member.authorized(now))
            .map(|member| member.info.clone())
            .collect()
    }

    pub fn participant(&self, name: &str, identity: &str) -> Option<ParticipantInfo> {
        let all = self.0.lock().unwrap();
        let member = all.get(name)?.members.get(identity)?;
        member
            .authorized(Instant::now())
            .then(|| member.info.clone())
    }
}

impl Membership {
    pub fn activate(&self) {
        let mut all = self.rooms.0.lock().unwrap();
        let Some(room) = all.get_mut(&self.room_name) else {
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
        let _ = room.updates.send(member.info.clone());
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
        let Some(room) = all.get_mut(&self.room_name) else {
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
        let room = all.get_mut(&self.room_name)?;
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
        let _ = room.updates.send(member.info.clone());
        Some(permit)
    }

    pub fn remove_publication(&self, sid: &str) {
        let mut all = self.rooms.0.lock().unwrap();
        let Some(room) = all.get_mut(&self.room_name) else {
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
            let _ = room.updates.send(member.info.clone());
        }
    }

    pub fn mute(&self, sid: &str, muted: bool) {
        let mut all = self.rooms.0.lock().unwrap();
        let Some(room) = all.get_mut(&self.room_name) else {
            return;
        };
        let Some(member) = room.members.get_mut(&self.participant.identity) else {
            return;
        };
        if member.info.sid != self.participant.sid {
            return;
        }
        if let Some(publication) = member.publications.get_mut(sid) {
            publication.permit.muted.store(muted, Ordering::Release);
            publication.info.muted = muted;
            if let Some(track) = member.info.tracks.iter_mut().find(|track| track.sid == sid) {
                track.muted = muted;
            }
            member.info.version += 1;
            let _ = room.updates.send(member.info.clone());
        }
    }

    pub fn publications(&self) -> Vec<Publication> {
        let all = self.rooms.0.lock().unwrap();
        all.get(&self.room_name).map_or_else(Vec::new, |room| {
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
        if let Some(room) = all.get_mut(&self.room_name) {
            if let Some(member) = room.members.get_mut(&self.participant.identity) {
                if member.info.sid == self.participant.sid
                    && member.info.state != State::Active as i32
                {
                    member.info.state = State::Active as i32;
                    member.info.version += 1;
                    let _ = room.updates.send(member.info.clone());
                }
            }
        }
    }
}

impl Drop for Membership {
    fn drop(&mut self) {
        self.stop.cancel();
        let mut all = self.rooms.0.lock().unwrap();
        let Some(room) = all.get_mut(&self.room_name) else {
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
        let _ = room.updates.send(member.info);
        if room.members.is_empty() {
            all.remove(&self.room_name);
        }
    }
}
