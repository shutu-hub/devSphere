//! Notifications -> Identity/Collaboration/Realtime precheck clients.
//!
//! All calls are authorized internal HTTP calls. Any timeout, malformed
//! response, unexpected status or mismatched item is a fail-closed dependency
//! failure; this module never substitutes an empty/default permission result.

use crate::{fanout::PendingFanout, intent::FANOUT_PAGE_SIZE};
use serde::Deserialize;
use std::time::Duration;
use syncwave_platform::{id::SnowflakeId, SafeError};

const MAX_RESPONSE_BYTES: usize = 256 * 1024;
pub(crate) const IDENTITY_SESSION_BATCH: usize = 1000;
pub(crate) const REALTIME_TARGET_BATCH: usize = 1000;

#[derive(Clone)]
pub(crate) struct PrecheckClients {
    http: reqwest::Client,
    identity_base: String,
    identity_token: String,
    collaboration_base: String,
    collaboration_token: String,
    realtime_base: String,
    realtime_token: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum IdentitySetting {
    Allowed,
    Blocked,
    UserNotFound,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum EligibilityOutcome {
    Eligible,
    Ineligible(String),
    Pending(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TargetQuery {
    pub user_id: SnowflakeId,
    pub device_id: SnowflakeId,
    pub session_id: SnowflakeId,
    pub platform: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TargetState {
    pub online: bool,
    pub foreground: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PrecheckError {
    Identity,
    Collaboration,
    Realtime,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReceiveSettingsResponse {
    users: Vec<ReceiveSettingsUser>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReceiveSettingsUser {
    user_id: SnowflakeId,
    global_recv_msg_opt: i16,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PushEligibilityResponse {
    items: Vec<PushEligibilityResult>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FanoutCandidatesResponse {
    user_ids: Vec<SnowflakeId>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PushEligibilityResult {
    intent_id: SnowflakeId,
    status: String,
    reason: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NotificationTargetsResponse {
    targets: Vec<NotificationTargetResult>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NotificationTargetResult {
    user_id: SnowflakeId,
    device_id: SnowflakeId,
    session_id: SnowflakeId,
    platform: String,
    online: bool,
    foreground: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SessionStatusBatchResponse {
    sessions: Vec<SessionStatusResult>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SessionStatusResult {
    session_id: SnowflakeId,
    active: bool,
}

impl PrecheckClients {
    pub(crate) fn new(
        identity_base: String,
        identity_token: String,
        collaboration_base: String,
        collaboration_token: String,
        realtime_base: String,
        realtime_token: String,
        timeout: Duration,
    ) -> Result<Self, SafeError> {
        let http = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy()
            .connect_timeout(Duration::from_secs(2))
            .timeout(timeout)
            .build()
            .map_err(|_| SafeError("notifications_precheck_client_build_failed"))?;
        Ok(Self {
            http,
            identity_base: identity_base.trim_end_matches('/').to_string(),
            identity_token,
            collaboration_base: collaboration_base.trim_end_matches('/').to_string(),
            collaboration_token,
            realtime_base: realtime_base.trim_end_matches('/').to_string(),
            realtime_token,
        })
    }

    pub(crate) async fn global_recv_setting(
        &self,
        user_id: SnowflakeId,
    ) -> Result<IdentitySetting, PrecheckError> {
        let response = self
            .http
            .post(format!(
                "{}/internal/v1/users/receive-settings",
                self.identity_base
            ))
            .bearer_auth(&self.identity_token)
            .json(&serde_json::json!({"user_ids": [user_id]}))
            .send()
            .await
            .map_err(|_| PrecheckError::Identity)?;
        let status = response.status();
        let body = read_body(response).await?;
        if status == reqwest::StatusCode::NOT_FOUND {
            let value: serde_json::Value =
                serde_json::from_slice(&body).map_err(|_| PrecheckError::Identity)?;
            if value
                .pointer("/error/code")
                .and_then(serde_json::Value::as_str)
                == Some("user_not_found")
            {
                return Ok(IdentitySetting::UserNotFound);
            }
            return Err(PrecheckError::Identity);
        }
        if status != reqwest::StatusCode::OK {
            return Err(PrecheckError::Identity);
        }
        let response: ReceiveSettingsResponse =
            serde_json::from_slice(&body).map_err(|_| PrecheckError::Identity)?;
        if response.users.len() != 1 || response.users[0].user_id != user_id {
            return Err(PrecheckError::Identity);
        }
        match response.users[0].global_recv_msg_opt {
            0 => Ok(IdentitySetting::Allowed),
            1 | 2 => Ok(IdentitySetting::Blocked),
            _ => Err(PrecheckError::Identity),
        }
    }

    pub(crate) async fn session_status_batch(
        &self,
        sessions: &[TargetQuery],
    ) -> Result<Vec<bool>, PrecheckError> {
        if sessions.is_empty() || sessions.len() > IDENTITY_SESSION_BATCH {
            return Err(PrecheckError::Identity);
        }
        let payload = serde_json::json!({
            "sessions": sessions.iter().map(|session| serde_json::json!({
                "user_id": session.user_id,
                "device_id": session.device_id,
                "session_id": session.session_id,
                "platform": session.platform,
            })).collect::<Vec<_>>()
        });
        let response = self
            .http
            .post(format!(
                "{}/internal/v1/auth/sessions/status-batch",
                self.identity_base
            ))
            .bearer_auth(&self.identity_token)
            .json(&payload)
            .send()
            .await
            .map_err(|_| PrecheckError::Identity)?;
        if response.status() != reqwest::StatusCode::OK {
            return Err(PrecheckError::Identity);
        }
        let body = read_body(response).await?;
        let response: SessionStatusBatchResponse =
            serde_json::from_slice(&body).map_err(|_| PrecheckError::Identity)?;
        if response.sessions.len() != sessions.len() {
            return Err(PrecheckError::Identity);
        }
        let mut active = Vec::with_capacity(sessions.len());
        for (query, result) in sessions.iter().zip(response.sessions.iter()) {
            if result.session_id != query.session_id {
                return Err(PrecheckError::Identity);
            }
            active.push(result.active);
        }
        Ok(active)
    }

    pub(crate) async fn fanout_candidates(
        &self,
        source: &PendingFanout,
    ) -> Result<Vec<SnowflakeId>, PrecheckError> {
        let response = self
            .http
            .post(format!(
                "{}/internal/v1/notifications/fanout-candidates",
                self.collaboration_base
            ))
            .bearer_auth(&self.collaboration_token)
            .json(&serde_json::json!({
                "message_id": source.message_id,
                "room_id": source.room_id,
                "room_seq": source.room_seq,
                "sender_id": source.sender_id,
                "room_acl_version": source.room_acl_version,
                "after_user_id": source.after_user_id,
            }))
            .send()
            .await
            .map_err(|_| PrecheckError::Collaboration)?;
        if response.status() != reqwest::StatusCode::OK {
            return Err(PrecheckError::Collaboration);
        }
        let body = read_body(response)
            .await
            .map_err(|_| PrecheckError::Collaboration)?;
        let page: FanoutCandidatesResponse =
            serde_json::from_slice(&body).map_err(|_| PrecheckError::Collaboration)?;
        if page.user_ids.len() > FANOUT_PAGE_SIZE
            || !page.user_ids.windows(2).all(|pair| pair[0] < pair[1])
            || page.user_ids.contains(&source.sender_id)
            || page
                .user_ids
                .first()
                .copied()
                .is_some_and(|id| Some(id) <= source.after_user_id)
        {
            return Err(PrecheckError::Collaboration);
        }
        Ok(page.user_ids)
    }

    pub(crate) async fn push_eligibility(
        &self,
        intent_id: SnowflakeId,
        message_id: SnowflakeId,
        room_id: SnowflakeId,
        room_seq: i64,
        target_user_id: SnowflakeId,
    ) -> Result<EligibilityOutcome, PrecheckError> {
        let response = self
            .http
            .post(format!(
                "{}/internal/v1/notifications/push-eligibility",
                self.collaboration_base
            ))
            .bearer_auth(&self.collaboration_token)
            .json(&serde_json::json!({
                "items": [{
                    "intent_id": intent_id,
                    "message_id": message_id,
                    "room_id": room_id,
                    "room_seq": room_seq,
                    "target_user_id": target_user_id
                }]
            }))
            .send()
            .await
            .map_err(|_| PrecheckError::Collaboration)?;
        if response.status() != reqwest::StatusCode::OK {
            return Err(PrecheckError::Collaboration);
        }
        let body = read_body(response)
            .await
            .map_err(|_| PrecheckError::Collaboration)?;
        let response: PushEligibilityResponse =
            serde_json::from_slice(&body).map_err(|_| PrecheckError::Collaboration)?;
        if response.items.len() != 1 || response.items[0].intent_id != intent_id {
            return Err(PrecheckError::Collaboration);
        }
        let item = &response.items[0];
        if item.reason.is_empty() || item.reason.len() > 64 {
            return Err(PrecheckError::Collaboration);
        }
        match item.status.as_str() {
            "eligible" if item.reason == "eligible" => Ok(EligibilityOutcome::Eligible),
            "ineligible" => Ok(EligibilityOutcome::Ineligible(item.reason.clone())),
            "pending" => Ok(EligibilityOutcome::Pending(item.reason.clone())),
            _ => Err(PrecheckError::Collaboration),
        }
    }

    pub(crate) async fn notification_targets(
        &self,
        targets: &[TargetQuery],
    ) -> Result<Vec<TargetState>, PrecheckError> {
        if targets.is_empty() || targets.len() > REALTIME_TARGET_BATCH {
            return Err(PrecheckError::Realtime);
        }
        let payload = serde_json::json!({
            "targets": targets.iter().map(|target| serde_json::json!({
                "user_id": target.user_id,
                "device_id": target.device_id,
                "session_id": target.session_id,
                "platform": target.platform,
            })).collect::<Vec<_>>()
        });
        let response = self
            .http
            .post(format!(
                "{}/internal/v1/presence/notification-targets",
                self.realtime_base
            ))
            .bearer_auth(&self.realtime_token)
            .json(&payload)
            .send()
            .await
            .map_err(|_| PrecheckError::Realtime)?;
        if response.status() != reqwest::StatusCode::OK {
            return Err(PrecheckError::Realtime);
        }
        let body = read_body(response)
            .await
            .map_err(|_| PrecheckError::Realtime)?;
        let response: NotificationTargetsResponse =
            serde_json::from_slice(&body).map_err(|_| PrecheckError::Realtime)?;
        if response.targets.len() != targets.len() {
            return Err(PrecheckError::Realtime);
        }
        let mut states = Vec::with_capacity(targets.len());
        for (query, result) in targets.iter().zip(response.targets.iter()) {
            if result.user_id != query.user_id
                || result.device_id != query.device_id
                || result.session_id != query.session_id
                || result.platform != query.platform
            {
                return Err(PrecheckError::Realtime);
            }
            states.push(TargetState {
                online: result.online,
                foreground: result.foreground,
            });
        }
        Ok(states)
    }
}

async fn read_body(response: reqwest::Response) -> Result<Vec<u8>, PrecheckError> {
    if response
        .content_length()
        .is_some_and(|length| length > MAX_RESPONSE_BYTES as u64)
    {
        return Err(PrecheckError::Identity);
    }
    let bytes = response
        .bytes()
        .await
        .map_err(|_| PrecheckError::Identity)?;
    if bytes.len() > MAX_RESPONSE_BYTES {
        return Err(PrecheckError::Identity);
    }
    Ok(bytes.to_vec())
}
