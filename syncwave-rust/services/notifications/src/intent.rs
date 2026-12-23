//! Accepted wire metadata for a single committed notification fan-out source.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use syncwave_platform::id::SnowflakeId;

pub(crate) const FANOUT_PAGE_SIZE: usize = 100;
const MAX_FANOUT_BYTES: usize = 64 * 1024;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct FanoutEnvelope {
    schema_version: u32,
    event_type: String,
    event_id: SnowflakeId,
    aggregate_id: SnowflakeId,
    aggregate_version: i64,
    occurred_at: DateTime<Utc>,
    #[serde(rename = "trace_id")]
    _trace_id: String,
    data: FanoutData,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct FanoutData {
    room_id: SnowflakeId,
    room_seq: i64,
    sender_id: SnowflakeId,
    room_acl_version: i64,
    offline_push: OfflinePush,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct OfflinePush {
    pub title: String,
    pub desc: String,
    pub ex: String,
    pub ios_push_sound: String,
}

pub(crate) struct FanoutSource {
    pub event_id: SnowflakeId,
    pub message_id: SnowflakeId,
    pub room_id: SnowflakeId,
    pub room_seq: i64,
    pub sender_id: SnowflakeId,
    pub room_acl_version: i64,
    pub created_at: DateTime<Utc>,
    pub offline_push: OfflinePush,
}

pub(crate) fn parse_fanout(raw: &[u8], shard: u32, shards: u32) -> Option<FanoutSource> {
    if raw.len() > MAX_FANOUT_BYTES || shard >= shards {
        return None;
    }
    let envelope: FanoutEnvelope = serde_json::from_slice(raw).ok()?;
    let data = envelope.data;
    if envelope.schema_version != 2
        || envelope.event_type != "notification.message_fanout"
        || envelope.aggregate_version != 1
        || data.room_seq <= 0
        || data.room_acl_version <= 0
        || !valid_offline_push(&data.offline_push)
        || shard_for_room(data.room_id, shards) != shard
    {
        return None;
    }
    Some(FanoutSource {
        event_id: envelope.event_id,
        message_id: envelope.aggregate_id,
        room_id: data.room_id,
        room_seq: data.room_seq,
        sender_id: data.sender_id,
        room_acl_version: data.room_acl_version,
        created_at: envelope.occurred_at.min(Utc::now()),
        offline_push: data.offline_push,
    })
}

fn valid_offline_push(push: &OfflinePush) -> bool {
    push.title.len() <= 256
        && push.desc.len() <= 2_048
        && push.ex.len() <= 4_096
        && push.ios_push_sound.len() <= 128
}

pub(crate) fn shard_for_room(room_id: SnowflakeId, shards: u32) -> u32 {
    let mut hash = 14_695_981_039_346_656_037u64;
    for byte in room_id.to_string().as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(1_099_511_628_211);
    }
    (hash % u64::from(shards)) as u32
}
