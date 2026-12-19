//! Message-pipeline sharding/naming primitives used by `realtime-push`.
//!
//! The same stable FNV-1a 64-bit hash over the decimal room id is duplicated
//! from the Collaboration message pipeline (NATS JetStream has no Kafka-style
//! keyed partitions). Changing this formula changes the room-to-shard mapping
//! and is a breaking deployment change.

use syncwave_platform::id::SnowflakeId;

pub(crate) const MESSAGE_SCHEMA_VERSION_V1: u32 = 1;
pub(crate) const MESSAGE_SCHEMA_VERSION: u32 = 2;

pub(crate) const DEFAULT_MESSAGE_SHARDS: u32 = 16;
pub(crate) const MAX_MESSAGE_SHARDS: u32 = 1024;

pub(crate) const STREAM_MESSAGE_TO_PUSH: &str = "SYNCWAVE_MESSAGE_TO_PUSH";
pub(crate) const STREAM_MESSAGE_DLQ: &str = "SYNCWAVE_MESSAGE_DLQ";
pub(crate) const CONSUMER_PREFIX: &str = "message-push-";
pub(crate) const SUBJECT_PREFIX: &str = "events.message.to_push";
pub(crate) const DLQ_SUBJECT_PREFIX: &str = "events.message.dlq.push";
pub(crate) const OWNER_KEY_PREFIX: &str = "syncwave:message:owner:push";
pub(crate) const NOTIFICATION_INTENT_SUBJECT_PREFIX: &str = "events.notification.intent";

pub(crate) fn valid_shard_count(shards: u32) -> bool {
    (1..=MAX_MESSAGE_SHARDS).contains(&shards)
}

/// Stable FNV-1a 64-bit hash over the decimal room id modulo the shard count.
pub(crate) fn shard_for_room(room_id: SnowflakeId, shards: u32) -> u32 {
    let mut hash = 14_695_981_039_346_656_037u64;
    for byte in room_id.to_string().as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(1_099_511_628_211);
    }
    (hash % u64::from(shards.max(1))) as u32
}

pub(crate) fn push_subject(shard: u32) -> String {
    format!("{SUBJECT_PREFIX}.{shard}")
}

pub(crate) fn push_consumer(shard: u32) -> String {
    format!("{CONSUMER_PREFIX}{shard}")
}

pub(crate) fn push_dlq_subject(shard: u32) -> String {
    format!("{DLQ_SUBJECT_PREFIX}.{shard}")
}

pub(crate) fn push_owner_key(shard: u32) -> String {
    format!("{OWNER_KEY_PREFIX}:{shard}")
}

pub(crate) fn notification_intent_subject(shard: u32) -> String {
    format!("{NOTIFICATION_INTENT_SUBJECT_PREFIX}.{shard}")
}

pub(crate) fn notification_intent_msg_id(
    message_id: SnowflakeId,
    target_user_id: SnowflakeId,
) -> String {
    format!("offline_push:{message_id}:{target_user_id}")
}

/// Accept the pre-cutover v1 envelopes and the current v2 envelopes while
/// collaboration producers roll forward.
pub(crate) fn supported_message_schema_version(version: u32) -> bool {
    matches!(version, MESSAGE_SCHEMA_VERSION_V1 | MESSAGE_SCHEMA_VERSION)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(raw: i64) -> SnowflakeId {
        SnowflakeId::from_raw(raw).expect("positive snowflake id")
    }

    #[test]
    fn room_shards_match_the_collaboration_fnv1a_contract() {
        // Fixed vectors computed from the frozen FNV-1a 64 formula over the
        // decimal room id; Collaboration uses the identical mapping.
        assert_eq!(shard_for_room(id(650_774_674_258_530_209), 16), 15);
        assert_eq!(shard_for_room(id(9_007_199_254_740_993), 16), 1);
        assert_eq!(shard_for_room(id(9_223_372_036_854_775_807), 16), 11);
        assert_eq!(shard_for_room(id(1_000_000_000_000_000_001), 16), 15);
        assert_eq!(shard_for_room(id(650_774_674_258_530_209), 17), 14);
        assert_eq!(shard_for_room(id(650_774_674_258_530_209), 7), 0);
        for shards in [1, 16, 17, 1024] {
            assert!(shard_for_room(id(9_223_372_036_854_775_807), shards) < shards);
        }
        assert!(valid_shard_count(1));
        assert!(valid_shard_count(MAX_MESSAGE_SHARDS));
        assert!(!valid_shard_count(0));
        assert!(!valid_shard_count(MAX_MESSAGE_SHARDS + 1));
    }

    #[test]
    fn shard_names_match_the_frozen_nats_and_redis_contract() {
        assert_eq!(push_subject(3), "events.message.to_push.3");
        assert_eq!(push_consumer(3), "message-push-3");
        assert_eq!(push_dlq_subject(3), "events.message.dlq.push.3");
        assert_eq!(push_owner_key(3), "syncwave:message:owner:push:3");
        assert_eq!(
            notification_intent_subject(3),
            "events.notification.intent.3"
        );
        assert_eq!(notification_intent_msg_id(id(1), id(2)), "offline_push:1:2");
        assert_eq!(STREAM_MESSAGE_TO_PUSH, "SYNCWAVE_MESSAGE_TO_PUSH");
        assert_eq!(STREAM_MESSAGE_DLQ, "SYNCWAVE_MESSAGE_DLQ");
        assert_eq!(DEFAULT_MESSAGE_SHARDS, 16);
        assert_eq!(MESSAGE_SCHEMA_VERSION_V1, 1);
        assert_eq!(MESSAGE_SCHEMA_VERSION, 2);
        assert!(supported_message_schema_version(MESSAGE_SCHEMA_VERSION_V1));
        assert!(supported_message_schema_version(MESSAGE_SCHEMA_VERSION));
        assert!(!supported_message_schema_version(0));
        assert!(!supported_message_schema_version(3));
    }
}
