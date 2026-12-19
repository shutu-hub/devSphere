pub mod config;
pub mod cursors;
pub mod error;
pub mod files;
mod http;
pub mod identity;
pub mod interactions;
pub mod model;
pub mod moments;
pub mod outbox;
pub mod privacy;
pub mod relationships;
pub mod state;
pub mod visibility;

use axum::Router;
use sqlx::PgPool;
use std::sync::Arc;
use std::time::Duration;
use syncwave_platform::{
    config::{Config, Service},
    health::Dependencies,
    id::IdGenerator,
    server,
    telemetry::Metrics,
    SafeError,
};
use tokio_util::sync::CancellationToken;

pub async fn serve() -> Result<(), SafeError> {
    server::run_with_async_metrics(Service::Social, |deps, stop, metrics| async move {
        let state = state::AppState::from_env(deps)?.with_metrics(metrics.clone());
        spawn_outbox_metrics(state.pool.clone(), metrics, stop);
        Ok(http::router(state))
    })
    .await
}

fn spawn_outbox_metrics(pool: PgPool, metrics: Arc<Metrics>, stop: CancellationToken) {
    tokio::spawn(async move {
        loop {
            if stop.is_cancelled() {
                break;
            }
            if let Ok((pending, failed, oldest_age_seconds)) = sqlx::query_as::<_, (i64, i64, i64)>(
                "SELECT \
                   count(*) FILTER (WHERE status = 'pending')::bigint, \
                   count(*) FILTER (WHERE status = 'failed')::bigint, \
                   COALESCE(EXTRACT(EPOCH FROM (now() - min(created_at) FILTER (WHERE status = 'pending')))::bigint, 0) \
                 FROM outbox_events",
            )
            .fetch_one(&pool)
            .await
            {
                metrics.gauge_set(
                    "syncwave_social_outbox_pending",
                    pending.max(0) as u64,
                );
                metrics.gauge_set("syncwave_social_outbox_failed", failed.max(0) as u64);
                metrics.gauge_set(
                    "syncwave_social_outbox_oldest_age_seconds",
                    oldest_age_seconds.max(0) as u64,
                );
            }
            tokio::select! {
                _ = stop.cancelled() => break,
                _ = tokio::time::sleep(Duration::from_secs(10)) => {}
            }
        }
    });
}

pub async fn migrate() -> Result<(), SafeError> {
    syncwave_platform::migrations::run(Service::Social, sqlx::migrate!("./migrations")).await
}

pub async fn build_router_from_env() -> Result<(Router, Arc<Dependencies>), SafeError> {
    let config = Config::from_env(Service::Social)?;
    let deps = Dependencies::start(&config).await?;
    match state::AppState::from_env(deps.clone()) {
        Ok(state) => Ok((http::router(state), deps)),
        Err(error) => {
            deps.close().await;
            Err(error)
        }
    }
}

#[doc(hidden)]
pub async fn build_router_with_generator(
    id_generator: IdGenerator,
) -> Result<(Router, Arc<Dependencies>), SafeError> {
    let config = Config::from_env(Service::Social)?;
    let deps = Dependencies::start(&config).await?;
    let settings = config::SocialSettings::from_env()?;
    match state::AppState::assemble(deps.clone(), settings, id_generator) {
        Ok(state) => Ok((http::router(state), deps)),
        Err(error) => {
            deps.close().await;
            Err(error)
        }
    }
}
