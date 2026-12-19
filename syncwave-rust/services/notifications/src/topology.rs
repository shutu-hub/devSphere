//! Frozen Notifications NATS/Redis naming contract for task 9.3.
//!
//! The shard count is shared with the message pipeline through
//! `SYNCWAVE_MESSAGE_SHARDS`; the names below must match the NATS setup and
//! the notifications-worker ownership keys.

pub const DEFAULT_NOTIFICATION_SHARDS: u32 = 16;
pub const MAX_NOTIFICATION_SHARDS: u32 = 1024;
pub const STREAM_NOTIFICATION_INTENTS: &str = "SYNCWAVE_NOTIFICATION_INTENTS";
pub const STREAM_NOTIFICATION_DLQ: &str = "SYNCWAVE_NOTIFICATION_DLQ";
pub const INTENT_SUBJECT_PREFIX: &str = "events.notification.intent";
pub const DLQ_SUBJECT_PREFIX: &str = "events.notification.dlq";
pub const CONSUMER_PREFIX: &str = "notification-intent-";
pub const OWNER_KEY_PREFIX: &str = "syncwave:notification:owner";

pub fn valid_shard_count(shards: u32) -> bool {
    (1..=MAX_NOTIFICATION_SHARDS).contains(&shards)
}

pub fn intent_subject(shard: u32) -> String {
    format!("{INTENT_SUBJECT_PREFIX}.{shard}")
}

pub fn dlq_subject(shard: u32) -> String {
    format!("{DLQ_SUBJECT_PREFIX}.{shard}")
}

pub fn consumer_name(shard: u32) -> String {
    format!("{CONSUMER_PREFIX}{shard}")
}

pub fn owner_key(shard: u32) -> String {
    format!("{OWNER_KEY_PREFIX}:{shard}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notification_names_match_the_frozen_contract() {
        assert_eq!(STREAM_NOTIFICATION_INTENTS, "SYNCWAVE_NOTIFICATION_INTENTS");
        assert_eq!(STREAM_NOTIFICATION_DLQ, "SYNCWAVE_NOTIFICATION_DLQ");
        assert_eq!(intent_subject(3), "events.notification.intent.3");
        assert_eq!(dlq_subject(3), "events.notification.dlq.3");
        assert_eq!(consumer_name(3), "notification-intent-3");
        assert_eq!(owner_key(3), "syncwave:notification:owner:3");
        assert!(valid_shard_count(1));
        assert!(valid_shard_count(MAX_NOTIFICATION_SHARDS));
        assert!(!valid_shard_count(0));
        assert!(!valid_shard_count(MAX_NOTIFICATION_SHARDS + 1));
        assert_eq!(DEFAULT_NOTIFICATION_SHARDS, 16);
    }
}
