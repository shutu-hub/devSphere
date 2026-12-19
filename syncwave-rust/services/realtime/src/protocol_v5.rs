//! Frozen WS v5 contract primitives.
//!
//! This module owns the v5 handshake gate and version-envelope validation used
//! by the Gateway and the frame protocol. Full per-frame v5 field/metadata
//! dispatch lives in `protocol.rs`: client `message.send` metadata/platform,
//! server message frames, and presence frames are validated there.
//!
//! Contract: `docs/engineering/openim-ws-v5-protocol-contract.md`
//! Vectors: `tests/fixture/ws_v5_contract.json`

use axum::http::{header::SEC_WEBSOCKET_PROTOCOL, HeaderMap};
use serde_json::Value;

pub const PROTOCOL_VERSION: u32 = 5;
pub const WS_SUBPROTOCOL: &str = "syncwave.ws.v5";
pub const MAX_FRAME_BYTES: usize = 524_288;
pub const MAX_CONTENT_BYTES: usize = 65_536;

/// Exact WebSocket subprotocol negotiation for v5.
///
/// Only a single `Sec-WebSocket-Protocol: syncwave.ws.v5` header is accepted.
/// Missing headers, duplicate headers, comma-separated lists, case variants,
/// whitespace variants, non-current protocols and unknown protocols are
/// rejected without echoing any protocol.
pub fn negotiate_subprotocol(headers: &HeaderMap) -> Option<&'static str> {
    let mut values = headers.get_all(SEC_WEBSOCKET_PROTOCOL).iter();
    let value = values.next()?;
    if values.next().is_some() {
        return None;
    }
    (value.as_bytes() == WS_SUBPROTOCOL.as_bytes()).then_some(WS_SUBPROTOCOL)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnvelopeError {
    TooLarge,
    InvalidJson,
    InvalidFrame,
    UnsupportedVersion,
}

impl EnvelopeError {
    /// Fixed, low-cardinality reason codes for logs and contract evidence.
    pub fn reason(self) -> &'static str {
        match self {
            EnvelopeError::TooLarge => "frame_too_large",
            EnvelopeError::InvalidJson => "invalid_json",
            EnvelopeError::InvalidFrame => "invalid_frame",
            EnvelopeError::UnsupportedVersion => "unsupported_version",
        }
    }
}

/// Validate the version/type envelope for any v5 frame (client or server).
///
/// Full per-frame schema validation is intentionally delegated to the frame
/// dispatch work; this gate covers the contract's version negotiation and current
/// version boundary. A text frame larger than [`MAX_FRAME_BYTES`] is rejected
/// before parsing.
pub fn validate_frame_envelope(text: &str) -> Result<(), EnvelopeError> {
    if text.len() > MAX_FRAME_BYTES {
        return Err(EnvelopeError::TooLarge);
    }
    let value: Value = serde_json::from_str(text).map_err(|_| EnvelopeError::InvalidJson)?;
    let object = value.as_object().ok_or(EnvelopeError::InvalidFrame)?;
    let version = object
        .get("version")
        .and_then(Value::as_u64)
        .ok_or(EnvelopeError::InvalidFrame)?;
    if version != PROTOCOL_VERSION as u64 {
        return Err(EnvelopeError::UnsupportedVersion);
    }
    match object.get("type").and_then(Value::as_str) {
        Some(_) => Ok(()),
        None => Err(EnvelopeError::InvalidFrame),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;
    use std::collections::BTreeSet;

    const CONTRACT: &str = include_str!("../../../tests/fixture/ws_v5_contract.json");
    const CLIENT_METADATA_KEYS: &[&str] = &[
        "is_online_only",
        "not_offline_push",
        "at_user_id_list",
        "at_all",
        "attached_info",
        "ex",
        "offline_push_info",
        "client_format_version",
    ];
    const EVENT_METADATA_KEYS: &[&str] = &[
        "sender_platform",
        "options",
        "at_user_id_list",
        "at_all",
        "attached_info",
        "ex",
        "offline_push_info",
        "client_format_version",
    ];
    const OPTION_KEYS: &[&str] = &[
        "is_not_notification",
        "is_send_msg",
        "is_history",
        "is_persistent",
        "is_offline_push",
        "is_unread_count",
        "is_conversation_update",
        "is_sender_sync",
        "is_not_private",
        "is_sender_conversation_update",
        "is_reaction_from_cache",
    ];
    const COVERAGE_VALUES: &[&str] = &["ws", "sync", "http", "service", "ui"];

    fn contract() -> Value {
        serde_json::from_str(CONTRACT).expect("ws_v5_contract.json must be valid JSON")
    }

    fn string_field<'a>(value: &'a Value, key: &str) -> &'a str {
        value
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or_else(|| panic!("missing string field {key}"))
    }

    fn header_map(values: &[String]) -> HeaderMap {
        let mut headers = HeaderMap::new();
        for value in values {
            headers.append(
                SEC_WEBSOCKET_PROTOCOL,
                HeaderValue::from_str(value).expect("test header value must be valid"),
            );
        }
        headers
    }

    fn key_set(value: &Value) -> BTreeSet<String> {
        value
            .as_object()
            .expect("expected JSON object")
            .keys()
            .cloned()
            .collect()
    }

    fn expected_keys(keys: &[&str]) -> BTreeSet<String> {
        keys.iter().map(|key| (*key).to_owned()).collect()
    }

    #[test]
    fn protocol_constants_are_frozen_for_v5() {
        assert_eq!(PROTOCOL_VERSION, 5);
        assert_eq!(WS_SUBPROTOCOL, "syncwave.ws.v5");
        assert_eq!(MAX_FRAME_BYTES, 524_288);
        assert_eq!(MAX_CONTENT_BYTES, 65_536);
        assert_eq!(
            EnvelopeError::UnsupportedVersion.reason(),
            "unsupported_version"
        );
        assert_eq!(EnvelopeError::TooLarge.reason(), "frame_too_large");
    }

    #[test]
    fn v5_subprotocol_requires_exact_single_header() {
        let contract = contract();
        let cases = contract["subprotocol_cases"]
            .as_array()
            .expect("subprotocol_cases must be an array");
        assert!(!cases.is_empty());
        let mut saw_v5_accept = false;
        let mut saw_reject = false;

        for case in cases {
            let id = string_field(case, "id");
            let headers = case["headers"]
                .as_array()
                .expect("headers must be an array")
                .iter()
                .map(|header| {
                    header
                        .as_str()
                        .expect("header value must be a string")
                        .to_owned()
                })
                .collect::<Vec<_>>();
            let negotiated = negotiate_subprotocol(&header_map(&headers));
            match string_field(case, "expected") {
                "accept" => {
                    assert_eq!(negotiated, Some(WS_SUBPROTOCOL), "case {id}");
                    if headers == ["syncwave.ws.v5".to_owned()] {
                        saw_v5_accept = true;
                    }
                }
                "reject" => {
                    assert_eq!(negotiated, None, "case {id}");
                    saw_reject = true;
                }
                other => panic!("unknown expected value {other} for case {id}"),
            }
        }

        assert!(
            saw_v5_accept,
            "the contract must contain an exact v5 handshake"
        );
        assert!(saw_reject, "the contract must contain a rejected handshake");
    }

    #[test]
    fn v5_envelope_accepts_contract_frames_and_rejects_noncurrent_versions() {
        let contract = contract();
        let frames = contract["frames"]
            .as_array()
            .expect("frames must be an array");
        assert!(!frames.is_empty());
        for case in frames {
            let id = string_field(case, "id");
            let frame = &case["frame"];
            assert_eq!(frame["version"], 5, "case {id}");
            let text = serde_json::to_string(frame).expect("serialize frame");
            assert_eq!(validate_frame_envelope(&text), Ok(()), "case {id}");
        }

        assert_eq!(
            validate_frame_envelope(r#"{"type":"ping","version":6}"#),
            Err(EnvelopeError::UnsupportedVersion)
        );
        assert_eq!(
            validate_frame_envelope(r#"{"type":"ping","version":"5"}"#),
            Err(EnvelopeError::InvalidFrame)
        );
        assert_eq!(
            validate_frame_envelope(r#"{"version":5}"#),
            Err(EnvelopeError::InvalidFrame)
        );
        assert_eq!(
            validate_frame_envelope("not-json"),
            Err(EnvelopeError::InvalidJson)
        );
        assert_eq!(
            validate_frame_envelope("[]"),
            Err(EnvelopeError::InvalidFrame)
        );
        let oversized = "x".repeat(MAX_FRAME_BYTES + 1);
        assert_eq!(
            validate_frame_envelope(&oversized),
            Err(EnvelopeError::TooLarge)
        );
    }

    #[test]
    fn frozen_v5_message_frames_decode_with_realtime_transport_types() {
        let contract = contract();
        let mut saw_created = false;
        let mut saw_ephemeral = false;
        let mut saw_updated = false;
        let mut saw_stream_chunk = false;
        let mut saw_stream_completed = false;
        for case in contract["frames"]
            .as_array()
            .expect("frames must be an array")
        {
            let id = string_field(case, "id");
            let frame = &case["frame"];
            let data = frame["data"].clone();
            match frame["type"].as_str().expect("frame type") {
                "message.created" => {
                    let parsed =
                        serde_json::from_value::<crate::protocol::MessageCreatedFrameData>(data)
                            .unwrap_or_else(|_| panic!("created frame {id} must decode"));
                    assert!(parsed.is_valid(), "created frame {id} must validate");
                    saw_created = true;
                }
                "message.ephemeral" => {
                    let parsed =
                        serde_json::from_value::<crate::protocol::MessageEphemeralFrameData>(data)
                            .unwrap_or_else(|_| panic!("ephemeral frame {id} must decode"));
                    assert!(parsed.is_valid(), "ephemeral frame {id} must validate");
                    saw_ephemeral = true;
                }
                "message.updated" => {
                    let parsed =
                        serde_json::from_value::<crate::protocol::MessageUpdatedFrameData>(data)
                            .unwrap_or_else(|_| panic!("updated frame {id} must decode"));
                    assert!(parsed.is_valid(), "updated frame {id} must validate");
                    saw_updated = true;
                }
                "stream.chunk" => {
                    let parsed =
                        serde_json::from_value::<crate::protocol::StreamChunkFrameData>(data)
                            .unwrap_or_else(|_| panic!("stream chunk frame {id} must decode"));
                    assert!(parsed.is_valid(), "stream chunk frame {id} must validate");
                    saw_stream_chunk = true;
                }
                "stream.completed" => {
                    let parsed =
                        serde_json::from_value::<crate::protocol::StreamCompletedFrameData>(data)
                            .unwrap_or_else(|_| panic!("stream completed frame {id} must decode"));
                    assert!(
                        parsed.is_valid(),
                        "stream completed frame {id} must validate"
                    );
                    saw_stream_completed = true;
                }
                _ => {}
            }
        }
        assert!(saw_created, "contract must include a created frame");
        assert!(
            saw_ephemeral,
            "contract must include ephemeral message frames"
        );
        assert!(saw_updated, "contract must include an updated frame");
        assert!(
            saw_stream_chunk,
            "contract must include stream chunk frames"
        );
        assert!(
            saw_stream_completed,
            "contract must include a stream completed frame"
        );
    }

    #[test]
    fn contract_vectors_cover_frame_types_and_reference_valid_ids() {
        let contract = contract();
        assert_eq!(string_field(&contract, "protocol"), WS_SUBPROTOCOL);

        let mut ids = BTreeSet::new();
        for section in ["subprotocol_cases", "frames"] {
            for case in contract[section]
                .as_array()
                .unwrap_or_else(|| panic!("{section} must be an array"))
            {
                let id = string_field(case, "id").to_owned();
                assert!(ids.insert(id.clone()), "duplicate vector id {id}");
            }
        }

        let mut frame_types = BTreeSet::new();
        for entry in contract["frame_types"]
            .as_array()
            .expect("frame_types must be an array")
        {
            let direction = string_field(entry, "direction").to_owned();
            let kind = string_field(entry, "type").to_owned();
            assert!(
                frame_types.insert((direction, kind)),
                "duplicate frame_types entry"
            );
        }

        let mut seen_frame_types = BTreeSet::new();
        for case in contract["frames"]
            .as_array()
            .expect("frames must be an array")
        {
            let id = string_field(case, "id");
            assert_eq!(string_field(case, "expected"), "accept", "case {id}");
            let frame = &case["frame"];
            assert_eq!(frame["version"], 5, "case {id}");
            let direction = string_field(case, "direction").to_owned();
            let kind = string_field(frame, "type").to_owned();
            assert!(
                frame_types.contains(&(direction.clone(), kind.clone())),
                "undeclared frame type {direction}/{kind} in case {id}"
            );
            let _ = seen_frame_types.insert((direction, kind.clone()));

            match kind.as_str() {
                "message.created" | "message.ephemeral" | "stream.completed" => {
                    let metadata = frame
                        .get("data")
                        .and_then(|data| data.get("metadata"))
                        .unwrap_or_else(|| panic!("case {id} must carry event metadata"));
                    assert_eq!(
                        key_set(metadata),
                        expected_keys(EVENT_METADATA_KEYS),
                        "event metadata fields for case {id}"
                    );
                    let options = metadata
                        .get("options")
                        .unwrap_or_else(|| panic!("case {id} must carry effective options"));
                    assert_eq!(
                        key_set(options),
                        expected_keys(OPTION_KEYS),
                        "effective option fields for case {id}"
                    );
                    assert!(
                        options
                            .as_object()
                            .expect("options must be an object")
                            .values()
                            .all(Value::is_boolean),
                        "all effective option values must be booleans in case {id}"
                    );
                }
                "message.send" => {
                    if let Some(metadata) = frame.get("metadata") {
                        let keys = key_set(metadata);
                        let allowed = expected_keys(CLIENT_METADATA_KEYS);
                        assert!(
                            keys.is_subset(&allowed),
                            "client message metadata fields for case {id}"
                        );
                    }
                }
                _ => {}
            }
        }
        assert_eq!(
            seen_frame_types.len(),
            frame_types.len(),
            "every declared frame type must have at least one valid contract example"
        );

        let matrix = contract["capability_matrix"]
            .as_array()
            .expect("capability_matrix must be an array");
        assert!(!matrix.is_empty());
        for entry in matrix {
            let spec = string_field(entry, "spec");
            let requirement = string_field(entry, "requirement");
            let coverage = entry["coverage"]
                .as_array()
                .expect("coverage must be an array");
            assert!(!coverage.is_empty(), "{spec}/{requirement} coverage");
            for value in coverage {
                let value = value.as_str().expect("coverage must be strings");
                assert!(
                    COVERAGE_VALUES.contains(&value),
                    "unknown coverage value {value} for {spec}/{requirement}"
                );
            }
            let vectors = entry["vectors"]
                .as_array()
                .expect("vectors must be an array");
            for vector in vectors {
                let id = vector.as_str().expect("vector id must be a string");
                assert!(
                    ids.contains(id),
                    "matrix {spec}/{requirement} references missing vector {id}"
                );
            }
            if coverage.iter().any(|value| value == "ws") {
                assert!(
                    !vectors.is_empty(),
                    "{spec}/{requirement} claims ws coverage without a vector"
                );
            }
        }
    }
}
