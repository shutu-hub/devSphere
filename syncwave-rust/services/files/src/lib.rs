pub mod config;
pub mod error;
pub mod grants;
mod http;
pub mod identity;
pub mod images;
mod media;
pub mod objects;
pub mod s3;
pub mod service;
mod sticker_catalog;
pub mod store;
pub mod worker;

use axum::Router;
use std::sync::Arc;
use syncwave_platform::{
    config::{Config, Service},
    health::Dependencies,
    id::IdGenerator,
    server, SafeError,
};

pub async fn serve() -> Result<(), SafeError> {
    server::run_with_async(Service::Files, |deps, _stop| async move {
        let service = http::build_service(deps).await?;
        Ok(http::router(service))
    })
    .await
}

pub async fn migrate() -> Result<(), SafeError> {
    syncwave_platform::migrations::run(Service::Files, sqlx::migrate!("./migrations")).await
}

pub async fn manage_sticker_catalog(command: &str, value: &str) -> Result<(), SafeError> {
    let config = Config::from_env(Service::Files)?;
    let deps = Dependencies::start(&config).await?;
    let result = match http::build_service(deps.clone()).await {
        Ok(service) => sticker_catalog::run(&service, command, value).await,
        Err(error) => Err(error),
    };
    deps.close().await;
    result
}

/// Real router assembly for integration tests; uses the same environment,
/// dependencies, startup bucket check, health probe and routes as the service.
pub async fn build_router_from_env() -> Result<(Router, Arc<Dependencies>), SafeError> {
    let config = Config::from_env(Service::Files)?;
    let deps = Dependencies::start(&config).await?;
    match http::build_service(deps.clone()).await {
        Ok(service) => Ok((http::router(service), deps)),
        Err(error) => {
            deps.close().await;
            Err(error)
        }
    }
}

/// Real HTTP router over an already assembled service. Integration tests use
/// this to exercise Bearer authentication against a real Identity service.
#[doc(hidden)]
pub fn router_for_service(service: service::FilesService) -> Router {
    http::router(service)
}

/// Test/service assembly with an explicit process id generator (tests use the
/// reserved test namespace). Environment still owns credentials and endpoints.
#[doc(hidden)]
pub async fn build_service_with_generator(
    id_generator: IdGenerator,
) -> Result<(service::FilesService, Arc<Dependencies>), SafeError> {
    let config = Config::from_env(Service::Files)?;
    let deps = Dependencies::start(&config).await?;
    let settings = config::FilesSettings::from_env()?;
    let store = objects::build_store(&settings.s3)?;
    if objects::probe(store.as_ref()).await.is_err() {
        deps.close().await;
        return Err(SafeError("files_object_storage_startup_failed"));
    }
    let pool = deps
        .postgres
        .clone()
        .ok_or(SafeError("files_requires_postgres"))?;
    let service =
        service::FilesService::with_generator(pool, settings, store.clone(), id_generator);
    match service {
        Ok(service) => {
            deps.register_probe(objects::health_probe(store));
            Ok((service, deps))
        }
        Err(error) => {
            deps.close().await;
            Err(error)
        }
    }
}
