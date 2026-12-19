use crate::{
    internal::{AcceptedAck, ReadResponse},
    lease::ConnectionLease,
    message_metadata::{MessageMetadata, MessageSendMetadata},
};
use axum::http::HeaderMap;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use syncwave_platform::id::SnowflakeId;

pub use crate::protocol_v5::PROTOCOL_VERSION;

const MAX_STREAM_CHUNK_PACKETS: usize = 256;
const MAX_STREAM_TYPE_BYTES: usize = 64;

/// Exact v5 subprotocol negotiation.
///
/// The single source of truth and its contract tests live in `protocol_v5`;
/// this wrapper keeps the Gateway-facing frame module API stable. Retired
/// non-current subprotocols, missing/duplicate headers, lists, case variants
/// and unknown values are rejected without echoing any protocol.
pub fn negotiate_subprotocol(headers: &HeaderMap) -> Option<&'static str> {
    crate::protocol_v5::negotiate_subprotocol(headers)
}

/// Exact v5 transport `message.created` frame data. The Gateway rejects any frame whose
/// data does not match this shape, and the Push worker only ever builds frames
/// from this type. `message.created` deliberately has no `change_cursor` and
/// always carries the server metadata object required by the v5 contract.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MessageCreatedFrameData {
    pub message_id: SnowflakeId,
    pub room_id: SnowflakeId,
    pub room_seq: i64,
    pub sender_id: SnowflakeId,
    pub client_msg_id: String,
    pub message_version: i64,
    pub content_type: String,
    pub content: String,
    pub created_at: DateTime<Utc>,
    pub room_acl_version: i64,
    pub metadata: MessageMetadata,
}

impl MessageCreatedFrameData {
    pub fn is_valid(&self) -> bool {
        self.room_seq > 0
            && self.message_version > 0
            && self.room_acl_version > 0
            && !self.client_msg_id.is_empty()
            && !self.content_type.is_empty()
            && self.content_type != "typing"
            && self.metadata.is_valid()
            && self.metadata.options.is_history
    }
}

/// Exact v5 transport `message.ephemeral` frame data for online-only,
/// non-history and Typing messages. It deliberately has no room sequence,
/// message version or change cursor.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MessageEphemeralFrameData {
    pub message_id: SnowflakeId,
    pub room_id: SnowflakeId,
    pub sender_id: SnowflakeId,
    pub client_msg_id: String,
    pub content_type: String,
    pub content: String,
    pub created_at: DateTime<Utc>,
    pub room_acl_version: i64,
    pub metadata: MessageMetadata,
}

impl MessageEphemeralFrameData {
    pub fn is_valid(&self) -> bool {
        self.room_acl_version > 0
            && !self.client_msg_id.is_empty()
            && !self.content_type.is_empty()
            && self.content_type != "stream"
            && self.metadata.is_valid()
            && !self.metadata.options.is_history
    }
}

/// Exact v5 transport `message.updated` frame data (recall notification). The persisted
/// change cursor exists for updated notifications but never for created ones.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MessageUpdatedFrameData {
    pub message_id: SnowflakeId,
    pub room_id: SnowflakeId,
    pub room_seq: i64,
    pub message_version: i64,
    pub change_cursor: i64,
    pub room_acl_version: i64,
    pub recalled_at: DateTime<Utc>,
    pub recalled_by: SnowflakeId,
}

impl MessageUpdatedFrameData {
    pub fn is_valid(&self) -> bool {
        self.room_seq > 0
            && self.message_version > 0
            && self.change_cursor > 0
            && self.room_acl_version > 0
    }
}

/// Exact v5 transport `stream.chunk` data: transient online content that is
/// not itself a persisted fact. It carries no sequence/version beyond the
/// stream identity's `room_seq`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StreamChunkFrameData {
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

impl StreamChunkFrameData {
    pub fn is_valid(&self) -> bool {
        if self.room_seq <= 0
            || self.room_acl_version <= 0
            || self.client_msg_id.is_empty()
            || self.packets.len() > MAX_STREAM_CHUNK_PACKETS
            || (!self.end && self.packets.is_empty())
        {
            return false;
        }
        let mut packet_bytes = 0usize;
        for packet in &self.packets {
            let Some(next) = packet_bytes.checked_add(packet.len()) else {
                return false;
            };
            packet_bytes = next;
        }
        packet_bytes <= crate::protocol_v5::MAX_CONTENT_BYTES
    }
}

/// Exact v5 transport `stream.completed` snapshot. It is built only after the
/// final content has been committed to PostgreSQL and carries the true
/// persisted message version and change cursor.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StreamCompletedFrameData {
    pub message_id: SnowflakeId,
    pub room_id: SnowflakeId,
    pub room_seq: i64,
    pub sender_id: SnowflakeId,
    pub client_msg_id: String,
    pub message_version: i64,
    pub change_cursor: i64,
    pub room_acl_version: i64,
    pub content_type: String,
    pub content: String,
    pub created_at: DateTime<Utc>,
    pub metadata: MessageMetadata,
    pub completed_at: DateTime<Utc>,
}

impl StreamCompletedFrameData {
    pub fn is_valid(&self) -> bool {
        self.room_seq > 0
            && self.message_version > 0
            && self.change_cursor > 0
            && self.room_acl_version > 0
            && !self.client_msg_id.is_empty()
            && self.content_type == "stream"
            && self.content.len() <= crate::protocol_v5::MAX_CONTENT_BYTES
            && self.metadata.is_valid()
            && self.metadata.options.is_history
            && self.metadata.options.is_persistent
            && self.completed_at >= self.created_at
            && valid_stream_final_content(&self.content)
    }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct StreamEnvelope {
    #[serde(rename = "type")]
    kind: String,
    content: String,
    packets: Vec<String>,
    end: bool,
}

fn valid_stream_type(value: &str) -> bool {
    (1..=MAX_STREAM_TYPE_BYTES).contains(&value.len())
        && value.bytes().all(|byte| {
            byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.' | b':' | b'/' | b'+' | b'-')
        })
}

fn valid_stream_final_content(content: &str) -> bool {
    if content.len() > crate::protocol_v5::MAX_CONTENT_BYTES {
        return false;
    }
    let Ok(envelope) = serde_json::from_str::<StreamEnvelope>(content) else {
        return false;
    };
    let Ok(canonical) = serde_json::to_string(&envelope) else {
        return false;
    };
    canonical == content && envelope.end && valid_stream_type(&envelope.kind)
}

#[derive(Debug)]
pub enum ProtocolError {
    InvalidJson,
    UnsupportedVersion,
    UnsupportedType,
    InvalidFrame,
}

impl ProtocolError {
    /// Fixed, low-cardinality reason codes for warning logs. Frame payloads are
    /// never included.
    pub fn reason(&self) -> &'static str {
        match self {
            ProtocolError::InvalidJson => "invalid_json",
            ProtocolError::UnsupportedVersion => "unsupported_version",
            ProtocolError::UnsupportedType => "unsupported_type",
            ProtocolError::InvalidFrame => "invalid_frame",
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SendFrame {
    #[serde(rename = "type")]
    pub kind: String,
    pub version: u32,
    pub request_id: String,
    pub room_id: SnowflakeId,
    pub client_msg_id: String,
    pub content_type: String,
    pub content: String,
    #[serde(default)]
    pub metadata: MessageSendMetadata,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReadFrame {
    #[serde(rename = "type")]
    pub kind: String,
    pub version: u32,
    pub request_id: String,
    pub room_id: SnowflakeId,
    pub last_read_seq: i64,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PingFrame {
    #[serde(rename = "type")]
    pub kind: String,
    pub version: u32,
    #[serde(default)]
    pub request_id: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PresenceSubscriptionsFrame {
    #[serde(rename = "type")]
    pub kind: String,
    pub version: u32,
    pub request_id: String,
    #[serde(default)]
    pub subscribe_user_ids: Vec<SnowflakeId>,
    #[serde(default)]
    pub unsubscribe_user_ids: Vec<SnowflakeId>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PresenceBackgroundFrame {
    #[serde(rename = "type")]
    pub kind: String,
    pub version: u32,
    pub request_id: String,
    pub background: bool,
}

#[derive(Debug)]
pub enum ClientFrame {
    MessageSend(SendFrame),
    MessageRead(ReadFrame),
    PresenceSubscriptions(PresenceSubscriptionsFrame),
    PresenceBackground(PresenceBackgroundFrame),
    Ping(Option<String>),
}

fn safe_identifier(value: &str) -> bool {
    (1..=64).contains(&value.len())
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.' | b':' | b'-'))
}

pub fn parse_client_frame(text: &str) -> Result<ClientFrame, ProtocolError> {
    let value: Value = serde_json::from_str(text).map_err(|_| ProtocolError::InvalidJson)?;
    let object = value.as_object().ok_or(ProtocolError::InvalidFrame)?;
    let version = object
        .get("version")
        .and_then(Value::as_u64)
        .ok_or(ProtocolError::InvalidFrame)?;
    if version != PROTOCOL_VERSION as u64 {
        return Err(ProtocolError::UnsupportedVersion);
    }
    let kind = object
        .get("type")
        .and_then(Value::as_str)
        .ok_or(ProtocolError::InvalidFrame)?;
    match kind {
        "message.send" => {
            let frame: SendFrame =
                serde_json::from_value(value).map_err(|_| ProtocolError::InvalidFrame)?;
            if frame.kind != "message.send"
                || frame.version != PROTOCOL_VERSION
                || !safe_identifier(&frame.request_id)
                || !safe_identifier(&frame.client_msg_id)
            {
                return Err(ProtocolError::InvalidFrame);
            }
            Ok(ClientFrame::MessageSend(frame))
        }
        "message.read" => {
            let frame: ReadFrame =
                serde_json::from_value(value).map_err(|_| ProtocolError::InvalidFrame)?;
            if frame.kind != "message.read"
                || frame.version != PROTOCOL_VERSION
                || !safe_identifier(&frame.request_id)
            {
                return Err(ProtocolError::InvalidFrame);
            }
            Ok(ClientFrame::MessageRead(frame))
        }
        "presence.subscriptions" => {
            let frame: PresenceSubscriptionsFrame =
                serde_json::from_value(value).map_err(|_| ProtocolError::InvalidFrame)?;
            if frame.kind != "presence.subscriptions"
                || frame.version != PROTOCOL_VERSION
                || !safe_identifier(&frame.request_id)
            {
                return Err(ProtocolError::InvalidFrame);
            }
            Ok(ClientFrame::PresenceSubscriptions(frame))
        }
        "presence.background" => {
            let frame: PresenceBackgroundFrame =
                serde_json::from_value(value).map_err(|_| ProtocolError::InvalidFrame)?;
            if frame.kind != "presence.background"
                || frame.version != PROTOCOL_VERSION
                || !safe_identifier(&frame.request_id)
            {
                return Err(ProtocolError::InvalidFrame);
            }
            Ok(ClientFrame::PresenceBackground(frame))
        }
        "ping" => {
            let frame: PingFrame =
                serde_json::from_value(value).map_err(|_| ProtocolError::InvalidFrame)?;
            if frame.kind != "ping"
                || frame.version != PROTOCOL_VERSION
                || frame
                    .request_id
                    .as_deref()
                    .is_some_and(|value| !safe_identifier(value))
            {
                return Err(ProtocolError::InvalidFrame);
            }
            Ok(ClientFrame::Ping(frame.request_id))
        }
        _ => Err(ProtocolError::UnsupportedType),
    }
}

pub fn connection_ready(lease: &ConnectionLease) -> Value {
    json!({
        "type": "connection.ready",
        "version": PROTOCOL_VERSION,
        "connection_id": lease.connection_id,
        "user_id": lease.user_id,
        "server_time": Utc::now(),
    })
}

pub fn message_accepted(request_id: &str, ack: &AcceptedAck) -> Value {
    json!({
        "type": "message.accepted",
        "version": PROTOCOL_VERSION,
        "request_id": request_id,
        "client_msg_id": ack.client_msg_id,
        "message_id": ack.message_id,
        "room_id": ack.room_id,
        "created_at": ack.created_at,
        "server_time": Utc::now(),
    })
}

pub fn message_event(event_id: SnowflakeId, event_type: &str, data: &Value) -> Value {
    json!({
        "type": event_type,
        "version": PROTOCOL_VERSION,
        "event_id": event_id,
        "data": data,
    })
}

/// Builds the exact v5 frame. Invalid data is rejected
/// rather than forwarded.
pub fn message_created_frame(
    event_id: SnowflakeId,
    data: &MessageCreatedFrameData,
) -> Result<Value, &'static str> {
    if !data.is_valid() {
        return Err("invalid_frame_data");
    }
    let data = serde_json::to_value(data).map_err(|_| "invalid_frame_data")?;
    Ok(message_event(event_id, "message.created", &data))
}

/// Builds the exact v5 frame. Invalid data is rejected
/// rather than forwarded.
pub fn message_updated_frame(
    event_id: SnowflakeId,
    data: &MessageUpdatedFrameData,
) -> Result<Value, &'static str> {
    if !data.is_valid() {
        return Err("invalid_frame_data");
    }
    let data = serde_json::to_value(data).map_err(|_| "invalid_frame_data")?;
    Ok(message_event(event_id, "message.updated", &data))
}

/// Builds the exact v5 ephemeral frame. Invalid data is rejected rather than
/// forwarded; ephemeral data never gains a room_seq/message_version.
pub fn message_ephemeral_frame(
    event_id: SnowflakeId,
    data: &MessageEphemeralFrameData,
) -> Result<Value, &'static str> {
    if !data.is_valid() {
        return Err("invalid_frame_data");
    }
    let data = serde_json::to_value(data).map_err(|_| "invalid_frame_data")?;
    Ok(message_event(event_id, "message.ephemeral", &data))
}

pub fn stream_chunk_frame(
    event_id: SnowflakeId,
    data: &StreamChunkFrameData,
) -> Result<Value, &'static str> {
    if !data.is_valid() {
        return Err("invalid_frame_data");
    }
    let data = serde_json::to_value(data).map_err(|_| "invalid_frame_data")?;
    Ok(message_event(event_id, "stream.chunk", &data))
}

pub fn stream_completed_frame(
    event_id: SnowflakeId,
    data: &StreamCompletedFrameData,
) -> Result<Value, &'static str> {
    if !data.is_valid() {
        return Err("invalid_frame_data");
    }
    let data = serde_json::to_value(data).map_err(|_| "invalid_frame_data")?;
    Ok(message_event(event_id, "stream.completed", &data))
}

pub fn read_updated(request_id: &str, user_id: SnowflakeId, response: &ReadResponse) -> Value {
    json!({
        "type": "read.updated",
        "version": PROTOCOL_VERSION,
        "request_id": request_id,
        "room_id": response.room_id,
        "user_id": user_id,
        "last_read_seq": response.last_read_seq,
        "server_time": Utc::now(),
    })
}

pub fn pong(request_id: Option<&str>) -> Value {
    let mut value = json!({
        "type": "pong",
        "version": PROTOCOL_VERSION,
    });
    if let Some(request_id) = request_id {
        value["request_id"] = json!(request_id);
    }
    value
}

pub fn presence_snapshot(request_id: &str, entries: &[crate::presence::PresenceStatus]) -> Value {
    json!({
        "type": "presence.snapshot",
        "version": PROTOCOL_VERSION,
        "request_id": request_id,
        "subscriptions": entries,
        "server_time": Utc::now(),
    })
}

pub fn presence_updated(event_id: SnowflakeId, status: &crate::presence::PresenceStatus) -> Value {
    json!({
        "type": "presence.updated",
        "version": PROTOCOL_VERSION,
        "event_id": event_id,
        "data": {
            "user_id": status.user_id,
            "online_platforms": status.online_platforms,
        },
    })
}

pub fn presence_background_updated(request_id: &str, background: bool) -> Value {
    json!({
        "type": "presence.background.updated",
        "version": PROTOCOL_VERSION,
        "request_id": request_id,
        "background": background,
        "server_time": Utc::now(),
    })
}

pub fn error_frame(code: &str, message: &str, retryable: bool, request_id: Option<&str>) -> Value {
    let mut value = json!({
        "type": "error",
        "version": PROTOCOL_VERSION,
        "code": code,
        "message": message,
        "retryable": retryable,
    });
    if let Some(request_id) = request_id {
        value["request_id"] = json!(request_id);
    }
    value
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::internal::{AcceptedAck, ReadResponse};
    use crate::lease::ConnectionLease;
    use crate::message_metadata::MessageMetadata;
    use crate::protocol_v5::WS_SUBPROTOCOL;
    use axum::http::{header::SEC_WEBSOCKET_PROTOCOL, HeaderValue};
    use chrono::Utc;
    use serde_json::json;

    fn id(raw: i64) -> SnowflakeId {
        SnowflakeId::from_raw(raw).expect("positive snowflake id")
    }

    fn subprotocol_headers(values: &[&str]) -> HeaderMap {
        let mut headers = HeaderMap::new();
        for value in values {
            headers.append(
                SEC_WEBSOCKET_PROTOCOL,
                HeaderValue::from_str(value).expect("valid test header value"),
            );
        }
        headers
    }

    fn sorted_keys(value: &Value) -> Vec<&str> {
        let mut keys: Vec<&str> = value
            .as_object()
            .expect("object value")
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
        keys
    }

    #[test]
    fn client_frames_are_strict_version_five_json() {
        let room_id = "9223372036854775807";
        let send = parse_client_frame(&format!(
            r#"{{"type":"message.send","version":5,"request_id":"r1","room_id":"{room_id}","client_msg_id":"c1","content_type":"text/plain","content":"hi"}}"#
        ))
        .expect("valid send");
        match send {
            ClientFrame::MessageSend(frame) => {
                assert_eq!(frame.version, 5);
                assert_eq!(frame.room_id.to_string(), room_id);
                assert_eq!(frame.request_id, "r1");
                assert_eq!(frame.client_msg_id, "c1");
            }
            _ => panic!("expected message.send"),
        }

        let ping = parse_client_frame(r#"{"type":"ping","version":5}"#).expect("valid ping");
        assert!(matches!(ping, ClientFrame::Ping(None)));

        assert!(matches!(
            parse_client_frame("not-json"),
            Err(ProtocolError::InvalidJson)
        ));
        // A non-current version is rejected before dispatch.
        for noncurrent in [
            r#"{"type":"ping","version":6}"#,
            &format!(
                r#"{{"type":"message.send","version":6,"request_id":"r1","room_id":"{room_id}","client_msg_id":"c1","content_type":"text/plain","content":"hi"}}"#
            ),
            &format!(
                r#"{{"type":"message.read","version":6,"request_id":"r1","room_id":"{room_id}","last_read_seq":1}}"#
            ),
        ] {
            assert!(
                matches!(
                    parse_client_frame(noncurrent),
                    Err(ProtocolError::UnsupportedVersion)
                ),
                "non-current version frame must be rejected: {noncurrent}"
            );
        }
        // Server-originated frames are never accepted as client input.
        for server_frame in [
            &format!(
                r#"{{"type":"message.updated","version":5,"request_id":"r1","room_id":"{room_id}"}}"#
            ),
            &format!(r#"{{"type":"message.created","version":5,"event_id":"9007199254740993"}}"#),
        ] {
            assert!(
                matches!(
                    parse_client_frame(server_frame),
                    Err(ProtocolError::UnsupportedType)
                ),
                "server frame type must be rejected: {server_frame}"
            );
        }
        assert!(matches!(
            parse_client_frame(r#"{"type":"message.updated","version":5}"#),
            Err(ProtocolError::UnsupportedType)
        ));
        assert!(matches!(
            parse_client_frame(r#"{"type":"ping","version":5,"extra":true}"#),
            Err(ProtocolError::InvalidFrame)
        ));
        assert!(matches!(
            parse_client_frame(&format!(
                r#"{{"type":"message.read","version":5,"request_id":"bad id","room_id":"{room_id}","last_read_seq":1}}"#
            )),
            Err(ProtocolError::InvalidFrame)
        ));
    }

    #[test]
    fn v5_contract_client_vectors_parse_with_message_send_metadata() {
        let contract: Value =
            serde_json::from_str(include_str!("../../../tests/fixture/ws_v5_contract.json"))
                .expect("ws_v5_contract.json must be valid JSON");
        let frames = contract["frames"].as_array().expect("frames array");
        let client_vectors: Vec<&Value> = frames
            .iter()
            .filter(|entry| entry["direction"] == "client")
            .collect();
        assert!(client_vectors.len() >= 10);
        for vector in &client_vectors {
            let frame_id = vector["id"].as_str().expect("vector id");
            let raw = vector["frame"].to_string();
            assert!(
                parse_client_frame(&raw).is_ok(),
                "client contract vector {frame_id} must parse"
            );
        }

        let full = client_vectors
            .iter()
            .find(|entry| entry["id"] == "C-SEND-FULL")
            .expect("C-SEND-FULL vector");
        match parse_client_frame(&full["frame"].to_string()).expect("full send") {
            ClientFrame::MessageSend(frame) => {
                assert!(!frame.metadata.is_online_only);
                assert!(!frame.metadata.not_offline_push);
                assert_eq!(
                    frame.metadata.at_user_id_list,
                    vec![id(1_000_000_000_000_000_002)]
                );
                assert!(!frame.metadata.at_all);
                assert_eq!(
                    frame.metadata.attached_info,
                    r#"{"source":"ws-v5-contract"}"#
                );
                assert_eq!(frame.metadata.ex, r#"{"contract":"v5"}"#);
                let push = frame.metadata.offline_push_info.expect("push metadata");
                assert_eq!(push.title, "Contract push");
                assert_eq!(push.desc, "v5 metadata");
                assert_eq!(push.ex, r#"{"push":true}"#);
                assert_eq!(push.ios_push_sound, "default");
                assert_eq!(push.ios_badge_count, 1);
                assert_eq!(frame.metadata.client_format_version, 1);
            }
            _ => panic!("expected message.send"),
        }

        let min = client_vectors
            .iter()
            .find(|entry| entry["id"] == "C-SEND-MIN")
            .expect("C-SEND-MIN vector");
        match parse_client_frame(&min["frame"].to_string()).expect("minimal send") {
            ClientFrame::MessageSend(frame) => {
                assert_eq!(
                    frame.metadata,
                    crate::message_metadata::MessageSendMetadata::default()
                );
                assert_eq!(frame.metadata.client_format_version, 1);
            }
            _ => panic!("expected message.send"),
        }
    }

    #[test]
    fn message_send_metadata_rejects_server_fields_and_unknown_shapes() {
        let contract: Value =
            serde_json::from_str(include_str!("../../../tests/fixture/ws_v5_contract.json"))
                .expect("ws_v5_contract.json must be valid JSON");
        let original = contract["frames"]
            .as_array()
            .expect("frames array")
            .iter()
            .find(|entry| entry["id"] == "C-SEND-FULL")
            .expect("C-SEND-FULL vector")["frame"]
            .clone();

        let mut metadata_server_fields = original.clone();
        metadata_server_fields["metadata"]["sender_platform"] = json!("web");
        assert!(matches!(
            parse_client_frame(&metadata_server_fields.to_string()),
            Err(ProtocolError::InvalidFrame)
        ));
        let mut metadata_unknown = original.clone();
        metadata_unknown["metadata"]["future_field"] = json!(true);
        assert!(matches!(
            parse_client_frame(&metadata_unknown.to_string()),
            Err(ProtocolError::InvalidFrame)
        ));
        let mut metadata_null_push = original.clone();
        metadata_null_push["metadata"]["offline_push_info"] = Value::Null;
        assert!(matches!(
            parse_client_frame(&metadata_null_push.to_string()),
            Err(ProtocolError::InvalidFrame)
        ));
        let mut top_level_server_field = original;
        top_level_server_field["sender_platform"] = json!("web");
        assert!(matches!(
            parse_client_frame(&top_level_server_field.to_string()),
            Err(ProtocolError::InvalidFrame)
        ));
    }

    #[test]
    fn ws_v5_subprotocol_requires_exactly_one_exact_header() {
        assert_eq!(PROTOCOL_VERSION, 5);
        assert_eq!(WS_SUBPROTOCOL, "syncwave.ws.v5");
        assert_eq!(
            negotiate_subprotocol(&subprotocol_headers(&["syncwave.ws.v5"])),
            Some(WS_SUBPROTOCOL)
        );

        for rejected in [
            vec!["syncwave.ws.v6"],
            vec!["SYNCWAVE.WS.V5"],
            vec!["Syncwave.Ws.V5"],
            vec!["syncwave.ws.v5x"],
            vec!["syncwave.ws.v5, syncwave.ws.v5"],
            vec!["syncwave.ws.v5, syncwave.ws.v6"],
            vec!["syncwave.ws.v6, syncwave.ws.v5"],
            vec!["syncwave.ws.v5, other"],
            vec![" syncwave.ws.v5"],
            vec!["syncwave.ws.v5 "],
            vec!["syncwave.ws.v5", "syncwave.ws.v5"],
            vec!["syncwave.ws.v5", "syncwave.ws.v6"],
            vec![""],
        ] {
            assert_eq!(
                negotiate_subprotocol(&subprotocol_headers(&rejected)),
                None,
                "subprotocol header {rejected:?} must be rejected"
            );
        }
        assert_eq!(negotiate_subprotocol(&HeaderMap::new()), None);
    }

    #[test]
    fn legacy_uuid_and_non_snowflake_entity_ids_are_rejected() {
        for room_id in [
            "01a27d62-7daf-7c73-ab5f-6c8e4709ac11",
            "0",
            "01",
            "-1",
            "9223372036854775808",
            "1000000000000000001x",
        ] {
            let send = format!(
                r#"{{"type":"message.send","version":5,"request_id":"r1","room_id":"{room_id}","client_msg_id":"c1","content_type":"text/plain","content":"hi"}}"#
            );
            assert!(
                matches!(parse_client_frame(&send), Err(ProtocolError::InvalidFrame)),
                "message.send room_id {room_id}"
            );
            let read = format!(
                r#"{{"type":"message.read","version":5,"request_id":"r1","room_id":"{room_id}","last_read_seq":1}}"#
            );
            assert!(
                matches!(parse_client_frame(&read), Err(ProtocolError::InvalidFrame)),
                "message.read room_id {room_id}"
            );
        }

        let numeric = r#"{"type":"message.send","version":5,"request_id":"r1","room_id":1000000000000000001,"client_msg_id":"c1","content_type":"text/plain","content":"hi"}"#;
        assert!(matches!(
            parse_client_frame(numeric),
            Err(ProtocolError::InvalidFrame)
        ));
    }

    #[test]
    fn accepted_and_event_frames_use_version_five_decimal_string_ids() {
        let message_id = id(9_007_199_254_740_993);
        let room_id = id(1_000_000_000_000_000_003);
        let user_id = id(1_000_000_000_000_000_005);
        let now = Utc::now();
        let frame = message_accepted(
            "r1",
            &AcceptedAck {
                message_id,
                room_id,
                client_msg_id: "c1".into(),
                created_at: now,
            },
        );
        assert_eq!(frame["type"], "message.accepted");
        assert_eq!(frame["version"], 5);
        assert_eq!(frame["request_id"], "r1");
        assert_eq!(frame["message_id"], json!(message_id.to_string()));
        assert_eq!(frame["room_id"], json!(room_id.to_string()));
        assert_eq!(frame["created_at"], json!(now));
        assert!(frame.get("room_seq").is_none());
        assert!(frame.get("server_time").is_some());
        assert_eq!(
            sorted_keys(&frame),
            vec![
                "client_msg_id",
                "created_at",
                "message_id",
                "request_id",
                "room_id",
                "server_time",
                "type",
                "version",
            ]
        );

        let read = read_updated(
            "r2",
            user_id,
            &ReadResponse {
                room_id,
                last_read_seq: 7,
            },
        );
        assert_eq!(read["version"], 5);
        assert_eq!(read["user_id"], json!(user_id.to_string()));
        assert_eq!(read["room_id"], json!(room_id.to_string()));

        let event_id = id(9_223_372_036_854_775_000);
        let event = message_event(
            event_id,
            "message.updated",
            &json!({ "room_id": room_id.to_string(), "message_id": message_id.to_string() }),
        );
        assert_eq!(event["version"], 5);
        assert_eq!(event["event_id"], json!(event_id.to_string()));
        assert_eq!(event["data"]["message_id"], json!(message_id.to_string()));
    }

    #[test]
    fn message_created_frame_has_exact_transport_fields_without_change_cursor() {
        let event_id = id(9_223_372_036_854_775_000);
        let message_id = id(9_007_199_254_740_993);
        let room_id = id(9_007_199_254_740_995);
        let sender_id = id(9_007_199_254_740_997);
        let now = Utc::now();
        let data = MessageCreatedFrameData {
            message_id,
            room_id,
            room_seq: 9,
            sender_id,
            client_msg_id: "c1".into(),
            message_version: 1,
            content_type: "file".into(),
            content: "{\"file_id\":\"9007199254740999\"}".into(),
            created_at: now,
            room_acl_version: 3,
            metadata: MessageMetadata::default(),
        };
        let frame = message_created_frame(event_id, &data).expect("valid created frame");
        assert_eq!(frame["type"], "message.created");
        assert_eq!(frame["version"], 5);
        assert_eq!(frame["event_id"], json!(event_id.to_string()));
        assert_eq!(
            sorted_keys(&frame),
            vec!["data", "event_id", "type", "version"]
        );
        assert_eq!(
            sorted_keys(&frame["data"]),
            vec![
                "client_msg_id",
                "content",
                "content_type",
                "created_at",
                "message_id",
                "message_version",
                "metadata",
                "room_acl_version",
                "room_id",
                "room_seq",
                "sender_id",
            ]
        );
        assert!(frame["data"].get("change_cursor").is_none());
        assert!(frame["data"].get("request_hash").is_none());
        assert!(frame["data"].get("sender_membership_epoch").is_none());
        assert_eq!(frame["data"]["content_type"], "file");
        assert_eq!(
            frame["data"]["content"],
            "{\"file_id\":\"9007199254740999\"}"
        );
        assert!(frame["data"].get("file").is_none());
        assert!(frame["data"].get("url").is_none());

        // Strict shape: extra or missing fields are rejected, including the old
        // change_cursor that only persisted room_events may provide.
        let mut with_cursor = serde_json::to_value(&data).expect("encode created data");
        with_cursor["change_cursor"] = json!(4);
        assert!(serde_json::from_value::<MessageCreatedFrameData>(with_cursor).is_err());
        let mut missing = serde_json::to_value(&data).expect("encode created data");
        missing
            .as_object_mut()
            .expect("object")
            .remove("room_acl_version");
        assert!(serde_json::from_value::<MessageCreatedFrameData>(missing).is_err());

        let mut invalid = data;
        invalid.room_seq = 0;
        assert_eq!(
            message_created_frame(event_id, &invalid),
            Err("invalid_frame_data")
        );
        let mut typing = invalid;
        typing.room_seq = 9;
        typing.content_type = "typing".into();
        assert_eq!(
            message_created_frame(event_id, &typing),
            Err("invalid_frame_data")
        );
        let mut ephemeral_metadata = typing;
        ephemeral_metadata.content_type = "text/plain".into();
        ephemeral_metadata.metadata.options.is_history = false;
        ephemeral_metadata.metadata.options.is_persistent = false;
        assert_eq!(
            message_created_frame(event_id, &ephemeral_metadata),
            Err("invalid_frame_data")
        );
    }

    #[test]
    fn message_ephemeral_frame_has_exact_transport_fields_without_sequence_or_version() {
        let event_id = id(9_223_372_036_854_775_004);
        let message_id = id(9_007_199_254_740_993);
        let room_id = id(9_007_199_254_740_995);
        let sender_id = id(9_007_199_254_740_997);
        let now = Utc::now();
        let mut metadata = MessageMetadata::default();
        metadata.options.is_history = false;
        metadata.options.is_persistent = false;
        metadata.options.is_offline_push = false;
        metadata.options.is_unread_count = false;
        metadata.options.is_conversation_update = false;
        metadata.options.is_sender_sync = false;
        metadata.options.is_sender_conversation_update = false;
        let data = MessageEphemeralFrameData {
            message_id,
            room_id,
            sender_id,
            client_msg_id: "typing-1".into(),
            content_type: "typing".into(),
            content: "{}".into(),
            created_at: now,
            room_acl_version: 3,
            metadata,
        };
        let frame = message_ephemeral_frame(event_id, &data).expect("valid ephemeral frame");
        assert_eq!(frame["type"], "message.ephemeral");
        assert_eq!(frame["version"], 5);
        assert_eq!(frame["event_id"], json!(event_id.to_string()));
        assert_eq!(
            sorted_keys(&frame),
            vec!["data", "event_id", "type", "version"]
        );
        assert_eq!(
            sorted_keys(&frame["data"]),
            vec![
                "client_msg_id",
                "content",
                "content_type",
                "created_at",
                "message_id",
                "metadata",
                "room_acl_version",
                "room_id",
                "sender_id",
            ]
        );
        for forbidden in ["room_seq", "message_version", "change_cursor"] {
            assert!(
                frame["data"].get(forbidden).is_none(),
                "ephemeral frames must not carry {forbidden}"
            );
        }
        assert_eq!(frame["data"]["content_type"], "typing");
        assert_eq!(frame["data"]["metadata"]["options"]["is_history"], false);

        let mut with_seq = serde_json::to_value(&data).expect("encode ephemeral data");
        with_seq["room_seq"] = json!(1);
        assert!(serde_json::from_value::<MessageEphemeralFrameData>(with_seq).is_err());
        let mut missing = serde_json::to_value(&data).expect("encode ephemeral data");
        missing.as_object_mut().expect("object").remove("metadata");
        assert!(serde_json::from_value::<MessageEphemeralFrameData>(missing).is_err());

        let mut history = data.clone();
        history.metadata.options.is_history = true;
        assert_eq!(
            message_ephemeral_frame(event_id, &history),
            Err("invalid_frame_data")
        );
        let mut stream = data;
        stream.content_type = "stream".into();
        assert_eq!(
            message_ephemeral_frame(event_id, &stream),
            Err("invalid_frame_data")
        );
    }

    #[test]
    fn message_updated_frame_keeps_change_cursor_and_rejects_extra_content() {
        let event_id = id(9_223_372_036_854_760_000);
        let message_id = id(9_007_199_254_740_993);
        let room_id = id(9_007_199_254_740_995);
        let recalled_by = id(9_007_199_254_740_997);
        let now = Utc::now();
        let data = MessageUpdatedFrameData {
            message_id,
            room_id,
            room_seq: 9,
            message_version: 2,
            change_cursor: 5,
            room_acl_version: 3,
            recalled_at: now,
            recalled_by,
        };
        let frame = message_updated_frame(event_id, &data).expect("valid updated frame");
        assert_eq!(frame["type"], "message.updated");
        assert_eq!(frame["version"], 5);
        assert_eq!(
            sorted_keys(&frame["data"]),
            vec![
                "change_cursor",
                "message_id",
                "message_version",
                "recalled_at",
                "recalled_by",
                "room_acl_version",
                "room_id",
                "room_seq",
            ]
        );
        assert_eq!(frame["data"]["change_cursor"], 5);
        assert!(frame["data"].get("content").is_none());
        assert!(frame["data"].get("sender_id").is_none());

        let mut with_content = serde_json::to_value(&data).expect("encode updated data");
        with_content["content"] = json!("leaked body");
        assert!(serde_json::from_value::<MessageUpdatedFrameData>(with_content).is_err());
        let mut missing = serde_json::to_value(&data).expect("encode updated data");
        missing
            .as_object_mut()
            .expect("object")
            .remove("recalled_by");
        assert!(serde_json::from_value::<MessageUpdatedFrameData>(missing).is_err());

        let mut invalid = data;
        invalid.change_cursor = 0;
        assert_eq!(
            message_updated_frame(event_id, &invalid),
            Err("invalid_frame_data")
        );
    }

    #[test]
    fn file_message_frames_are_forwarded_as_opaque_v5_payloads() {
        let event_id = id(9_223_372_036_854_775_000);
        let data = json!({
            "room_id": "9007199254740993",
            "message_id": "9007199254740995",
            "room_seq": 9,
            "room_acl_version": 3,
            "content_type": "image",
            "content": "{\"file_id\":\"9007199254740999\"}",
        });
        let event = message_event(event_id, "message.created", &data);
        assert_eq!(event["version"], 5);
        assert_eq!(event["data"], data);
        assert_eq!(event["data"]["content_type"], "image");
        assert_eq!(
            event["data"]["content"],
            "{\"file_id\":\"9007199254740999\"}"
        );
        assert!(event["data"].get("file").is_none());
        assert!(event["data"].get("url").is_none());
    }

    #[test]
    fn client_file_send_frames_are_parsed_without_parsing_or_rewriting_content() {
        let content = r#"{ "file_id": "9007199254740999" }"#;
        let send = json!({
            "type": "message.send",
            "version": 5,
            "request_id": "r1",
            "room_id": "9223372036854775807",
            "client_msg_id": "c1",
            "content_type": "image",
            "content": content,
        });
        let send = serde_json::to_string(&send).expect("encode image frame");
        match parse_client_frame(&send).expect("structurally valid image frame") {
            ClientFrame::MessageSend(frame) => {
                assert_eq!(frame.version, 5);
                assert_eq!(frame.content_type, "image");
                // Gateway never normalizes or validates file content; the
                // bytes (including spacing) are forwarded as-is.
                assert_eq!(frame.content, content);
            }
            _ => panic!("expected message.send"),
        }
    }

    #[test]
    fn connection_ready_carries_snowflake_ids() {
        let connection_id = id(9_223_372_036_854_775_001);
        let user_id = id(9_007_199_254_740_993);
        let device_id = id(9_007_199_254_740_995);
        let session_id = id(9_007_199_254_740_997);
        let lease = ConnectionLease {
            connection_id,
            user_id,
            device_id,
            session_id,
            node_id: "node-a".into(),
            node_generation: id(9_223_372_036_854_775_002),
            platform: "win32".into(),
            background: false,
        };
        let frame = connection_ready(&lease);
        assert_eq!(frame["type"], "connection.ready");
        assert_eq!(frame["version"], 5);
        assert_eq!(frame["connection_id"], json!(connection_id.to_string()));
        assert_eq!(frame["user_id"], json!(user_id.to_string()));
        assert!(frame["connection_id"].is_string());
        assert!(frame["user_id"].is_string());
        assert_eq!(
            sorted_keys(&frame),
            vec!["connection_id", "server_time", "type", "user_id", "version",]
        );
    }

    #[test]
    fn presence_frames_are_strict_and_match_frozen_shapes() {
        let a = id(1_000_000_000_000_000_002);
        let b = id(1_000_000_000_000_000_021);
        let sub = parse_client_frame(&format!(
            r#"{{"type":"presence.subscriptions","version":5,"request_id":"req-sub","subscribe_user_ids":["{a}","{b}"],"unsubscribe_user_ids":["{a}"]}}"#
        ))
        .expect("valid presence subscription frame");
        match sub {
            ClientFrame::PresenceSubscriptions(frame) => {
                assert_eq!(frame.version, 5);
                assert_eq!(frame.request_id, "req-sub");
                assert_eq!(frame.subscribe_user_ids, vec![a, b]);
                assert_eq!(frame.unsubscribe_user_ids, vec![a]);
            }
            _ => panic!("expected presence.subscriptions"),
        }
        let read = parse_client_frame(
            r#"{"type":"presence.subscriptions","version":5,"request_id":"req-read"}"#,
        )
        .expect("pure read frame");
        match read {
            ClientFrame::PresenceSubscriptions(frame) => {
                assert!(frame.subscribe_user_ids.is_empty());
                assert!(frame.unsubscribe_user_ids.is_empty());
            }
            _ => panic!("expected presence.subscriptions read"),
        }
        let background = parse_client_frame(
            r#"{"type":"presence.background","version":5,"request_id":"req-bg","background":true}"#,
        )
        .expect("valid background frame");
        match background {
            ClientFrame::PresenceBackground(frame) => {
                assert_eq!(frame.request_id, "req-bg");
                assert!(frame.background);
            }
            _ => panic!("expected presence.background"),
        }

        for invalid in [
            r#"{"type":"presence.subscriptions","version":5,"request_id":"r","subscribe_user_ids":null}"#,
            r#"{"type":"presence.subscriptions","version":5,"request_id":"r","subscribe_user_ids":"nope"}"#,
            r#"{"type":"presence.subscriptions","version":5,"request_id":"r","subscribe_user_ids":["00000000-0000-0000-0000-000000001001"]}"#,
            r#"{"type":"presence.subscriptions","version":5,"subscribe_user_ids":["1000000000000000002"]}"#,
            r#"{"type":"presence.subscriptions","version":5,"request_id":"r","extra":true}"#,
            r#"{"type":"presence.background","version":5,"request_id":"r","background":"true"}"#,
            r#"{"type":"presence.background","version":5,"request_id":"r"}"#,
            r#"{"type":"presence.background","version":5,"request_id":"r","background":true,"user_id":"1000000000000000002"}"#,
        ] {
            assert!(
                matches!(
                    parse_client_frame(invalid),
                    Err(ProtocolError::InvalidFrame)
                ),
                "invalid presence frame must be rejected: {invalid}"
            );
        }

        let duplicate = parse_client_frame(&format!(
            r#"{{"type":"presence.subscriptions","version":5,"request_id":"r","subscribe_user_ids":["{a}","{a}"]}}"#
        ))
        .expect("duplicate semantic error is decided after structural parsing");
        assert!(matches!(duplicate, ClientFrame::PresenceSubscriptions(_)));

        let status = crate::presence::PresenceStatus {
            user_id: a,
            online_platforms: vec!["web".into(), "win32".into()],
        };
        let updated = presence_updated(id(9_223_372_036_854_775_001), &status);
        assert_eq!(
            sorted_keys(&updated),
            vec!["data", "event_id", "type", "version"]
        );
        assert_eq!(updated["type"], "presence.updated");
        assert_eq!(updated["version"], 5);
        assert_eq!(updated["event_id"], "9223372036854775001");
        assert_eq!(
            sorted_keys(&updated["data"]),
            vec!["online_platforms", "user_id"]
        );
        assert_eq!(updated["data"]["user_id"], a.to_string());
        assert_eq!(updated["data"]["online_platforms"], json!(["web", "win32"]));

        let snapshot = presence_snapshot("req-sub", &[status]);
        assert_eq!(
            sorted_keys(&snapshot),
            vec![
                "request_id",
                "server_time",
                "subscriptions",
                "type",
                "version"
            ]
        );
        assert_eq!(snapshot["type"], "presence.snapshot");
        assert_eq!(snapshot["request_id"], "req-sub");
        assert_eq!(snapshot["subscriptions"][0]["user_id"], a.to_string());
        assert_eq!(
            snapshot["subscriptions"][0]["online_platforms"],
            json!(["web", "win32"])
        );
        assert!(snapshot["server_time"].is_string());

        let background = presence_background_updated("req-bg", true);
        assert_eq!(
            sorted_keys(&background),
            vec!["background", "request_id", "server_time", "type", "version"]
        );
        assert_eq!(background["type"], "presence.background.updated");
        assert_eq!(background["background"], true);
        assert_eq!(background["request_id"], "req-bg");
    }

    #[test]
    fn protocol_errors_and_pong_have_stable_shapes() {
        let error = error_frame("message_conflict", "conflict", false, Some("r1"));
        assert_eq!(
            error,
            json!({
                "type": "error",
                "version": 5,
                "code": "message_conflict",
                "message": "conflict",
                "retryable": false,
                "request_id": "r1",
            })
        );
        assert_eq!(pong(Some("r2"))["request_id"], "r2");
        assert_eq!(pong(Some("r2"))["version"], 5);
        assert!(pong(None).get("request_id").is_none());
    }

    #[test]
    fn protocol_error_reasons_are_fixed_low_cardinality_codes() {
        assert_eq!(ProtocolError::InvalidJson.reason(), "invalid_json");
        assert_eq!(
            ProtocolError::UnsupportedVersion.reason(),
            "unsupported_version"
        );
        assert_eq!(ProtocolError::UnsupportedType.reason(), "unsupported_type");
        assert_eq!(ProtocolError::InvalidFrame.reason(), "invalid_frame");
    }

    #[test]
    fn stream_chunk_frame_has_exact_fields_and_enforces_packet_limits() {
        let event_id = id(9_223_372_036_854_775_010);
        let data = StreamChunkFrameData {
            message_id: id(9_007_199_254_740_993),
            room_id: id(9_007_199_254_740_995),
            room_seq: 43,
            sender_id: id(9_007_199_254_740_997),
            client_msg_id: "stream-1".into(),
            start_index: 2,
            packets: vec!["a".into(), "b".into()],
            end: false,
            room_acl_version: 3,
        };
        let frame = stream_chunk_frame(event_id, &data).expect("valid chunk frame");
        assert_eq!(frame["type"], "stream.chunk");
        assert_eq!(frame["version"], 5);
        assert_eq!(
            sorted_keys(&frame),
            vec!["data", "event_id", "type", "version"]
        );
        assert_eq!(
            sorted_keys(&frame["data"]),
            vec![
                "client_msg_id",
                "end",
                "message_id",
                "packets",
                "room_acl_version",
                "room_id",
                "room_seq",
                "sender_id",
                "start_index",
            ]
        );
        assert_eq!(frame["data"]["start_index"], 2);
        assert_eq!(frame["data"]["packets"], json!(["a", "b"]));
        assert!(frame["data"].get("metadata").is_none());
        assert!(frame["data"].get("message_version").is_none());

        let mut empty_open = data.clone();
        empty_open.packets.clear();
        assert_eq!(
            stream_chunk_frame(event_id, &empty_open),
            Err("invalid_frame_data")
        );
        let mut too_many = data.clone();
        too_many.packets = vec!["x".into(); MAX_STREAM_CHUNK_PACKETS + 1];
        assert_eq!(
            stream_chunk_frame(event_id, &too_many),
            Err("invalid_frame_data")
        );
        let mut too_large = data;
        too_large.packets = vec!["x".repeat(crate::protocol_v5::MAX_CONTENT_BYTES + 1)];
        assert_eq!(
            stream_chunk_frame(event_id, &too_large),
            Err("invalid_frame_data")
        );
    }

    #[test]
    fn stream_completed_frame_requires_final_content_and_history_metadata() {
        let event_id = id(9_223_372_036_854_775_011);
        let created_at = Utc::now();
        let data = StreamCompletedFrameData {
            message_id: id(9_007_199_254_740_993),
            room_id: id(9_007_199_254_740_995),
            room_seq: 43,
            sender_id: id(9_007_199_254_740_997),
            client_msg_id: "stream-1".into(),
            message_version: 2,
            change_cursor: 102,
            room_acl_version: 3,
            content_type: "stream".into(),
            content:
                "{\"type\":\"markdown\",\"content\":\"\",\"packets\":[\"a\",\"b\"],\"end\":true}"
                    .into(),
            created_at,
            metadata: MessageMetadata::default(),
            completed_at: created_at + chrono::Duration::seconds(4),
        };
        let frame = stream_completed_frame(event_id, &data).expect("valid completed frame");
        assert_eq!(frame["type"], "stream.completed");
        assert_eq!(frame["version"], 5);
        assert_eq!(
            sorted_keys(&frame["data"]),
            vec![
                "change_cursor",
                "client_msg_id",
                "completed_at",
                "content",
                "content_type",
                "created_at",
                "message_id",
                "message_version",
                "metadata",
                "room_acl_version",
                "room_id",
                "room_seq",
                "sender_id",
            ]
        );
        assert_eq!(frame["data"]["message_version"], 2);
        assert_eq!(frame["data"]["change_cursor"], 102);
        assert_eq!(frame["data"]["metadata"]["options"]["is_history"], true);

        let mut non_final = data.clone();
        non_final.content =
            "{\"type\":\"markdown\",\"content\":\"\",\"packets\":[],\"end\":false}".into();
        assert_eq!(
            stream_completed_frame(event_id, &non_final),
            Err("invalid_frame_data")
        );
        let mut non_canonical = data.clone();
        non_canonical.content = non_canonical.content.replace(',', ", ");
        assert_eq!(
            stream_completed_frame(event_id, &non_canonical),
            Err("invalid_frame_data")
        );
        let mut wrong_type = data.clone();
        wrong_type.content_type = "text/plain".into();
        assert_eq!(
            stream_completed_frame(event_id, &wrong_type),
            Err("invalid_frame_data")
        );
        let mut bad_metadata = data.clone();
        bad_metadata.metadata.options.is_history = false;
        bad_metadata.metadata.options.is_persistent = false;
        assert_eq!(
            stream_completed_frame(event_id, &bad_metadata),
            Err("invalid_frame_data")
        );
        let mut reversed = data;
        reversed.completed_at = created_at - chrono::Duration::seconds(1);
        assert_eq!(
            stream_completed_frame(event_id, &reversed),
            Err("invalid_frame_data")
        );
    }
}
