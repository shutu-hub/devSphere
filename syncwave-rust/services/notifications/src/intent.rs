//! Offline-push intent decoding and validation for the Notifications worker.

use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::json;
use syncwave_platform::id::SnowflakeId;

const INTENT_VERSION: u32 = 1;
const EVENT_TYPE: &str = "notification.offline_push";
const MAX_INTENT_BYTES: usize = 64 * 1024;
const MAX_TITLE_BYTES: usize = 256;
const MAX_DESC_BYTES: usize = 2_048;
const MAX_EX_BYTES: usize = 4_096;
const MAX_SOUND_BYTES: usize = 128;
const SUPPORTED_PLATFORMS: [&str; 3] = ["android", "ios", "web"];

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct IntentEnvelope {
    version: u32,
    event_type: String,
    intent_id: SnowflakeId,
    created_at: DateTime<Utc>,
    data: IntentData,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct IntentData {
    message_id: SnowflakeId,
    room_id: SnowflakeId,
    room_seq: i64,
    sender_id: SnowflakeId,
    target_user_id: SnowflakeId,
    target_platforms: Vec<String>,
    room_acl_version: i64,
    offline_push: OfflinePush,
}

#[derive(Debug, Clone, Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct OfflinePush {
    pub title: String,
    pub desc: String,
    pub ex: String,
    pub ios_push_sound: String,
}

#[derive(Debug)]
pub(crate) struct NotificationIntent {
    pub intent_id: SnowflakeId,
    pub created_at: DateTime<Utc>,
    pub message_id: SnowflakeId,
    pub room_id: SnowflakeId,
    pub room_seq: i64,
    pub sender_id: SnowflakeId,
    pub target_user_id: SnowflakeId,
    pub target_platforms: Vec<String>,
    pub offline_push: OfflinePush,
}

#[derive(Debug)]
pub(crate) struct InvalidIntent;

#[derive(Clone, Copy)]
pub(crate) struct DeadLetterIntent {
    pub intent_id: SnowflakeId,
    pub message_id: SnowflakeId,
    pub room_id: SnowflakeId,
    pub target_user_id: SnowflakeId,
}

impl From<&NotificationIntent> for DeadLetterIntent {
    fn from(intent: &NotificationIntent) -> Self {
        Self {
            intent_id: intent.intent_id,
            message_id: intent.message_id,
            room_id: intent.room_id,
            target_user_id: intent.target_user_id,
        }
    }
}

pub(crate) fn parse_intent(
    raw: &[u8],
    shard: u32,
    shards: u32,
) -> Result<NotificationIntent, InvalidIntent> {
    if raw.len() > MAX_INTENT_BYTES || shards == 0 || shard >= shards {
        return Err(InvalidIntent);
    }
    let envelope: IntentEnvelope = serde_json::from_slice(raw).map_err(|_| InvalidIntent)?;
    if envelope.version != INTENT_VERSION || envelope.event_type != EVENT_TYPE {
        return Err(InvalidIntent);
    }
    if envelope.intent_id.get() <= 0
        || envelope.data.message_id.get() <= 0
        || envelope.data.room_id.get() <= 0
        || envelope.data.room_seq <= 0
        || envelope.data.sender_id.get() <= 0
        || envelope.data.target_user_id.get() <= 0
        || envelope.data.sender_id == envelope.data.target_user_id
        || envelope.data.room_acl_version <= 0
    {
        return Err(InvalidIntent);
    }
    if !valid_platforms(&envelope.data.target_platforms)
        || !valid_offline_push(&envelope.data.offline_push)
    {
        return Err(InvalidIntent);
    }
    if shard_for_room(envelope.data.room_id, shards) != shard {
        return Err(InvalidIntent);
    }
    Ok(NotificationIntent {
        intent_id: envelope.intent_id,
        created_at: envelope.created_at,
        message_id: envelope.data.message_id,
        room_id: envelope.data.room_id,
        room_seq: envelope.data.room_seq,
        sender_id: envelope.data.sender_id,
        target_user_id: envelope.data.target_user_id,
        target_platforms: envelope.data.target_platforms,
        offline_push: envelope.data.offline_push,
    })
}

fn valid_platforms(platforms: &[String]) -> bool {
    !platforms.is_empty()
        && platforms.len() <= SUPPORTED_PLATFORMS.len()
        && platforms
            .iter()
            .all(|platform| SUPPORTED_PLATFORMS.contains(&platform.as_str()))
        && platforms.windows(2).all(|pair| pair[0] < pair[1])
}

fn valid_offline_push(push: &OfflinePush) -> bool {
    push.title.len() <= MAX_TITLE_BYTES
        && push.desc.len() <= MAX_DESC_BYTES
        && push.ex.len() <= MAX_EX_BYTES
        && push.ios_push_sound.len() <= MAX_SOUND_BYTES
}

pub(crate) fn shard_for_room(room_id: SnowflakeId, shards: u32) -> u32 {
    let mut hash = 14_695_981_039_346_656_037u64;
    for byte in room_id.to_string().as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(1_099_511_628_211);
    }
    (hash % u64::from(shards.max(1))) as u32
}

pub(crate) fn dead_letter_snapshot(
    source_id: SnowflakeId,
    reason: &str,
    stream_sequence: u64,
    subject: &str,
    intent: Option<DeadLetterIntent>,
) -> serde_json::Value {
    json!({
        "dlq_version": 1,
        "failed_at": Utc::now(),
        "source_type": "intent",
        "source_id": source_id.to_string(),
        "reason": reason,
        "stream_sequence": stream_sequence,
        "original_subject": subject,
        "intent_id": intent.map(|intent| intent.intent_id.to_string()),
        "message_id": intent.map(|intent| intent.message_id.to_string()),
        "room_id": intent.map(|intent| intent.room_id.to_string()),
        "target_user_id": intent.map(|intent| intent.target_user_id.to_string()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn id(raw: i64) -> SnowflakeId {
        SnowflakeId::from_raw(raw).expect("positive snowflake")
    }

    fn valid_payload(room_id: SnowflakeId) -> Value {
        json!({
            "version": 1,
            "event_type": "notification.offline_push",
            "intent_id": "9001",
            "created_at": "2026-12-19T00:00:00Z",
            "data": {
                "message_id": "9002",
                "room_id": room_id.to_string(),
                "room_seq": 7,
                "sender_id": "9003",
                "target_user_id": "9004",
                "target_platforms": ["android", "web"],
                "room_acl_version": 2,
                "offline_push": {
                    "title": "title",
                    "desc": "desc",
                    "ex": "ex",
                    "ios_push_sound": "default"
                }
            }
        })
    }

    #[test]
    fn valid_intent_round_trips_all_frozen_fields() {
        let room_id = id(2000);
        let shard = shard_for_room(room_id, 16);
        let raw = serde_json::to_vec(&valid_payload(room_id)).expect("payload");
        let intent = parse_intent(&raw, shard, 16).expect("valid intent");
        assert_eq!(intent.intent_id, id(9001));
        assert_eq!(intent.message_id, id(9002));
        assert_eq!(intent.room_seq, 7);
        assert_eq!(intent.target_user_id, id(9004));
        assert_eq!(intent.target_platforms, vec!["android", "web"]);
        assert_eq!(intent.offline_push.title, "title");
    }

    #[test]
    fn invalid_version_type_platform_order_and_unknown_fields_are_rejected() {
        let room_id = id(2000);
        let shard = shard_for_room(room_id, 16);
        let mutations: [fn(&mut Value); 11] = [
            |value| value["version"] = json!(2),
            |value| value["event_type"] = json!("other"),
            |value| value["data"]["target_platforms"] = json!(["ios", "android"]),
            |value| value["data"]["target_platforms"] = json!([]),
            |value| value["data"]["target_platforms"] = json!(["ios", "ios"]),
            |value| value["data"]["target_platforms"] = json!(["windows"]),
            |value| value["data"]["offline_push"]["ios_badge_count"] = json!(1),
            |value| value["data"]["content"] = json!("body must not enter"),
            |value| value["data"]["sender_id"] = json!("9004"),
            |value| value["data"]["room_seq"] = json!(0),
            |value| value["extra"] = json!(true),
        ];
        for mutation in mutations {
            let mut value = valid_payload(room_id);
            mutation(&mut value);
            let raw = serde_json::to_vec(&value).expect("payload");
            assert!(parse_intent(&raw, shard, 16).is_err());
        }
    }

    #[test]
    fn shard_and_size_bounds_are_enforced() {
        let room_id = id(2000);
        let shard = shard_for_room(room_id, 16);
        let raw = serde_json::to_vec(&valid_payload(room_id)).expect("payload");
        assert!(parse_intent(&raw, (shard + 1) % 16, 16).is_err());
        assert!(parse_intent(&raw, 16, 16).is_err());
        assert!(parse_intent(&vec![b' '; MAX_INTENT_BYTES + 1], shard, 16).is_err());

        let mut value = valid_payload(room_id);
        value["data"]["offline_push"]["title"] = json!("x".repeat(MAX_TITLE_BYTES + 1));
        let raw = serde_json::to_vec(&value).expect("payload");
        assert!(parse_intent(&raw, shard, 16).is_err());
    }

    #[test]
    fn dead_letter_snapshot_contains_only_safe_summary_fields() {
        let room_id = id(2000);
        let raw = serde_json::to_vec(&valid_payload(room_id)).expect("payload");
        let shard = shard_for_room(room_id, 16);
        let intent = parse_intent(&raw, shard, 16).expect("intent");
        let snapshot = dead_letter_snapshot(
            intent.intent_id,
            "provider_precheck_timeout",
            42,
            &format!("events.notification.intent.{shard}"),
            Some(DeadLetterIntent::from(&intent)),
        );
        assert_eq!(snapshot["source_type"], "intent");
        assert_eq!(snapshot["source_id"], "9001");
        assert_eq!(snapshot["reason"], "provider_precheck_timeout");
        assert_eq!(snapshot["stream_sequence"], 42);
        assert_eq!(snapshot["message_id"], "9002");
        assert!(snapshot.get("content").is_none());
        assert!(snapshot.get("payload").is_none());
        assert!(snapshot.get("token").is_none());
    }
}
