use crate::{message_options::UserMessageKind, service::ServiceError};
use serde::{Deserialize, Serialize};
use syncwave_platform::id::SnowflakeId;

pub(crate) const MAX_MESSAGE_BYTES: usize = 65_536;
pub(crate) const TEXT_CONTENT_TYPE: &str = "text/plain";
const MAX_STREAM_TYPE_BYTES: usize = 64;

pub(crate) fn is_file_content_type(content_type: &str) -> bool {
    matches!(
        content_type,
        "image" | "voice" | "video" | "file" | "sticker"
    )
}

/// Maps reserved v5 content-type tokens to the semantic classes understood by
/// the message-options classifier. Other tokens are normal user messages until
/// the content registry (task 8.1) defines more specific classes.
pub(crate) fn message_kind(content_type: &str) -> UserMessageKind {
    match content_type {
        "typing" => UserMessageKind::Typing,
        "stream" => UserMessageKind::Stream,
        _ => UserMessageKind::Normal,
    }
}

/// The only accepted shape of a file-class message content: compact JSON with
/// the single key `file_id` holding a decimal snowflake string. No metadata,
/// URLs, base64 or other client supplied fields are ever stored.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct FileContent {
    file_id: SnowflakeId,
}

/// Initial Stream content is a canonical JSON envelope. The final content is
/// only written by the terminal stream flow (task 8.14); creation must carry
/// an empty packet list, an open stream, and no client-supplied deadline.
#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct StreamEnvelope {
    #[serde(rename = "type")]
    pub(crate) kind: String,
    pub(crate) content: String,
    pub(crate) packets: Vec<String>,
    pub(crate) end: bool,
}

fn parse_file_content(content: &str) -> Result<SnowflakeId, ()> {
    let parsed: FileContent = serde_json::from_str(content).map_err(|_| ())?;
    let canonical = serde_json::to_string(&parsed).map_err(|_| ())?;
    // Re-serialization equality rejects whitespace, escaped keys/values, any
    // non-canonical ordering and duplicate keys that serde would not echo.
    if canonical != content {
        return Err(());
    }
    Ok(parsed.file_id)
}

fn valid_stream_type(value: &str) -> bool {
    (1..=MAX_STREAM_TYPE_BYTES).contains(&value.len())
        && value.bytes().all(|byte| {
            byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.' | b':' | b'/' | b'+' | b'-')
        })
}

fn parse_stream_envelope(content: &str) -> Result<StreamEnvelope, ()> {
    if content.len() > MAX_MESSAGE_BYTES {
        return Err(());
    }
    let parsed: StreamEnvelope = serde_json::from_str(content).map_err(|_| ())?;
    let canonical = serde_json::to_string(&parsed).map_err(|_| ())?;
    if canonical != content {
        return Err(());
    }
    if !valid_stream_type(&parsed.kind) {
        return Err(());
    }
    Ok(parsed)
}

pub(crate) fn parse_stream_initial_content(content: &str) -> Result<StreamEnvelope, ()> {
    let parsed = parse_stream_envelope(content)?;
    if !parsed.packets.is_empty() || parsed.end {
        return Err(());
    }
    Ok(parsed)
}

pub(crate) fn parse_stream_final_content(content: &str) -> Result<StreamEnvelope, ()> {
    let parsed = parse_stream_envelope(content)?;
    if !parsed.end {
        return Err(());
    }
    Ok(parsed)
}

/// Validates `(content_type, content)` for the currently accepted message
/// content types. The global content limit is aligned with the 64 KiB v5
/// contract and the 0008 database constraint. `text/plain` keeps its existing
/// P1 validation (`invalid_request` over the limit); file-class, custom and
/// stream content violations use `invalid_content`.
pub(crate) fn validate_message_content(
    content_type: &str,
    content: &str,
) -> Result<Option<SnowflakeId>, ServiceError> {
    match content_type {
        TEXT_CONTENT_TYPE => {
            if content.len() > MAX_MESSAGE_BYTES {
                return Err(ServiceError::InvalidRequest);
            }
            Ok(None)
        }
        "image" | "voice" | "video" | "file" | "sticker" => {
            if content.len() > MAX_MESSAGE_BYTES {
                return Err(ServiceError::InvalidContent);
            }
            parse_file_content(content)
                .map(Some)
                .map_err(|_| ServiceError::InvalidContent)
        }
        "custom" => {
            if content.len() > MAX_MESSAGE_BYTES {
                return Err(ServiceError::InvalidContent);
            }
            Ok(None)
        }
        "stream" => {
            if content.len() > MAX_MESSAGE_BYTES {
                return Err(ServiceError::PayloadTooLarge);
            }
            parse_stream_initial_content(content)
                .map(|_| None)
                .map_err(|_| ServiceError::InvalidContent)
        }
        _ => Err(ServiceError::InvalidContentType),
    }
}

/// File id referenced by an already stored message, or `None` for text,
/// unknown types and non-canonical content (e.g. a recalled tombstone).
pub(crate) fn stored_file_id(content_type: &str, content: &str) -> Option<SnowflakeId> {
    if !is_file_content_type(content_type) {
        return None;
    }
    parse_file_content(content).ok()
}

#[cfg(test)]
pub(crate) fn file_content(file_id: SnowflakeId) -> String {
    serde_json::to_string(&FileContent { file_id }).expect("file content serializes")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id() -> SnowflakeId {
        SnowflakeId::from_raw(1_234_567_890_123).expect("positive id")
    }

    #[test]
    fn canonical_file_content_is_accepted_for_all_file_types() {
        let content = format!("{{\"file_id\":\"{}\"}}", id());
        for kind in ["image", "voice", "video", "file", "sticker"] {
            assert_eq!(
                validate_message_content(kind, &content).expect("canonical content"),
                Some(id())
            );
            assert_eq!(stored_file_id(kind, &content), Some(id()));
        }
    }

    #[test]
    fn text_custom_and_unknown_content_types_keep_their_errors() {
        assert_eq!(
            validate_message_content("text/plain", "hello").expect("text"),
            None,
            "text content has no file reference"
        );
        assert_eq!(
            validate_message_content("text/plain", "").expect("empty text"),
            None
        );
        assert!(validate_message_content("text/plain", &"x".repeat(MAX_MESSAGE_BYTES)).is_ok());
        assert!(matches!(
            validate_message_content("text/plain", &"x".repeat(MAX_MESSAGE_BYTES + 1)),
            Err(ServiceError::InvalidRequest)
        ));
        assert!(validate_message_content("custom", "{}")
            .expect("custom")
            .is_none());
        assert!(validate_message_content("custom", &"x".repeat(MAX_MESSAGE_BYTES)).is_ok());
        assert!(matches!(
            validate_message_content("custom", &"x".repeat(MAX_MESSAGE_BYTES + 1)),
            Err(ServiceError::InvalidContent)
        ));
        assert!(matches!(
            validate_message_content(
                "image",
                &format!("{{\"file_id\":\"{}\"}}", id()).repeat(400)
            ),
            Err(ServiceError::InvalidContent)
        ));
        for unknown in [
            "application/json",
            "text/markdown",
            "video/mp4",
            "IMAGE",
            "",
        ] {
            assert!(matches!(
                validate_message_content(unknown, "{}"),
                Err(ServiceError::InvalidContentType)
            ));
        }
    }

    #[test]
    fn non_canonical_json_metadata_and_multiple_files_are_rejected() {
        let id = id();
        let valid = format!("{{\"file_id\":\"{id}\"}}");
        let id_prefix = id.to_string();
        let id_prefix = &id_prefix[..id_prefix.len() - 1];
        assert!(validate_message_content("image", &valid).is_ok());
        let rejected = [
            // Whitespace anywhere is non-canonical.
            format!(" {valid}"),
            format!("{valid} "),
            format!("{{\"file_id\": \"{id}\"}}"),
            format!("{{\"file_id\":\"{id}\" }}"),
            format!("{{\"file_id\":\"{id}\"}}\n"),
            // Extra/unknown fields and metadata.
            format!("{{\"file_id\":\"{id}\",\"name\":\"a.png\"}}"),
            format!("{{\"file_id\":\"{id}\",\"size\":1}}"),
            format!("{{\"file_id\":\"{id}\",\"content_type\":\"image/png\"}}"),
            format!("{{\"file_id\":\"{id}\",\"url\":\"https://x\"}}"),
            format!("{{\"file_id\":\"{id}\",\"file_ids\":[]}}"),
            // Duplicate key.
            format!("{{\"file_id\":\"{id}\",\"file_id\":\"{id}\"}}"),
            // Wrong value types.
            format!("{{\"file_id\":{id}}}"),
            format!("{{\"file_id\":[\"{id}\"]}}"),
            "{\"file_id\":null}".to_string(),
            format!("{{\"file_id\":\"{id}\".}}"),
            // Multiple files / arrays.
            format!("{{\"file_id\":[\"{id}\",\"{id}\"]}}"),
            format!("[{valid}]"),
            format!("\"{valid}\""),
            // Other JSON shapes.
            "{}".to_string(),
            "null".to_string(),
            "".to_string(),
            "not json".to_string(),
            // Escaped key/value forms are accepted by a JSON parser but are not canonical.
            format!("{{\"\\u0066ile_id\":\"{id}\"}}"),
            format!("{{\"file_id\":\"{id_prefix}\\u0031\"}}"),
            // Invalid IDs.
            "{\"file_id\":\"0\"}".to_string(),
            format!("{{\"file_id\":\"0{id}\"}}"),
            "{\"file_id\":\"-1\"}".to_string(),
            "{\"file_id\":\"+1\"}".to_string(),
            "{\"file_id\":\" 1\"}".to_string(),
            "{\"file_id\":\"01\"}".to_string(),
            "{\"file_id\":\"9223372036854775808\"}".to_string(),
            "{\"file_id\":\"0190a5c4-7b4e-7c3a-9f2e-1d2c3b4a5f60\"}".to_string(),
            "{\"file_id\":\"\"}".to_string(),
        ];
        for content in rejected {
            assert!(
                matches!(
                    validate_message_content("image", &content),
                    Err(ServiceError::InvalidContent)
                ),
                "content must be rejected: {content:?}"
            );
            assert_eq!(stored_file_id("image", &content), None);
        }
        // Text/unknown types never expose a stored file reference.
        assert_eq!(stored_file_id("text/plain", &valid), None);
        assert_eq!(stored_file_id("application/json", &valid), None);
        assert_eq!(stored_file_id("image", ""), None, "recall tombstone");
    }

    #[test]
    fn file_content_helper_round_trips() {
        let content = file_content(id());
        assert_eq!(content, format!("{{\"file_id\":\"{}\"}}", id()));
        assert_eq!(stored_file_id("file", &content), Some(id()));
    }

    #[test]
    fn stream_initial_envelope_is_canonical_open_and_packetless() {
        for kind in ["markdown", "text"] {
            let content =
                format!("{{\"type\":\"{kind}\",\"content\":\"\",\"packets\":[],\"end\":false}}");
            assert!(validate_message_content("stream", &content).is_ok());
            assert_eq!(stored_file_id("stream", &content), None);
        }

        let rejected = [
            "{}".to_string(),
            "{\"type\":\"text\",\"content\":\"\",\"packets\":[],\"end\":true}".to_string(),
            "{\"type\":\"text\",\"content\":\"\",\"packets\":[\"x\"],\"end\":false}".to_string(),
            "{\"type\":\"text\",\"content\":\"\",\"packets\":[],\"end\":false,\"deadline\":1}"
                .to_string(),
            "{\"type\":\"\",\"content\":\"\",\"packets\":[],\"end\":false}".to_string(),
            format!(
                "{{\"type\":\"{}\",\"content\":\"\",\"packets\":[],\"end\":false}}",
                "x".repeat(MAX_STREAM_TYPE_BYTES + 1)
            ),
            "{\"type\":\"text/plain;drop\",\"content\":\"\",\"packets\":[],\"end\":false}"
                .to_string(),
            "{\"type\":\"text\",\"content\":\"\",\"packets\":[],\"end\":false,\"x\":1}".to_string(),
            "{\"type\":\"text\",\"content\":\"\",\"packets\":[],\"end\":false}"
                .replace(',', ", ")
                .to_string(),
            "{\"end\":false,\"type\":\"text\",\"content\":\"\",\"packets\":[]}".to_string(),
            "{\"type\":\"te\\u0078t\",\"content\":\"\",\"packets\":[],\"end\":false}".to_string(),
            "{\"type\":\"text\",\"type\":\"text\",\"content\":\"\",\"packets\":[],\"end\":false}"
                .to_string(),
            "{\"type\":\"text\",\"content\":\"\",\"packets\":[],\"end\":0}".to_string(),
            "{\"type\":\"text\",\"content\":\"\",\"packets\":\"\",\"end\":false}".to_string(),
            "[]".to_string(),
            "".to_string(),
        ];
        for content in rejected {
            assert!(
                matches!(
                    validate_message_content("stream", &content),
                    Err(ServiceError::InvalidContent)
                ),
                "stream initial content must be rejected: {content:?}"
            );
        }

        let oversized = format!(
            "{{\"type\":\"text\",\"content\":\"{}\",\"packets\":[],\"end\":false}}",
            "x".repeat(MAX_MESSAGE_BYTES)
        );
        assert!(matches!(
            validate_message_content("stream", &oversized),
            Err(ServiceError::PayloadTooLarge)
        ));
    }

    #[test]
    fn stream_final_envelope_requires_end_and_keeps_canonical_encoding() {
        let final_content =
            "{\"type\":\"markdown\",\"content\":\"\",\"packets\":[\"a\",\"b\"],\"end\":true}";
        let envelope = parse_stream_final_content(final_content).expect("canonical final envelope");
        assert_eq!(envelope.packets, vec!["a".to_string(), "b".to_string()]);
        assert!(envelope.end);
        assert!(parse_stream_initial_content(final_content).is_err());
        assert!(parse_stream_final_content(
            "{\"type\":\"markdown\",\"content\":\"\",\"packets\":[],\"end\":false}"
        )
        .is_err());
        assert!(parse_stream_final_content(
            &"{\"type\":\"markdown\",\"content\":\"\",\"packets\":[],\"end\":true}"
                .replace(',', ", ")
        )
        .is_err());
    }
}
