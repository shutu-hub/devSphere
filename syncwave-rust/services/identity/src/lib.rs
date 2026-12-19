mod config;
mod error;
mod http;
mod presence;
mod security;
mod store;

use axum::Router;
use std::{collections::BTreeSet, sync::Arc};
use syncwave_platform::{
    config::{Config, Service},
    health::Dependencies,
    id::{IdGenerator, SnowflakeId},
    server, SafeError,
};

pub async fn serve() -> Result<(), SafeError> {
    server::run_with(Service::Identity, |deps| {
        let state = http::AppState::from_env(deps)?;
        Ok(http::router(state))
    })
    .await
}

pub async fn migrate() -> Result<(), SafeError> {
    syncwave_platform::migrations::run(Service::Identity, sqlx::migrate!("./migrations")).await
}

/// Real router assembly for integration tests; uses the same environment,
/// dependencies and routes as the deployed service entry.
pub async fn build_router_from_env() -> Result<(Router, Arc<Dependencies>), SafeError> {
    let config = Config::from_env(Service::Identity)?;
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
    let config = Config::from_env(Service::Identity)?;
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

/// Test-only assembly with an explicit admin allowlist. Production assembly
/// always reads `SYNCWAVE_IDENTITY_ADMIN_USER_IDS` through `build_router_from_env`.
#[doc(hidden)]
pub async fn build_router_with_generator_and_admin_ids(
    id_generator: IdGenerator,
    admin_user_ids: BTreeSet<SnowflakeId>,
) -> Result<(Router, Arc<Dependencies>), SafeError> {
    let config = Config::from_env(Service::Identity)?;
    let deps = Dependencies::start(&config).await?;
    let state = match http::AppState::from_env_with_generator_and_admin_ids(
        deps.clone(),
        id_generator,
        admin_user_ids,
    ) {
        Ok(state) => state,
        Err(error) => {
            deps.close().await;
            return Err(error);
        }
    };
    Ok((http::router(state), deps))
}
