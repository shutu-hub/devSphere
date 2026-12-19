use crate::{config::Service, SafeError};
use sqlx::{migrate::Migrator, postgres::PgPoolOptions};
use std::time::Duration;
use url::Url;

const MIGRATION_CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const MIGRATION_RUN_TIMEOUT: Duration = Duration::from_secs(60);

/// Validates a migration URL without storing it or including it in diagnostics.
pub fn validate_migration_endpoint(service: Service, raw: &str) -> Result<(), SafeError> {
    let database = service
        .pg_role()
        .map(|(database, _)| database)
        .ok_or(SafeError("migration_not_supported"))?;
    let role = service
        .migrator_role()
        .ok_or(SafeError("migration_not_supported"))?;
    let parsed = Url::parse(raw.trim()).map_err(|_| SafeError("migration_invalid_url"))?;
    if !matches!(parsed.scheme(), "postgres" | "postgresql") || parsed.host_str().is_none() {
        return Err(SafeError("migration_invalid_url"));
    }
    if parsed.query().is_some() || parsed.fragment().is_some() {
        return Err(SafeError("migration_query_not_allowed"));
    }
    if parsed.path().trim_start_matches('/') != database
        || parsed.username() != role
        || parsed.password().is_none()
    {
        return Err(SafeError("migration_endpoint_mismatch"));
    }
    Ok(())
}

/// Runs one service's versioned migrations with a dedicated migrator URL.
/// Runtime service startup never calls this function.
pub async fn run(service: Service, migrator: Migrator) -> Result<(), SafeError> {
    let env_key = service
        .migrate_env_key()
        .ok_or(SafeError("migration_not_supported"))?;
    let raw = std::env::var(env_key)
        .ok()
        .filter(|value| !value.trim().is_empty())
        .ok_or(SafeError("migration_missing_url"))?;
    validate_migration_endpoint(service, &raw)?;
    let pool = tokio::time::timeout(
        MIGRATION_CONNECT_TIMEOUT,
        PgPoolOptions::new()
            .max_connections(1)
            .acquire_timeout(MIGRATION_CONNECT_TIMEOUT)
            .connect(&raw),
    )
    .await
    .map_err(|_| SafeError("migration_connect_timeout"))?
    .map_err(|_| SafeError("migration_connect_failed"))?;
    let result = tokio::time::timeout(MIGRATION_RUN_TIMEOUT, migrator.run(&pool))
        .await
        .map_err(|_| SafeError("migration_timeout"))?
        .map_err(|_| SafeError("migration_failed"));
    pool.close().await;
    result
}
