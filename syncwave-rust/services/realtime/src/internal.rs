use chrono::{DateTime, Utc};
use reqwest::{redirect::Policy, StatusCode};
use serde::{Deserialize, Serialize};
use std::time::Duration;
use syncwave_platform::{id::SnowflakeId, rtc_delivery::{CallScope, DeliveryProjection, DeliveryRequest}, SafeError};

use crate::message_metadata::MessageSendMetadata;

const MAX_RESPONSE_BYTES: usize = 256 * 1024;
const MAX_COLLAB_RESPONSE_BYTES: usize = 2 * 1024 * 1024;

#[derive(Debug)]
pub enum IdentityCallError {
    Unauthorized,
    Unavailable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LimitedReadError {
    Unavailable,
    TooLarge,
}

/// Reads a response body while enforcing a hard byte cap. The body is consumed
/// incrementally so a chunked or under-declared upstream response cannot grow
/// past the limit in memory, and an over-limit response is never partially
/// forwarded.
async fn read_limited_body(
    mut response: reqwest::Response,
    limit: usize,
) -> Result<Vec<u8>, LimitedReadError> {
    if response
        .content_length()
        .is_some_and(|length| length > limit as u64)
    {
        return Err(LimitedReadError::TooLarge);
    }
    let mut bytes = Vec::new();
    loop {
        match response.chunk().await {
            Ok(Some(chunk)) => {
                if bytes.len().saturating_add(chunk.len()) > limit {
                    return Err(LimitedReadError::TooLarge);
                }
                bytes.extend_from_slice(&chunk);
            }
            Ok(None) => return Ok(bytes),
            Err(_) => return Err(LimitedReadError::Unavailable),
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
pub struct WsTicketContext {
    pub user_id: SnowflakeId,
    pub device_id: SnowflakeId,
    pub session_id: SnowflakeId,
    #[serde(default)]
    pub platform: String,
}

#[derive(Clone, Debug, Deserialize)]
pub struct AccessSessionContext {
    pub user_id: SnowflakeId,
    pub device_id: SnowflakeId,
    pub session_id: SnowflakeId,
}

#[derive(Clone, Debug, Deserialize)]
struct SessionStatusResponse {
    active: bool,
}

#[derive(Clone)]
pub struct IdentityClient {
    client: reqwest::Client,
    base_url: String,
    service_token: String,
}

#[derive(Clone, Debug, Deserialize)]
struct BatchUsersResponse {
    users: Vec<BatchUser>,
}

#[derive(Clone, Debug, Deserialize)]
struct BatchUser {
    id: SnowflakeId,
}

impl IdentityClient {
    pub fn new(base_url: &str, service_token: &str) -> Result<Self, SafeError> {
        Ok(Self {
            client: client()?,
            base_url: base_url.trim_end_matches('/').to_string(),
            service_token: service_token.to_string(),
        })
    }

    async fn read_limited(response: reqwest::Response) -> Result<Vec<u8>, IdentityCallError> {
        read_limited_body(response, MAX_RESPONSE_BYTES)
            .await
            .map_err(|_| IdentityCallError::Unavailable)
    }

    pub async fn verify_ws_ticket(
        &self,
        ticket: &str,
    ) -> Result<WsTicketContext, IdentityCallError> {
        let response = self
            .client
            .post(format!(
                "{}/internal/v1/auth/ws-tickets/verify",
                self.base_url
            ))
            .bearer_auth(&self.service_token)
            .json(&serde_json::json!({"ticket": ticket}))
            .send()
            .await
            .map_err(|_| IdentityCallError::Unavailable)?;
        if response.status() == StatusCode::UNAUTHORIZED {
            return Err(IdentityCallError::Unauthorized);
        }
        if response.status() != StatusCode::OK {
            return Err(IdentityCallError::Unavailable);
        }
        let bytes = Self::read_limited(response).await?;
        serde_json::from_slice(&bytes).map_err(|_| IdentityCallError::Unavailable)
    }

    pub async fn session_active(&self, session_id: SnowflakeId) -> Result<bool, IdentityCallError> {
        let response = self
            .client
            .post(format!(
                "{}/internal/v1/auth/sessions/status",
                self.base_url
            ))
            .bearer_auth(&self.service_token)
            .json(&serde_json::json!({"session_id": session_id}))
            .send()
            .await
            .map_err(|_| IdentityCallError::Unavailable)?;
        if response.status() != StatusCode::OK {
            return Err(IdentityCallError::Unavailable);
        }
        let bytes = Self::read_limited(response).await?;
        let parsed: SessionStatusResponse =
            serde_json::from_slice(&bytes).map_err(|_| IdentityCallError::Unavailable)?;
        Ok(parsed.active)
    }

    /// Verifies that every requested user exists using the existing
    /// Collaboration batch endpoint in chunks of at most 100. A missing user is
    /// a successful `false`; any dependency/auth/shape failure is unavailable
    /// so presence can fail closed instead of treating targets as offline.
    pub async fn users_exist(&self, user_ids: &[SnowflakeId]) -> Result<bool, IdentityCallError> {
        for chunk in user_ids.chunks(100) {
            let response = self
                .client
                .post(format!("{}/internal/v1/users/batch", self.base_url))
                .bearer_auth(&self.service_token)
                .json(&serde_json::json!({"user_ids": chunk}))
                .send()
                .await
                .map_err(|_| IdentityCallError::Unavailable)?;
            if response.status() != StatusCode::OK {
                return Err(IdentityCallError::Unavailable);
            }
            let bytes = Self::read_limited(response).await?;
            let parsed: BatchUsersResponse =
                serde_json::from_slice(&bytes).map_err(|_| IdentityCallError::Unavailable)?;
            let mut found = std::collections::HashSet::with_capacity(parsed.users.len());
            for user in parsed.users {
                found.insert(user.id);
            }
            if chunk.iter().any(|user_id| !found.contains(user_id)) {
                return Ok(false);
            }
        }
        Ok(true)
    }

    pub async fn verify_access_session(
        &self,
        access_token: &str,
    ) -> Result<AccessSessionContext, IdentityCallError> {
        let response = self
            .client
            .post(format!(
                "{}/internal/v1/auth/sessions/verify",
                self.base_url
            ))
            .bearer_auth(&self.service_token)
            .json(&serde_json::json!({"access_token": access_token}))
            .send()
            .await
            .map_err(|_| IdentityCallError::Unavailable)?;
        if response.status() == StatusCode::UNAUTHORIZED {
            return Err(IdentityCallError::Unauthorized);
        }
        if response.status() != StatusCode::OK {
            return Err(IdentityCallError::Unavailable);
        }
        let bytes = Self::read_limited(response).await?;
        serde_json::from_slice(&bytes).map_err(|_| IdentityCallError::Unavailable)
    }
}

fn client() -> Result<reqwest::Client, SafeError> {
    reqwest::Client::builder()
        .redirect(Policy::none())
        .no_proxy()
        .connect_timeout(Duration::from_secs(2))
        .timeout(Duration::from_secs(5))
        .build()
        .map_err(|_| SafeError("realtime_http_client_failed"))
}

#[derive(Clone, Debug, Serialize)]
pub struct SendMessageInput {
    pub user_id: SnowflakeId,
    pub client_msg_id: String,
    pub content_type: String,
    pub content: String,
    pub metadata: MessageSendMetadata,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sender_platform: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct AcceptedAck {
    pub message_id: SnowflakeId,
    pub room_id: SnowflakeId,
    pub client_msg_id: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Clone, Debug, Serialize)]
struct ReadInput {
    user_id: SnowflakeId,
    last_read_seq: i64,
}

#[derive(Clone, Debug, Deserialize)]
pub struct ReadResponse {
    pub room_id: SnowflakeId,
    pub last_read_seq: i64,
}

#[derive(Clone, Debug, Deserialize)]
pub struct MembershipSnapshot {
    pub room_id: SnowflakeId,
    pub status: String,
    pub acl_version: i64,
    pub profile_version: i64,
    pub members: Vec<MembershipMember>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct MembershipMember {
    pub user_id: SnowflakeId,
    pub membership_epoch: i64,
    pub join_seq: i64,
}

impl MembershipSnapshot {
    /// Final snapshot shape required by Push/Router. Older snapshots without
    /// status/profile/profile member epochs are rejected rather than defaulted.
    pub fn usable_for_delivery(&self, room_id: SnowflakeId, required_acl: i64) -> bool {
        if self.room_id != room_id
            || self.acl_version <= 0
            || self.acl_version < required_acl
            || self.profile_version <= 0
        {
            return false;
        }
        let members_valid = self
            .members
            .iter()
            .all(|member| member.membership_epoch > 0 && member.join_seq >= 0);
        match self.status.as_str() {
            "active" => members_valid && !self.members.is_empty(),
            "disbanded" => members_valid && self.members.is_empty(),
            _ => false,
        }
    }
}

#[derive(Clone, Debug)]
pub struct CollabCallError {
    pub code: String,
    pub message: String,
    pub retryable: bool,
    pub reset_scope: Option<String>,
}

impl CollabCallError {
    pub fn unavailable() -> Self {
        Self {
            code: "dependency_unavailable".into(),
            message: "Collaboration service unavailable".into(),
            retryable: true,
            reset_scope: None,
        }
    }

    /// A /v1/sync response exceeded the shared 2 MiB transport cap. This is a
    /// stable, non-retryable BFF error; the caller must keep its previous
    /// cursor because no token was returned.
    pub fn sync_response_too_large() -> Self {
        Self {
            code: "sync_response_too_large".into(),
            message: "Sync response exceeded the size limit".into(),
            retryable: false,
            reset_scope: None,
        }
    }
}

#[derive(Deserialize)]
struct ErrorEnvelope {
    error: ErrorBody,
}

#[derive(Deserialize)]
struct ErrorBody {
    code: String,
    message: String,
    #[serde(default)]
    reset_scope: Option<String>,
}

async fn read_limited(response: reqwest::Response) -> Result<Vec<u8>, LimitedReadError> {
    read_limited_body(response, MAX_COLLAB_RESPONSE_BYTES).await
}

/// Retryable classification for Collaboration error codes that must not be
/// mistaken for permanent failures even if a proxy maps them to a 4xx status.
fn retryable_error_code(code: &str) -> bool {
    matches!(
        code,
        "dependency_unavailable"
            | "message_in_progress"
            | "message_queue_unavailable"
            | "message_state_unavailable"
            | "message_pending_persistence"
    )
}

fn error_from_response(status: StatusCode, bytes: &[u8]) -> CollabCallError {
    let parsed = serde_json::from_slice::<ErrorEnvelope>(bytes).ok();
    let (mut code, message, reset_scope) = parsed
        .map(|body| (body.error.code, body.error.message, body.error.reset_scope))
        .unwrap_or_else(|| {
            (
                if status.is_server_error() {
                    "dependency_unavailable".into()
                } else {
                    "invalid_request".into()
                },
                "Collaboration request failed".into(),
                None,
            )
        });
    // A 401 on these internal routes is the service-caller configuration,
    // never the end user's session token (that token never leaves Identity/Main).
    if status == StatusCode::UNAUTHORIZED {
        code = "dependency_unavailable".into();
    }
    let retryable = status.is_server_error()
        || status == StatusCode::UNAUTHORIZED
        || retryable_error_code(&code);
    CollabCallError {
        code,
        message,
        retryable,
        reset_scope,
    }
}

#[derive(Clone)]
pub struct CollaborationClient {
    client: reqwest::Client,
    base_url: String,
    service_token: String,
}

impl CollaborationClient {
    pub fn new(base_url: &str, service_token: &str) -> Result<Self, SafeError> {
        Ok(Self {
            client: client()?,
            base_url: base_url.trim_end_matches('/').to_string(),
            service_token: service_token.to_string(),
        })
    }

    async fn request(
        &self,
        method: reqwest::Method,
        path: String,
        body: Option<serde_json::Value>,
    ) -> Result<(StatusCode, Vec<u8>), CollabCallError> {
        let mut builder = self
            .client
            .request(method, format!("{}{}", self.base_url, path))
            .bearer_auth(&self.service_token);
        if let Some(body) = body {
            builder = builder.json(&body);
        }
        let response = builder
            .send()
            .await
            .map_err(|_| CollabCallError::unavailable())?;
        let status = response.status();
        let bytes = read_limited(response)
            .await
            .map_err(|_| CollabCallError::unavailable())?;
        if status.is_success() {
            Ok((status, bytes))
        } else {
            Err(error_from_response(status, &bytes))
        }
    }

    pub(crate) async fn rtc_audience(&self, call: SnowflakeId, scope: CallScope) -> Result<Vec<SnowflakeId>, CollabCallError> {
        let (_, bytes) = self.request(reqwest::Method::POST, format!("/internal/v1/rtc/calls/{call}/audience"),
            Some(serde_json::to_value(scope).map_err(|_| CollabCallError::unavailable())?)).await?;
        let users: Vec<_> = serde_json::from_slice(&bytes).map_err(|_| CollabCallError::unavailable())?;
        if users.len() > syncwave_platform::rtc_delivery::MAX_AUDIENCE { return Err(CollabCallError::unavailable()); }
        Ok(users)
    }

    pub(crate) async fn rtc_delivery(&self, call: SnowflakeId, request: &DeliveryRequest) -> Result<Vec<DeliveryProjection>, CollabCallError> {
        let (_, bytes) = self.request(reqwest::Method::POST, format!("/internal/v1/rtc/calls/{call}/delivery"),
            Some(serde_json::to_value(request).map_err(|_| CollabCallError::unavailable())?)).await?;
        serde_json::from_slice(&bytes).map_err(|_| CollabCallError::unavailable())
    }

    pub async fn send_message(
        &self,
        room_id: SnowflakeId,
        input: SendMessageInput,
    ) -> Result<AcceptedAck, CollabCallError> {
        let (_, bytes) = self
            .request(
                reqwest::Method::POST,
                format!("/internal/v1/rooms/{room_id}/messages"),
                Some(serde_json::to_value(&input).map_err(|_| CollabCallError::unavailable())?),
            )
            .await?;
        serde_json::from_slice(&bytes).map_err(|_| CollabCallError::unavailable())
    }

    pub async fn update_read(
        &self,
        user_id: SnowflakeId,
        room_id: SnowflakeId,
        last_read_seq: i64,
    ) -> Result<ReadResponse, CollabCallError> {
        let (_, bytes) = self
            .request(
                reqwest::Method::PUT,
                format!("/internal/v1/rooms/{room_id}/read"),
                Some(
                    serde_json::to_value(ReadInput {
                        user_id,
                        last_read_seq,
                    })
                    .map_err(|_| CollabCallError::unavailable())?,
                ),
            )
            .await?;
        serde_json::from_slice(&bytes).map_err(|_| CollabCallError::unavailable())
    }

    pub async fn membership_snapshot(
        &self,
        room_id: SnowflakeId,
    ) -> Result<MembershipSnapshot, CollabCallError> {
        let (_, bytes) = self
            .request(
                reqwest::Method::GET,
                format!("/internal/v1/rooms/{room_id}/membership-snapshot"),
                None,
            )
            .await?;
        serde_json::from_slice(&bytes).map_err(|_| CollabCallError::unavailable())
    }

    /// Startup reachability/credential probe for the internal membership
    /// endpoint. A syntactically valid, non-existent room must produce the
    /// Collaboration `room_not_found` contract (read-only, no side effects);
    /// reachability, auth or any other failure is surfaced to the caller.
    pub async fn probe_membership_endpoint(&self) -> Result<(), CollabCallError> {
        const PROBE_ROOM_ID: i64 = 1;
        let room_id =
            SnowflakeId::from_raw(PROBE_ROOM_ID).map_err(|_| CollabCallError::unavailable())?;
        match self.membership_snapshot(room_id).await {
            Ok(_) => Ok(()),
            Err(error) if error.code == "room_not_found" => Ok(()),
            Err(error) => Err(error),
        }
    }

    pub async fn sync(
        &self,
        session: &AccessSessionContext,
        since: Option<String>,
        limit: Option<i64>,
    ) -> Result<serde_json::Value, CollabCallError> {
        let mut query: Vec<(&str, String)> = Vec::new();
        if let Some(since) = since {
            query.push(("since", since));
        }
        if let Some(limit) = limit {
            query.push(("limit", limit.to_string()));
        }
        let response = self
            .client
            .get(format!("{}/internal/v1/sync", self.base_url))
            .bearer_auth(&self.service_token)
            .header("X-Syncwave-User-Id", session.user_id.to_string())
            .header("X-Syncwave-Device-Id", session.device_id.to_string())
            .header("X-Syncwave-Session-Id", session.session_id.to_string())
            .query(&query)
            .send()
            .await
            .map_err(|_| CollabCallError::unavailable())?;
        let status = response.status();
        let bytes = match read_limited(response).await {
            Ok(bytes) => bytes,
            Err(LimitedReadError::TooLarge) => {
                return Err(CollabCallError::sync_response_too_large());
            }
            Err(LimitedReadError::Unavailable) => return Err(CollabCallError::unavailable()),
        };
        if status.is_success() {
            serde_json::from_slice(&bytes).map_err(|_| CollabCallError::unavailable())
        } else {
            Err(error_from_response(status, &bytes))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(raw: i64) -> SnowflakeId {
        SnowflakeId::from_raw(raw).expect("positive snowflake id")
    }

    #[test]
    fn internal_request_bodies_serialize_ids_as_decimal_strings() {
        let value = serde_json::to_value(SendMessageInput {
            user_id: id(9_223_372_036_854_775_001),
            client_msg_id: "c1".into(),
            content_type: "text/plain".into(),
            content: "hi".into(),
            metadata: MessageSendMetadata::default(),
            sender_platform: None,
        })
        .expect("send input encoding");
        assert_eq!(value["user_id"], "9223372036854775001");
        assert!(value["user_id"].is_string());

        let value = serde_json::to_value(ReadInput {
            user_id: id(9_007_199_254_740_993),
            last_read_seq: 3,
        })
        .expect("read input encoding");
        assert_eq!(value["user_id"], "9007199254740993");
        assert!(value["user_id"].is_string());
    }

    #[test]
    fn internal_message_send_forwards_client_metadata_and_platform() {
        let value = serde_json::to_value(SendMessageInput {
            user_id: id(9_007_199_254_740_993),
            client_msg_id: "c2".into(),
            content_type: "text/plain".into(),
            content: "hi".into(),
            metadata: MessageSendMetadata {
                is_online_only: true,
                at_user_id_list: vec![id(1_000_000_000_000_000_002)],
                ..MessageSendMetadata::default()
            },
            sender_platform: Some("win32".into()),
        })
        .expect("send input encoding");
        assert_eq!(value["sender_platform"], "win32");
        assert_eq!(value["metadata"]["is_online_only"], true);
        assert_eq!(
            value["metadata"]["at_user_id_list"][0],
            "1000000000000000002"
        );
        assert_eq!(value["metadata"]["client_format_version"], 1);
        assert!(value["metadata"].get("offline_push_info").is_none());
    }

    #[test]
    fn internal_responses_require_snowflake_ids() {
        let value = serde_json::json!({
            "message_id": "9223372036854775807",
            "room_id": "9007199254740993",
            "client_msg_id": "c1",
            "created_at": "2026-12-16T00:00:00Z",
        });
        let ack: AcceptedAck = serde_json::from_value(value).expect("snowflake accepted ack");
        assert_eq!(ack.message_id.get(), 9_223_372_036_854_775_807);
        assert_eq!(ack.room_id.get(), 9_007_199_254_740_993);
        assert_eq!(ack.client_msg_id, "c1");

        let legacy = serde_json::json!({
            "message_id": "01a27d62-7daf-7c73-ab5f-6c8e4709ac11",
            "room_id": "01a27d62-7daf-7c73-ab5f-6c8e4709ac12",
            "client_msg_id": "c1",
            "created_at": "2026-12-16T00:00:00Z",
        });
        assert!(serde_json::from_value::<AcceptedAck>(legacy).is_err());

        let snapshot = serde_json::json!({
            "room_id": "9223372036854775807",
            "status": "active",
            "acl_version": 2,
            "profile_version": 3,
            "members": [{
                "user_id": "9007199254740993",
                "membership_epoch": 1,
                "join_seq": 0
            }],
        });
        let snapshot: MembershipSnapshot =
            serde_json::from_value(snapshot).expect("snowflake snapshot");
        assert_eq!(snapshot.members[0].user_id.get(), 9_007_199_254_740_993);
        assert_eq!(snapshot.members[0].membership_epoch, 1);
        assert_eq!(snapshot.profile_version, 3);
        assert!(snapshot.usable_for_delivery(
            SnowflakeId::from_raw(9_223_372_036_854_775_807).expect("snapshot room"),
            2
        ));

        let ticket = serde_json::json!({
            "user_id": "9007199254740993",
            "device_id": "9007199254740995",
            "session_id": "9007199254740997",
        });
        let ticket: WsTicketContext =
            serde_json::from_value(ticket).expect("snowflake ticket context");
        assert_eq!(ticket.session_id.get(), 9_007_199_254_740_997);

        let legacy_ticket = serde_json::json!({
            "user_id": "01a27d62-7daf-7c73-ab5f-6c8e4709ac11",
            "device_id": "01a27d62-7daf-7c73-ab5f-6c8e4709ac12",
            "session_id": "01a27d62-7daf-7c73-ab5f-6c8e4709ac13",
        });
        assert!(serde_json::from_value::<WsTicketContext>(legacy_ticket).is_err());
    }

    #[test]
    fn membership_snapshot_accepts_admin_role_extra_fields_and_empty_disbanded_members() {
        let snapshot = serde_json::json!({
            "room_id": "9223372036854775807",
            "status": "active",
            "acl_version": 4,
            "profile_version": 5,
            "members": [
                {
                    "user_id": "9007199254740993",
                    "role": "admin",
                    "membership_epoch": 2,
                    "join_seq": 7,
                    "muted_until": "2026-12-17T00:00:00Z",
                },
                {
                    "user_id": "9007199254740995",
                    "role": "owner",
                    "membership_epoch": 1,
                    "join_seq": 0,
                    "muted_until": null,
                    "future_field": true,
                }
            ]
        });
        let snapshot: MembershipSnapshot =
            serde_json::from_value(snapshot).expect("admin roles and extra snapshot fields parse");
        assert_eq!(snapshot.acl_version, 4);
        assert_eq!(snapshot.members.len(), 2);
        assert_eq!(snapshot.members[0].user_id.get(), 9_007_199_254_740_993);
        assert_eq!(snapshot.members[0].membership_epoch, 2);
        assert_eq!(snapshot.members[0].join_seq, 7);
        assert_eq!(snapshot.members[1].join_seq, 0);

        let disbanded = serde_json::json!({
            "room_id": "9223372036854775807",
            "status": "disbanded",
            "acl_version": 9,
            "profile_version": 5,
            "members": [],
        });
        let disbanded: MembershipSnapshot =
            serde_json::from_value(disbanded).expect("disbanded empty snapshot parses");
        assert_eq!(disbanded.acl_version, 9);
        assert!(disbanded.members.is_empty());
        assert!(disbanded.usable_for_delivery(
            SnowflakeId::from_raw(9_223_372_036_854_775_807).expect("room"),
            9
        ));

        let old_shape = serde_json::json!({
            "room_id": "9223372036854775807",
            "acl_version": 2,
            "members": [{"user_id": "9007199254740993", "join_seq": 0}],
        });
        assert!(
            serde_json::from_value::<MembershipSnapshot>(old_shape).is_err(),
            "old snapshot without status/profile_version/membership_epoch must fail closed"
        );
    }

    #[test]
    fn membership_snapshot_versions_and_shape_fail_closed() {
        let room_id = 9_223_372_036_854_775_807i64;
        let parse = |value: serde_json::Value| -> MembershipSnapshot {
            serde_json::from_value(value).expect("final snapshot shape")
        };
        let active = |acl_version: i64, profile_version: i64, members: serde_json::Value| {
            serde_json::json!({
                "room_id": room_id.to_string(),
                "status": "active",
                "acl_version": acl_version,
                "profile_version": profile_version,
                "members": members,
            })
        };
        let member = |epoch: i64, join_seq: i64| {
            serde_json::json!([{
                "user_id": "9007199254740993",
                "membership_epoch": epoch,
                "join_seq": join_seq,
            }])
        };
        let room = SnowflakeId::from_raw(room_id).expect("room id");

        // A high profile_version never substitutes for the required ACL version.
        assert!(!parse(active(1, 99, member(1, 0))).usable_for_delivery(room, 2));
        // A high ACL version with an invalid profile version is still rejected.
        assert!(!parse(active(9, 0, member(1, 0))).usable_for_delivery(room, 9));
        // Active snapshots must have active members; disbanded snapshots must be empty.
        assert!(!parse(active(2, 1, serde_json::json!([]))).usable_for_delivery(room, 1));
        let disbanded_with_member = serde_json::json!({
            "room_id": room_id.to_string(),
            "status": "disbanded",
            "acl_version": 3,
            "profile_version": 1,
            "members": member(1, 0),
        });
        assert!(!parse(disbanded_with_member).usable_for_delivery(room, 1));
        // Member epochs and join boundaries must be current valid integers.
        assert!(!parse(active(2, 1, member(0, 0))).usable_for_delivery(room, 1));
        assert!(!parse(active(2, 1, member(1, -1))).usable_for_delivery(room, 1));
        // Only the complete current final shape is usable.
        assert!(parse(active(2, 1, member(1, 0))).usable_for_delivery(room, 2));
    }

    #[test]
    fn retryable_message_error_codes_stay_retryable_and_permanent_ones_do_not() {
        for code in [
            "dependency_unavailable",
            "message_in_progress",
            "message_queue_unavailable",
            "message_state_unavailable",
            "message_pending_persistence",
        ] {
            assert!(retryable_error_code(code), "{code} must be retryable");
            let error = error_from_response(
                StatusCode::CONFLICT,
                serde_json::json!({"error": {"code": code, "message": "x"}})
                    .to_string()
                    .as_bytes(),
            );
            assert!(error.retryable, "{code} classified retryable");
        }
        for code in [
            "message_conflict",
            "invalid_content",
            "friendship_required",
            "muted",
            "room_not_found",
        ] {
            assert!(!retryable_error_code(code), "{code} must be permanent");
            let error = error_from_response(
                StatusCode::CONFLICT,
                serde_json::json!({"error": {"code": code, "message": "x"}})
                    .to_string()
                    .as_bytes(),
            );
            assert!(!error.retryable, "{code} classified permanent");
        }
    }

    fn session() -> AccessSessionContext {
        AccessSessionContext {
            user_id: id(9_007_199_254_740_993),
            device_id: id(9_007_199_254_740_995),
            session_id: id(9_007_199_254_740_997),
        }
    }

    fn client_for(base_url: &str) -> CollaborationClient {
        CollaborationClient::new(base_url, &"c".repeat(48)).expect("test client")
    }

    /// Minimal one-shot local HTTP responder for transport-boundary tests. It
    /// does not implement business logic or return fabricated sync success for
    /// the real-chain fixtures; it only exercises the BFF read-limit branch.
    fn spawn_http_response(response: Vec<u8>) -> String {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind test listener");
        let address = listener.local_addr().expect("test listener address");
        std::thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut request = [0u8; 4096];
                let _ = stream.read(&mut request);
                let _ = stream.write_all(&response);
                let _ = stream.flush();
            }
        });
        format!("http://{address}")
    }

    fn http_response(body: &[u8], chunked: bool) -> Vec<u8> {
        let mut response = Vec::new();
        if chunked {
            response.extend_from_slice(
                b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n",
            );
            for chunk in body.chunks(64 * 1024) {
                response.extend_from_slice(format!("{:x}\r\n", chunk.len()).as_bytes());
                response.extend_from_slice(chunk);
                response.extend_from_slice(b"\r\n");
            }
            response.extend_from_slice(b"0\r\n\r\n");
        } else {
            response.extend_from_slice(
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                )
                .as_bytes(),
            );
            response.extend_from_slice(body);
        }
        response
    }

    fn http_status_response(status_line: &str, body: &[u8]) -> Vec<u8> {
        let mut response = format!(
            "HTTP/1.1 {status_line}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        )
        .into_bytes();
        response.extend_from_slice(body);
        response
    }

    #[tokio::test]
    async fn membership_probe_accepts_only_a_reachable_authorised_endpoint() {
        let not_found = serde_json::to_vec(&serde_json::json!({
            "error": {
                "code": "room_not_found",
                "message": "Room not found",
                "request_id": "0123456789abcdef0123456789abcdef"
            }
        }))
        .expect("error body");
        let base = spawn_http_response(http_status_response("404 Not Found", &not_found));
        client_for(&base)
            .probe_membership_endpoint()
            .await
            .expect("the stable room_not_found contract proves reachability and auth");

        for (status, code) in [
            ("401 Unauthorized", "dependency_unavailable"),
            ("503 Service Unavailable", "dependency_unavailable"),
            ("500 Internal Server Error", "internal_error"),
        ] {
            let body = serde_json::to_vec(&serde_json::json!({
                "error": {
                    "code": code,
                    "message": "failed",
                    "request_id": "0123456789abcdef0123456789abcdef"
                }
            }))
            .expect("error body");
            let base = spawn_http_response(http_status_response(status, &body));
            assert!(
                client_for(&base).probe_membership_endpoint().await.is_err(),
                "probe must fail for {status}"
            );
        }

        let base = spawn_http_response(http_status_response(
            "200 OK",
            br#"{"room_id":"1","status":"active","acl_version":1,"profile_version":1,"members":[]}"#,
        ));
        client_for(&base)
            .probe_membership_endpoint()
            .await
            .expect("reachable endpoint with a valid snapshot response");
    }

    fn oversized_sync_body() -> Vec<u8> {
        let filler = "a".repeat(MAX_COLLAB_RESPONSE_BYTES + 1 - 12);
        format!("{{\"token\":\"{filler}\"}}").into_bytes()
    }

    fn sync_body_of_exact_limit() -> Vec<u8> {
        let filler = "b".repeat(MAX_COLLAB_RESPONSE_BYTES - 12);
        let body = format!("{{\"token\":\"{filler}\"}}").into_bytes();
        assert_eq!(body.len(), MAX_COLLAB_RESPONSE_BYTES);
        body
    }

    #[tokio::test]
    async fn sync_response_at_exact_two_mib_limit_is_forwarded() {
        let base = spawn_http_response(http_response(&sync_body_of_exact_limit(), false));
        let value = client_for(&base)
            .sync(&session(), None, None)
            .await
            .expect("response at exact cap is allowed");
        assert!(value["token"]
            .as_str()
            .is_some_and(|token| token.len() > 20));
    }

    #[tokio::test]
    async fn sync_over_two_mib_is_a_stable_bff_error_for_declared_and_chunked_bodies() {
        for chunked in [false, true] {
            let base = spawn_http_response(http_response(&oversized_sync_body(), chunked));
            let error = client_for(&base)
                .sync(&session(), None, None)
                .await
                .expect_err("over-limit sync response must fail");
            assert_eq!(error.code, "sync_response_too_large");
            assert_eq!(error.message, "Sync response exceeded the size limit");
            assert!(!error.retryable);
            assert!(error.reset_scope.is_none());
        }
    }

    #[tokio::test]
    async fn non_sync_collaboration_reads_keep_dependency_unavailable_on_oversize() {
        let base = spawn_http_response(http_response(&oversized_sync_body(), false));
        let error = client_for(&base)
            .membership_snapshot(id(9_007_199_254_740_993))
            .await
            .expect_err("over-limit snapshot response must fail closed");
        assert_eq!(error.code, "dependency_unavailable");
        assert!(error.retryable);
    }

    #[tokio::test]
    async fn sync_passes_current_segments_through_without_parsing_business_fields() {
        let body = serde_json::json!({
            "token": "v5.eyJ0b2tlbiI6InY1In0.c2lnbmF0dXJl",
            "control": { "items": [], "has_more": false },
            "rooms": { "items": [], "has_more": false },
            "groups": { "items": [], "has_more": false },
            "group_members": { "items": [], "has_more": false },
            "group_join_requests": { "items": [], "has_more": false },
            "contacts": {
                "items": [{
                    "user_id": "9007199254740993",
                    "remark": "好友备注",
                    "created_at": "2026-12-16T00:00:00Z"
                }],
                "has_more": false
            },
            "friend_requests": {
                "items": [{
                    "id": "9007199254740995",
                    "requester_id": "9007199254740997",
                    "target_id": "9007199254740999",
                    "message": "你好",
                    "status": "pending",
                    "created_at": "2026-12-16T00:00:00Z"
                }],
                "has_more": false
            },
            "blocks": {
                "items": [{ "user_id": "9007199254741001", "created_at": "2026-12-16T00:00:00Z" }],
                "has_more": false
            },
            "sticker_favorites": { "items": [], "has_more": false }
        });
        let base = spawn_http_response(http_response(
            &serde_json::to_vec(&body).expect("encode body"),
            false,
        ));
        let value = client_for(&base)
            .sync(&session(), Some("v5.cursor".into()), Some(100))
            .await
            .expect("current response");
        assert_eq!(value, body);
    }

    #[tokio::test]
    async fn sync_preserves_reset_required_error_scope() {
        // A 409 error envelope is still read under the same cap and surfaced
        // without rewriting reset_scope.
        let body = serde_json::json!({
            "error": {
                "code": "reset_required",
                "message": "Sync position must be reset",
                "reset_scope": "sync",
                "request_id": "0123456789abcdef0123456789abcdef"
            }
        });
        let bytes = serde_json::to_vec(&body).expect("encode error");
        let mut raw = Vec::new();
        raw.extend_from_slice(
            format!(
                "HTTP/1.1 409 Conflict\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                bytes.len()
            )
            .as_bytes(),
        );
        raw.extend_from_slice(&bytes);
        let base = spawn_http_response(raw);
        let error = client_for(&base)
            .sync(&session(), Some("v5.stale.token".into()), None)
            .await
            .expect_err("reset_required sync error");
        assert_eq!(error.code, "reset_required");
        assert_eq!(error.reset_scope.as_deref(), Some("sync"));
    }
}
