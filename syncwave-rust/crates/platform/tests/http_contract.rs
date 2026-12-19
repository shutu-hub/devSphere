use syncwave_platform::{
    config::{Config, Service},
    health::Dependencies,
    server,
};
use tokio_util::sync::CancellationToken;

// Controlled transport fixture proves HTTP/adapter contracts only, not real Redis.
#[tokio::test]
async fn live_never_probes_and_optional_failure_is_degraded_real_http() {
    let config = Config {
        service: Service::Identity,
        bind: "127.0.0.1:0".parse().unwrap(),
        postgres: None,
        redis: Some("redis://127.0.0.1:1/".into()),
        redis_business: None,
        nats: None,
        nats_user: None,
        nats_password: None,
    };
    let deps = Dependencies::start(&config).await.unwrap();
    let listener = tokio::net::TcpListener::bind(config.bind).await.unwrap();
    let address = listener.local_addr().unwrap();
    let stop = CancellationToken::new();
    let shutdown = stop.clone();
    let app = server::router(deps.clone(), stop.clone());
    let task = tokio::spawn(async move {
        axum::serve(listener, app)
            .with_graceful_shutdown(shutdown.cancelled_owned())
            .await
            .unwrap()
    });
    let client = reqwest::Client::new();
    let live = client
        .get(format!("http://{address}/health/live"))
        .send()
        .await
        .unwrap();
    assert_eq!(live.status(), 200);
    let body: serde_json::Value = live.json().await.unwrap();
    assert_eq!(body["checks"], serde_json::json!({}));
    let ready = client
        .get(format!("http://{address}/health/ready"))
        .send()
        .await
        .unwrap();
    assert_eq!(ready.status(), 200);
    let body: serde_json::Value = ready.json().await.unwrap();
    assert_eq!(body["status"], "degraded");
    assert_eq!(body["checks"]["redis"]["status"], "unavailable");
    assert_eq!(
        client
            .get(format!("http://{address}/api/messages"))
            .send()
            .await
            .unwrap()
            .status(),
        404
    );
    let metrics = client
        .get(format!("http://{address}/metrics"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(metrics.contains("syncwave_health_requests_total{endpoint=\"live\",status=\"ok\"} 1"));
    stop.cancel();
    tokio::time::timeout(std::time::Duration::from_secs(5), task)
        .await
        .unwrap()
        .unwrap();
    deps.close().await;
    assert!(tokio::net::TcpListener::bind(address).await.is_ok());
}

#[tokio::test]
async fn required_connection_failure_returns_safe_non_success() {
    let config = Config {
        service: Service::Realtime,
        bind: "127.0.0.1:0".parse().unwrap(),
        postgres: None,
        redis: Some("redis://passwordSecret@127.0.0.1:1/".into()),
        redis_business: None,
        nats: None,
        nats_user: None,
        nats_password: None,
    };
    let error = Dependencies::start(&config)
        .await
        .err()
        .expect("required dependency must fail");
    assert_eq!(error.0, "required_dependency_initial_connection_failed");
    assert!(!error.to_string().contains("passwordSecret"));
}

#[tokio::test]
async fn controlled_adapter_timeout_has_one_connection_attempt_per_check_no_retry() {
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };
    let fixture = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let fixture_address = fixture.local_addr().unwrap();
    let count = Arc::new(AtomicUsize::new(0));
    let attempts = count.clone();
    let fixture_stop = CancellationToken::new();
    let fixture_shutdown = fixture_stop.clone();
    let fixture_task = tokio::spawn(async move {
        // Two finite slots retain silent transports (one initial, one ready).
        let mut sockets = Vec::with_capacity(2);
        for _ in 0..2 {
            let (socket, _) = fixture.accept().await.unwrap();
            attempts.fetch_add(1, Ordering::SeqCst);
            sockets.push(socket);
        }
        fixture_shutdown.cancelled().await;
        drop(sockets);
    });
    let config = Config {
        service: Service::Identity,
        bind: "127.0.0.1:0".parse().unwrap(),
        postgres: None,
        redis: Some(format!("redis://{fixture_address}/")),
        redis_business: None,
        nats: None,
        nats_user: None,
        nats_password: None,
    };
    let deps = Dependencies::start(&config).await.unwrap();
    assert_eq!(count.load(Ordering::SeqCst), 1);
    let listener = tokio::net::TcpListener::bind(config.bind).await.unwrap();
    let address = listener.local_addr().unwrap();
    let stop = CancellationToken::new();
    let shutdown = stop.clone();
    let app = server::router(deps.clone(), stop.clone());
    let task = tokio::spawn(async move {
        axum::serve(listener, app)
            .with_graceful_shutdown(shutdown.cancelled_owned())
            .await
            .unwrap()
    });
    let client = reqwest::Client::new();
    assert_eq!(
        client
            .get(format!("http://{address}/health/live"))
            .send()
            .await
            .unwrap()
            .status(),
        200
    );
    assert_eq!(count.load(Ordering::SeqCst), 1);
    let start = std::time::Instant::now();
    let response = client
        .get(format!("http://{address}/health/ready"))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    let body: serde_json::Value = response.json().await.unwrap();
    assert_eq!(body["status"], "degraded");
    assert_eq!(body["checks"]["redis"]["status"], "timeout");
    assert!(start.elapsed() < std::time::Duration::from_secs(2));
    assert_eq!(count.load(Ordering::SeqCst), 2);
    stop.cancel();
    tokio::time::timeout(std::time::Duration::from_secs(5), task)
        .await
        .unwrap()
        .unwrap();
    deps.close().await;
    fixture_stop.cancel();
    fixture_task.await.unwrap();
}
