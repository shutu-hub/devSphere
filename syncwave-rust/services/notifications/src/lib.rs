//! Notifications service setup validation, shard ownership, offline-intent
//! consumption and public push-token/badge APIs (tasks 9.2/9.3/9.5/9.6).
//!
//! The service owns its PostgreSQL database and receives real dependency
//! validation from the shared platform layer. The Notifications schema and
//! setup are required readiness probes: a database without the 9.2 tables or
//! the 9.5 worker columns never reports ready. Provider adapters/config and
//! task dispatch, attempts, retries, terminal/DLQ handling and the trusted
//! operator replay path are implemented in 9.7/9.8.

mod config;
mod consumer_setup;
mod error;
mod fanout;
mod http;
mod identity_client;
mod intent;
pub mod ops;
mod owner_redis;
mod precheck;
pub mod providers;
mod push_store;
mod runtime;
mod schema;
mod store;
mod topology;
pub mod worker;

use syncwave_platform::{
    config::Service,
    id::{IdGenerator, IdNamespace},
    server, SafeError,
};

pub async fn serve() -> Result<(), SafeError> {
    server::run_with_async(Service::Notifications, |deps, _stop| async move {
        schema::register_readiness_probe(deps.as_ref())?;
        let pool = deps
            .postgres
            .clone()
            .ok_or(SafeError("notifications_database_required"))?;
        let config = config::NotificationsServerConfig::from_env()?;
        let _provider_clients = providers::ProviderClients::connect(
            &config.provider_settings,
            std::time::Duration::from_secs(5),
        )
        .await?;
        let runtime = runtime::NotificationRuntime::connect(config.runtime.clone()).await?;
        runtime.validate_setup().await?;
        runtime.register_readiness_probes(deps.as_ref());
        let identity = identity_client::IdentityClient::new(
            &config.identity_internal_url,
            &config.identity_service_token,
        )?;
        let ids = IdGenerator::new(IdNamespace::Notifications, config.snowflake_instance_id)
            .map_err(|_| SafeError("notifications_id_generator_init_failed"))?;
        Ok(http::router(http::AppState {
            pool,
            identity,
            ids,
            providers: config.enabled_providers,
        }))
    })
    .await
}

pub async fn migrate() -> Result<(), SafeError> {
    syncwave_platform::migrations::run(Service::Notifications, sqlx::migrate!("./migrations")).await
}
