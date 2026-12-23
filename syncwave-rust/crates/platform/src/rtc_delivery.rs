use crate::id::SnowflakeId;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

pub const SUBJECT: &str = "events.collaboration.call.changed";
pub const STREAM: &str = "SYNCWAVE_COLLABORATION_EVENTS";
pub const CONSUMER: &str = "rtc-call-delivery";
pub const DLQ_SUBJECT: &str = "events.realtime.dlq.rtc";
pub const DLQ_STREAM: &str = "SYNCWAVE_REALTIME_DLQ";
pub const MAX_TARGETS: usize = 100;
// A long group call can have more former invitees than concurrent seats.
// Delivery checks current membership and the room membership limit is 500.
pub const MAX_AUDIENCE: usize = 500;

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CallScope {
    pub room_id: SnowflakeId,
    pub min_version: i64,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RtcTarget {
    pub connection_id: SnowflakeId,
    pub user_id: SnowflakeId,
    pub device_id: SnowflakeId,
    pub session_id: SnowflakeId,
    pub node_generation: SnowflakeId,
    pub platform: String,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct DeliveryRequest {
    pub scope: CallScope,
    pub targets: Vec<RtcTarget>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RtcHint {
    pub node_id: String,
    pub event_id: SnowflakeId,
    pub call_id: SnowflakeId,
    pub request: DeliveryRequest,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct DeliveryProjection {
    pub connection_id: SnowflakeId,
    pub call: CallView,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct MySeat {
    pub state: String,
    pub on_this_device: bool,
    pub media_state: Option<String>,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CallView {
    pub call_id: SnowflakeId,
    pub room_id: SnowflakeId,
    pub initiator_user_id: SnowflakeId,
    pub media_kind: String,
    pub state: String,
    pub version: i64,
    pub room_generation: i64,
    pub created_at: DateTime<Utc>,
    pub ring_deadline: Option<DateTime<Utc>>,
    pub connected_at: Option<DateTime<Utc>>,
    pub ended_at: Option<DateTime<Utc>>,
    pub end_reason: Option<String>,
    pub my_seat: MySeat,
}

pub fn node_subject(node: &str) -> String {
    format!("delivery.rtc.node.{node}")
}
