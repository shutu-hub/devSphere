//! Task 8.9/8.10: read API over the durable message search projection created
//! by task 8.8. The projection is a derived view; every result is re-joined to
//! the authoritative `messages` row with matching version and current room
//! membership/visibility checks. Substring candidates are obtained through the
//! immutable folded-gram GIN index (task 8.10), followed by an exact folded
//! substr recheck in a materialized candidate CTE. The CTE is deliberate: a
//! caller with memberships in many rooms otherwise makes PostgreSQL prefer a
//! room_members/messages scan plus primary-key lookup of every document row
//! over the selective GIN index. Search query failures are surfaced as
//! `search_unavailable` rather than an empty successful page.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use std::collections::HashSet;
use syncwave_platform::id::SnowflakeId;

use crate::service::{MessageView, ServiceError};

pub(crate) const SEARCHABLE_CONTENT_TYPES: [&str; 8] = [
    "text/plain",
    "image",
    "voice",
    "video",
    "file",
    "sticker",
    "custom",
    "stream",
];

const MAX_QUERY_BYTES: usize = 512;
const MAX_ROOM_IDS: usize = 100;
const MAX_CONTENT_TYPES: usize = 50;
const DEFAULT_SEARCH_LIMIT: i64 = 50;
const MAX_SEARCH_LIMIT: i64 = 100;

/// SQL text used by `POST /v1/messages/search` (task 8.9) and its performance
/// verification (task 8.10). Bind order:
///
/// 1. caller user id (`bigint`)
/// 2. optional room id array (`bigint[]`)
/// 3. content type array (`text[]`)
/// 4. optional `from` timestamp (`timestamptz`, inclusive)
/// 5. optional `to` timestamp (`timestamptz`, exclusive)
/// 6. optional cursor timestamp (`timestamptz`)
/// 7. optional cursor message id (`bigint`)
/// 8. raw search query (`text`)
/// 9. page size plus one (`bigint`)
pub const MESSAGE_SEARCH_SQL: &str = "WITH matched AS MATERIALIZED ( \
        SELECT d.message_id, d.message_version, d.content_type \
        FROM message_search_documents d \
        WHERE d.content_type = ANY($3::text[]) \
          AND ($2::bigint[] IS NULL OR d.room_id = ANY($2)) \
          AND public.syncwave_search_document_grams(d.content) \
              @> public.syncwave_search_query_grams($8) \
          AND strpos( \
              public.syncwave_search_fold(d.content), \
              public.syncwave_search_fold($8) \
          ) > 0 \
    ) \
    SELECT m.id, m.room_id, m.room_seq, m.sender_id, \
    m.client_msg_id, m.content_type, m.content, m.version, m.recalled_at, \
    m.recalled_by, m.created_at, m.updated_at \
    FROM matched d \
    JOIN messages m ON m.id = d.message_id \
    JOIN rooms r ON r.id = m.room_id AND r.status = 'active' \
    JOIN room_members rm ON rm.room_id = m.room_id \
      AND rm.user_id = $1 AND rm.left_at IS NULL \
    WHERE m.version = d.message_version \
      AND d.content_type = m.content_type \
      AND m.recalled_at IS NULL \
      AND m.room_seq > GREATEST(rm.join_seq, rm.min_seq) \
      AND ($2::bigint[] IS NULL OR m.room_id = ANY($2)) \
      AND m.content_type = ANY($3::text[]) \
      AND NOT EXISTS ( \
          SELECT 1 FROM message_user_deletions d \
          WHERE d.user_id = $1 AND d.message_id = m.id \
      ) \
      AND ($4::timestamptz IS NULL OR m.created_at >= $4) \
      AND ($5::timestamptz IS NULL OR m.created_at < $5) \
      AND ($6::timestamptz IS NULL OR (m.created_at, m.id) < ($6::timestamptz, $7::bigint)) \
      AND NOT EXISTS ( \
          SELECT 1 FROM user_blocks b \
          WHERE b.owner_id = $1 AND b.blocked_id = m.sender_id \
      ) \
    ORDER BY m.created_at DESC, m.id DESC \
    LIMIT $9";

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MessageSearchInput {
    pub query: String,
    #[serde(default)]
    pub room_ids: Option<Vec<SnowflakeId>>,
    #[serde(default)]
    pub content_types: Option<Vec<String>>,
    #[serde(default)]
    pub from: Option<String>,
    #[serde(default)]
    pub to: Option<String>,
    #[serde(default)]
    pub cursor: Option<String>,
    #[serde(default)]
    pub limit: Option<i64>,
}

#[derive(Debug, Serialize)]
pub struct MessageSearchResponse {
    pub messages: Vec<MessageView>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_cursor: Option<String>,
}

#[derive(Debug, Clone, Copy)]
struct SearchCursor {
    created_at: DateTime<Utc>,
    message_id: SnowflakeId,
}

#[derive(Debug)]
struct SearchSpec {
    query: String,
    room_ids: Option<Vec<i64>>,
    content_types: Vec<String>,
    from: Option<DateTime<Utc>>,
    to: Option<DateTime<Utc>>,
    cursor: Option<SearchCursor>,
    limit: i64,
}

fn parse_time(value: Option<String>) -> Result<Option<DateTime<Utc>>, ServiceError> {
    value
        .map(|raw| {
            DateTime::parse_from_rfc3339(&raw)
                .map(|parsed| parsed.with_timezone(&Utc))
                .map_err(|_| ServiceError::InvalidRequest)
        })
        .transpose()
}

fn encode_search_cursor(
    user_id: SnowflakeId,
    created_at: DateTime<Utc>,
    message_id: SnowflakeId,
) -> String {
    hex::encode(format!(
        "ms1:{user_id}:{}:{message_id}",
        created_at.timestamp_micros()
    ))
}

fn decode_search_cursor(
    expected_user: SnowflakeId,
    raw: &str,
) -> Result<SearchCursor, ServiceError> {
    let bytes = hex::decode(raw).map_err(|_| ServiceError::InvalidCursor)?;
    let text = String::from_utf8(bytes).map_err(|_| ServiceError::InvalidCursor)?;
    let mut parts = text.split(':');
    if parts.next() != Some("ms1") {
        return Err(ServiceError::InvalidCursor);
    }
    let user = parts
        .next()
        .ok_or(ServiceError::InvalidCursor)?
        .parse::<SnowflakeId>()
        .map_err(|_| ServiceError::InvalidCursor)?;
    if user != expected_user {
        return Err(ServiceError::InvalidCursor);
    }
    let micros = parts
        .next()
        .ok_or(ServiceError::InvalidCursor)?
        .parse::<i64>()
        .map_err(|_| ServiceError::InvalidCursor)?;
    let created_at = DateTime::from_timestamp_micros(micros).ok_or(ServiceError::InvalidCursor)?;
    let message_id = parts
        .next()
        .ok_or(ServiceError::InvalidCursor)?
        .parse::<SnowflakeId>()
        .map_err(|_| ServiceError::InvalidCursor)?;
    if parts.next().is_some() {
        return Err(ServiceError::InvalidCursor);
    }
    Ok(SearchCursor {
        created_at,
        message_id,
    })
}

impl MessageSearchInput {
    fn validate(self, user_id: SnowflakeId) -> Result<SearchSpec, ServiceError> {
        if self.query.is_empty()
            || self.query.len() > MAX_QUERY_BYTES
            || self.query.as_bytes().contains(&0)
        {
            return Err(ServiceError::InvalidRequest);
        }
        let room_ids = match self.room_ids {
            Some(ids) => {
                if ids.is_empty() || ids.len() > MAX_ROOM_IDS {
                    return Err(ServiceError::InvalidRequest);
                }
                let mut seen = HashSet::with_capacity(ids.len());
                let mut values = Vec::with_capacity(ids.len());
                for id in ids {
                    let value = id.get();
                    if !seen.insert(value) {
                        return Err(ServiceError::InvalidRequest);
                    }
                    values.push(value);
                }
                Some(values)
            }
            None => None,
        };
        let content_types = match self.content_types {
            Some(types) => {
                if types.is_empty() || types.len() > MAX_CONTENT_TYPES {
                    return Err(ServiceError::InvalidRequest);
                }
                let mut seen = HashSet::with_capacity(types.len());
                for content_type in &types {
                    if !SEARCHABLE_CONTENT_TYPES.contains(&content_type.as_str())
                        || !seen.insert(content_type.as_str())
                    {
                        return Err(ServiceError::InvalidRequest);
                    }
                }
                types
            }
            None => SEARCHABLE_CONTENT_TYPES
                .iter()
                .map(|content_type| (*content_type).to_string())
                .collect(),
        };
        let from = parse_time(self.from)?;
        let to = parse_time(self.to)?;
        if let (Some(from), Some(to)) = (from, to) {
            if from >= to {
                return Err(ServiceError::InvalidRequest);
            }
        }
        let cursor = self
            .cursor
            .as_deref()
            .map(|raw| decode_search_cursor(user_id, raw))
            .transpose()?;
        let limit = self.limit.unwrap_or(DEFAULT_SEARCH_LIMIT);
        if !(1..=MAX_SEARCH_LIMIT).contains(&limit) {
            return Err(ServiceError::InvalidRequest);
        }
        Ok(SearchSpec {
            query: self.query,
            room_ids,
            content_types,
            from,
            to,
            cursor,
            limit,
        })
    }
}

fn query_unavailable(_error: sqlx::Error) -> ServiceError {
    tracing::warn!(code = "message_search_query_unavailable");
    ServiceError::SearchUnavailable
}

pub async fn search_messages(
    pool: &PgPool,
    user_id: SnowflakeId,
    input: MessageSearchInput,
) -> Result<MessageSearchResponse, ServiceError> {
    let spec = input.validate(user_id)?;
    let SearchSpec {
        query,
        room_ids,
        content_types,
        from,
        to,
        cursor,
        limit,
    } = spec;
    let cursor_at = cursor.map(|cursor| cursor.created_at);
    let cursor_id = cursor.map(|cursor| cursor.message_id.get());
    let mut messages = sqlx::query_as::<_, MessageView>(MESSAGE_SEARCH_SQL)
        .bind(user_id)
        .bind(room_ids)
        .bind(content_types)
        .bind(from)
        .bind(to)
        .bind(cursor_at)
        .bind(cursor_id)
        .bind(query)
        .bind(limit + 1)
        .fetch_all(pool)
        .await
        .map_err(query_unavailable)?;
    let has_more = messages.len() as i64 > limit;
    if has_more {
        messages.truncate(limit as usize);
    }
    let next_cursor = if has_more {
        messages
            .last()
            .map(|message| encode_search_cursor(user_id, message.created_at, message.id))
    } else {
        None
    };
    Ok(MessageSearchResponse {
        messages,
        next_cursor,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(raw: i64) -> SnowflakeId {
        SnowflakeId::from_raw(raw).expect("positive snowflake id")
    }

    fn input(query: &str) -> MessageSearchInput {
        MessageSearchInput {
            query: query.to_string(),
            room_ids: None,
            content_types: None,
            from: None,
            to: None,
            cursor: None,
            limit: None,
        }
    }

    #[test]
    fn search_input_accepts_defaults_and_valid_filters() {
        let user = id(100);
        let spec = input("keyword")
            .validate(user)
            .expect("default search spec");
        assert_eq!(spec.limit, 50);
        assert_eq!(
            spec.content_types,
            SEARCHABLE_CONTENT_TYPES
                .iter()
                .map(|value| (*value).to_string())
                .collect::<Vec<_>>()
        );
        assert!(spec.room_ids.is_none());
        assert!(spec.from.is_none());
        assert!(spec.to.is_none());
        assert!(spec.cursor.is_none());

        let from = "2026-12-18T00:00:00+08:00";
        let to = "2026-12-19T00:00:00Z";
        let mut valid = input(&"q".repeat(512));
        valid.room_ids = Some(vec![id(1), id(2)]);
        valid.content_types = Some(vec!["text/plain".to_string(), "custom".to_string()]);
        valid.from = Some(from.to_string());
        valid.to = Some(to.to_string());
        valid.limit = Some(100);
        let spec = valid.validate(user).expect("valid filters");
        assert_eq!(spec.room_ids, Some(vec![1, 2]));
        assert_eq!(spec.content_types, vec!["text/plain", "custom"]);
        assert_eq!(spec.limit, 100);
        let parsed_from = spec.from.expect("from");
        let parsed_to = spec.to.expect("to");
        assert_eq!(parsed_from.to_rfc3339(), "2026-12-17T16:00:00+00:00");
        assert_eq!(parsed_to.to_rfc3339(), "2026-12-19T00:00:00+00:00");
    }

    #[test]
    fn search_input_rejects_invalid_query_lists_time_and_limit() {
        let user = id(100);
        for query in ["".to_string(), "\0".to_string(), "q".repeat(513)] {
            assert!(matches!(
                input(&query).validate(user),
                Err(ServiceError::InvalidRequest)
            ));
        }

        let mut empty_rooms = input("q");
        empty_rooms.room_ids = Some(Vec::new());
        assert!(matches!(
            empty_rooms.validate(user),
            Err(ServiceError::InvalidRequest)
        ));
        let mut duplicate_rooms = input("q");
        duplicate_rooms.room_ids = Some(vec![id(1), id(1)]);
        assert!(matches!(
            duplicate_rooms.validate(user),
            Err(ServiceError::InvalidRequest)
        ));
        let mut too_many_rooms = input("q");
        too_many_rooms.room_ids = Some((1..=101).map(id).collect());
        assert!(matches!(
            too_many_rooms.validate(user),
            Err(ServiceError::InvalidRequest)
        ));

        let mut empty_types = input("q");
        empty_types.content_types = Some(Vec::new());
        assert!(matches!(
            empty_types.validate(user),
            Err(ServiceError::InvalidRequest)
        ));
        let mut duplicate_types = input("q");
        duplicate_types.content_types = Some(vec!["image".to_string(), "image".to_string()]);
        assert!(matches!(
            duplicate_types.validate(user),
            Err(ServiceError::InvalidRequest)
        ));
        let mut unknown_type = input("q");
        unknown_type.content_types = Some(vec!["typing".to_string()]);
        assert!(matches!(
            unknown_type.validate(user),
            Err(ServiceError::InvalidRequest)
        ));

        let mut invalid_from = input("q");
        invalid_from.from = Some("not-rfc3339".to_string());
        assert!(matches!(
            invalid_from.validate(user),
            Err(ServiceError::InvalidRequest)
        ));
        let mut reversed = input("q");
        reversed.from = Some("2026-12-19T00:00:00Z".to_string());
        reversed.to = Some("2026-12-19T00:00:00Z".to_string());
        assert!(matches!(
            reversed.validate(user),
            Err(ServiceError::InvalidRequest)
        ));
        let mut reversed = input("q");
        reversed.from = Some("2026-12-20T00:00:00Z".to_string());
        reversed.to = Some("2026-12-19T00:00:00Z".to_string());
        assert!(matches!(
            reversed.validate(user),
            Err(ServiceError::InvalidRequest)
        ));

        for limit in [0, 101] {
            let mut invalid = input("q");
            invalid.limit = Some(limit);
            assert!(matches!(
                invalid.validate(user),
                Err(ServiceError::InvalidRequest)
            ));
        }
    }

    #[test]
    fn search_cursor_is_bound_to_caller_and_rejects_malformed_values() {
        let user = id(100);
        let other = id(101);
        let message = id(200);
        let created_at =
            DateTime::<Utc>::from_timestamp(1_700_000_000, 123_456_000).expect("timestamp");
        let cursor = encode_search_cursor(user, created_at, message);
        let decoded = decode_search_cursor(user, &cursor).expect("valid cursor");
        assert_eq!(decoded.created_at, created_at);
        assert_eq!(decoded.message_id, message);
        assert!(matches!(
            decode_search_cursor(other, &cursor),
            Err(ServiceError::InvalidCursor)
        ));
        assert!(matches!(
            decode_search_cursor(user, "not-hex"),
            Err(ServiceError::InvalidCursor)
        ));
        assert!(matches!(
            decode_search_cursor(user, &hex::encode("ms2:1:1:1")),
            Err(ServiceError::InvalidCursor)
        ));
        assert!(matches!(
            decode_search_cursor(user, &hex::encode(format!("ms1:{user}:1:1:extra"))),
            Err(ServiceError::InvalidCursor)
        ));
    }
}
