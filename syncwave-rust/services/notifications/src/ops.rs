//! Trusted operator commands for Notifications (task 9.8).
//!
//! This binary is not an HTTP surface. It uses the Notifications runtime
//! database role and prints JSON. Replay resets the original task/intent in
//! place; the worker still re-runs all current-state permission checks before
//! any provider call.

use crate::config::NotificationsOpsConfig;
use chrono::Utc;
use serde_json::{json, Map, Value};
use sqlx::{postgres::PgPoolOptions, PgPool};
use std::collections::BTreeMap;
use std::time::Duration;
use syncwave_platform::{id::SnowflakeId, SafeError};

const DB_UNAVAILABLE: &str = "notifications_ops_database_unavailable";
type ProviderPercentiles = Vec<(String, Option<f64>, Option<f64>, Option<f64>)>;

enum Command {
    Stats,
    Replay(SnowflakeId),
    Discard(SnowflakeId),
}

pub async fn run() -> Result<(), SafeError> {
    let command = parse_args()?;
    let config = NotificationsOpsConfig::from_env()?;
    let pool = PgPoolOptions::new()
        .max_connections(2)
        .acquire_timeout(Duration::from_secs(5))
        .connect(&config.postgres_url)
        .await
        .map_err(|_| SafeError(DB_UNAVAILABLE))?;
    crate::schema::require_schema(&pool).await?;
    let output = match command {
        Command::Stats => stats(&pool).await?,
        Command::Replay(dlq_id) => replay(&pool, dlq_id).await?,
        Command::Discard(dlq_id) => discard(&pool, dlq_id).await?,
    };
    let rendered = serde_json::to_string_pretty(&output)
        .map_err(|_| SafeError("notifications_ops_output_failed"))?;
    println!("{rendered}");
    Ok(())
}

fn parse_args() -> Result<Command, SafeError> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.as_slice() {
        [command] if command == "stats" => Ok(Command::Stats),
        [command, flag, raw]
            if (command == "replay" || command == "discard") && flag == "--dead-letter-id" =>
        {
            let id = raw
                .parse::<SnowflakeId>()
                .map_err(|_| SafeError("notifications_ops_invalid_dead_letter_id"))?;
            if command == "replay" {
                Ok(Command::Replay(id))
            } else {
                Ok(Command::Discard(id))
            }
        }
        _ => {
            eprintln!(
                "usage: notifications-ops stats | replay --dead-letter-id <id> | discard --dead-letter-id <id>"
            );
            Err(SafeError("notifications_ops_invalid_arguments"))
        }
    }
}

async fn stats(pool: &PgPool) -> Result<Value, SafeError> {
    let fanouts: Vec<(String, i64)> = sqlx::query_as(
        "SELECT state, count(*) FROM notification_fanouts GROUP BY state ORDER BY state",
    )
    .fetch_all(pool)
    .await
    .map_err(db_unavailable)?;
    let oldest_fanout_age: Option<f64> = sqlx::query_scalar(
        "SELECT EXTRACT(EPOCH FROM (now() - min(created_at)))::double precision \
         FROM notification_fanouts WHERE state = 'pending'",
    )
    .fetch_one(pool)
    .await
    .map_err(db_unavailable)?;
    let intents: Vec<(String, i64)> = sqlx::query_as(
        "SELECT state, count(*) FROM notification_intents GROUP BY state ORDER BY state",
    )
    .fetch_all(pool)
    .await
    .map_err(db_unavailable)?;
    let tasks: Vec<(String, i64)> = sqlx::query_as(
        "SELECT state, count(*) FROM notification_tasks GROUP BY state ORDER BY state",
    )
    .fetch_all(pool)
    .await
    .map_err(db_unavailable)?;
    let task_provider_state: Vec<(String, String, i64)> = sqlx::query_as(
        "SELECT provider, state, count(*) FROM notification_tasks \
         GROUP BY provider, state ORDER BY provider, state",
    )
    .fetch_all(pool)
    .await
    .map_err(db_unavailable)?;
    let attempt_provider_result: Vec<(String, String, i64)> = sqlx::query_as(
        "SELECT provider, COALESCE(result_class, 'in_progress'), count(*) \
         FROM notification_attempts GROUP BY provider, COALESCE(result_class, 'in_progress') \
         ORDER BY provider, 2",
    )
    .fetch_all(pool)
    .await
    .map_err(db_unavailable)?;
    let attempt_provider_platform_result: Vec<(String, String, String, i64)> = sqlx::query_as(
        "SELECT a.provider, t.platform, COALESCE(a.result_class, 'in_progress'), count(*) \
         FROM notification_attempts a JOIN notification_tasks t ON t.task_id = a.task_id \
         GROUP BY a.provider, t.platform, COALESCE(a.result_class, 'in_progress') \
         ORDER BY a.provider, t.platform, 3",
    )
    .fetch_all(pool)
    .await
    .map_err(db_unavailable)?;
    let task_state_reason: Vec<(String, String, i64)> = sqlx::query_as(
        "SELECT state, COALESCE(last_error_code, 'none'), count(*) \
         FROM notification_tasks WHERE state IN ('skipped', 'failed_terminal') \
         GROUP BY state, COALESCE(last_error_code, 'none') ORDER BY state, 2",
    )
    .fetch_all(pool)
    .await
    .map_err(db_unavailable)?;
    let dead_letter_sources: Vec<(String, String, String, i64)> = sqlx::query_as(
        "SELECT source_type, reason_code, state, count(*) \
         FROM notification_dead_letters \
         GROUP BY source_type, reason_code, state ORDER BY source_type, reason_code, state",
    )
    .fetch_all(pool)
    .await
    .map_err(db_unavailable)?;
    let dead_letter_states: Vec<(String, i64)> = sqlx::query_as(
        "SELECT state, count(*) FROM notification_dead_letters GROUP BY state ORDER BY state",
    )
    .fetch_all(pool)
    .await
    .map_err(db_unavailable)?;
    let backlog: (i64, i64, i64, i64, i64, i64, i64) = sqlx::query_as(
        "SELECT \
           count(*) FILTER (WHERE state = 'pending')::bigint, \
           count(*) FILTER (WHERE state = 'retry_wait')::bigint, \
           count(*) FILTER (WHERE state = 'leased')::bigint, \
           count(*) FILTER (WHERE state = 'leased' AND lease_until <= now())::bigint, \
           count(*) FILTER (WHERE state = 'failed_terminal')::bigint, \
           count(*) FILTER (WHERE state = 'succeeded')::bigint, \
           count(*) FILTER (WHERE state = 'skipped')::bigint \
         FROM notification_tasks",
    )
    .fetch_one(pool)
    .await
    .map_err(db_unavailable)?;
    let due_tasks: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM notification_tasks t \
         JOIN notification_intents i ON i.intent_id = t.intent_id \
         WHERE i.state = 'processed' \
           AND ((t.state IN ('pending', 'retry_wait') AND t.available_at <= now()) \
                OR (t.state = 'leased' AND t.lease_until <= now()))",
    )
    .fetch_one(pool)
    .await
    .map_err(db_unavailable)?;
    let received_intents: i64 =
        sqlx::query_scalar("SELECT count(*) FROM notification_intents WHERE state = 'received'")
            .fetch_one(pool)
            .await
            .map_err(db_unavailable)?;
    let oldest_inflight_age: Option<f64> = sqlx::query_scalar(
        "SELECT max(EXTRACT(EPOCH FROM (now() - i.created_at)))::double precision \
         FROM notification_tasks t JOIN notification_intents i ON i.intent_id = t.intent_id \
         WHERE t.state IN ('pending', 'retry_wait', 'leased')",
    )
    .fetch_one(pool)
    .await
    .map_err(db_unavailable)?;
    let replay: (i64, i64, i64) = sqlx::query_as(
        "SELECT COALESCE(SUM(replay_count), 0)::bigint, \
                count(*) FILTER (WHERE state = 'replayed')::bigint, \
                count(*) FILTER (WHERE state = 'discarded')::bigint \
         FROM notification_dead_letters",
    )
    .fetch_one(pool)
    .await
    .map_err(db_unavailable)?;
    // Lease recovery marks an unfinished attempt with `finished_at`; that
    // duration is worker downtime, not provider latency. Real unknown provider
    // outcomes always carry a provider_code (for example response_json/status).
    let provider_latency: ProviderPercentiles = sqlx::query_as(
        "SELECT provider, \
                percentile_cont(0.5) WITHIN GROUP (ORDER BY EXTRACT(EPOCH FROM (finished_at - started_at))::double precision * 1000.0), \
                percentile_cont(0.95) WITHIN GROUP (ORDER BY EXTRACT(EPOCH FROM (finished_at - started_at))::double precision * 1000.0), \
                max(EXTRACT(EPOCH FROM (finished_at - started_at))::double precision * 1000.0) \
         FROM notification_attempts WHERE finished_at IS NOT NULL \
           AND NOT (result_class = 'unknown' AND provider_code IS NULL) \
         GROUP BY provider ORDER BY provider",
    )
    .fetch_all(pool)
    .await
    .map_err(db_unavailable)?;
    let provider_task_age: ProviderPercentiles = sqlx::query_as(
        "SELECT a.provider, \
                percentile_cont(0.5) WITHIN GROUP (ORDER BY EXTRACT(EPOCH FROM (a.started_at - i.created_at))::double precision * 1000.0), \
                percentile_cont(0.95) WITHIN GROUP (ORDER BY EXTRACT(EPOCH FROM (a.started_at - i.created_at))::double precision * 1000.0), \
                max(EXTRACT(EPOCH FROM (a.started_at - i.created_at))::double precision * 1000.0) \
         FROM notification_attempts a \
         JOIN notification_tasks t ON t.task_id = a.task_id \
         JOIN notification_intents i ON i.intent_id = t.intent_id \
         GROUP BY a.provider ORDER BY a.provider",
    )
    .fetch_all(pool)
    .await
    .map_err(db_unavailable)?;

    let intents = count_map(intents);
    let tasks = count_map(tasks);
    let task_provider_state = nested_two(task_provider_state);
    let attempt_provider_result = nested_two(attempt_provider_result);
    let attempt_provider_platform_result = nested_three(attempt_provider_platform_result);
    let task_state_reason = nested_two(task_state_reason);
    let dead_letter_sources = nested_three(dead_letter_sources);
    let dead_letter_states = count_map(dead_letter_states);
    let intent_total: i64 = intents.values().sum();
    let task_total: i64 = tasks.values().sum();
    let attempt_total: i64 = attempt_provider_result
        .values()
        .flat_map(|values| values.values())
        .sum();
    let dead_letter_total: i64 = dead_letter_states.values().sum();

    let mut latency = Map::new();
    for (provider, p50, p95, max) in provider_latency {
        latency.insert(
            provider,
            json!({"p50_ms": p50, "p95_ms": p95, "max_ms": max}),
        );
    }
    let mut task_age = Map::new();
    for (provider, p50, p95, max) in provider_task_age {
        task_age.insert(
            provider,
            json!({"p50_ms": p50, "p95_ms": p95, "max_ms": max}),
        );
    }

    Ok(json!({
        "generated_at": Utc::now(),
        "purpose": "offline_push",
        "fanouts": {"by_state": count_map(fanouts), "oldest_pending_age_seconds": oldest_fanout_age},
        "intents": {"total": intent_total, "by_state": intents},
        "tasks": {
            "total": task_total,
            "by_state": tasks,
            "by_provider_state": task_provider_state,
            "terminal_by_state_reason": task_state_reason
        },
        "attempts": {
            "total": attempt_total,
            "by_provider_result": attempt_provider_result,
            "by_provider_platform_result": attempt_provider_platform_result,
            "provider_latency_ms": latency,
            "provider_task_age_ms": task_age
        },
        "backlog": {
            "pending_tasks": backlog.0,
            "retry_wait_tasks": backlog.1,
            "leased_tasks": backlog.2,
            "expired_leases": backlog.3,
            "failed_terminal_tasks": backlog.4,
            "succeeded_tasks": backlog.5,
            "skipped_tasks": backlog.6,
            "due_tasks": due_tasks,
            "received_intents": received_intents,
            "open_dead_letters": dead_letter_states.get("open").copied().unwrap_or(0),
            "oldest_inflight_task_age_seconds": oldest_inflight_age
        },
        "dead_letters": {
            "total": dead_letter_total,
            "by_state": dead_letter_states,
            "by_source_reason_state": dead_letter_sources
        },
        "replay": {
            "total_replays": replay.0,
            "replayed_dead_letters": replay.1,
            "discarded_dead_letters": replay.2
        }
    }))
}

fn count_map(rows: Vec<(String, i64)>) -> BTreeMap<String, i64> {
    rows.into_iter().collect()
}

fn nested_two(rows: Vec<(String, String, i64)>) -> BTreeMap<String, BTreeMap<String, i64>> {
    let mut out: BTreeMap<String, BTreeMap<String, i64>> = BTreeMap::new();
    for (outer, inner, count) in rows {
        out.entry(outer).or_default().insert(inner, count);
    }
    out
}

fn nested_three(
    rows: Vec<(String, String, String, i64)>,
) -> BTreeMap<String, BTreeMap<String, BTreeMap<String, i64>>> {
    let mut out: BTreeMap<String, BTreeMap<String, BTreeMap<String, i64>>> = BTreeMap::new();
    for (outer, middle, inner, count) in rows {
        out.entry(outer)
            .or_default()
            .entry(middle)
            .or_default()
            .insert(inner, count);
    }
    out
}

async fn replay(pool: &PgPool, dlq_id: SnowflakeId) -> Result<Value, SafeError> {
    let mut tx = pool.begin().await.map_err(db_unavailable)?;
    let row: Option<(String, SnowflakeId, String, String)> = sqlx::query_as(
        "SELECT source_type, source_id, state, reason_code FROM notification_dead_letters \
         WHERE dlq_id = $1 FOR UPDATE",
    )
    .bind(dlq_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(db_unavailable)?;
    let Some((source_type, source_id, state, reason)) = row else {
        return Err(SafeError("notifications_ops_dead_letter_not_found"));
    };
    if state == "replayed" {
        tx.commit().await.map_err(db_unavailable)?;
        return Ok(json!({
            "operation": "replay",
            "dlq_id": dlq_id.to_string(),
            "source_type": source_type,
            "source_id": source_id.to_string(),
            "replayed": false,
            "already_replayed": true
        }));
    }
    if state != "open" {
        return Err(SafeError("notifications_ops_dead_letter_not_open"));
    }

    let reset = match source_type.as_str() {
        "task" => replay_task(&mut tx, source_id).await?,
        "intent" => replay_intent(&mut tx, source_id).await?,
        "fanout" if reason == "fanout_precheck_timeout" => {
            let result = sqlx::query(
                "UPDATE notification_fanouts SET state = 'pending', started_at = now(), \
                        available_at = now(), failures = 0, last_error_code = NULL, \
                        generation = generation + 1 \
                 WHERE message_id = $1 AND state = 'failed'",
            )
            .bind(source_id)
            .execute(&mut *tx)
            .await
            .map_err(db_unavailable)?;
            if result.rows_affected() != 1 {
                return Err(SafeError("notifications_ops_fanout_not_replayable"));
            }
            0
        }
        _ => return Err(SafeError("notifications_ops_dead_letter_source_invalid")),
    };
    sqlx::query(
        "UPDATE notification_dead_letters \
         SET state = 'replayed', replay_count = replay_count + 1 \
         WHERE dlq_id = $1",
    )
    .bind(dlq_id)
    .execute(&mut *tx)
    .await
    .map_err(db_unavailable)?;
    tx.commit().await.map_err(db_unavailable)?;
    Ok(json!({
        "operation": "replay",
        "dlq_id": dlq_id.to_string(),
        "source_type": source_type,
        "source_id": source_id.to_string(),
        "replayed": true,
        "reset_tasks": reset
    }))
}

async fn replay_task(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    task_id: SnowflakeId,
) -> Result<i64, SafeError> {
    let row: Option<(String, SnowflakeId, Option<String>)> = sqlx::query_as(
        "SELECT state, intent_id, last_error_code FROM notification_tasks \
         WHERE task_id = $1 FOR UPDATE",
    )
    .bind(task_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db_unavailable)?;
    let Some((state, intent_id, last_error_code)) = row else {
        return Err(SafeError("notifications_ops_task_not_found"));
    };
    let replayable = state == "failed_terminal"
        || (state == "skipped" && last_error_code.as_deref() == Some("provider_precheck_timeout"));
    if !replayable {
        return Err(SafeError("notifications_ops_task_not_replayable"));
    }
    let intent_state: Option<String> = sqlx::query_scalar(
        "SELECT state FROM notification_intents WHERE intent_id = $1 FOR UPDATE",
    )
    .bind(intent_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db_unavailable)?;
    if intent_state.as_deref() != Some("processed") {
        return Err(SafeError("notifications_ops_task_parent_not_replayable"));
    }
    sqlx::query(
        "UPDATE notification_tasks \
         SET state = 'pending', attempts = 0, available_at = now(), \
             lease_owner = NULL, lease_until = NULL, last_error_code = NULL, \
             finished_at = NULL, updated_at = now() \
         WHERE task_id = $1",
    )
    .bind(task_id)
    .execute(&mut **tx)
    .await
    .map_err(db_unavailable)?;
    Ok(1)
}

async fn replay_intent(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    intent_id: SnowflakeId,
) -> Result<i64, SafeError> {
    let state: Option<String> = sqlx::query_scalar(
        "SELECT state FROM notification_intents WHERE intent_id = $1 FOR UPDATE",
    )
    .bind(intent_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db_unavailable)?;
    if state.as_deref() != Some("failed") {
        return Err(SafeError("notifications_ops_intent_not_replayable"));
    }
    let reset = sqlx::query(
        "UPDATE notification_tasks \
         SET state = 'pending', attempts = 0, available_at = now(), \
             lease_owner = NULL, lease_until = NULL, last_error_code = NULL, \
             finished_at = NULL, updated_at = now() \
         WHERE intent_id = $1 AND state = 'skipped' \
           AND last_error_code = 'provider_precheck_timeout'",
    )
    .bind(intent_id)
    .execute(&mut **tx)
    .await
    .map_err(db_unavailable)?
    .rows_affected();
    if reset == 0 {
        return Err(SafeError("notifications_ops_intent_not_replayable"));
    }
    sqlx::query(
        "UPDATE notification_intents SET state = 'processed' \
         WHERE intent_id = $1 AND state = 'failed'",
    )
    .bind(intent_id)
    .execute(&mut **tx)
    .await
    .map_err(db_unavailable)?;
    Ok(i64::try_from(reset).unwrap_or(i64::MAX))
}

async fn discard(pool: &PgPool, dlq_id: SnowflakeId) -> Result<Value, SafeError> {
    let mut tx = pool.begin().await.map_err(db_unavailable)?;
    let state: Option<String> = sqlx::query_scalar(
        "SELECT state FROM notification_dead_letters WHERE dlq_id = $1 FOR UPDATE",
    )
    .bind(dlq_id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(db_unavailable)?;
    let Some(state) = state else {
        return Err(SafeError("notifications_ops_dead_letter_not_found"));
    };
    if state == "replayed" {
        return Err(SafeError("notifications_ops_dead_letter_already_replayed"));
    }
    if state == "open" {
        sqlx::query("UPDATE notification_dead_letters SET state = 'discarded' WHERE dlq_id = $1")
            .bind(dlq_id)
            .execute(&mut *tx)
            .await
            .map_err(db_unavailable)?;
    } else if state != "discarded" {
        return Err(SafeError("notifications_ops_dead_letter_state_invalid"));
    }
    tx.commit().await.map_err(db_unavailable)?;
    Ok(json!({
        "operation": "discard",
        "dlq_id": dlq_id.to_string(),
        "discarded": true,
        "already_discarded": state == "discarded"
    }))
}

fn db_unavailable(_: sqlx::Error) -> SafeError {
    SafeError(DB_UNAVAILABLE)
}
