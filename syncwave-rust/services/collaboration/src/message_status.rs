//! Read-side message send status and server clock for task 8.4.
//!
//! Persisted state comes from PostgreSQL, accepted state comes from the
//! durable-queue acceptance recorded in Redis, and failed state comes from the
//! terminal failure marker written by the owning pipeline worker. A status
//! query only reads these facts; it never creates an idempotency key or
//! republishes an event.

use crate::{
    message_store::{IdempotencyState, MessageStore},
    service::ServiceError,
};
use chrono::{SecondsFormat, Utc};
use serde::Serialize;
use sqlx::PgPool;
use syncwave_platform::id::SnowflakeId;

#[derive(Debug, Clone, Serialize)]
pub struct MessageSendStatusView {
    pub room_id: SnowflakeId,
    pub client_msg_id: String,
    pub state: &'static str,
    pub message_id: Option<SnowflakeId>,
    pub room_seq: Option<i64>,
    pub message_version: Option<i32>,
    pub failure_code: Option<String>,
    pub server_time: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct MessageServerTimeView {
    pub server_time: String,
    pub server_time_ms: i64,
}

fn server_now() -> (String, i64) {
    let now = Utc::now();
    (
        now.to_rfc3339_opts(SecondsFormat::Nanos, true),
        now.timestamp_millis(),
    )
}

pub fn server_time() -> MessageServerTimeView {
    let (server_time, server_time_ms) = server_now();
    MessageServerTimeView {
        server_time,
        server_time_ms,
    }
}

pub async fn send_status(
    pool: &PgPool,
    store: &MessageStore,
    sender_id: SnowflakeId,
    room_id: SnowflakeId,
    client_msg_id: &str,
) -> Result<MessageSendStatusView, ServiceError> {
    let persisted: Option<(SnowflakeId, i64, i32)> = sqlx::query_as(
        "SELECT id, room_seq, version FROM messages \
         WHERE room_id = $1 AND sender_id = $2 AND client_msg_id = $3",
    )
    .bind(room_id)
    .bind(sender_id)
    .bind(client_msg_id)
    .fetch_optional(pool)
    .await
    .map_err(|_| ServiceError::MessageStateUnavailable)?;

    let (state, message_id, room_seq, message_version, failure_code) =
        if let Some((message_id, room_seq, message_version)) = persisted {
            (
                "persisted",
                Some(message_id),
                Some(room_seq),
                Some(message_version),
                None,
            )
        } else {
            let failure = store
                .terminal_failure(room_id, sender_id, client_msg_id)
                .await?;
            if let Some(failure) = failure {
                (
                    "failed",
                    Some(failure.message_id),
                    None,
                    None,
                    Some(failure.failure_code),
                )
            } else {
                let key = MessageStore::idempotency_key(room_id, sender_id, client_msg_id);
                let accepted = store
                    .read_idempotency(&key)
                    .await?
                    .filter(|(_, record)| record.state == IdempotencyState::Accepted)
                    .map(|(_, record)| record.message_id);
                (
                    if accepted.is_some() {
                        "accepted"
                    } else {
                        "not_found"
                    },
                    accepted,
                    None,
                    None,
                    None,
                )
            }
        };

    let (server_time, _) = server_now();
    Ok(MessageSendStatusView {
        room_id,
        client_msg_id: client_msg_id.to_string(),
        state,
        message_id,
        room_seq,
        message_version,
        failure_code,
        server_time,
    })
}
