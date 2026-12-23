use crate::{
    content::{
        CallSummaryContent, CallSummaryMediaKind, CallSummaryOutcome, RTC_CALL_SUMMARY_TYPE,
    },
    files::FilesClient,
    message_accept::{accept_rtc_summary, MessageRuntime, RtcSummaryIdentity},
    service::{SendMessageInput, ServiceError},
};
use chrono::{DateTime, Utc};
use sqlx::PgPool;
use std::time::Duration;
use syncwave_platform::id::{IdGenerator, SnowflakeId};
use tokio_util::sync::CancellationToken;

#[derive(sqlx::FromRow)]
struct PendingSummary {
    call_id: SnowflakeId,
    attempts: i64,
    message_id: Option<SnowflakeId>,
    event_id: Option<SnowflakeId>,
}

#[derive(sqlx::FromRow)]
struct FinishedCall {
    room_id: SnowflakeId,
    room_status: Option<String>,
    media_kind: String,
    connected_at: Option<DateTime<Utc>>,
    ended_at: DateTime<Utc>,
    end_reason: String,
}

impl FinishedCall {
    fn content(&self) -> Option<CallSummaryContent> {
        let media_kind = match self.media_kind.as_str() {
            "audio" => CallSummaryMediaKind::Audio,
            "video" => CallSummaryMediaKind::Video,
            _ => return None,
        };
        let (outcome, duration_seconds) = match self.connected_at {
            Some(connected) => (
                CallSummaryOutcome::Connected,
                Some((self.ended_at - connected).num_seconds().max(0) as u64),
            ),
            None => (
                match self.end_reason.as_str() {
                    "missed" => CallSummaryOutcome::Missed,
                    "declined" => CallSummaryOutcome::Declined,
                    "cancelled" => CallSummaryOutcome::Cancelled,
                    _ => CallSummaryOutcome::Unconnected,
                },
                None,
            ),
        };
        Some(CallSummaryContent {
            media_kind,
            outcome,
            duration_seconds,
        })
    }
}

enum Decision {
    Wait,
    Retry,
    Delivered,
    RoomClosed,
    Failed(&'static str),
}

async fn claim(pool: &PgPool) -> Result<Option<PendingSummary>, sqlx::Error> {
    sqlx::query_as(
        "WITH next AS ( \
             SELECT call_id FROM rtc_call_summaries \
             WHERE outcome IS NULL AND next_attempt_at <= statement_timestamp() \
             ORDER BY next_attempt_at, call_id LIMIT 1 FOR UPDATE SKIP LOCKED \
         ) UPDATE rtc_call_summaries s SET attempts = s.attempts + 1, \
             next_attempt_at = statement_timestamp() + interval '20 seconds' \
         FROM next WHERE s.call_id = next.call_id \
         RETURNING s.call_id, s.attempts, s.message_id, s.event_id",
    )
    .fetch_optional(pool)
    .await
}

async fn advance(
    pool: &PgPool,
    ids: &IdGenerator,
    files: &FilesClient,
    runtime: &MessageRuntime,
    pending: &PendingSummary,
) -> Result<Decision, sqlx::Error> {
    let call: Option<FinishedCall> = sqlx::query_as(
        "SELECT c.room_id, r.status AS room_status, c.media_kind, c.connected_at, c.ended_at, c.end_reason \
         FROM rtc_calls c LEFT JOIN rooms r ON r.id = c.room_id WHERE c.id = $1 AND c.state = 'ended'",
    )
    .bind(pending.call_id)
    .fetch_optional(pool)
    .await?;
    let Some(call) = call else {
        return Ok(Decision::Failed("source_invalid"));
    };
    let Some(content) = call.content() else {
        return Ok(Decision::Failed("source_invalid"));
    };
    let content = serde_json::to_string(&content).expect("call summary fields serialize");
    let client_msg_id = format!("rtc-summary:{}", pending.call_id);

    let stored: Option<(SnowflakeId, String, String)> = sqlx::query_as(
        "SELECT id, content_type, content FROM messages \
         WHERE room_id = $1 AND sender_id = $1 AND client_msg_id = $2",
    )
    .bind(call.room_id)
    .bind(&client_msg_id)
    .fetch_optional(pool)
    .await?;
    if let Some((id, kind, stored_content)) = stored {
        return Ok(
            if Some(id) == pending.message_id
                && kind == RTC_CALL_SUMMARY_TYPE
                && stored_content == content
            {
                Decision::Delivered
            } else {
                Decision::Failed("message_conflict")
            },
        );
    }
    if call.room_status.as_deref() != Some("active") {
        return Ok(Decision::RoomClosed);
    }

    let (message_id, event_id) = if let Some(identity) = pending.message_id.zip(pending.event_id) {
        match runtime
            .store
            .terminal_failure(call.room_id, call.room_id, &client_msg_id)
            .await
        {
            Ok(Some(failure)) if failure.message_id == identity.0 => {
                return Ok(Decision::Failed("pipeline_terminal"))
            }
            Err(_) => return Ok(Decision::Retry),
            _ => {}
        }
        identity
    } else {
        let (Ok(message_id), Ok(event_id)) = (ids.next(), ids.next()) else {
            return Ok(Decision::Retry);
        };
        let reserved = sqlx::query(
            "UPDATE rtc_call_summaries SET message_id = $3, event_id = $4 \
             WHERE call_id = $1 AND attempts = $2 AND outcome IS NULL AND message_id IS NULL",
        )
        .bind(pending.call_id)
        .bind(pending.attempts)
        .bind(message_id)
        .bind(event_id)
        .execute(pool)
        .await?;
        if reserved.rows_affected() != 1 {
            return Ok(Decision::Retry);
        }
        (message_id, event_id)
    };
    let input = SendMessageInput {
        client_msg_id,
        content_type: RTC_CALL_SUMMARY_TYPE.to_owned(),
        content,
        metadata: Default::default(),
    };
    let result = accept_rtc_summary(
        pool,
        ids,
        files,
        runtime,
        call.room_id,
        &input,
        RtcSummaryIdentity {
            message_id,
            event_id,
            created_at: call.ended_at,
        },
    )
    .await;
    Ok(match result {
        Ok(ack) if ack.message_id == message_id => Decision::Wait,
        Ok(_) | Err(ServiceError::MessageConflict) => Decision::Failed("message_conflict"),
        Err(ServiceError::RoomNotFound) => Decision::RoomClosed,
        Err(_) => Decision::Retry,
    })
}

async fn settle(
    pool: &PgPool,
    pending: &PendingSummary,
    decision: Decision,
) -> Result<(), sqlx::Error> {
    let (outcome, last_error, delay) = match decision {
        Decision::Wait => (None, None, 1_i64 << pending.attempts.min(3)),
        Decision::Retry => (None, None, 1_i64 << pending.attempts.min(5)),
        Decision::Delivered => (Some("delivered"), None, 0),
        Decision::RoomClosed => (Some("room_closed"), None, 0),
        Decision::Failed(code) => (Some("failed"), Some(code), 0),
    };
    let updated = sqlx::query(
        "UPDATE rtc_call_summaries SET outcome = $3, last_error = $4, \
             next_attempt_at = statement_timestamp() + $5::bigint * interval '1 second' \
         WHERE call_id = $1 AND attempts = $2 AND outcome IS NULL",
    )
    .bind(pending.call_id)
    .bind(pending.attempts)
    .bind(outcome)
    .bind(last_error)
    .bind(delay)
    .execute(pool)
    .await?;
    if updated.rows_affected() == 1 {
        if let Some(reason) = last_error {
            tracing::error!(code = "rtc_summary_failed", reason, call_id = %pending.call_id);
        }
    }
    Ok(())
}

pub(crate) async fn run(
    pool: &PgPool,
    ids: &IdGenerator,
    files: &FilesClient,
    runtime: &MessageRuntime,
    stop: CancellationToken,
) {
    while !stop.is_cancelled() {
        match claim(pool).await {
            Ok(Some(pending)) => {
                let decision = match tokio::time::timeout(
                    Duration::from_secs(12),
                    advance(pool, ids, files, runtime, &pending),
                )
                .await
                {
                    Ok(Ok(decision)) => decision,
                    _ => Decision::Retry,
                };
                if settle(pool, &pending, decision).await.is_err() {
                    tracing::warn!(code = "rtc_summary_settle_unavailable");
                }
                continue;
            }
            Ok(None) => {}
            Err(_) => tracing::warn!(code = "rtc_summary_claim_unavailable"),
        }
        tokio::select! {
            _ = stop.cancelled() => break,
            _ = tokio::time::sleep(Duration::from_millis(500)) => {}
        }
    }
}
