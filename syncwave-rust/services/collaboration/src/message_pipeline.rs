//! Shared, non-secret contract primitives for the OpenIM-style message
//! pipeline. The same room hash/subject conventions are used by the accept
//! path, both collaboration workers, and the external Push worker.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use syncwave_platform::id::SnowflakeId;

use crate::message_metadata::{legacy_request_fingerprint_version, MessageMetadata};
use crate::message_options::ClientMessageFlags;

pub const MESSAGE_SCHEMA_VERSION_V1: u32 = 1;
pub const MESSAGE_SCHEMA_VERSION: u32 = 2;
pub const DEFAULT_MESSAGE_SHARDS: u32 = 16;
pub const MAX_MESSAGE_SHARDS: u32 = 1024;

pub const EVENT_MESSAGE_ACCEPTED: &str = "message.accepted";
pub const EVENT_MESSAGE_CREATED: &str = "message.created";
pub const EVENT_MESSAGE_EPHEMERAL: &str = "message.ephemeral";
pub const EVENT_MESSAGE_UPDATED: &str = "message.updated";
pub const EVENT_STREAM_CHUNK: &str = "stream.chunk";
pub const EVENT_STREAM_COMPLETED: &str = "stream.completed";

pub const STREAM_MESSAGE_TO_REDIS: &str = "SYNCWAVE_MESSAGE_TO_REDIS";
pub const STREAM_MESSAGE_TO_PUSH: &str = "SYNCWAVE_MESSAGE_TO_PUSH";
pub const STREAM_MESSAGE_TO_PERSIST: &str = "SYNCWAVE_MESSAGE_TO_PERSIST";
pub const STREAM_MESSAGE_DLQ: &str = "SYNCWAVE_MESSAGE_DLQ";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MessageStage {
    Seq,
    Push,
    Persist,
}

impl MessageStage {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Seq => "seq",
            Self::Push => "push",
            Self::Persist => "persist",
        }
    }

    pub const fn stream(self) -> &'static str {
        match self {
            Self::Seq => STREAM_MESSAGE_TO_REDIS,
            Self::Push => STREAM_MESSAGE_TO_PUSH,
            Self::Persist => STREAM_MESSAGE_TO_PERSIST,
        }
    }

    pub const fn subject_prefix(self) -> &'static str {
        match self {
            Self::Seq => "events.message.to_redis",
            Self::Push => "events.message.to_push",
            Self::Persist => "events.message.to_persist",
        }
    }

    pub const fn consumer_prefix(self) -> &'static str {
        match self {
            Self::Seq => "message-seq",
            Self::Push => "message-push",
            Self::Persist => "message-persist",
        }
    }
}

pub fn subject_for(stage: MessageStage, shard: u32) -> String {
    format!("{}.{}", stage.subject_prefix(), shard)
}

pub fn consumer_for(stage: MessageStage, shard: u32) -> String {
    format!("{}-{}", stage.consumer_prefix(), shard)
}

pub fn dlq_subject_for(stage: MessageStage, shard: u32) -> String {
    format!("events.message.dlq.{}.{}", stage.as_str(), shard)
}

pub fn owner_key(stage: MessageStage, shard: u32) -> String {
    format!("syncwave:message:owner:{}:{}", stage.as_str(), shard)
}

/// Internal message events were extended in place under schema v1 during the
/// OpenIM parity rollout. New producers emit v2; consumers accept both v1
/// (queued before the cutover) and v2 while the old stages drain.
pub fn supported_message_schema_version(version: u32) -> bool {
    matches!(version, MESSAGE_SCHEMA_VERSION_V1 | MESSAGE_SCHEMA_VERSION)
}

/// Stable FNV-1a 64-bit hash over the decimal room id. Keeping this function
/// in the Collaboration crate and duplicating the exact formula in the
/// Realtime Push worker is required because NATS JetStream does not implement
/// Kafka-style keyed partition assignment.
pub fn shard_for_room(room_id: SnowflakeId, shards: u32) -> u32 {
    let mut hash = 14_695_981_039_346_656_037u64;
    for byte in room_id.to_string().as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(1_099_511_628_211);
    }
    (hash % u64::from(shards.max(1))) as u32
}

pub fn valid_shard_count(shards: u32) -> bool {
    (1..=MAX_MESSAGE_SHARDS).contains(&shards)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MessageEnvelope<T> {
    pub schema_version: u32,
    pub event_id: SnowflakeId,
    pub event_type: String,
    pub occurred_at: DateTime<Utc>,
    pub trace_id: String,
    pub data: T,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MessageAcceptedData {
    pub message_id: SnowflakeId,
    pub room_id: SnowflakeId,
    pub sender_id: SnowflakeId,
    pub client_msg_id: String,
    pub request_hash: String,
    pub content_type: String,
    pub content: String,
    pub created_at: DateTime<Utc>,
    pub room_acl_version: i64,
    pub sender_membership_epoch: i64,
    #[serde(default = "legacy_request_fingerprint_version")]
    pub request_fingerprint_version: u8,
    #[serde(default)]
    pub client_flags: ClientMessageFlags,
    #[serde(default)]
    pub metadata: MessageMetadata,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MessageCreatedData {
    pub message_id: SnowflakeId,
    pub room_id: SnowflakeId,
    pub room_seq: i64,
    pub sender_id: SnowflakeId,
    pub client_msg_id: String,
    pub request_hash: String,
    pub content_type: String,
    pub content: String,
    pub message_version: i32,
    pub created_at: DateTime<Utc>,
    pub room_acl_version: i64,
    pub sender_membership_epoch: i64,
    #[serde(default = "legacy_request_fingerprint_version")]
    pub request_fingerprint_version: u8,
    #[serde(default)]
    pub client_flags: ClientMessageFlags,
    #[serde(default)]
    pub metadata: MessageMetadata,
}

impl MessageCreatedData {
    pub fn from_accepted(
        message_id: SnowflakeId,
        room_seq: i64,
        accepted: MessageAcceptedData,
    ) -> Self {
        Self {
            message_id,
            room_id: accepted.room_id,
            room_seq,
            sender_id: accepted.sender_id,
            client_msg_id: accepted.client_msg_id,
            request_hash: accepted.request_hash,
            content_type: accepted.content_type,
            content: accepted.content,
            message_version: 1,
            created_at: accepted.created_at,
            room_acl_version: accepted.room_acl_version,
            sender_membership_epoch: accepted.sender_membership_epoch,
            request_fingerprint_version: accepted.request_fingerprint_version,
            client_flags: accepted.client_flags,
            metadata: accepted.metadata,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MessageEphemeralData {
    pub message_id: SnowflakeId,
    pub room_id: SnowflakeId,
    pub sender_id: SnowflakeId,
    pub client_msg_id: String,
    pub request_hash: String,
    pub content_type: String,
    pub content: String,
    pub created_at: DateTime<Utc>,
    pub room_acl_version: i64,
    pub sender_membership_epoch: i64,
    #[serde(default = "legacy_request_fingerprint_version")]
    pub request_fingerprint_version: u8,
    #[serde(default)]
    pub client_flags: ClientMessageFlags,
    #[serde(default)]
    pub metadata: MessageMetadata,
}

impl MessageEphemeralData {
    pub fn from_accepted(accepted: MessageAcceptedData) -> Self {
        Self {
            message_id: accepted.message_id,
            room_id: accepted.room_id,
            sender_id: accepted.sender_id,
            client_msg_id: accepted.client_msg_id,
            request_hash: accepted.request_hash,
            content_type: accepted.content_type,
            content: accepted.content,
            created_at: accepted.created_at,
            room_acl_version: accepted.room_acl_version,
            sender_membership_epoch: accepted.sender_membership_epoch,
            request_fingerprint_version: accepted.request_fingerprint_version,
            client_flags: accepted.client_flags,
            metadata: accepted.metadata,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MessageUpdatedData {
    pub message_id: SnowflakeId,
    pub room_id: SnowflakeId,
    pub room_seq: i64,
    pub message_version: i32,
    pub change_cursor: i64,
    pub room_acl_version: i64,
    pub recalled_at: DateTime<Utc>,
    pub recalled_by: SnowflakeId,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MessageStreamChunkData {
    pub message_id: SnowflakeId,
    pub room_id: SnowflakeId,
    pub room_seq: i64,
    pub sender_id: SnowflakeId,
    pub client_msg_id: String,
    pub start_index: u64,
    pub packets: Vec<String>,
    pub end: bool,
    pub room_acl_version: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MessageStreamCompletedData {
    pub message_id: SnowflakeId,
    pub room_id: SnowflakeId,
    pub room_seq: i64,
    pub sender_id: SnowflakeId,
    pub client_msg_id: String,
    pub message_version: i32,
    pub change_cursor: i64,
    pub room_acl_version: i64,
    pub content_type: String,
    pub content: String,
    pub created_at: DateTime<Utc>,
    pub metadata: MessageMetadata,
    pub completed_at: DateTime<Utc>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn room_shards_are_stable_and_in_range() {
        let room = SnowflakeId::from_raw(650_774_674_258_530_209).expect("id");
        let first = shard_for_room(room, DEFAULT_MESSAGE_SHARDS);
        for _ in 0..10 {
            assert_eq!(shard_for_room(room, DEFAULT_MESSAGE_SHARDS), first);
        }
        assert!(first < DEFAULT_MESSAGE_SHARDS);
        assert_eq!(
            subject_for(MessageStage::Seq, first),
            format!("events.message.to_redis.{first}")
        );
        assert_eq!(
            consumer_for(MessageStage::Push, first),
            format!("message-push-{first}")
        );
        assert_eq!(
            dlq_subject_for(MessageStage::Persist, first),
            format!("events.message.dlq.persist.{first}")
        );
    }

    #[test]
    fn envelope_uses_decimal_snowflake_ids() {
        let message = SnowflakeId::from_raw(650_774_674_258_530_209).expect("id");
        let room = SnowflakeId::from_raw(650_774_674_258_530_210).expect("id");
        let sender = SnowflakeId::from_raw(650_774_674_258_530_211).expect("id");
        let event = MessageEnvelope {
            schema_version: MESSAGE_SCHEMA_VERSION,
            event_id: SnowflakeId::from_raw(650_774_674_258_530_212).expect("id"),
            event_type: EVENT_MESSAGE_ACCEPTED.into(),
            occurred_at: Utc::now(),
            trace_id: "trace".into(),
            data: MessageAcceptedData {
                message_id: message,
                room_id: room,
                sender_id: sender,
                client_msg_id: "client".into(),
                request_hash: "00".into(),
                content_type: "text/plain".into(),
                content: "hello".into(),
                created_at: Utc::now(),
                room_acl_version: 1,
                sender_membership_epoch: 1,
                request_fingerprint_version: 1,
                client_flags: ClientMessageFlags::default(),
                metadata: MessageMetadata::default(),
            },
        };
        let value = serde_json::to_value(&event).expect("serialize");
        assert_eq!(value["data"]["message_id"], message.to_string());
        assert_eq!(value["data"]["room_id"], room.to_string());
        assert_eq!(value["schema_version"], MESSAGE_SCHEMA_VERSION);
        assert_eq!(MESSAGE_SCHEMA_VERSION, 2);
        assert!(supported_message_schema_version(MESSAGE_SCHEMA_VERSION_V1));
        assert!(supported_message_schema_version(MESSAGE_SCHEMA_VERSION));
        assert!(!supported_message_schema_version(0));
        assert!(!supported_message_schema_version(3));
    }

    #[test]
    fn legacy_events_default_to_fingerprint_v1_and_default_metadata() {
        let legacy = serde_json::json!({
            "schema_version": 1,
            "event_id": "1000000000000000012",
            "event_type": "message.accepted",
            "occurred_at": "2026-12-17T14:00:00Z",
            "trace_id": "legacy",
            "data": {
                "message_id": "1000000000000000010",
                "room_id": "1000000000000000005",
                "sender_id": "1000000000000000001",
                "client_msg_id": "legacy-client",
                "request_hash": "00",
                "content_type": "text/plain",
                "content": "legacy",
                "created_at": "2026-12-17T14:00:00Z",
                "room_acl_version": 1,
                "sender_membership_epoch": 1
            }
        });
        let decoded: MessageEnvelope<MessageAcceptedData> =
            serde_json::from_value(legacy).expect("legacy event decodes with defaults");
        assert_eq!(decoded.data.request_fingerprint_version, 1);
        assert_eq!(decoded.data.metadata, MessageMetadata::default());
        assert_eq!(decoded.data.client_flags, ClientMessageFlags::default());
    }

    #[test]
    fn ephemeral_event_data_has_no_room_sequence_or_message_version() {
        let accepted = MessageAcceptedData {
            message_id: SnowflakeId::from_raw(650_774_674_258_530_220).expect("id"),
            room_id: SnowflakeId::from_raw(650_774_674_258_530_221).expect("id"),
            sender_id: SnowflakeId::from_raw(650_774_674_258_530_222).expect("id"),
            client_msg_id: "ephemeral-client".into(),
            request_hash: "00".into(),
            content_type: "text/plain".into(),
            content: "typing-like online-only content".into(),
            created_at: Utc::now(),
            room_acl_version: 7,
            sender_membership_epoch: 2,
            request_fingerprint_version: 2,
            client_flags: ClientMessageFlags {
                is_online_only: true,
                not_offline_push: false,
            },
            metadata: MessageMetadata {
                options: crate::message_options::MessageOptions::for_user_message(
                    crate::message_options::UserMessageKind::Normal,
                    ClientMessageFlags {
                        is_online_only: true,
                        not_offline_push: false,
                    },
                    false,
                )
                .expect("online-only options"),
                ..MessageMetadata::default()
            },
        };
        let data = MessageEphemeralData::from_accepted(accepted);
        let value = serde_json::to_value(&data).expect("serialize ephemeral event data");
        assert_eq!(value["message_id"], "650774674258530220");
        assert_eq!(value["sender_id"], "650774674258530222");
        assert_eq!(value["metadata"]["options"]["is_history"], false);
        assert_eq!(value["metadata"]["options"]["is_persistent"], false);
        assert!(value.get("room_seq").is_none());
        assert!(value.get("message_version").is_none());
        assert!(value.get("change_cursor").is_none());
    }
}
