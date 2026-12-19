#![allow(dead_code)]
use bytes::Bytes;
use futures_util::stream;
use object_store::ObjectStore;
use std::sync::Arc;
use std::time::Duration;
use syncwave_files::{
    config::{FilesSettings, S3Settings, WorkerConfig},
    grants::{sign_grant, GrantClaims},
    identity::AuthenticatedUser,
    objects,
    service::FilesService,
};
use syncwave_platform::id::{IdGenerator, IdNamespace, SnowflakeId};

pub fn required_env(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("missing test env {name}"))
}

pub fn optional_env(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|value| !value.is_empty())
}

pub fn test_instance_id() -> u16 {
    required_env("SYNCWAVE_TEST_FILES_INSTANCE_ID")
        .parse::<u16>()
        .expect("numeric test instance id")
}

pub fn test_generator() -> IdGenerator {
    IdGenerator::new(IdNamespace::Test, test_instance_id()).expect("test id generator")
}

pub fn test_s3() -> S3Settings {
    S3Settings {
        endpoint: required_env("SYNCWAVE_TEST_FILES_S3_ENDPOINT"),
        region: required_env("SYNCWAVE_TEST_FILES_S3_REGION"),
        bucket: required_env("SYNCWAVE_TEST_FILES_S3_BUCKET"),
        access_key: required_env("SYNCWAVE_TEST_FILES_S3_ACCESS_KEY"),
        secret_key: required_env("SYNCWAVE_TEST_FILES_S3_SECRET_KEY"),
        force_path_style: true,
    }
}

pub fn test_store() -> Arc<dyn ObjectStore> {
    objects::build_store(&test_s3()).expect("test object store")
}

pub fn test_settings(s3: S3Settings) -> FilesSettings {
    FilesSettings {
        identity_internal_url: required_env("SYNCWAVE_TEST_FILES_IDENTITY_INTERNAL_URL"),
        identity_service_token: required_env("SYNCWAVE_TEST_FILES_IDENTITY_SERVICE_TOKEN"),
        read_grant_secret: required_env("SYNCWAVE_TEST_FILES_READ_GRANT_SECRET"),
        collaboration_service_token: required_env(
            "SYNCWAVE_TEST_FILES_SERVICE_COLLABORATION_TOKEN",
        ),
        social_service_token: required_env("SYNCWAVE_TEST_FILES_SERVICE_SOCIAL_TOKEN"),
        s3,
        snowflake_instance_id: test_instance_id(),
    }
}

pub fn test_worker_config() -> WorkerConfig {
    let get = |key: &str| -> Option<String> {
        match key {
            "SYNCWAVE_POSTGRES_URL" => optional_env("SYNCWAVE_TEST_FILES_POSTGRES_URL"),
            "SYNCWAVE_FILES_S3_ENDPOINT" => optional_env("SYNCWAVE_TEST_FILES_S3_ENDPOINT"),
            "SYNCWAVE_FILES_S3_REGION" => optional_env("SYNCWAVE_TEST_FILES_S3_REGION"),
            "SYNCWAVE_FILES_S3_BUCKET" => optional_env("SYNCWAVE_TEST_FILES_S3_BUCKET"),
            "SYNCWAVE_FILES_S3_ACCESS_KEY" => optional_env("SYNCWAVE_TEST_FILES_S3_ACCESS_KEY"),
            "SYNCWAVE_FILES_S3_SECRET_KEY" => optional_env("SYNCWAVE_TEST_FILES_S3_SECRET_KEY"),
            "SYNCWAVE_FILES_S3_FORCE_PATH_STYLE" => Some("true".to_string()),
            "SYNCWAVE_NATS_URL" => optional_env("SYNCWAVE_TEST_NATS_URL"),
            "SYNCWAVE_FILES_NATS_USER" => {
                optional_env("SYNCWAVE_TEST_FILES_NATS_USER").or(Some("files".to_string()))
            }
            "SYNCWAVE_FILES_NATS_PASSWORD" => optional_env("SYNCWAVE_TEST_FILES_NATS_PASSWORD"),
            "SYNCWAVE_COLLABORATION_INTERNAL_URL" => {
                optional_env("SYNCWAVE_TEST_FILES_COLLABORATION_INTERNAL_URL")
                    .or(Some("http://127.0.0.1:1".to_string()))
            }
            "SYNCWAVE_COLLABORATION_SERVICE_TOKEN" => {
                optional_env("SYNCWAVE_TEST_FILES_COLLABORATION_CALLER_TOKEN")
            }
            "SYNCWAVE_SOCIAL_INTERNAL_URL" => {
                optional_env("SYNCWAVE_TEST_FILES_SOCIAL_INTERNAL_URL")
            }
            "SYNCWAVE_SOCIAL_SERVICE_TOKEN" => {
                optional_env("SYNCWAVE_TEST_FILES_SOCIAL_CALLER_TOKEN")
            }
            _ => None,
        }
    };
    WorkerConfig::load(get).expect("valid test worker config")
}

pub async fn test_pool() -> sqlx::PgPool {
    use sqlx::postgres::PgPoolOptions;
    PgPoolOptions::new()
        .max_connections(4)
        .acquire_timeout(Duration::from_secs(5))
        .test_before_acquire(true)
        .connect(&required_env("SYNCWAVE_TEST_FILES_POSTGRES_URL"))
        .await
        .expect("files runtime connects")
}

pub async fn test_service(pool: sqlx::PgPool) -> FilesService {
    let s3 = test_s3();
    let store = objects::build_store(&s3).expect("test object store");
    objects::probe(store.as_ref())
        .await
        .expect("test bucket reachable");
    // File IDs use the reserved Files namespace with the test instance id; the
    // test-side user/message/event generators use the separate Test namespace,
    // so the two generator families cannot collide inside one tick.
    FilesService::new(pool, test_settings(s3), store).expect("test service")
}

pub fn test_user() -> AuthenticatedUser {
    let generator = test_generator();
    AuthenticatedUser {
        user_id: generator.next().expect("user id"),
        device_id: generator.next().expect("device id"),
        session_id: generator.next().expect("session id"),
        access_expires_at: chrono::Utc::now() + chrono::Duration::hours(1),
    }
}

pub async fn upload_bytes(
    service: &FilesService,
    user: &AuthenticatedUser,
    purpose: &str,
    name: &str,
    bytes: &[u8],
) -> Result<syncwave_files::store::FileView, syncwave_files::error::ServiceError> {
    let chunks: Vec<Result<Bytes, syncwave_files::service::BoxError>> = bytes
        .chunks(64 * 1024)
        .map(|chunk| Ok(Bytes::copy_from_slice(chunk)))
        .collect();
    service
        .upload(
            user,
            purpose,
            name.to_string(),
            bytes.len() as u64,
            stream::iter(chunks),
        )
        .await
}

pub fn png_bytes(width: u32, height: u32) -> Vec<u8> {
    use image::{DynamicImage, ImageFormat, Rgb, RgbImage};
    let image = DynamicImage::ImageRgb8(RgbImage::from_pixel(width, height, Rgb([9, 8, 7])));
    let mut cursor = std::io::Cursor::new(Vec::new());
    image
        .write_to(&mut cursor, ImageFormat::Png)
        .expect("png encode");
    cursor.into_inner()
}

pub fn sign_grant_for(
    user: &AuthenticatedUser,
    file_id: SnowflakeId,
    purpose: &str,
    now: i64,
    ttl: i64,
) -> String {
    let claims = GrantClaims {
        v: 1,
        iss: "collaboration".into(),
        aud: "files".into(),
        sub: user.user_id,
        sid: user.session_id,
        fid: file_id,
        purpose: purpose.into(),
        iat: now,
        exp: now + ttl,
        jti: None,
    };
    sign_grant(
        &required_env("SYNCWAVE_TEST_FILES_READ_GRANT_SECRET"),
        &claims,
    )
}

pub async fn cleanup_file(pool: &sqlx::PgPool, store: &Arc<dyn ObjectStore>, file_id: SnowflakeId) {
    let _ = objects::delete_object(store.as_ref(), &objects::original_path(file_id)).await;
    let _ = objects::delete_object(store.as_ref(), &objects::thumbnail_path(file_id)).await;
    let _ = objects::delete_object(store.as_ref(), &objects::staging_path(file_id)).await;
    let _ = sqlx::query("DELETE FROM file_references WHERE file_id = $1")
        .bind(file_id)
        .execute(pool)
        .await;
    let _ = sqlx::query("DELETE FROM files WHERE id = $1")
        .bind(file_id)
        .execute(pool)
        .await;
}

pub fn reference_data(
    ref_type: &str,
    ref_id: SnowflakeId,
    scope_id: Option<SnowflakeId>,
    ref_version: i64,
    file_ids: &[SnowflakeId],
) -> serde_json::Value {
    let mut value = serde_json::json!({
        "ref_type": ref_type,
        "ref_id": ref_id,
        "ref_version": ref_version,
        "file_ids": file_ids,
    });
    if let Some(scope_id) = scope_id {
        value["scope_id"] = serde_json::json!(scope_id);
    }
    value
}

pub fn event_envelope(
    event_id: SnowflakeId,
    event_type: &str,
    aggregate_id: SnowflakeId,
    aggregate_version: i64,
    data: serde_json::Value,
) -> Vec<u8> {
    serde_json::to_vec(&serde_json::json!({
        "event_id": event_id,
        "event_type": event_type,
        "schema_version": 2,
        "aggregate_id": aggregate_id,
        "aggregate_version": aggregate_version,
        "occurred_at": chrono::Utc::now(),
        "trace_id": "files-test-trace",
        "data": data,
    }))
    .expect("event envelope")
}
