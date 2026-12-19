use sqlx::PgPool;
use std::sync::Arc;
use syncwave_platform::{
    health::{Dependencies, ExternalProbe, ProbeFuture},
    SafeError,
};

const REQUIRED_TABLES_SQL: &str = "\
    SELECT count(*) FROM information_schema.tables \
    WHERE table_schema = 'public' AND table_type = 'BASE TABLE' \
      AND table_name IN ( \
        'push_tokens', 'push_device_states', 'notification_intents', \
        'notification_tasks', 'notification_attempts', 'notification_dead_letters' \
      )";

const REQUIRED_WORKER_COLUMNS_SQL: &str = "\
    SELECT count(*) FROM information_schema.columns \
    WHERE table_schema = 'public' AND table_name = 'notification_intents' \
      AND column_name IN ('shard', 'offline_push')";

pub(crate) async fn require_schema(pool: &PgPool) -> Result<(), SafeError> {
    let tables: i64 = sqlx::query_scalar(REQUIRED_TABLES_SQL)
        .fetch_one(pool)
        .await
        .map_err(|_| SafeError("notifications_schema_unavailable"))?;
    let columns: i64 = sqlx::query_scalar(REQUIRED_WORKER_COLUMNS_SQL)
        .fetch_one(pool)
        .await
        .map_err(|_| SafeError("notifications_schema_unavailable"))?;
    if tables != 6 || columns != 2 {
        return Err(SafeError("notifications_schema_unavailable"));
    }
    Ok(())
}

/// Registers a required readiness probe for the six Notifications tables and
/// the task-9.5 intent worker columns.
///
/// Platform dependency checks already validate PostgreSQL connectivity, role
/// identity and NATS JetStream access at startup. This probe prevents a
/// process with an unmigrated or under-granted database from reporting ready.
pub(crate) fn register_readiness_probe(deps: &Dependencies) -> Result<(), SafeError> {
    let pool = deps
        .postgres
        .clone()
        .ok_or(SafeError("notifications_database_required"))?;
    let probe_pool = pool.clone();
    deps.register_probe(ExternalProbe {
        name: "notifications_schema",
        required: true,
        probe: Arc::new(move || -> ProbeFuture {
            let pool = probe_pool.clone();
            Box::pin(async move { require_schema(&pool).await })
        }),
    });
    Ok(())
}
