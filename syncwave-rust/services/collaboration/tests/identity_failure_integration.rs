use axum::{
    body::Body,
    http::{header, Method, Request, StatusCode},
};
use serde_json::Value;
use std::time::Duration;
use syncwave_collaboration::build_router_with_generator;
use syncwave_platform::id::{IdGenerator, IdNamespace};
use tower::ServiceExt;

#[tokio::test]
async fn collaboration_returns_safe_503_when_real_identity_endpoint_is_unreachable() {
    // Only this test binary overrides the endpoint. A real TCP connection is
    // attempted and refused; no mock Identity server is used.
    std::env::set_var("SYNCWAVE_IDENTITY_INTERNAL_URL", "http://127.0.0.1:1");
    let id_generator =
        IdGenerator::new(IdNamespace::Test, 4200).expect("explicit test id generator");
    let (app, deps) = build_router_with_generator(id_generator)
        .await
        .expect("Collaboration dependencies still assemble; only Identity is unreachable");
    let request = Request::builder()
        .method(Method::GET)
        .uri("/v1/rooms")
        .header(
            header::AUTHORIZATION,
            "Bearer syntactically-valid-but-unverifiable",
        )
        .body(Body::empty())
        .unwrap();
    let response = tokio::time::timeout(Duration::from_secs(10), app.clone().oneshot(request))
        .await
        .expect("bounded Identity failure")
        .unwrap();
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), 1024 * 1024)
        .await
        .unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(body["error"]["code"], "dependency_unavailable");
    assert!(body["error"]["request_id"].as_str().is_some());
    assert!(!body
        .to_string()
        .contains("syntactically-valid-but-unverifiable"));
    deps.close().await;
}
