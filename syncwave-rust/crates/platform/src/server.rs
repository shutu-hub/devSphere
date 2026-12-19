use crate::{
    config::{Config, Service, EXIT_TIMEOUT, READY_TIMEOUT},
    health::{Dependencies, Health},
    telemetry::Metrics,
    SafeError,
};
use axum::{
    extract::{Request, State},
    http::StatusCode,
    middleware::{self, Next},
    response::Response,
    routing::get,
    Json, Router,
};
use std::{
    future::Future,
    sync::{atomic::Ordering, Arc},
    time::Instant,
};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

#[derive(Clone)]
struct App {
    deps: Arc<Dependencies>,
    metrics: Arc<Metrics>,
    stop: CancellationToken,
}

pub fn router(deps: Arc<Dependencies>, stop: CancellationToken) -> Router {
    router_with_business(deps, stop, Router::new())
}

/// Combines the fixed S1 health/metrics routes with one service-owned business
/// router. Both routers are state-free after their own `with_state`, so unknown
/// business routes keep their service-defined fallback (or default 404).
pub fn router_with_business(
    deps: Arc<Dependencies>,
    stop: CancellationToken,
    business: Router,
) -> Router {
    router_with_business_metrics(deps, stop, business, Arc::new(Metrics::default()))
}

fn router_with_business_metrics(
    deps: Arc<Dependencies>,
    stop: CancellationToken,
    business: Router,
    metrics_handle: Arc<Metrics>,
) -> Router {
    let app = App {
        deps,
        metrics: metrics_handle,
        stop,
    };
    let health = Router::new()
        .route("/health/live", get(live))
        .route("/health/ready", get(ready))
        .route("/metrics", get(metrics))
        .with_state(app.clone());
    health
        .merge(business)
        .layer(middleware::from_fn_with_state(app.clone(), count_request))
}

async fn count_request(State(app): State<App>, request: Request, next: Next) -> Response {
    app.metrics.requests.fetch_add(1, Ordering::Relaxed);
    next.run(request).await
}

async fn live(State(app): State<App>) -> Json<Health> {
    app.metrics.live.fetch_add(1, Ordering::Relaxed);
    Json(crate::health::summarize(
        app.deps.service,
        Default::default(),
    ))
}

async fn ready(State(app): State<App>) -> (StatusCode, Json<Health>) {
    let result = tokio::select! {
        _ = app.stop.cancelled() => None,
        result = tokio::time::timeout(READY_TIMEOUT, app.deps.check()) => result.ok(),
    };
    let health = result.unwrap_or_else(|| Health {
        service: app.deps.service.name(),
        status: "unavailable",
        checks: Default::default(),
        request_id: crate::id::random_correlation_id(),
    });
    let (status, counter) = match health.status {
        "ok" => (StatusCode::OK, &app.metrics.ready_ok),
        "degraded" => (StatusCode::OK, &app.metrics.ready_degraded),
        _ => (
            StatusCode::SERVICE_UNAVAILABLE,
            &app.metrics.ready_unavailable,
        ),
    };
    counter.fetch_add(1, Ordering::Relaxed);
    tracing::info!(
        service = health.service,
        request_id = health.request_id,
        status = health.status,
        code = "health_ready"
    );
    (status, Json(health))
}

async fn metrics(
    State(app): State<App>,
) -> ([(axum::http::header::HeaderName, &'static str); 1], String) {
    (
        [(
            axum::http::header::CONTENT_TYPE,
            "text/plain; version=0.0.4; charset=utf-8",
        )],
        app.metrics.render(app.deps.postgres.as_ref()),
    )
}

pub async fn run(service: Service) -> Result<(), SafeError> {
    run_with(service, |_| Ok(Router::new())).await
}

/// Runs a service with its business router. The builder receives the real
/// dependencies and must validate service-specific configuration; startup is
/// failed safely (and dependencies are closed) if it cannot build.
pub async fn run_with<F>(service: Service, build: F) -> Result<(), SafeError>
where
    F: FnOnce(Arc<Dependencies>) -> Result<Router, SafeError>,
{
    run_with_async(service, move |deps, _stop| async move { build(deps) }).await
}

/// Same lifecycle contract as `run_with`, for services whose business state
/// must perform real asynchronous startup (shared NATS subscription, lease
/// recovery, or other explicit dependency checks) before the listener binds.
pub async fn run_with_async<F, Fut>(service: Service, build: F) -> Result<(), SafeError>
where
    F: FnOnce(Arc<Dependencies>, CancellationToken) -> Fut,
    Fut: Future<Output = Result<Router, SafeError>>,
{
    run_with_async_metrics(service, move |deps, stop, _metrics| build(deps, stop)).await
}

/// Same lifecycle as `run_with_async`, but the builder also receives the
/// process metrics handle for bounded service-owned counters/gauges.
pub async fn run_with_async_metrics<F, Fut>(service: Service, build: F) -> Result<(), SafeError>
where
    F: FnOnce(Arc<Dependencies>, CancellationToken, Arc<Metrics>) -> Fut,
    Fut: Future<Output = Result<Router, SafeError>>,
{
    let config = Config::from_env(service)?;
    let deps = Dependencies::start(&config).await?;
    let stop = CancellationToken::new();
    let metrics = Arc::new(Metrics::default());
    let business = match build(deps.clone(), stop.clone(), metrics.clone()).await {
        Ok(business) => business,
        Err(error) => {
            deps.close().await;
            return Err(error);
        }
    };
    let listener = TcpListener::bind(config.bind)
        .await
        .map_err(|_| SafeError("http_bind_failed"))?;
    let signal_stop = stop.clone();
    let signal = tokio::spawn(async move {
        if let Err(error) = shutdown_signal().await {
            tracing::error!(code = error.0);
        }
        signal_stop.cancel();
    });
    tracing::info!(service = service.name(), code = "http_started");
    let serve_stop = stop.clone();
    let serving = axum::serve(
        listener,
        router_with_business_metrics(deps.clone(), stop.clone(), business, metrics),
    )
    .with_graceful_shutdown(async move { serve_stop.cancelled().await });
    let mut serving = std::pin::pin!(std::future::IntoFuture::into_future(serving));
    let outcome = tokio::select! {
        biased;
        _ = stop.cancelled() => {
            let deadline = Instant::now() + EXIT_TIMEOUT;
            let drain = tokio::time::timeout_at(deadline.into(), &mut serving).await;
            let close = tokio::time::timeout_at(deadline.into(), deps.close()).await;
            if drain.is_err() || close.is_err() { Err(SafeError("shutdown_deadline_exceeded")) }
            else { drain.map_err(|_| SafeError("shutdown_deadline_exceeded"))?.map_err(|_| SafeError("http_server_failed")) }
        },
        result = &mut serving => {
            stop.cancel();
            if tokio::time::timeout(EXIT_TIMEOUT, deps.close()).await.is_err() {
                Err(SafeError("shutdown_deadline_exceeded"))
            } else {
                result.map_err(|_| SafeError("http_server_failed"))
            }
        }
    };
    signal.abort();
    let _ = signal.await;
    outcome
}

async fn shutdown_signal() -> Result<(), SafeError> {
    #[cfg(unix)]
    {
        let mut terminate =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
                .map_err(|_| SafeError("signal_registration_failed"))?;
        tokio::select! {
            result = tokio::signal::ctrl_c() => result.map_err(|_| SafeError("signal_registration_failed"))?,
            _ = terminate.recv() => (),
        }
    }
    #[cfg(not(unix))]
    tokio::signal::ctrl_c()
        .await
        .map_err(|_| SafeError("signal_registration_failed"))?;
    Ok(())
}
