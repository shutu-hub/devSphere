use axum::{
    body::Body,
    http::{header, Method, Request, StatusCode},
    Router,
};
use serde_json::{json, Value};
use syncwave_collaboration::build_router_with_generator;
use syncwave_platform::id::{random_correlation_id, IdGenerator, IdNamespace, SnowflakeId};
use tower::ServiceExt;

fn env(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("missing real test environment: {name}"))
}

fn unique(prefix: &str) -> String {
    let suffix = random_correlation_id();
    format!("{prefix}{}", &suffix[..18])
}

fn test_generator(instance_id: u16) -> IdGenerator {
    IdGenerator::new(IdNamespace::Test, instance_id).expect("explicit test id generator")
}

async fn create_identity_user_with_commands(base: &str) -> SnowflakeId {
    let client = reqwest::Client::new();
    let username = unique("syncfail");
    let password = "identity sync page failure password";
    let register = client
        .post(format!("{base}/v1/auth/register"))
        .json(&json!({"username": username, "password": password}))
        .send()
        .await
        .expect("real Identity register");
    assert_eq!(register.status(), reqwest::StatusCode::CREATED);
    let login = client
        .post(format!("{base}/v1/auth/login"))
        .json(&json!({
            "username": username,
            "password": password,
            "device": {"name": "sync failure test", "platform": "test"}
        }))
        .send()
        .await
        .expect("real Identity login");
    assert_eq!(login.status(), reqwest::StatusCode::OK);
    let login: Value = login.json().await.expect("login JSON");
    let user_id = login["user"]["id"]
        .as_str()
        .expect("snowflake user id")
        .parse::<SnowflakeId>()
        .expect("valid snowflake user id");
    let access = login["access_token"].as_str().expect("access token");
    for (index, command_uuid) in ["first", "second"].into_iter().enumerate() {
        let created = client
            .post(format!("{base}/v1/users/{user_id}/commands"))
            .bearer_auth(access)
            .json(&json!({
                "type": 7,
                "uuid": command_uuid,
                "value": format!("value-{index}"),
            }))
            .send()
            .await
            .expect("real Identity command create");
        assert_eq!(created.status(), reqwest::StatusCode::CREATED);
    }
    user_id
}

async fn sync_call(
    app: &Router,
    service_token: &str,
    user: SnowflakeId,
    device: SnowflakeId,
    session: SnowflakeId,
    since: Option<&str>,
    limit: i64,
) -> (StatusCode, Value) {
    let user_text = user.to_string();
    let device_text = device.to_string();
    let session_text = session.to_string();
    let uri = match since {
        Some(token) => format!("/internal/v1/sync?limit={limit}&since={token}"),
        None => format!("/internal/v1/sync?limit={limit}"),
    };
    let request = Request::builder()
        .method(Method::GET)
        .uri(uri)
        .header(header::AUTHORIZATION, format!("Bearer {service_token}"))
        .header("x-syncwave-user-id", user_text)
        .header("x-syncwave-device-id", device_text)
        .header("x-syncwave-session-id", session_text)
        .body(Body::empty())
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), 2 * 1024 * 1024)
        .await
        .unwrap();
    let value = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap_or(Value::Null)
    };
    (status, value)
}

#[tokio::test]
async fn sync_identity_page_failure_is_real_and_does_not_issue_a_token() {
    let real_identity_url = env("SYNCWAVE_IDENTITY_INTERNAL_URL");
    let user = create_identity_user_with_commands(&real_identity_url).await;
    let service_token = env("SYNCWAVE_COLLABORATION_SERVICE_REALTIME_TOKEN");
    let id_generator = test_generator(7001);
    let device = id_generator.next().expect("device id");
    let session = id_generator.next().expect("session id");

    let (real_app, real_deps) = build_router_with_generator(test_generator(7002))
        .await
        .expect("Collaboration with real Identity must assemble");
    let (status, first_page) =
        sync_call(&real_app, &service_token, user, device, session, None, 1).await;
    assert_eq!(status, StatusCode::OK, "first sync page: {first_page}");
    assert_eq!(
        first_page["user_commands"]["has_more"], true,
        "two commands with limit=1 must leave the identity page incomplete"
    );
    let token = first_page["token"]
        .as_str()
        .expect("first page token")
        .to_string();

    // The next page is served by a Collaboration assembly whose Identity
    // endpoint is genuinely unreachable (real TCP connection refusal).
    std::env::set_var("SYNCWAVE_IDENTITY_INTERNAL_URL", "http://127.0.0.1:1");
    let (unreachable_app, unreachable_deps) = build_router_with_generator(test_generator(7003))
        .await
        .expect("Collaboration must still assemble without Identity");
    let (status, failed) = sync_call(
        &unreachable_app,
        &service_token,
        user,
        device,
        session,
        Some(&token),
        1,
    )
    .await;
    std::env::set_var("SYNCWAVE_IDENTITY_INTERNAL_URL", real_identity_url);
    assert_eq!(
        status,
        StatusCode::SERVICE_UNAVAILABLE,
        "unreachable Identity must fail the sync page: {failed}"
    );
    assert_eq!(failed["error"]["code"], "dependency_unavailable");
    assert!(
        failed.get("token").is_none(),
        "a failed identity page must not issue a token"
    );

    let (status, resumed) = sync_call(
        &real_app,
        &service_token,
        user,
        device,
        session,
        Some(&token),
        1,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::OK,
        "the unchanged token must resume after Identity recovers: {resumed}"
    );
    assert_eq!(
        resumed["profile"]["items"].as_array().unwrap().len(),
        0,
        "the completed profile fragment must not be re-emitted on resume"
    );
    assert_eq!(
        resumed["user_commands"]["items"].as_array().unwrap().len(),
        1,
        "the second command must arrive on the resumed page"
    );
    assert_eq!(resumed["user_commands"]["has_more"], false);
    assert!(resumed.get("token").is_some());

    unreachable_deps.close().await;
    real_deps.close().await;
}
