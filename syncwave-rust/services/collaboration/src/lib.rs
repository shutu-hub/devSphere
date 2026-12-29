mod config;
mod contacts;
mod content;
pub mod conversation_retention;
mod conversations;
mod error;
mod file_refs;
mod files;
mod http;
mod identity;
pub mod message_accept;
pub mod message_config;
pub mod message_metadata;
pub mod message_options;
pub mod message_persist;
pub mod message_pipeline;
pub mod message_publisher;
pub mod message_search;
pub mod message_search_query;
pub mod message_seq_init;
pub mod message_status;
pub mod message_store;
pub mod message_stream;
pub mod message_stream_terminal;
pub mod message_transfer;
pub mod message_worker;
pub mod outbox;
mod push_eligibility;
mod rtc;
mod rtc_call_summary;
mod rtc_commands;
#[cfg(feature = "integration")]
#[doc(hidden)]
pub mod rtc_lease_timings;
mod rtc_media_events;
mod rtc_media_reconcile;
mod rtc_outbox;
mod rtc_reads;
mod service;
mod stickers;
mod sync;

use axum::Router;
use std::sync::Arc;
use syncwave_platform::{
    config::{Config, Service},
    health::Dependencies,
    id::IdGenerator,
    server, SafeError,
};

pub(crate) const OUTBOX_EVENT_SCHEMA_VERSION: i32 = 2;

pub async fn serve() -> Result<(), SafeError> {
    let mut expiry_worker = None;
    let result = server::run_with_async_metrics(Service::Collaboration, |deps, stop, metrics| {
        let expiry_worker = &mut expiry_worker;
        async move {
            let state = http::AppState::from_env(deps)?;
            state.ensure_message_ready().await?;
            *expiry_worker = Some(state.spawn_call_expiry_worker(stop, metrics));
            Ok(http::router(state))
        }
    })
    .await;
    if let Some(worker) = expiry_worker {
        worker.abort();
        let _ = worker.await;
    }
    result
}

pub async fn migrate() -> Result<(), SafeError> {
    syncwave_platform::migrations::run(Service::Collaboration, sqlx::migrate!("./migrations")).await
}

/// Real router assembly for integration tests; uses the same environment,
/// dependencies and routes as the deployed service entry.
pub async fn build_router_from_env() -> Result<(Router, Arc<Dependencies>), SafeError> {
    let config = Config::from_env(Service::Collaboration)?;
    let deps = Dependencies::start(&config).await?;
    let state = match http::AppState::from_env(deps.clone()) {
        Ok(state) => state,
        Err(error) => {
            deps.close().await;
            return Err(error);
        }
    };
    Ok((http::router(state), deps))
}

/// Explicit-generator assembly for integration tests. Environment still owns
/// the service tokens and real dependencies, but the caller supplies the
/// process id generator (tests use the reserved test namespace).
#[doc(hidden)]
pub async fn build_router_with_generator(
    id_generator: IdGenerator,
) -> Result<(Router, Arc<Dependencies>), SafeError> {
    let config = Config::from_env(Service::Collaboration)?;
    let deps = Dependencies::start(&config).await?;
    let state = match http::AppState::from_env_with_generator(deps.clone(), id_generator) {
        Ok(state) => state,
        Err(error) => {
            deps.close().await;
            return Err(error);
        }
    };
    Ok((http::router(state), deps))
}

/// Explicit-generator assembly with an overridden Files base URL, used only by
/// integration tests that exercise Files-unavailable / old-ACK behaviour
/// without a reachable Files server. All other environment settings are real.
#[doc(hidden)]
pub async fn build_router_with_generator_and_files_url(
    id_generator: IdGenerator,
    files_internal_url: String,
) -> Result<(Router, Arc<Dependencies>), SafeError> {
    let config = Config::from_env(Service::Collaboration)?;
    let deps = Dependencies::start(&config).await?;
    let mut settings = config::CollaborationSettings::from_env()?;
    settings.files_internal_url = files_internal_url;
    let state = match http::AppState::assemble(deps.clone(), settings, id_generator) {
        Ok(state) => state,
        Err(error) => {
            deps.close().await;
            return Err(error);
        }
    };
    Ok((http::router(state), deps))
}

/// Test-only assembly using an explicit PostgreSQL pool instead of the
/// platform-validated database endpoint. All routes, authentication and
/// business code are the same as the deployed service; used by temporary
/// database integration tests before a migration is applied to the live DB.
#[doc(hidden)]
pub async fn build_router_with_pool(
    pool: sqlx::PgPool,
    id_generator: IdGenerator,
) -> Result<Router, SafeError> {
    let settings = config::CollaborationSettings::from_env()?;
    let state = http::AppState::from_pool(pool, settings, id_generator)?;
    Ok(http::router(state))
}
