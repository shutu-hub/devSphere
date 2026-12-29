use std::{
    future::pending,
    net::IpAddr,
    sync::Arc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use axum::extract::ws::{Message, WebSocket};
use prost::Message as _;
use syncwave_platform::SafeError;
use tokio::sync::{mpsc, oneshot, watch};

use crate::{
    media::{candidate_io_error, Transport},
    media_webhook::MediaWebhook,
    rooms::{Membership, ParticipantUpdateError, RoomUpdate, Rooms},
    signaling::{
        livekit::{
            leave_request, signal_request, signal_response, DisconnectReason, JoinResponse,
            LeaveRequest, MuteTrackRequest, ParticipantInfo, ParticipantUpdate, Pong,
            ReconnectResponse, RoomUpdate as SignalRoomUpdate, ServerInfo, SignalRequest,
            SignalResponse, TrackUnpublishedResponse, UpdateParticipantRequest, UpdateSubscription,
        },
        unix_seconds, Admission, Preflight,
    },
    tracks::Tracks,
    turn::TurnConfiguration,
};

pub(crate) const SIGNAL_LIMIT: usize = 1024 * 1024;
const RENEW_INTERVAL: Duration = Duration::from_millis(250);
const SIGNAL_REFRESH_INTERVAL: Duration = Duration::from_secs(10);
const SIGNAL_TIMEOUT_SECONDS: i32 = 15;

pub(crate) struct ResumeSignal {
    socket: WebSocket,
    deadline: Instant,
    subscription: Option<UpdateSubscription>,
}

pub(crate) enum AdminCommand {
    Subscriptions {
        selection: UpdateSubscription,
        deadline: Instant,
        outcome: oneshot::Sender<bool>,
    },
    UpdateParticipant {
        request: UpdateParticipantRequest,
        deadline: Instant,
        outcome: oneshot::Sender<Result<ParticipantInfo, ParticipantUpdateError>>,
    },
}

struct SignalConnection {
    socket: Option<WebSocket>,
    resume_until: Option<Instant>,
}

impl SignalConnection {
    async fn receive(&mut self) -> Option<Result<Message, axum::Error>> {
        match &mut self.socket {
            Some(socket) => socket.recv().await,
            None => pending().await,
        }
    }

    async fn write(&mut self, message: signal_response::Message, deadline: Instant) -> bool {
        if let Some(socket) = &mut self.socket {
            if send(socket, message, deadline).await.is_ok() {
                return true;
            }
            self.detach();
        }
        false
    }

    fn detach(&mut self) {
        self.socket = None;
        self.resume_until =
            Some(Instant::now() + Duration::from_secs(SIGNAL_TIMEOUT_SECONDS as u64));
    }
}

pub(crate) async fn run(
    mut socket: WebSocket,
    mut admission: Admission,
    preflight: Arc<Preflight>,
    rooms: Arc<Rooms>,
    media_ip: IpAddr,
    webhook: Option<Arc<MediaWebhook>>,
    turn: Option<Arc<TurnConfiguration>>,
) -> Result<(), SafeError> {
    let mut request = admission
        .request
        .take()
        .ok_or(SafeError("sfu_join_request_missing"))?;
    let mut authorized_until = admission.deadline;
    if request.reconnect {
        if let Some(signaling) = rooms.resume(&admission, &request.participant_sid) {
            match signaling.try_send(ResumeSignal {
                socket,
                deadline: authorized_until,
                subscription: request.sync_state.and_then(|state| state.subscription),
            }) {
                Ok(()) => return Ok(()),
                Err(error) => socket = error.into_inner().socket,
            }
        }
        return send(&mut socket, stale_resume(), authorized_until).await;
    }
    if !request.add_track_requests.is_empty() {
        return Err(SafeError("sfu_initial_tracks_not_supported"));
    }
    let mut media = Transport::bind(media_ip).await?;
    let answer = request
        .publisher_offer
        .take()
        .map(|offer| media.answer(offer))
        .transpose()?;
    if Instant::now() >= authorized_until {
        return Err(SafeError("sfu_lease_expired"));
    }
    let (tx, mut renewal) = watch::channel(Some(authorized_until));
    let (resume, mut offered_socket) = mpsc::channel(1);
    let (admin, mut admin_commands) = mpsc::channel::<AdminCommand>(8);
    let mut membership = rooms
        .join(&admission, renewal.clone(), resume, admin)
        .ok_or(SafeError("sfu_room_limit"))?;
    let mut tracks = Tracks::new(
        &admission.permission,
        request
            .connection_settings
            .is_some_and(|settings| settings.auto_subscribe),
    );
    let stop = membership.stop.clone();
    let scope = admission.scope;
    let authority = Arc::clone(&preflight);
    tokio::spawn(async move {
        let mut interval =
            tokio::time::interval_at(tokio::time::Instant::now() + RENEW_INTERVAL, RENEW_INTERVAL);
        interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                _ = stop.cancelled() => return,
                _ = interval.tick() => {}
            }
            let result = tokio::select! {
                _ = stop.cancelled() => return,
                result = authority.renew(scope) => result.ok().flatten(),
            };
            if tx.send(result).is_err() || result.is_none() {
                return;
            }
        }
    });

    let welcome = JoinResponse {
        room: Some(membership.room.clone()),
        participant: Some(membership.participant.clone()),
        other_participants: std::mem::take(&mut membership.others),
        ice_servers: TurnConfiguration::issue(turn.as_deref(), &membership.participant.sid)?,
        server_info: Some(server_info()),
        ping_interval: 5,
        ping_timeout: SIGNAL_TIMEOUT_SECONDS,
        fast_publish: admission.permission.can_publish,
        ..Default::default()
    };
    send(
        &mut socket,
        signal_response::Message::Join(welcome),
        authorized_until,
    )
    .await?;
    if let Some(answer) = answer {
        send(
            &mut socket,
            signal_response::Message::Answer(answer),
            authorized_until,
        )
        .await?;
    }

    let mut signal = SignalConnection {
        socket: Some(socket),
        resume_until: None,
    };

    let mut packet = [0; 2048];
    let mut _connected_webhook = None;
    let mut connected = false;
    let mut reconcile_tracks = true;
    let mut refresh_at = Instant::now();
    let mut refresh_after = refresh_at;
    let mut effective_permission = admission.permission.clone();
    loop {
        let now = Instant::now();
        if membership.stop.is_cancelled()
            || now >= authorized_until
            || signal
                .resume_until
                .is_some_and(|deadline| !connected || now >= deadline)
        {
            break;
        }
        if signal.socket.is_some() && now >= refresh_at {
            let issued = unix_seconds().ok_or(SafeError("sfu_signal_refresh_failed"))?;
            if membership.stop.is_cancelled() {
                break;
            }
            let token = preflight.refresh_grant(&admission, &effective_permission, issued)?;
            signal
                .write(
                    signal_response::Message::RefreshToken(token),
                    authorized_until,
                )
                .await;
            refresh_at = now + SIGNAL_REFRESH_INTERVAL;
        }
        let activity = media.advance()?;
        if activity.connected {
            if !connected {
                membership.activate();
                _connected_webhook = webhook.as_ref().map(|webhook| {
                    webhook.connected(
                        admission.room.clone(),
                        admission.identity.clone(),
                        membership.participant.sid.clone(),
                        membership.participant.joined_at_ms,
                    )
                });
                connected = true;
            }
            reconcile_tracks = true;
        }
        tracks.ingest(&membership, activity);
        if connected && reconcile_tracks && signal.socket.is_some() {
            reconcile_tracks = false;
            if let Some(requirement) = tracks.reconcile(&membership, &mut media)? {
                signal
                    .write(
                        signal_response::Message::MediaSectionsRequirement(requirement),
                        authorized_until,
                    )
                    .await;
            }
        }
        media.send_pending(authorized_until, |ssrc| {
            !membership.stop.is_cancelled() && tracks.allowed_ssrc(ssrc)
        })?;
        let media_deadline = media
            .deadline()
            .into_iter()
            .chain(tracks.deadline())
            .min()
            .unwrap_or(authorized_until);
        let detached_deadline = signal.resume_until.unwrap_or(authorized_until);
        tokio::select! {
            _ = membership.stop.cancelled() => break,
            _ = tokio::time::sleep_until(authorized_until.into()) => break,
            _ = tokio::time::sleep_until(detached_deadline.into()), if signal.resume_until.is_some() => break,
            _ = tokio::time::sleep_until(refresh_at.into()), if signal.socket.is_some() => {},
            result = renewal.changed() => {
                if result.is_err() || Instant::now() >= authorized_until { break; }
                let Some(deadline) = *renewal.borrow_and_update() else { break };
                if Instant::now() >= deadline { break; }
                authorized_until = deadline;
            }
            replacement = offered_socket.recv() => {
                let Some(mut replacement) = replacement else { break; };
                let deadline = authorized_until.min(replacement.deadline).min(detached_deadline);
                if !connected || membership.stop.is_cancelled() {
                    let _ = send(&mut replacement.socket, stale_resume(), deadline).await;
                    continue;
                }
                let reconnect = ReconnectResponse {
                    ice_servers: TurnConfiguration::issue(turn.as_deref(), &membership.participant.sid)?,
                    server_info: Some(server_info()),
                    ..Default::default()
                };
                if send(&mut replacement.socket, signal_response::Message::Reconnect(reconnect), deadline).await.is_ok() {
                    signal = SignalConnection { socket: Some(replacement.socket), resume_until: None };
                    refresh_at = Instant::now().max(refresh_after);
                    tracks.signal_resumed();
                    if membership.metadata.borrow().is_some() {
                        membership.metadata.mark_changed();
                    }
                    if let Some(subscription) = replacement.subscription {
                        tracks.select(&membership, subscription);
                    }
                    reconcile_tracks = true;
                }
            }
            frame = signal.receive() => match frame {
                Some(Ok(Message::Binary(bytes))) => {
                    let (response, renegotiate) = handle_frame(&mut media, &mut tracks, &membership, &bytes)?;
                    reconcile_tracks |= renegotiate;
                    if let Some(response) = response {
                        signal.write(response, authorized_until).await;
                    }
                }
                Some(Ok(Message::Pong(_) | Message::Ping(_))) => {}
                Some(Ok(Message::Text(_))) => return Err(SafeError("sfu_signal_frame_invalid")),
                _ => signal.detach(),
            },
            update = membership.updates.recv(), if signal.socket.is_some() => {
                let Ok(update) = update else { break };
                let response = match update {
                    RoomUpdate::Participant(participant) => {
                        reconcile_tracks = true;
                        signal_response::Message::Update(ParticipantUpdate { participants: vec![participant] })
                    }
                    RoomUpdate::AdminMute { participant_sid, track_sid } => {
                        if participant_sid != membership.participant.sid || !membership.currently_muted(&track_sid) {
                            continue;
                        }
                        signal_response::Message::Mute(MuteTrackRequest { sid: track_sid, muted: true })
                    }
                    RoomUpdate::AdminUnpublish { participant_sid, track_sid } => {
                        if participant_sid != membership.participant.sid {
                            continue;
                        }
                        signal_response::Message::TrackUnpublished(TrackUnpublishedResponse { track_sid })
                    }
                };
                if !signal.write(response, authorized_until).await { break; }
            }
            metadata = membership.metadata.changed(), if signal.socket.is_some() => {
                if metadata.is_err() { break; }
                let Some(room) = membership.room_view() else { break };
                let response = signal_response::Message::RoomUpdate(SignalRoomUpdate { room: Some(room) });
                if !signal.write(response, authorized_until).await {
                    membership.metadata.mark_changed();
                }
            }
            command = admin_commands.recv() => {
                let Some(command) = command else { break };
                let now = Instant::now();
                if membership.stop.is_cancelled() || now >= authorized_until {
                    break;
                }
                match command {
                    AdminCommand::Subscriptions { selection, deadline, outcome } => {
                        if now < deadline && !outcome.is_closed() {
                            if effective_permission.can_subscribe {
                                reconcile_tracks |= tracks.select(&membership, selection);
                            }
                            let _ = outcome.send(effective_permission.can_subscribe);
                        }
                    }
                    AdminCommand::UpdateParticipant { request, deadline, outcome } => {
                        if now < deadline && !outcome.is_closed() {
                            let result = membership.admin_update(&admission, request);
                            if let Some(permission) = result.as_ref().ok().and_then(|info| info.permission.as_ref()) {
                                if permission != &effective_permission {
                                    tracks.apply_permission(permission, &mut media)?;
                                    effective_permission = permission.clone();
                                    reconcile_tracks = true;
                                    refresh_after = Instant::now() + Duration::from_secs(1);
                                    refresh_at = refresh_after;
                                }
                            }
                            let _ = outcome.send(result);
                        }
                    }
                }
            }
            incoming = membership.media_events.recv() => {
                match incoming {
                    Ok(event) => tracks.event(&mut media, &membership, event)?,
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                }
            }
            datagram = media.socket.recv_from(&mut packet) => {
                match datagram {
                    Ok((size, from)) => media.receive(&packet[..size], from),
                    Err(error) if candidate_io_error(&error) => {}
                    Err(_) => return Err(SafeError("sfu_datagram_receive_failed")),
                }
            }
            _ = tokio::time::sleep_until(media_deadline.into()) => {}
        }
    }
    if membership.removed_by_admin() {
        signal
            .write(
                signal_response::Message::Leave(LeaveRequest {
                    action: leave_request::Action::Disconnect as i32,
                    reason: DisconnectReason::ParticipantRemoved as i32,
                    ..Default::default()
                }),
                authorized_until,
            )
            .await;
    }
    Ok(())
}

fn stale_resume() -> signal_response::Message {
    signal_response::Message::Leave(LeaveRequest {
        action: leave_request::Action::Reconnect as i32,
        reason: DisconnectReason::StateMismatch as i32,
        ..Default::default()
    })
}

fn server_info() -> ServerInfo {
    ServerInfo {
        protocol: 20,
        version: env!("CARGO_PKG_VERSION").into(),
        ..Default::default()
    }
}

async fn send(
    socket: &mut WebSocket,
    message: signal_response::Message,
    deadline: Instant,
) -> Result<(), SafeError> {
    if deadline <= Instant::now() {
        return Err(SafeError("sfu_lease_expired"));
    }
    let payload = SignalResponse {
        message: Some(message),
    }
    .encode_to_vec();
    tokio::time::timeout_at(
        deadline.into(),
        socket.send(Message::Binary(payload.into())),
    )
    .await
    .map_err(|_| SafeError("sfu_signal_timeout"))?
    .map_err(|_| SafeError("sfu_signal_closed"))
}

fn handle_frame(
    media: &mut Transport,
    tracks: &mut Tracks,
    membership: &Membership,
    frame: &[u8],
) -> Result<(Option<signal_response::Message>, bool), SafeError> {
    use signal_request::Message as Request;
    use signal_response::Message as Response;
    let request =
        SignalRequest::decode(frame).map_err(|_| SafeError("sfu_signal_frame_invalid"))?;
    Ok(match request.message {
        Some(Request::Offer(offer)) => (
            Some(Response::Answer(
                tracks.offer_from_client(media, membership, offer)?,
            )),
            true,
        ),
        Some(Request::AddTrack(track)) => (Some(tracks.reserve(membership, track)), false),
        Some(Request::Subscription(subscription)) => {
            tracks.select(membership, subscription);
            (None, true)
        }
        Some(Request::TrackSetting(settings)) => {
            tracks.set_video_quality(membership, settings);
            (None, false)
        }
        Some(Request::SyncState(state)) => {
            if let Some(subscription) = state.subscription {
                tracks.select(membership, subscription);
            }
            (None, true)
        }
        Some(Request::Mute(mute)) => {
            tracks.set_muted(membership, &mute.sid, mute.muted);
            (None, false)
        }
        Some(Request::Trickle(candidate)) => {
            if !candidate.r#final && candidate.target == 0 {
                media.remote_candidate(&candidate.candidate_init)?;
            }
            (None, false)
        }
        Some(Request::Ping(_)) => (Some(Response::Pong(unix_millis())), false),
        Some(Request::PingReq(ping)) => (
            Some(Response::PongResp(Pong {
                last_ping_timestamp: ping.timestamp,
                timestamp: unix_millis(),
            })),
            false,
        ),
        Some(Request::Leave(_)) => return Err(SafeError("sfu_participant_left")),
        _ => (None, false),
    })
}

fn unix_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}
