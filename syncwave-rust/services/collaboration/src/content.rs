use crate::{message_options::UserMessageKind, service::ServiceError};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::collections::HashSet;
use syncwave_platform::id::SnowflakeId;

pub(crate) const MAX_MESSAGE_BYTES: usize = 65_536;
pub(crate) const TEXT_CONTENT_TYPE: &str = "text/plain";
pub(crate) const RTC_CALL_SUMMARY_TYPE: &str = "rtc_call_summary";
const MAX_STREAM_TYPE_BYTES: usize = 64;
const MAX_MERGE_TITLE_CHARS: usize = 200;
const MAX_MERGE_IDS: usize = 100;
const MAX_CARD_TITLE_CHARS: usize = 200;
const MAX_CARD_DESCRIPTION_CHARS: usize = 2_000;
const MAX_CARD_URL_BYTES: usize = 2_048;
const MAX_LOCATION_DESCRIPTION_CHARS: usize = 500;
const MAX_QUOTE_TEXT_BYTES: usize = 4_096;
const MAX_REACTION_BYTES: usize = 128;
const MAX_BUSINESS_KEY_BYTES: usize = 128;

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
        "custom_not_trigger_conversation" => UserMessageKind::CustomNotTriggerConversation,
        "custom_online_only" => UserMessageKind::CustomOnlineOnly,
        "reaction_modifier" => UserMessageKind::ReactionModifier,
        "reaction_deleter" => UserMessageKind::ReactionDeleter,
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

/// Canonical JSON content for the structured non-file types. Field order is
/// part of the final content contract: re-serializing in this order must equal
/// the client input byte-for-byte.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct MergeContent {
    title: String,
    message_ids: Vec<SnowflakeId>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct CardContent {
    title: String,
    description: String,
    url: String,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct LocationContent {
    description: String,
    longitude: serde_json::Number,
    latitude: serde_json::Number,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct QuoteContent {
    message_id: SnowflakeId,
    text: String,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ReactionContent {
    message_id: SnowflakeId,
    reaction: String,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct BusinessNotificationContent {
    key: String,
    data: String,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum CallSummaryMediaKind {
    Audio,
    Video,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum CallSummaryOutcome {
    Connected,
    Missed,
    Declined,
    Cancelled,
    Unconnected,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CallSummaryContent {
    pub(crate) media_kind: CallSummaryMediaKind,
    pub(crate) outcome: CallSummaryOutcome,
    pub(crate) duration_seconds: Option<u64>,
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

fn parse_canonical_json<T>(content: &str) -> Result<T, ()>
where
    T: DeserializeOwned + Serialize,
{
    let parsed: T = serde_json::from_str(content).map_err(|_| ())?;
    let canonical = serde_json::to_string(&parsed).map_err(|_| ())?;
    if canonical != content {
        return Err(());
    }
    Ok(parsed)
}

fn valid_merge_content(parsed: &MergeContent) -> bool {
    !parsed.title.is_empty()
        && parsed.title.chars().count() <= MAX_MERGE_TITLE_CHARS
        && (1..=MAX_MERGE_IDS).contains(&parsed.message_ids.len())
        && parsed.message_ids.iter().collect::<HashSet<_>>().len() == parsed.message_ids.len()
}

fn valid_card_content(parsed: &CardContent) -> bool {
    !parsed.title.is_empty()
        && parsed.title.chars().count() <= MAX_CARD_TITLE_CHARS
        && parsed.description.chars().count() <= MAX_CARD_DESCRIPTION_CHARS
        && parsed.url.len() <= MAX_CARD_URL_BYTES
}

fn valid_location_content(parsed: &LocationContent) -> bool {
    let (Some(longitude), Some(latitude)) = (parsed.longitude.as_f64(), parsed.latitude.as_f64())
    else {
        return false;
    };
    parsed.description.chars().count() <= MAX_LOCATION_DESCRIPTION_CHARS
        && longitude.is_finite()
        && (-180.0..=180.0).contains(&longitude)
        && latitude.is_finite()
        && (-90.0..=90.0).contains(&latitude)
}

fn valid_quote_content(parsed: &QuoteContent) -> bool {
    parsed.text.len() <= MAX_QUOTE_TEXT_BYTES
}

fn valid_reaction_content(parsed: &ReactionContent) -> bool {
    (1..=MAX_REACTION_BYTES).contains(&parsed.reaction.len())
}

fn valid_business_notification_content(parsed: &BusinessNotificationContent) -> bool {
    (1..=MAX_BUSINESS_KEY_BYTES).contains(&parsed.key.len())
        && parsed.key.bytes().all(|byte| byte.is_ascii_graphic())
}

pub(crate) fn business_notification_content(key: &str, data: &str) -> String {
    serde_json::to_string(&BusinessNotificationContent {
        key: key.to_owned(),
        data: data.to_owned(),
    })
    .expect("serializing a string-only notification envelope cannot fail")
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
/// P1 validation (`invalid_request` over the limit); other content violations
/// use `invalid_content` (`stream` oversize uses `payload_too_large`).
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
        "at_text"
        | "typing"
        | "advanced_text"
        | "markdown"
        | "custom_not_trigger_conversation"
        | "custom_online_only" => {
            if content.len() > MAX_MESSAGE_BYTES {
                return Err(ServiceError::InvalidContent);
            }
            Ok(None)
        }
        "merge" => {
            if content.len() > MAX_MESSAGE_BYTES {
                return Err(ServiceError::InvalidContent);
            }
            parse_canonical_json::<MergeContent>(content)
                .ok()
                .filter(valid_merge_content)
                .map(|_| None)
                .ok_or(ServiceError::InvalidContent)
        }
        "card" => {
            if content.len() > MAX_MESSAGE_BYTES {
                return Err(ServiceError::InvalidContent);
            }
            parse_canonical_json::<CardContent>(content)
                .ok()
                .filter(valid_card_content)
                .map(|_| None)
                .ok_or(ServiceError::InvalidContent)
        }
        "location" => {
            if content.len() > MAX_MESSAGE_BYTES {
                return Err(ServiceError::InvalidContent);
            }
            parse_canonical_json::<LocationContent>(content)
                .ok()
                .filter(valid_location_content)
                .map(|_| None)
                .ok_or(ServiceError::InvalidContent)
        }
        "quote" => {
            if content.len() > MAX_MESSAGE_BYTES {
                return Err(ServiceError::InvalidContent);
            }
            parse_canonical_json::<QuoteContent>(content)
                .ok()
                .filter(valid_quote_content)
                .map(|_| None)
                .ok_or(ServiceError::InvalidContent)
        }
        "reaction_modifier" | "reaction_deleter" => {
            if content.len() > MAX_MESSAGE_BYTES {
                return Err(ServiceError::InvalidContent);
            }
            parse_canonical_json::<ReactionContent>(content)
                .ok()
                .filter(valid_reaction_content)
                .map(|_| None)
                .ok_or(ServiceError::InvalidContent)
        }
        "business_notification" => {
            if content.len() > MAX_MESSAGE_BYTES {
                return Err(ServiceError::InvalidContent);
            }
            parse_canonical_json::<BusinessNotificationContent>(content)
                .ok()
                .filter(valid_business_notification_content)
                .map(|_| None)
                .ok_or(ServiceError::InvalidContent)
        }
        RTC_CALL_SUMMARY_TYPE => {
            if content.len() > 128 {
                return Err(ServiceError::InvalidContent);
            }
            parse_canonical_json::<CallSummaryContent>(content)
                .ok()
                .filter(|summary| {
                    matches!(summary.outcome, CallSummaryOutcome::Connected)
                        == summary.duration_seconds.is_some()
                })
                .map(|_| None)
                .ok_or(ServiceError::InvalidContent)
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

    #[test]
    fn new_textual_content_types_accept_utf8_up_to_the_global_limit() {
        for content_type in [
            "at_text",
            "typing",
            "advanced_text",
            "markdown",
            "custom_not_trigger_conversation",
            "custom_online_only",
        ] {
            assert_eq!(
                validate_message_content(content_type, "你好 {}")
                    .expect("registered text-like content"),
                None
            );
            assert!(validate_message_content(content_type, &"x".repeat(MAX_MESSAGE_BYTES)).is_ok());
            assert!(matches!(
                validate_message_content(content_type, &"x".repeat(MAX_MESSAGE_BYTES + 1)),
                Err(ServiceError::InvalidContent)
            ));
        }
    }

    #[test]
    fn structured_content_types_require_canonical_valid_shapes() {
        let first = id();
        let second = SnowflakeId::from_raw(1_234_567_890_124).expect("positive id");
        let merge = format!("{{\"title\":\"summary\",\"message_ids\":[\"{first}\",\"{second}\"]}}");
        assert!(validate_message_content("merge", &merge).is_ok());
        assert!(validate_message_content("merge", &merge.replace(',', ", ")).is_err());
        let empty_ids = "{\"title\":\"summary\",\"message_ids\":[]}".to_string();
        assert!(validate_message_content("merge", &empty_ids).is_err());
        let duplicate_ids =
            format!("{{\"title\":\"summary\",\"message_ids\":[\"{first}\",\"{first}\"]}}");
        assert!(validate_message_content("merge", &duplicate_ids).is_err());
        let too_many_ids = format!(
            "{{\"title\":\"summary\",\"message_ids\":[{}]}}",
            (0..=100)
                .map(|_| format!("\"{first}\""))
                .collect::<Vec<_>>()
                .join(",")
        );
        assert!(validate_message_content("merge", &too_many_ids).is_err());
        let long_title = format!(
            "{{\"title\":\"{}\",\"message_ids\":[\"{first}\"]}}",
            "x".repeat(201)
        );
        assert!(validate_message_content("merge", &long_title).is_err());

        let card = "{\"title\":\"card\",\"description\":\"desc\",\"url\":\"https://example.test\"}";
        assert!(validate_message_content("card", card).is_ok());
        assert!(validate_message_content("card", "{\"title\":\"card\"}").is_err());
        let long_card = format!(
            "{{\"title\":\"card\",\"description\":\"{}\",\"url\":\"\"}}",
            "x".repeat(2001)
        );
        assert!(validate_message_content("card", &long_card).is_err());

        let location = "{\"description\":\"home\",\"longitude\":121.47,\"latitude\":31.23}";
        assert!(validate_message_content("location", location).is_ok());
        assert!(validate_message_content(
            "location",
            "{\"description\":\"home\",\"longitude\":121,\"latitude\":31}"
        )
        .is_ok());
        for invalid in [
            "{\"description\":\"home\",\"longitude\":181.0,\"latitude\":31.23}",
            "{\"description\":\"home\",\"longitude\":121.47,\"latitude\":-91.0}",
            "{\"description\":\"home\",\"longitude\":121.47}",
        ] {
            assert!(
                validate_message_content("location", invalid).is_err(),
                "{invalid}"
            );
        }

        let quote = format!("{{\"message_id\":\"{first}\",\"text\":\"quoted\"}}");
        assert!(validate_message_content("quote", &quote).is_ok());
        assert!(validate_message_content("quote", &quote.replace(':', ": ")).is_err());
        let long_quote_text = "x".repeat(MAX_QUOTE_TEXT_BYTES + 1);
        let long_quote = format!("{{\"message_id\":\"{first}\",\"text\":\"{long_quote_text}\"}}");
        assert!(validate_message_content("quote", &long_quote).is_err());

        for content_type in ["reaction_modifier", "reaction_deleter"] {
            let reaction = format!("{{\"message_id\":\"{first}\",\"reaction\":\"👍\"}}");
            assert!(validate_message_content(content_type, &reaction).is_ok());
            let empty = format!("{{\"message_id\":\"{first}\",\"reaction\":\"\"}}");
            assert!(validate_message_content(content_type, &empty).is_err());
            let long = format!(
                "{{\"message_id\":\"{first}\",\"reaction\":\"{}\"}}",
                "x".repeat(MAX_REACTION_BYTES + 1)
            );
            assert!(validate_message_content(content_type, &long).is_err());
        }
    }

    #[test]
    fn business_notification_content_is_registered_but_only_its_own_route_accepts_it() {
        let valid = "{\"key\":\"order.changed\",\"data\":\"{\\\"order_id\\\":123}\"}";
        assert!(validate_message_content("business_notification", valid).is_ok());
        assert!(validate_message_content(
            "business_notification",
            "{\"key\":\"order changed\",\"data\":\"{}\"}"
        )
        .is_err());
        assert!(validate_message_content(
            "business_notification",
            "{\"key\":\"\",\"data\":\"{}\"}"
        )
        .is_err());
        assert!(validate_message_content(
            "business_notification",
            "{\"key\":\"order.changed\",\"data\":\"{}\",\"extra\":1}"
        )
        .is_err());
    }

    #[test]
    fn new_content_kinds_map_to_their_options_classifier_classes() {
        assert_eq!(
            message_kind("custom_not_trigger_conversation"),
            UserMessageKind::CustomNotTriggerConversation
        );
        assert_eq!(
            message_kind("custom_online_only"),
            UserMessageKind::CustomOnlineOnly
        );
        assert_eq!(
            message_kind("reaction_modifier"),
            UserMessageKind::ReactionModifier
        );
        assert_eq!(
            message_kind("reaction_deleter"),
            UserMessageKind::ReactionDeleter
        );
        assert_eq!(message_kind("typing"), UserMessageKind::Typing);
        assert_eq!(message_kind("stream"), UserMessageKind::Stream);
        assert_eq!(message_kind("merge"), UserMessageKind::Normal);
        assert_eq!(message_kind("text/plain"), UserMessageKind::Normal);
    }
}
