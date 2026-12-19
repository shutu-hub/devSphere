#![cfg(feature = "integration")]

use reqwest::StatusCode;
use serde_json::Value;
use std::{
    io::Read,
    path::Path,
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};
use tokio::time::sleep;
use url::Url;

fn required(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("missing {name}"))
}

fn free_bind() -> String {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("reserve a local test port");
    let bind = listener
        .local_addr()
        .expect("test port address")
        .to_string();
    drop(listener);
    bind
}

fn provider_fixture_path() -> String {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/fcm-test-service-account.json")
        .to_string_lossy()
        .into_owned()
}

#[derive(Clone)]
struct BusinessEnv {
    nats_url: String,
    nats_user: String,
    nats_password: String,
    redis_url: String,
    shards: String,
}

fn business_env() -> BusinessEnv {
    BusinessEnv {
        nats_url: required("SYNCWAVE_TEST_NOTIFICATIONS_NATS_URL"),
        nats_user: required("SYNCWAVE_TEST_NOTIFICATIONS_NATS_USER"),
        nats_password: required("SYNCWAVE_TEST_NOTIFICATIONS_NATS_PASSWORD"),
        redis_url: required("SYNCWAVE_TEST_NOTIFICATIONS_REDIS_URL"),
        shards: required("SYNCWAVE_TEST_NOTIFICATIONS_SHARDS"),
    }
}

fn common_server_command(
    bind: &str,
    postgres_url: &str,
    health_nats_url: &str,
    health_nats_password: &str,
    business: &BusinessEnv,
) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_notifications-server"));
    command
        .env("SYNCWAVE_BIND", bind)
        .env("SYNCWAVE_POSTGRES_URL", postgres_url)
        .env("SYNCWAVE_NATS_URL", health_nats_url)
        .env("SYNCWAVE_NATS_USER", "health")
        .env("SYNCWAVE_NATS_PASSWORD", health_nats_password)
        .env("SYNCWAVE_NOTIFICATIONS_NATS_USER", &business.nats_user)
        .env(
            "SYNCWAVE_NOTIFICATIONS_NATS_PASSWORD",
            &business.nats_password,
        )
        .env("SYNCWAVE_NOTIFICATIONS_REDIS_URL", &business.redis_url)
        .env("SYNCWAVE_MESSAGE_SHARDS", &business.shards)
        .env(
            "SYNCWAVE_SNOWFLAKE_INSTANCE_ID",
            required("SYNCWAVE_TEST_NOTIFICATIONS_SERVER_SNOWFLAKE_INSTANCE_ID"),
        )
        .env(
            "SYNCWAVE_IDENTITY_INTERNAL_URL",
            required("SYNCWAVE_TEST_NOTIFICATIONS_IDENTITY_URL"),
        )
        .env(
            "SYNCWAVE_IDENTITY_SERVICE_TOKEN",
            required("SYNCWAVE_TEST_NOTIFICATIONS_IDENTITY_TOKEN"),
        )
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    command
}

fn add_provider_config(command: &mut Command) {
    command
        .env(
            "SYNCWAVE_NOTIFICATIONS_FCM_CREDENTIALS_FILE",
            provider_fixture_path(),
        )
        .env(
            "SYNCWAVE_NOTIFICATIONS_GETUI_PUSH_URL",
            "https://getui.example/v2/syncwave-test",
        )
        .env("SYNCWAVE_NOTIFICATIONS_GETUI_APP_KEY", "test-getui-app")
        .env(
            "SYNCWAVE_NOTIFICATIONS_GETUI_MASTER_SECRET",
            "test-getui-secret",
        )
        .env("SYNCWAVE_NOTIFICATIONS_GETUI_INTENT", "intent:#Intent;end")
        .env("SYNCWAVE_NOTIFICATIONS_GETUI_CHANNEL_ID", "test-channel")
        .env("SYNCWAVE_NOTIFICATIONS_GETUI_CHANNEL_NAME", "Test Channel")
        .env(
            "SYNCWAVE_NOTIFICATIONS_JPUSH_PUSH_URL",
            "https://jpush.example/v3/push",
        )
        .env("SYNCWAVE_NOTIFICATIONS_JPUSH_APP_KEY", "test-jpush-app")
        .env(
            "SYNCWAVE_NOTIFICATIONS_JPUSH_MASTER_SECRET",
            "test-jpush-secret",
        )
        .env(
            "SYNCWAVE_NOTIFICATIONS_JPUSH_PUSH_INTENT",
            "intent:#Intent;end",
        )
        .env("SYNCWAVE_NOTIFICATIONS_IOS_PUSH_PRODUCTION", "false");
}

fn spawn_server(
    bind: &str,
    postgres_url: &str,
    health_nats_url: &str,
    health_nats_password: &str,
    business: &BusinessEnv,
) -> Child {
    let mut command = common_server_command(
        bind,
        postgres_url,
        health_nats_url,
        health_nats_password,
        business,
    );
    command
        .env(
            "SYNCWAVE_NOTIFICATIONS_ENABLED_PROVIDERS",
            required("SYNCWAVE_TEST_NOTIFICATIONS_ENABLED_PROVIDERS"),
        )
        .env("RUST_LOG", "error");
    add_provider_config(&mut command);
    command.spawn().expect("spawn notifications-server")
}

fn spawn_server_with_unconfigured_fcm(
    bind: &str,
    postgres_url: &str,
    health_nats_url: &str,
    health_nats_password: &str,
    business: &BusinessEnv,
) -> Child {
    let mut command = common_server_command(
        bind,
        postgres_url,
        health_nats_url,
        health_nats_password,
        business,
    );
    command
        .env("SYNCWAVE_NOTIFICATIONS_ENABLED_PROVIDERS", "fcm")
        .env("RUST_LOG", "error");
    command
        .spawn()
        .expect("spawn notifications-server without provider config")
}

fn finish_with_stderr(child: &mut Child) -> String {
    let mut stderr = String::new();
    if let Some(mut pipe) = child.stderr.take() {
        pipe.read_to_string(&mut stderr)
            .expect("read notifications-server stderr");
    }
    stderr
}

async fn expect_ready(child: &mut Child, bind: &str) -> Value {
    let client = reqwest::Client::new();
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut last_body = String::new();
    loop {
        if let Some(status) = child.try_wait().expect("poll notifications-server") {
            let stderr = finish_with_stderr(child);
            panic!("notifications-server exited before ready: {status}; stderr={stderr}");
        }
        if let Ok(response) = client
            .get(format!("http://{bind}/health/ready"))
            .send()
            .await
        {
            let status = response.status();
            last_body = response.text().await.unwrap_or_default();
            if status == StatusCode::OK {
                return serde_json::from_str(&last_body).expect("ready health JSON");
            }
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            let stderr = finish_with_stderr(child);
            panic!(
                "notifications-server did not become ready; last body={last_body}; stderr={stderr}"
            );
        }
        sleep(Duration::from_millis(100)).await;
    }
}

async fn expect_startup_failure(child: &mut Child) -> String {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(status) = child.try_wait().expect("poll failed notifications-server") {
            assert!(
                !status.success(),
                "notifications-server must fail startup for missing required dependency"
            );
            return finish_with_stderr(child);
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("notifications-server did not fail startup in time");
        }
        sleep(Duration::from_millis(100)).await;
    }
}

fn bad_local_endpoint(raw: &str) -> String {
    let mut url = Url::parse(raw).expect("valid dependency URL");
    url.set_host(Some("127.0.0.1")).expect("set local host");
    url.set_port(Some(1)).expect("set closed local port");
    url.to_string()
}

#[tokio::test]
async fn notifications_server_is_ready_with_real_postgres_nats_schema_redis_and_setup() {
    let postgres_url = required("SYNCWAVE_TEST_NOTIFICATIONS_POSTGRES_URL");
    let nats_password = required("NATS_HEALTH_PASSWORD");
    let business = business_env();
    let bind = free_bind();
    let mut child = spawn_server(
        &bind,
        &postgres_url,
        &business.nats_url,
        &nats_password,
        &business,
    );

    let body = expect_ready(&mut child, &bind).await;
    assert_eq!(body["service"], "notifications");
    assert_eq!(body["status"], "ok");
    for check in [
        "postgres",
        "nats",
        "notifications_schema",
        "notifications_nats_setup",
        "notifications_redis",
    ] {
        assert_eq!(
            body["checks"][check]["status"], "ok",
            "required readiness check {check}: {body}"
        );
        assert_eq!(
            body["checks"][check]["required"], true,
            "required flag for {check}: {body}"
        );
    }
    let live = reqwest::Client::new()
        .get(format!("http://{bind}/health/live"))
        .send()
        .await
        .expect("live health request");
    assert_eq!(live.status(), StatusCode::OK);

    child.kill().expect("stop notifications-server");
    let _ = child.wait();
}

#[tokio::test]
async fn notifications_server_fails_startup_when_nats_is_unavailable() {
    let postgres_url = required("SYNCWAVE_TEST_NOTIFICATIONS_POSTGRES_URL");
    let nats_password = required("NATS_HEALTH_PASSWORD");
    let mut business = business_env();
    let bad_nats = "nats://127.0.0.1:1".to_string();
    business.nats_url = bad_nats.clone();
    let bind = free_bind();
    let mut child = spawn_server(&bind, &postgres_url, &bad_nats, &nats_password, &business);
    let stderr = expect_startup_failure(&mut child).await;
    assert!(
        stderr.contains("required_dependency_initial_connection_failed")
            || stderr.contains("nats_connection_failed"),
        "unexpected startup failure output: {stderr}"
    );
}

#[tokio::test]
async fn notifications_server_fails_startup_when_postgres_is_unavailable() {
    let postgres_url = required("SYNCWAVE_TEST_NOTIFICATIONS_POSTGRES_URL");
    let nats_password = required("NATS_HEALTH_PASSWORD");
    let business = business_env();
    let bind = free_bind();
    let bad_postgres = bad_local_endpoint(&postgres_url);
    let mut child = spawn_server(
        &bind,
        &bad_postgres,
        &business.nats_url,
        &nats_password,
        &business,
    );
    let stderr = expect_startup_failure(&mut child).await;
    assert!(
        stderr.contains("required_dependency_initial_connection_failed"),
        "unexpected startup failure output: {stderr}"
    );
}

#[tokio::test]
async fn notifications_server_fails_startup_when_intent_setup_is_missing() {
    let postgres_url = required("SYNCWAVE_TEST_NOTIFICATIONS_POSTGRES_URL");
    let nats_password = required("NATS_HEALTH_PASSWORD");
    let mut business = business_env();
    let configured: u32 = business
        .shards
        .parse()
        .expect("numeric SYNCWAVE_TEST_NOTIFICATIONS_SHARDS");
    business.shards = (configured + 1).to_string();
    let bind = free_bind();
    let mut child = spawn_server(
        &bind,
        &postgres_url,
        &business.nats_url,
        &nats_password,
        &business,
    );
    let stderr = expect_startup_failure(&mut child).await;
    assert!(
        stderr.contains("notifications_intent_consumer_unavailable"),
        "unexpected missing-setup failure output: {stderr}"
    );
}

#[tokio::test]
async fn notifications_server_fails_startup_when_enabled_provider_config_is_missing() {
    let postgres_url = required("SYNCWAVE_TEST_NOTIFICATIONS_POSTGRES_URL");
    let nats_password = required("NATS_HEALTH_PASSWORD");
    let business = business_env();
    let bind = free_bind();
    let mut child = spawn_server_with_unconfigured_fcm(
        &bind,
        &postgres_url,
        &business.nats_url,
        &nats_password,
        &business,
    );
    let stderr = expect_startup_failure(&mut child).await;
    assert!(
        stderr.contains("config_missing_notifications_provider_value"),
        "unexpected provider-config failure output: {stderr}"
    );
}
