//! Offline-intent worker (openim-im-parity task 9.5).
//!
//! The worker claims Redis shard ownership, consumes the durable intent
//! stream, persists intents/tasks before ACKing, and rechecks Identity,
//! Collaboration and Realtime current facts before leaving provider tasks
//! pending. Provider clients are configured in 9.7; task dispatch, leasing,
//! attempts and retries belong to 9.8.

use crate::{
    config::NotificationsWorkerConfig,
    intent::{dead_letter_snapshot, parse_intent, DeadLetterIntent, OfflinePush},
    owner_redis::OwnerRedis,
    precheck::{
        self, EligibilityOutcome, IdentitySetting, PrecheckClients, PrecheckError, TargetQuery,
    },
    providers::{DeliveryClass, ProviderClients, ProviderMessage},
    runtime::NotificationRuntime,
    schema,
    store::{
        AttemptFinalization, AttemptFinalizeOutcome, AttemptTransition, DeadLetterInsert, DueTask,
        EnsureOutcome, IntentStore, IntentStoreError, LeaseRecovery, PendingTask, ReceivedIntent,
    },
    topology::{
        consumer_name, dlq_subject, intent_subject, owner_key, STREAM_NOTIFICATION_INTENTS,
    },
};
use async_nats::{
    jetstream::{
        self,
        consumer::{pull, PullConsumer},
        AckKind,
    },
    HeaderMap,
};
use chrono::{DateTime, Utc};
use futures_util::StreamExt;
use sqlx::postgres::PgPoolOptions;
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use syncwave_platform::{
    id::{random_correlation_id, IdGenerator, IdNamespace, SnowflakeId},
    SafeError,
};
use tokio::{task::JoinSet, time::MissedTickBehavior};
use tokio_util::sync::CancellationToken;

const FETCH_EXPIRES: Duration = Duration::from_secs(2);
const FETCH_ERROR_BACKOFF: Duration = Duration::from_millis(500);
const NAK_DELAY: Duration = Duration::from_millis(500);
const SWEEP_BATCH: i64 = 50;
const DLQ_PUBLISH_TIMEOUT: Duration = Duration::from_secs(5);
const WORKER_PG_MAX_CONNECTIONS: u32 = 8;
const PRECHECK_TIMEOUT_CODE: &str = "provider_precheck_timeout";
const PERMISSION_CODE: &str = "permission_recheck_failed";
const INVALID_INTENT_CODE: &str = "notification_intent_invalid";
const TOKEN_INVALID_CODE: &str = "push_token_invalid";
const FOREGROUND_SKIP_CODE: &str = "foreground_online";
const TASK_DISPATCH_BATCH: i64 = 20;
const PRECHECK_PENDING_CODE: &str = "provider_precheck_pending";
const PROVIDER_DISABLED_CODE: &str = "provider_not_configured";
const TASK_PAYLOAD_INVALID_CODE: &str = "notification_intent_invalid";

struct WorkerContext {
    config: NotificationsWorkerConfig,
    js: jetstream::Context,
    redis: OwnerRedis,
    store: IntentStore,
    ids: IdGenerator,
    prechecks: PrecheckClients,
    providers: ProviderClients,
}

pub async fn run() -> Result<(), SafeError> {
    let config = NotificationsWorkerConfig::from_env()?;
    let runtime = NotificationRuntime::connect(config.runtime.clone()).await?;
    runtime.validate_setup().await?;

    let pool = PgPoolOptions::new()
        .max_connections(WORKER_PG_MAX_CONNECTIONS)
        .acquire_timeout(Duration::from_secs(5))
        .connect(&config.postgres_url)
        .await
        .map_err(|_| SafeError("notifications_postgres_unavailable"))?;
    schema::require_schema(&pool).await?;
    let ids = IdGenerator::new(IdNamespace::Notifications, config.snowflake_instance_id)
        .map_err(|_| SafeError("notifications_id_generator_init_failed"))?;
    let prechecks = PrecheckClients::new(
        config.identity_internal_url.clone(),
        config.identity_service_token.clone(),
        config.collaboration_internal_url.clone(),
        config.collaboration_service_token.clone(),
        config.realtime_internal_url.clone(),
        config.realtime_service_token.clone(),
        config.http_timeout,
    )?;
    let providers =
        ProviderClients::connect(&config.provider_settings, config.http_timeout).await?;
    let enabled_providers: Vec<String> = providers
        .provider_names()
        .into_iter()
        .map(str::to_string)
        .collect();
    let ctx = Arc::new(WorkerContext {
        js: runtime.js.clone(),
        redis: runtime.redis.clone(),
        store: IntentStore::new(pool, enabled_providers),
        ids,
        prechecks,
        providers,
        config,
    });

    let stream = ctx
        .js
        .get_stream(STREAM_NOTIFICATION_INTENTS)
        .await
        .map_err(|_| SafeError("notifications_intent_stream_unavailable"))?;
    let mut consumers = Vec::with_capacity(ctx.config.runtime.shards as usize);
    for shard in 0..ctx.config.runtime.shards {
        let consumer = stream
            .get_consumer::<pull::Config>(&consumer_name(shard))
            .await
            .map_err(|_| SafeError("notifications_intent_consumer_unavailable"))?;
        consumers.push((shard, consumer));
    }

    let ttl_ms = u64::try_from(ctx.config.runtime.owner_ttl.as_millis())
        .map_err(|_| SafeError("notifications_invalid_owner_ttl"))?;
    let worker_value = format!(
        "notifications-worker:{}:{}",
        std::process::id(),
        random_correlation_id()
    );
    let mut owned = Vec::new();
    let mut tokens = Vec::new();
    let mut assignments = Vec::new();
    for (shard, consumer) in consumers {
        let key = owner_key(shard);
        match ctx.redis.acquire_owner(&key, &worker_value, ttl_ms).await {
            Ok(true) => {
                match ctx.redis.renew_owner(&key, &worker_value, ttl_ms).await {
                    Ok(true) => {}
                    Ok(false) => {
                        let _ = ctx.redis.release_owner(&key, &worker_value).await;
                        release_owned(&ctx.redis, &owned, &worker_value).await;
                        return Err(SafeError("notifications_owner_renewal_failed"));
                    }
                    Err(_) => {
                        let _ = ctx.redis.release_owner(&key, &worker_value).await;
                        release_owned(&ctx.redis, &owned, &worker_value).await;
                        return Err(SafeError("notifications_redis_unavailable"));
                    }
                }
                let token = CancellationToken::new();
                owned.push(shard);
                tokens.push(token.clone());
                assignments.push((shard, consumer, token));
                tracing::info!(code = "notifications_owner_acquired", shard);
            }
            Ok(false) => {
                tracing::warn!(code = "notifications_owner_conflict", shard);
            }
            Err(_) => {
                release_owned(&ctx.redis, &owned, &worker_value).await;
                return Err(SafeError("notifications_redis_unavailable"));
            }
        }
    }
    if assignments.is_empty() {
        return Err(SafeError("notifications_owner_conflict"));
    }
    tracing::info!(
        code = "notifications_worker_ready",
        owned = assignments.len(),
        shards = ctx.config.runtime.shards,
        owner_ttl_ms = u64::try_from(ctx.config.runtime.owner_ttl.as_millis()).unwrap_or(u64::MAX),
        owner_heartbeat_ms =
            u64::try_from(ctx.config.runtime.owner_heartbeat.as_millis()).unwrap_or(u64::MAX),
        task_max_attempts = ctx.config.task_max_attempts,
        task_lease_ms =
            u64::try_from(ctx.config.task_lease.as_millis()).unwrap_or(u64::MAX),
        task_dispatch_interval_ms =
            u64::try_from(ctx.config.task_dispatch_interval.as_millis()).unwrap_or(u64::MAX),
        providers = ?ctx.providers.provider_names()
    );

    let mut tasks = JoinSet::new();
    for (shard, consumer, token) in assignments {
        tasks.spawn(run_shard(ctx.clone(), shard, consumer, token.clone()));
        tasks.spawn(run_task_shard(
            ctx.clone(),
            shard,
            worker_value.clone(),
            token,
        ));
    }
    let mut ticker = tokio::time::interval(ctx.config.runtime.owner_heartbeat);
    ticker.set_missed_tick_behavior(MissedTickBehavior::Skip);
    let shutdown = shutdown_signal();
    tokio::pin!(shutdown);
    let outcome: Result<(), SafeError> = loop {
        tokio::select! {
            biased;
            signal = &mut shutdown => {
                match signal {
                    Ok(()) => break Ok(()),
                    Err(error) => break Err(error),
                }
            }
            result = tasks.join_next(), if !tasks.is_empty() => {
                match result {
                    Some(Ok(())) => {
                        tracing::error!(code = "notifications_shard_task_ended");
                        break Err(SafeError("notifications_shard_task_failed"));
                    }
                    Some(Err(error)) => {
                        tracing::error!(code = "notifications_shard_task_panicked", error = %error);
                        break Err(SafeError("notifications_shard_task_failed"));
                    }
                    None => {}
                }
            }
            _ = ticker.tick() => {
                let mut failure = None;
                for shard in &owned {
                    match ctx
                        .redis
                        .renew_owner(&owner_key(*shard), &worker_value, ttl_ms)
                        .await
                    {
                        Ok(true) => {}
                        Ok(false) => {
                            tracing::warn!(code = "notifications_owner_lost", shard);
                            failure = Some(SafeError("notifications_owner_lost"));
                            break;
                        }
                        Err(_) => {
                            failure = Some(SafeError("notifications_redis_unavailable"));
                            break;
                        }
                    }
                }
                if let Some(error) = failure {
                    break Err(error);
                }
            }
        }
    };

    for token in &tokens {
        token.cancel();
    }
    while let Some(result) = tasks.join_next().await {
        if let Err(error) = result {
            tracing::error!(code = "notifications_shard_task_panicked", error = %error);
        }
    }
    release_owned(&ctx.redis, &owned, &worker_value).await;
    match outcome {
        Ok(()) => {
            tracing::info!(code = "notifications_worker_stopped");
            Ok(())
        }
        Err(error) => Err(error),
    }
}

async fn run_shard(
    ctx: Arc<WorkerContext>,
    shard: u32,
    consumer: PullConsumer,
    stop: CancellationToken,
) {
    let mut sweep = tokio::time::interval(ctx.config.sweep_interval);
    sweep.set_missed_tick_behavior(MissedTickBehavior::Skip);
    sweep.tick().await;
    if !stop.is_cancelled() {
        sweep_shard(&ctx, shard, &stop).await;
    }
    loop {
        if stop.is_cancelled() {
            break;
        }
        let mut messages = tokio::select! {
            biased;
            _ = stop.cancelled() => break,
            _ = sweep.tick() => {
                sweep_shard(&ctx, shard, &stop).await;
                continue;
            }
            result = consumer
                .fetch()
                .max_messages(1)
                .expires(FETCH_EXPIRES)
                .messages() => match result {
                    Ok(messages) => messages,
                    Err(_) => {
                        tracing::warn!(code = "notifications_intent_fetch_failed", shard);
                        tokio::select! {
                            _ = stop.cancelled() => break,
                            _ = tokio::time::sleep(FETCH_ERROR_BACKOFF) => {}
                        }
                        continue;
                    }
                },
        };
        while let Some(item) = tokio::select! {
            biased;
            _ = stop.cancelled() => None,
            item = messages.next() => item,
        } {
            match item {
                Ok(message) => {
                    if stop.is_cancelled() {
                        let (_, stream_sequence) = message_info(&message);
                        nak_message(&message, shard, stream_sequence).await;
                        break;
                    }
                    process_message(&ctx, shard, message, &stop).await;
                }
                Err(_) => {
                    tracing::warn!(code = "notifications_intent_message_receive_failed", shard);
                }
            }
        }
    }
}

async fn sweep_shard(ctx: &WorkerContext, shard: u32, stop: &CancellationToken) {
    let intents = match ctx.store.load_received_for_shard(shard, SWEEP_BATCH).await {
        Ok(intents) => intents,
        Err(_) => {
            tracing::warn!(code = "notifications_intent_sweep_state_unavailable", shard);
            return;
        }
    };
    for intent in intents {
        if stop.is_cancelled() {
            break;
        }
        if process_intent(ctx, shard, &intent, stop).await.is_err() {
            tracing::warn!(
                code = "notifications_intent_state_unavailable",
                shard,
                intent_id = %intent.intent_id
            );
        }
    }
}

async fn run_task_shard(
    ctx: Arc<WorkerContext>,
    shard: u32,
    worker_value: String,
    stop: CancellationToken,
) {
    let mut ticker = tokio::time::interval(ctx.config.task_dispatch_interval);
    ticker.set_missed_tick_behavior(MissedTickBehavior::Skip);
    // Tokio's first interval tick completes immediately. Consume it so a
    // configured interval is honored before the first provider dispatch.
    ticker.tick().await;
    loop {
        tokio::select! {
            biased;
            _ = stop.cancelled() => break,
            _ = ticker.tick() => {
                dispatch_due_tasks(&ctx, shard, &worker_value, &stop).await;
            }
        }
    }
}

async fn dispatch_due_tasks(
    ctx: &WorkerContext,
    shard: u32,
    worker_value: &str,
    stop: &CancellationToken,
) {
    let tasks = match ctx
        .store
        .due_tasks(shard, TASK_DISPATCH_BATCH, ctx.config.task_max_attempts)
        .await
    {
        Ok(tasks) => tasks,
        Err(_) => {
            tracing::warn!(code = "notifications_task_sweep_state_unavailable", shard);
            return;
        }
    };
    for task in tasks {
        if stop.is_cancelled() {
            break;
        }
        let task_id = task.task_id;
        let intent_id = task.intent_id;
        if process_due_task(ctx, shard, worker_value, task, stop)
            .await
            .is_err()
        {
            tracing::warn!(
                code = "notifications_task_state_unavailable",
                shard,
                task_id = %task_id,
                intent_id = %intent_id
            );
        }
    }
}

async fn process_due_task(
    ctx: &WorkerContext,
    shard: u32,
    worker_value: &str,
    mut task: DueTask,
    stop: &CancellationToken,
) -> Result<(), IntentStoreError> {
    if stop.is_cancelled() {
        return Ok(());
    }

    if task.state == "leased" {
        let reason = "provider_unknown_outcome";
        let snapshot = task_dead_letter_snapshot(
            &task,
            TaskDeadLetter {
                reason,
                attempts: task.attempts,
                max_attempts: ctx.config.task_max_attempts,
                retry_exhausted: task.attempts >= ctx.config.task_max_attempts,
                result_class: Some("unknown"),
                cause: "lease_expired",
                provider_code: None,
            },
        );
        let dlq_id = ctx.ids.next().map_err(|_| IntentStoreError)?;
        let dead_letter = DeadLetterInsert {
            dlq_id,
            reason_code: reason,
            snapshot: &snapshot,
        };
        match ctx
            .store
            .recover_expired_lease(task.task_id, ctx.config.task_max_attempts, dead_letter)
            .await?
        {
            LeaseRecovery::Gone => return Ok(()),
            LeaseRecovery::Requeued => {
                tracing::warn!(
                    code = "notifications_task_lease_reclaimed",
                    shard,
                    task_id = %task.task_id,
                    intent_id = %task.intent_id,
                    attempts = task.attempts
                );
                task.state = "pending".into();
            }
            LeaseRecovery::Failed {
                dead_letter_inserted,
            } => {
                tracing::error!(
                    code = "notifications_task_lease_exhausted",
                    shard,
                    task_id = %task.task_id,
                    intent_id = %task.intent_id,
                    attempts = task.attempts,
                    max_attempts = ctx.config.task_max_attempts
                );
                if dead_letter_inserted {
                    publish_task_dlq(ctx, shard, dlq_id, reason, &snapshot).await;
                }
                return Ok(());
            }
        }
    }

    if stop.is_cancelled() {
        return Ok(());
    }
    if !ctx.providers.is_configured(&task.provider) {
        let skipped = ctx
            .store
            .skip_due_task(task.task_id, PROVIDER_DISABLED_CODE, None)
            .await?;
        if skipped {
            tracing::warn!(
                code = "notifications_task_provider_disabled",
                shard,
                task_id = %task.task_id,
                intent_id = %task.intent_id,
                provider = %task.provider
            );
        }
        return Ok(());
    }

    let Some(offline_push) = task
        .offline_push
        .as_ref()
        .and_then(|value| serde_json::from_value::<OfflinePush>(value.clone()).ok())
    else {
        let skipped = ctx
            .store
            .skip_due_task(task.task_id, TASK_PAYLOAD_INVALID_CODE, None)
            .await?;
        if skipped {
            tracing::warn!(
                code = "notifications_task_payload_invalid",
                shard,
                task_id = %task.task_id,
                intent_id = %task.intent_id,
                provider = %task.provider
            );
        }
        return Ok(());
    };

    match precheck_due_task(ctx, &task).await {
        TaskPrecheck::Skip {
            reason,
            invalidate_token,
        } => {
            let skipped = ctx
                .store
                .skip_due_task(
                    task.task_id,
                    reason,
                    if invalidate_token {
                        Some(task.token_id)
                    } else {
                        None
                    },
                )
                .await?;
            if skipped {
                tracing::info!(
                    code = "notifications_task_precheck_skipped",
                    shard,
                    task_id = %task.task_id,
                    intent_id = %task.intent_id,
                    provider = %task.provider,
                    platform = %task.platform,
                    reason
                );
            }
        }
        TaskPrecheck::Pending => {
            let anchor = task.intent_created_at.min(task.intent_received_at);
            if precheck_expired(anchor, ctx.config.precheck_window) {
                let reason = PRECHECK_TIMEOUT_CODE;
                let snapshot = task_dead_letter_snapshot(
                    &task,
                    TaskDeadLetter {
                        reason,
                        attempts: task.attempts,
                        max_attempts: ctx.config.task_max_attempts,
                        retry_exhausted: false,
                        result_class: None,
                        cause: "precheck_timeout",
                        provider_code: None,
                    },
                );
                let dlq_id = ctx.ids.next().map_err(|_| IntentStoreError)?;
                let dead_letter = DeadLetterInsert {
                    dlq_id,
                    reason_code: reason,
                    snapshot: &snapshot,
                };
                let inserted = ctx
                    .store
                    .timeout_precheck_task(task.task_id, reason, dead_letter)
                    .await?;
                tracing::warn!(
                    code = "notifications_task_precheck_timeout",
                    shard,
                    task_id = %task.task_id,
                    intent_id = %task.intent_id,
                    attempts = task.attempts,
                    inserted
                );
                if inserted {
                    publish_task_dlq(ctx, shard, dlq_id, reason, &snapshot).await;
                }
            } else {
                let available_at = after_duration(Utc::now(), ctx.config.sweep_interval);
                let deferred = ctx
                    .store
                    .defer_due_task(task.task_id, available_at, PRECHECK_PENDING_CODE)
                    .await?;
                if deferred {
                    tracing::info!(
                        code = "notifications_task_precheck_pending",
                        shard,
                        task_id = %task.task_id,
                        intent_id = %task.intent_id,
                        provider = %task.provider
                    );
                }
            }
        }
        TaskPrecheck::Ready => {
            if stop.is_cancelled() {
                return Ok(());
            }
            let attempt_id = ctx.ids.next().map_err(|_| IntentStoreError)?;
            let lease_until = after_duration(Utc::now(), ctx.config.task_lease);
            let Some(claimed) = ctx
                .store
                .claim_provider_attempt(
                    task.task_id,
                    attempt_id,
                    worker_value,
                    lease_until,
                    ctx.config.task_max_attempts,
                )
                .await?
            else {
                tracing::info!(
                    code = "notifications_task_claim_skipped",
                    shard,
                    task_id = %task.task_id,
                    intent_id = %task.intent_id,
                    provider = %task.provider
                );
                return Ok(());
            };
            let Some(token) = task.token.as_ref() else {
                tracing::warn!(
                    code = "notifications_task_token_missing",
                    shard,
                    task_id = %task.task_id,
                    intent_id = %task.intent_id
                );
                return Ok(());
            };
            let message = ProviderMessage {
                token: token.token.clone(),
                platform: task.platform.clone(),
                title: offline_push.title.clone(),
                body: offline_push.desc.clone(),
                ex: offline_push.ex.clone(),
                ios_push_sound: offline_push.ios_push_sound.clone(),
                badge: task.badge_count,
                intent_id: task.intent_id,
                task_id: task.task_id,
            };
            tracing::info!(
                code = "notifications_task_attempt_started",
                shard,
                task_id = %task.task_id,
                intent_id = %task.intent_id,
                provider = %task.provider,
                platform = %task.platform,
                attempt = claimed.attempt_number,
                attempts = claimed.attempts
            );
            let started = Instant::now();
            let outcome = ctx.providers.send(&task.provider, &message).await;
            let elapsed = started.elapsed();
            let result_class = outcome.class.as_str();
            let error_code = if matches!(outcome.class, DeliveryClass::Success) {
                None
            } else {
                Some(outcome.error_code.unwrap_or("provider_unknown_outcome"))
            };
            let retry_exhausted = matches!(
                outcome.class,
                DeliveryClass::Retryable | DeliveryClass::Unknown
            ) && claimed.attempts >= ctx.config.task_max_attempts;
            let transition = match outcome.class {
                DeliveryClass::Success => AttemptTransition::Succeeded,
                DeliveryClass::InvalidToken => AttemptTransition::FailedTerminal {
                    invalidate_token: true,
                },
                DeliveryClass::Permanent => AttemptTransition::FailedTerminal {
                    invalidate_token: false,
                },
                DeliveryClass::Retryable | DeliveryClass::Unknown if retry_exhausted => {
                    AttemptTransition::FailedTerminal {
                        invalidate_token: false,
                    }
                }
                DeliveryClass::Retryable | DeliveryClass::Unknown => AttemptTransition::RetryWait {
                    available_at: retry_available_at(
                        Utc::now(),
                        claimed.attempts,
                        ctx.config.task_initial_backoff,
                        ctx.config.task_max_backoff,
                        task.task_id,
                    ),
                },
            };
            let snapshot = if matches!(transition, AttemptTransition::FailedTerminal { .. }) {
                Some(task_dead_letter_snapshot(
                    &task,
                    TaskDeadLetter {
                        reason: error_code.unwrap_or("provider_unknown_outcome"),
                        attempts: claimed.attempts,
                        max_attempts: ctx.config.task_max_attempts,
                        retry_exhausted,
                        result_class: Some(result_class),
                        cause: if retry_exhausted {
                            "max_attempts"
                        } else {
                            "provider_terminal"
                        },
                        provider_code: outcome.provider_code.as_deref(),
                    },
                ))
            } else {
                None
            };
            let dlq_id = if snapshot.is_some() {
                Some(ctx.ids.next().map_err(|_| IntentStoreError)?)
            } else {
                None
            };
            let dead_letter =
                snapshot
                    .as_ref()
                    .zip(dlq_id)
                    .map(|(snapshot, dlq_id)| DeadLetterInsert {
                        dlq_id,
                        reason_code: error_code.unwrap_or("provider_unknown_outcome"),
                        snapshot,
                    });
            let finalization = AttemptFinalization {
                task_id: task.task_id,
                attempt_id,
                worker_value,
                result_class,
                error_code,
                provider_code: outcome.provider_code.as_deref(),
                provider_message_id: outcome.provider_message_id.as_deref(),
                transition,
                dead_letter,
            };
            match ctx.store.finalize_task_attempt(finalization).await {
                Ok(AttemptFinalizeOutcome::Finalized {
                    dead_letter_inserted,
                }) => {
                    tracing::info!(
                        code = "notifications_task_attempt_finished",
                        shard,
                        task_id = %task.task_id,
                        intent_id = %task.intent_id,
                        provider = %task.provider,
                        platform = %task.platform,
                        attempt = claimed.attempt_number,
                        attempts = claimed.attempts,
                        result_class,
                        error_code = error_code.unwrap_or("none"),
                        duration_ms = u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX)
                    );
                    match transition {
                        AttemptTransition::Succeeded => {
                            tracing::info!(
                                code = "notifications_task_succeeded",
                                shard,
                                task_id = %task.task_id,
                                intent_id = %task.intent_id,
                                provider = %task.provider
                            );
                        }
                        AttemptTransition::RetryWait { .. } => {
                            tracing::info!(
                                code = "notifications_task_retry_scheduled",
                                shard,
                                task_id = %task.task_id,
                                intent_id = %task.intent_id,
                                provider = %task.provider,
                                attempts = claimed.attempts
                            );
                        }
                        AttemptTransition::FailedTerminal { .. } => {
                            tracing::warn!(
                                code = "notifications_task_failed_terminal",
                                shard,
                                task_id = %task.task_id,
                                intent_id = %task.intent_id,
                                provider = %task.provider,
                                attempts = claimed.attempts,
                                max_attempts = ctx.config.task_max_attempts,
                                retry_exhausted
                            );
                            if dead_letter_inserted {
                                publish_task_dlq(
                                    ctx,
                                    shard,
                                    dlq_id.expect("terminal task has a dead letter id"),
                                    error_code.unwrap_or("provider_unknown_outcome"),
                                    snapshot.as_ref().expect("terminal task has a snapshot"),
                                )
                                .await;
                            }
                        }
                    }
                }
                Ok(AttemptFinalizeOutcome::LeaseLost) => {
                    tracing::warn!(
                        code = "notifications_task_attempt_lease_lost",
                        shard,
                        task_id = %task.task_id,
                        intent_id = %task.intent_id,
                        provider = %task.provider,
                        attempt = claimed.attempt_number
                    );
                }
                Err(_) => {
                    tracing::warn!(
                        code = "notifications_task_attempt_state_unavailable",
                        shard,
                        task_id = %task.task_id,
                        intent_id = %task.intent_id,
                        provider = %task.provider
                    );
                }
            }
        }
    }
    Ok(())
}

enum TaskPrecheck {
    Ready,
    Skip {
        reason: &'static str,
        invalidate_token: bool,
    },
    Pending,
}

async fn precheck_due_task(ctx: &WorkerContext, task: &DueTask) -> TaskPrecheck {
    let Some(token) = task.token.as_ref() else {
        return TaskPrecheck::Skip {
            reason: TOKEN_INVALID_CODE,
            invalidate_token: false,
        };
    };
    if !due_task_token_valid(task) {
        return TaskPrecheck::Skip {
            reason: TOKEN_INVALID_CODE,
            invalidate_token: false,
        };
    }
    let query = TargetQuery {
        user_id: task.target_user_id,
        device_id: token.device_id,
        session_id: task.session_id,
        platform: task.platform.clone(),
    };
    match ctx
        .prechecks
        .session_status_batch(std::slice::from_ref(&query))
        .await
    {
        Ok(active) if active.len() == 1 => {
            if !active[0] {
                tracing::warn!(
                    code = "notifications_task_session_invalid",
                    task_id = %task.task_id,
                    intent_id = %task.intent_id
                );
                return TaskPrecheck::Skip {
                    reason: TOKEN_INVALID_CODE,
                    invalidate_token: true,
                };
            }
        }
        Ok(_) => {
            tracing::warn!(
                code = "notifications_task_session_status_shape_invalid",
                task_id = %task.task_id,
                intent_id = %task.intent_id
            );
            return TaskPrecheck::Pending;
        }
        Err(error) => {
            log_task_precheck_error("notifications_task_session_status_unavailable", error, task);
            return TaskPrecheck::Pending;
        }
    }

    match ctx.prechecks.global_recv_setting(task.target_user_id).await {
        Ok(IdentitySetting::Allowed) => {}
        Ok(IdentitySetting::Blocked) => {
            tracing::info!(
                code = "notifications_task_permission_blocked",
                task_id = %task.task_id,
                intent_id = %task.intent_id,
                dependency = "identity",
                detail = "global_recv_msg_opt_blocked"
            );
            return TaskPrecheck::Skip {
                reason: PERMISSION_CODE,
                invalidate_token: false,
            };
        }
        Ok(IdentitySetting::UserNotFound) => {
            tracing::info!(
                code = "notifications_task_permission_blocked",
                task_id = %task.task_id,
                intent_id = %task.intent_id,
                dependency = "identity",
                detail = "target_user_not_found"
            );
            return TaskPrecheck::Skip {
                reason: PERMISSION_CODE,
                invalidate_token: false,
            };
        }
        Err(error) => {
            log_task_precheck_error(
                "notifications_task_identity_settings_unavailable",
                error,
                task,
            );
            return TaskPrecheck::Pending;
        }
    }

    match ctx
        .prechecks
        .push_eligibility(
            task.intent_id,
            task.message_id,
            task.room_id,
            task.room_seq,
            task.target_user_id,
        )
        .await
    {
        Ok(EligibilityOutcome::Eligible) => {}
        Ok(EligibilityOutcome::Ineligible(detail)) => {
            tracing::info!(
                code = "notifications_task_permission_blocked",
                task_id = %task.task_id,
                intent_id = %task.intent_id,
                dependency = "collaboration",
                detail = %detail
            );
            return TaskPrecheck::Skip {
                reason: PERMISSION_CODE,
                invalidate_token: false,
            };
        }
        Ok(EligibilityOutcome::Pending(detail)) => {
            tracing::info!(
                code = "notifications_task_eligibility_pending",
                task_id = %task.task_id,
                intent_id = %task.intent_id,
                dependency = "collaboration",
                detail = %detail
            );
            return TaskPrecheck::Pending;
        }
        Err(error) => {
            log_task_precheck_error(
                "notifications_task_collaboration_eligibility_unavailable",
                error,
                task,
            );
            return TaskPrecheck::Pending;
        }
    }

    match ctx
        .prechecks
        .notification_targets(std::slice::from_ref(&query))
        .await
    {
        Ok(states) if states.len() == 1 => {
            if states[0].foreground {
                tracing::info!(
                    code = "notifications_task_foreground_online",
                    task_id = %task.task_id,
                    intent_id = %task.intent_id
                );
                return TaskPrecheck::Skip {
                    reason: FOREGROUND_SKIP_CODE,
                    invalidate_token: false,
                };
            }
        }
        Ok(_) => {
            tracing::warn!(
                code = "notifications_task_targets_shape_invalid",
                task_id = %task.task_id,
                intent_id = %task.intent_id
            );
            return TaskPrecheck::Pending;
        }
        Err(error) => {
            log_task_precheck_error(
                "notifications_task_realtime_targets_unavailable",
                error,
                task,
            );
            return TaskPrecheck::Pending;
        }
    }
    TaskPrecheck::Ready
}

fn due_task_token_valid(task: &DueTask) -> bool {
    task.token.as_ref().is_some_and(|token| {
        token.state == "active"
            && token.user_id == task.target_user_id
            && token.platform == task.platform
            && token.session_id == task.session_id
            && token.provider == task.provider
    })
}

fn log_task_precheck_error(code: &'static str, error: PrecheckError, task: &DueTask) {
    let dependency = match error {
        PrecheckError::Identity => "identity",
        PrecheckError::Collaboration => "collaboration",
        PrecheckError::Realtime => "realtime",
    };
    tracing::warn!(
        code,
        dependency,
        task_id = %task.task_id,
        intent_id = %task.intent_id
    );
}

fn after_duration(now: DateTime<Utc>, duration: Duration) -> DateTime<Utc> {
    let millis = i64::try_from(duration.as_millis()).unwrap_or(i64::MAX);
    now + chrono::Duration::milliseconds(millis)
}

fn retry_available_at(
    now: DateTime<Utc>,
    attempts: i32,
    initial: Duration,
    max: Duration,
    task_id: SnowflakeId,
) -> DateTime<Utc> {
    let max_ms = u64::try_from(max.as_millis()).unwrap_or(u64::MAX);
    let initial_ms = u64::try_from(initial.as_millis()).unwrap_or(u64::MAX);
    let exponent = u32::try_from(attempts.saturating_sub(1))
        .unwrap_or(0)
        .min(20);
    let base = initial_ms.saturating_mul(1u64 << exponent).min(max_ms);
    let mut x = (task_id.get() as u64)
        ^ (u64::try_from(attempts).unwrap_or(0)).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    x ^= x >> 30;
    x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 27;
    x = x.wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^= x >> 31;
    let jitter = base.saturating_mul(x % 21) / 100;
    let delay = base.saturating_add(jitter).min(max_ms);
    now + chrono::Duration::milliseconds(i64::try_from(delay).unwrap_or(i64::MAX))
}

struct TaskDeadLetter<'a> {
    reason: &'a str,
    attempts: i32,
    max_attempts: i32,
    retry_exhausted: bool,
    result_class: Option<&'a str>,
    cause: &'static str,
    provider_code: Option<&'a str>,
}

fn task_dead_letter_snapshot(task: &DueTask, details: TaskDeadLetter<'_>) -> serde_json::Value {
    serde_json::json!({
        "dlq_version": 1,
        "failed_at": Utc::now(),
        "source_type": "task",
        "source_id": task.task_id.to_string(),
        "reason": details.reason,
        "task_id": task.task_id.to_string(),
        "intent_id": task.intent_id.to_string(),
        "provider": task.provider,
        "platform": task.platform,
        "message_id": task.message_id.to_string(),
        "room_id": task.room_id.to_string(),
        "target_user_id": task.target_user_id.to_string(),
        "attempts": details.attempts,
        "max_attempts": details.max_attempts,
        "retry_exhausted": details.retry_exhausted,
        "result_class": details.result_class,
        "provider_code": details.provider_code,
        "cause": details.cause
    })
}

async fn publish_task_dlq(
    ctx: &WorkerContext,
    shard: u32,
    dlq_id: SnowflakeId,
    reason: &str,
    snapshot: &serde_json::Value,
) -> bool {
    let Ok(payload) = serde_json::to_vec(snapshot) else {
        tracing::warn!(
            code = "notifications_task_dlq_payload_invalid",
            shard,
            dlq_id = %dlq_id,
            reason
        );
        return false;
    };
    let mut headers = HeaderMap::new();
    headers.insert("Nats-Msg-Id", format!("notifications-dlq:task:{dlq_id}"));
    headers.insert("X-Syncwave-Dlq-Reason", reason.to_string());
    headers.insert("X-Syncwave-Source-Type", "task".to_string());
    let publish = tokio::time::timeout(DLQ_PUBLISH_TIMEOUT, async {
        let ack = ctx
            .js
            .publish_with_headers(dlq_subject(shard), headers, payload.into())
            .await
            .map_err(|_| ())?;
        ack.await.map(|_| ()).map_err(|_| ())
    })
    .await;
    if matches!(publish, Ok(Ok(()))) {
        tracing::warn!(
            code = "notifications_task_dlq_published",
            shard,
            dlq_id = %dlq_id,
            reason
        );
        true
    } else {
        tracing::error!(
            code = "notifications_task_dlq_publish_failed",
            shard,
            dlq_id = %dlq_id,
            reason
        );
        false
    }
}

async fn process_message(
    ctx: &WorkerContext,
    shard: u32,
    message: jetstream::Message,
    stop: &CancellationToken,
) {
    let (delivered, stream_sequence) = message_info(&message);
    let raw = message.payload.clone();
    let subject = message.subject.to_string();
    let parsed = parse_intent(&raw, shard, ctx.config.runtime.shards);
    let intent = match parsed {
        Ok(intent) => intent,
        Err(_) => {
            let Some(source_id) = fallback_source_id(ctx, stream_sequence) else {
                tracing::error!(
                    code = "notifications_intent_dlq_source_unavailable",
                    shard,
                    delivered,
                    stream_sequence
                );
                nak_message(&message, shard, stream_sequence).await;
                return;
            };
            let snapshot = dead_letter_snapshot(
                source_id,
                INVALID_INTENT_CODE,
                stream_sequence,
                &subject,
                None,
            );
            if publish_intent_dlq(ctx, shard, source_id, INVALID_INTENT_CODE, &snapshot).await {
                tracing::warn!(
                    code = "notifications_intent_malformed",
                    shard,
                    delivered,
                    stream_sequence
                );
                ack_message(&message, shard, stream_sequence).await;
            } else {
                nak_message(&message, shard, stream_sequence).await;
            }
            return;
        }
    };

    match ctx.store.ensure_intent(&ctx.ids, &intent, shard).await {
        Err(_) => {
            tracing::warn!(
                code = "notifications_intent_persist_failed",
                shard,
                delivered,
                stream_sequence
            );
            nak_message(&message, shard, stream_sequence).await;
        }
        Ok(EnsureOutcome::IntentIdConflict) => {
            let snapshot = dead_letter_snapshot(
                intent.intent_id,
                INVALID_INTENT_CODE,
                stream_sequence,
                &subject,
                Some(DeadLetterIntent::from(&intent)),
            );
            if publish_intent_dlq(ctx, shard, intent.intent_id, INVALID_INTENT_CODE, &snapshot)
                .await
            {
                tracing::warn!(
                    code = "notifications_intent_id_conflict",
                    shard,
                    delivered,
                    stream_sequence,
                    intent_id = %intent.intent_id
                );
                ack_message(&message, shard, stream_sequence).await;
            } else {
                nak_message(&message, shard, stream_sequence).await;
            }
        }
        Ok(EnsureOutcome::Ready {
            intent_id,
            state,
            created,
            tasks_created,
        }) => {
            if created {
                if state == "no_target" {
                    tracing::info!(
                        code = "notifications_intent_no_target",
                        shard,
                        intent_id = %intent_id
                    );
                } else {
                    tracing::info!(
                        code = "notifications_intent_received",
                        shard,
                        intent_id = %intent_id,
                        tasks = tasks_created
                    );
                }
            } else {
                tracing::info!(
                    code = "notifications_intent_duplicate",
                    shard,
                    intent_id = %intent_id,
                    state = %state
                );
            }
            // The intent and any new tasks are committed before ACK. Pending
            // work is then retried by the durable sweep (or immediately here)
            // without consuming provider attempts.
            ack_message(&message, shard, stream_sequence).await;
            if state == "received" && !stop.is_cancelled() {
                match ctx.store.load_received_intent(intent_id).await {
                    Ok(Some(received)) => {
                        if process_intent(ctx, shard, &received, stop).await.is_err() {
                            tracing::warn!(
                                code = "notifications_intent_state_unavailable",
                                shard,
                                intent_id = %received.intent_id
                            );
                        }
                    }
                    Ok(None) => {}
                    Err(_) => {
                        tracing::warn!(
                            code = "notifications_intent_state_unavailable",
                            shard,
                            intent_id = %intent_id
                        );
                    }
                }
            }
        }
    }
}

async fn process_intent(
    ctx: &WorkerContext,
    shard: u32,
    intent: &ReceivedIntent,
    stop: &CancellationToken,
) -> Result<(), IntentStoreError> {
    if stop.is_cancelled() {
        return Ok(());
    }
    let pending = ctx.store.pending_tasks(intent.intent_id).await?;
    if pending.is_empty() {
        let changed = ctx
            .store
            .mark_processed_if_no_pending(intent.intent_id)
            .await?;
        if changed > 0 {
            tracing::info!(
                code = "notifications_intent_processed",
                shard,
                intent_id = %intent.intent_id,
                reason = "no_pending_tasks"
            );
        }
        return Ok(());
    }
    if precheck_expired(
        intent.created_at.min(intent.received_at),
        ctx.config.precheck_window,
    ) {
        return timeout_intent(ctx, shard, intent, stop).await;
    }

    skip_invalid_token_tasks(ctx, intent.intent_id, &pending).await?;
    if ctx.store.pending_count(intent.intent_id).await? == 0 {
        ctx.store
            .mark_processed_if_no_pending(intent.intent_id)
            .await?;
        tracing::info!(
            code = "notifications_intent_processed",
            shard,
            intent_id = %intent.intent_id,
            reason = "tokens_invalid"
        );
        return Ok(());
    }
    if !skip_inactive_session_tasks(ctx, intent, &pending).await? {
        return Ok(());
    }
    if ctx.store.pending_count(intent.intent_id).await? == 0 {
        ctx.store
            .mark_processed_if_no_pending(intent.intent_id)
            .await?;
        tracing::info!(
            code = "notifications_intent_processed",
            shard,
            intent_id = %intent.intent_id,
            reason = "identity_sessions_inactive"
        );
        return Ok(());
    }
    if stop.is_cancelled() {
        return Ok(());
    }

    match ctx
        .prechecks
        .global_recv_setting(intent.target_user_id)
        .await
    {
        Ok(IdentitySetting::Allowed) => {}
        Ok(IdentitySetting::Blocked) => {
            skip_for_permission(ctx, intent, "global_recv_msg_opt_blocked").await?;
            return Ok(());
        }
        Ok(IdentitySetting::UserNotFound) => {
            skip_for_permission(ctx, intent, "target_user_not_found").await?;
            return Ok(());
        }
        Err(error) => {
            log_precheck_error("identity_receive_settings_unavailable", error, intent);
            return Ok(());
        }
    }
    if stop.is_cancelled() {
        return Ok(());
    }

    match ctx
        .prechecks
        .push_eligibility(
            intent.intent_id,
            intent.message_id,
            intent.room_id,
            intent.room_seq,
            intent.target_user_id,
        )
        .await
    {
        Ok(EligibilityOutcome::Eligible) => {}
        Ok(EligibilityOutcome::Ineligible(detail)) => {
            skip_for_permission(ctx, intent, &detail).await?;
            return Ok(());
        }
        Ok(EligibilityOutcome::Pending(detail)) => {
            tracing::info!(
                code = "notifications_intent_pending",
                shard,
                intent_id = %intent.intent_id,
                reason = %detail
            );
            return Ok(());
        }
        Err(error) => {
            log_precheck_error("collaboration_push_eligibility_unavailable", error, intent);
            return Ok(());
        }
    }

    let pending = ctx.store.pending_tasks(intent.intent_id).await?;
    if pending.is_empty() {
        ctx.store
            .mark_processed_if_no_pending(intent.intent_id)
            .await?;
        return Ok(());
    }
    skip_invalid_token_tasks(ctx, intent.intent_id, &pending).await?;
    if ctx.store.pending_count(intent.intent_id).await? == 0 {
        ctx.store
            .mark_processed_if_no_pending(intent.intent_id)
            .await?;
        tracing::info!(
            code = "notifications_intent_processed",
            shard,
            intent_id = %intent.intent_id,
            reason = "tokens_invalid"
        );
        return Ok(());
    }
    if stop.is_cancelled() {
        return Ok(());
    }

    let mut states = Vec::with_capacity(pending.len());
    for chunk in pending.chunks(precheck::REALTIME_TARGET_BATCH) {
        if stop.is_cancelled() {
            return Ok(());
        }
        let queries: Vec<TargetQuery> = chunk
            .iter()
            .map(|task| TargetQuery {
                user_id: task.target_user_id,
                device_id: task
                    .token_device_id
                    .expect("token was validated before realtime precheck"),
                session_id: task.session_id,
                platform: task.platform.clone(),
            })
            .collect();
        match ctx.prechecks.notification_targets(&queries).await {
            Ok(chunk_states) => states.extend(chunk_states),
            Err(error) => {
                log_precheck_error("realtime_notification_targets_unavailable", error, intent);
                return Ok(());
            }
        }
    }
    if stop.is_cancelled() {
        return Ok(());
    }
    if precheck_expired(
        intent.created_at.min(intent.received_at),
        ctx.config.precheck_window,
    ) {
        return timeout_intent(ctx, shard, intent, stop).await;
    }

    let foreground: Vec<SnowflakeId> = pending
        .iter()
        .zip(states.iter())
        .filter(|(_, state)| state.foreground)
        .map(|(task, _)| task.task_id)
        .collect();
    if !foreground.is_empty() {
        let skipped = ctx
            .store
            .skip_tasks(intent.intent_id, &foreground, FOREGROUND_SKIP_CODE)
            .await?;
        tracing::info!(
            code = "notifications_task_foreground_skipped",
            shard,
            intent_id = %intent.intent_id,
            skipped
        );
    }
    ctx.store.mark_processed(intent.intent_id).await?;
    tracing::info!(
        code = "notifications_intent_processed",
        shard,
        intent_id = %intent.intent_id,
        remaining_pending = pending.len().saturating_sub(foreground.len()),
        reason = "precheck_eligible"
    );
    Ok(())
}

async fn skip_invalid_token_tasks(
    ctx: &WorkerContext,
    intent_id: SnowflakeId,
    pending: &[PendingTask],
) -> Result<(), IntentStoreError> {
    let invalid: Vec<SnowflakeId> = pending
        .iter()
        .filter(|task| !token_binding_valid(task))
        .map(|task| task.task_id)
        .collect();
    if invalid.is_empty() {
        return Ok(());
    }
    let skipped = ctx
        .store
        .skip_tasks(intent_id, &invalid, TOKEN_INVALID_CODE)
        .await?;
    tracing::warn!(
        code = "notifications_task_token_invalid",
        intent_id = %intent_id,
        skipped
    );
    Ok(())
}

fn token_binding_valid(task: &PendingTask) -> bool {
    task.token_state.as_deref() == Some("active")
        && task.token_device_id.is_some()
        && task.token_user_id == Some(task.target_user_id)
        && task.token_platform.as_deref() == Some(task.platform.as_str())
        && task.token_session_id == Some(task.session_id)
        && task.token_provider.as_deref() == Some(task.provider.as_str())
}

async fn skip_inactive_session_tasks(
    ctx: &WorkerContext,
    intent: &ReceivedIntent,
    pending: &[PendingTask],
) -> Result<bool, IntentStoreError> {
    let active_tasks: Vec<&PendingTask> = pending
        .iter()
        .filter(|task| token_binding_valid(task))
        .collect();
    let mut inactive_tasks = Vec::new();
    let mut inactive_tokens = Vec::new();
    for chunk in active_tasks.chunks(precheck::IDENTITY_SESSION_BATCH) {
        let queries: Vec<TargetQuery> = chunk
            .iter()
            .map(|task| TargetQuery {
                user_id: task.target_user_id,
                device_id: task
                    .token_device_id
                    .expect("token binding was validated before session precheck"),
                session_id: task.session_id,
                platform: task.platform.clone(),
            })
            .collect();
        match ctx.prechecks.session_status_batch(&queries).await {
            Ok(states) => {
                for (task, active) in chunk.iter().zip(states.iter()) {
                    if !active {
                        inactive_tasks.push(task.task_id);
                        inactive_tokens.push(task.token_id);
                    }
                }
            }
            Err(error) => {
                log_precheck_error("identity_session_status_batch_unavailable", error, intent);
                return Ok(false);
            }
        }
    }
    if inactive_tasks.is_empty() {
        return Ok(true);
    }
    let invalidated = ctx.store.invalidate_tokens(&inactive_tokens).await?;
    let skipped = ctx
        .store
        .skip_tasks(intent.intent_id, &inactive_tasks, TOKEN_INVALID_CODE)
        .await?;
    tracing::warn!(
        code = "notifications_task_session_invalid",
        intent_id = %intent.intent_id,
        skipped,
        invalidated,
        detail = "identity_session_invalid_or_binding_mismatch"
    );
    Ok(true)
}

async fn skip_for_permission(
    ctx: &WorkerContext,
    intent: &ReceivedIntent,
    detail: &str,
) -> Result<(), IntentStoreError> {
    let skipped = ctx
        .store
        .skip_all_pending_and_mark_processed(intent.intent_id, PERMISSION_CODE)
        .await?;
    tracing::info!(
        code = "notifications_intent_permission_skipped",
        intent_id = %intent.intent_id,
        reason = detail,
        skipped
    );
    Ok(())
}

async fn timeout_intent(
    ctx: &WorkerContext,
    shard: u32,
    intent: &ReceivedIntent,
    stop: &CancellationToken,
) -> Result<(), IntentStoreError> {
    if stop.is_cancelled() {
        return Ok(());
    }
    let snapshot = dead_letter_snapshot(
        intent.intent_id,
        PRECHECK_TIMEOUT_CODE,
        0,
        &intent_subject(shard),
        Some(DeadLetterIntent {
            intent_id: intent.intent_id,
            message_id: intent.message_id,
            room_id: intent.room_id,
            target_user_id: intent.target_user_id,
        }),
    );
    if !publish_intent_dlq(
        ctx,
        shard,
        intent.intent_id,
        PRECHECK_TIMEOUT_CODE,
        &snapshot,
    )
    .await
    {
        tracing::warn!(
            code = "notifications_intent_timeout_dlq_pending",
            shard,
            intent_id = %intent.intent_id
        );
        return Ok(());
    }
    if stop.is_cancelled() {
        return Ok(());
    }
    let skipped = ctx
        .store
        .fail_timeout(intent.intent_id, PRECHECK_TIMEOUT_CODE)
        .await?;
    tracing::warn!(
        code = "notifications_intent_timeout",
        shard,
        intent_id = %intent.intent_id,
        skipped
    );
    Ok(())
}

async fn publish_intent_dlq(
    ctx: &WorkerContext,
    shard: u32,
    source_id: SnowflakeId,
    reason: &str,
    snapshot: &serde_json::Value,
) -> bool {
    if ctx
        .store
        .ensure_dead_letter(&ctx.ids, source_id, reason, snapshot)
        .await
        .is_err()
    {
        tracing::warn!(
            code = "notifications_intent_dlq_state_unavailable",
            shard,
            source_id = %source_id,
            reason
        );
        return false;
    }
    let Ok(payload) = serde_json::to_vec(snapshot) else {
        tracing::warn!(
            code = "notifications_intent_dlq_payload_invalid",
            shard,
            source_id = %source_id
        );
        return false;
    };
    let mut headers = HeaderMap::new();
    headers.insert(
        "Nats-Msg-Id",
        format!("notifications-dlq:intent:{source_id}:{reason}"),
    );
    headers.insert("X-Syncwave-Dlq-Reason", reason.to_string());
    headers.insert("X-Syncwave-Source-Type", "intent".to_string());
    let publish = tokio::time::timeout(DLQ_PUBLISH_TIMEOUT, async {
        let ack = ctx
            .js
            .publish_with_headers(dlq_subject(shard), headers, payload.into())
            .await
            .map_err(|_| ())?;
        ack.await.map(|_| ()).map_err(|_| ())
    })
    .await;
    if matches!(publish, Ok(Ok(()))) {
        tracing::warn!(
            code = "notifications_intent_dlq_published",
            shard,
            source_id = %source_id,
            reason
        );
        true
    } else {
        tracing::error!(
            code = "notifications_intent_dlq_publish_failed",
            shard,
            source_id = %source_id,
            reason
        );
        false
    }
}

fn fallback_source_id(ctx: &WorkerContext, stream_sequence: u64) -> Option<SnowflakeId> {
    if let Ok(raw) = i64::try_from(stream_sequence) {
        if let Ok(id) = SnowflakeId::from_raw(raw) {
            return Some(id);
        }
    }
    ctx.ids.next().ok()
}

fn precheck_expired(anchor: DateTime<Utc>, window: Duration) -> bool {
    let window_ms = i64::try_from(window.as_millis()).unwrap_or(i64::MAX);
    Utc::now().signed_duration_since(anchor).num_milliseconds() >= window_ms
}

fn log_precheck_error(code: &'static str, error: PrecheckError, intent: &ReceivedIntent) {
    let dependency = match error {
        PrecheckError::Identity => "identity",
        PrecheckError::Collaboration => "collaboration",
        PrecheckError::Realtime => "realtime",
    };
    tracing::warn!(
        code,
        dependency,
        intent_id = %intent.intent_id
    );
}

fn message_info(message: &jetstream::Message) -> (u64, u64) {
    match message.info() {
        Ok(info) => (
            u64::try_from(info.delivered).unwrap_or(0),
            info.stream_sequence,
        ),
        Err(_) => (1, 0),
    }
}

async fn ack_message(message: &jetstream::Message, shard: u32, stream_sequence: u64) {
    if message.ack().await.is_err() {
        tracing::warn!(
            code = "notifications_intent_ack_failed",
            shard,
            stream_sequence
        );
    }
}

async fn nak_message(message: &jetstream::Message, shard: u32, stream_sequence: u64) {
    if message
        .ack_with(AckKind::Nak(Some(NAK_DELAY)))
        .await
        .is_err()
    {
        tracing::warn!(
            code = "notifications_intent_nak_failed",
            shard,
            stream_sequence
        );
    }
}

async fn release_owned(redis: &OwnerRedis, owned: &[u32], worker_value: &str) {
    for shard in owned {
        if redis
            .release_owner(&owner_key(*shard), worker_value)
            .await
            .is_err()
        {
            tracing::warn!(code = "notifications_owner_release_failed", shard);
        }
    }
}

async fn shutdown_signal() -> Result<(), SafeError> {
    #[cfg(unix)]
    {
        let mut terminate =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
                .map_err(|_| SafeError("signal_registration_failed"))?;
        tokio::select! {
            result = tokio::signal::ctrl_c() => result.map_err(|_| SafeError("signal_registration_failed")),
            _ = terminate.recv() => Ok(()),
        }
    }
    #[cfg(not(unix))]
    {
        tokio::signal::ctrl_c()
            .await
            .map_err(|_| SafeError("signal_registration_failed"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn task_retry_backoff_is_deterministic_and_bounded() {
        let now = Utc::now();
        let id = SnowflakeId::from_raw(987_654_321).expect("positive snowflake");
        let initial = Duration::from_millis(1_000);
        let max = Duration::from_millis(8_000);

        let first = retry_available_at(now, 1, initial, max, id);
        let first_ms = first.signed_duration_since(now).num_milliseconds();
        assert!((1_000..=1_200).contains(&first_ms));
        assert_eq!(first, retry_available_at(now, 1, initial, max, id));

        let later = retry_available_at(now, 2, initial, max, id);
        let later_ms = later.signed_duration_since(now).num_milliseconds();
        assert!((2_000..=2_400).contains(&later_ms));

        let capped = retry_available_at(now, 9, initial, max, id);
        assert_eq!(capped.signed_duration_since(now).num_milliseconds(), 8_000);
    }
}
