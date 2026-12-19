use std::time::Duration;
use syncwave_platform::{
    id::{parse_instance_id, INSTANCE_ENV},
    SafeError,
};
use url::Url;

pub const DEFAULT_REF_STREAM: &str = "SYNCWAVE_FILES_REF_EVENTS";
pub const DEFAULT_REF_CONSUMER: &str = "files-reference-reconciler";
pub const DEFAULT_DLQ_SUBJECT: &str = "events.files.dlq";
pub const DLQ_STREAM: &str = "SYNCWAVE_FILES_REF_DLQ";

pub const DEFAULT_UPLOAD_GRACE_MS: u64 = 24 * 60 * 60 * 1000;
pub const DEFAULT_UNBOUND_GRACE_MS: u64 = 24 * 60 * 60 * 1000;
pub const DEFAULT_RELEASED_GRACE_MS: u64 = 7 * 24 * 60 * 60 * 1000;
pub const DEFAULT_GC_INTERVAL_MS: u64 = 5 * 60 * 1000;
pub const DEFAULT_RECONCILE_AFTER_MS: u64 = 60 * 60 * 1000;
pub const DEFAULT_GC_BATCH: i64 = 100;
pub const DEFAULT_RECONCILE_BATCH: i64 = 50;

/// File-serving runtime settings. No Debug implementation: it holds service
/// tokens, the grant HMAC secret and object-storage credentials.
#[derive(Clone)]
pub struct FilesSettings {
    pub identity_internal_url: String,
    pub identity_service_token: String,
    pub read_grant_secret: String,
    pub collaboration_service_token: String,
    pub social_service_token: String,
    pub s3: S3Settings,
    pub snowflake_instance_id: u16,
}

#[derive(Clone)]
pub struct S3Settings {
    pub endpoint: String,
    pub region: String,
    pub bucket: String,
    pub access_key: String,
    pub secret_key: String,
    pub force_path_style: bool,
}

impl std::fmt::Debug for S3Settings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("S3Settings(<redacted>)")
    }
}

impl std::fmt::Debug for FilesSettings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("FilesSettings(<redacted>)")
    }
}

impl std::fmt::Debug for WorkerConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("WorkerConfig(<redacted>)")
    }
}

impl S3Settings {
    pub fn load(get: &impl Fn(&str) -> Option<String>) -> Result<Self, SafeError> {
        let endpoint = get("SYNCWAVE_FILES_S3_ENDPOINT")
            .filter(|value| !value.is_empty())
            .ok_or(SafeError("files_missing_s3_endpoint"))?;
        if !valid_root_url(&endpoint, &["http", "https"]) {
            return Err(SafeError("files_invalid_s3_endpoint"));
        }
        let region = get("SYNCWAVE_FILES_S3_REGION")
            .filter(|value| !value.is_empty())
            .ok_or(SafeError("files_missing_s3_region"))?;
        if region.len() > 64
            || !region
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
        {
            return Err(SafeError("files_invalid_s3_region"));
        }
        let bucket = get("SYNCWAVE_FILES_S3_BUCKET")
            .filter(|value| !value.is_empty())
            .ok_or(SafeError("files_missing_s3_bucket"))?;
        if !valid_bucket(&bucket) {
            return Err(SafeError("files_invalid_s3_bucket"));
        }
        let access_key = get("SYNCWAVE_FILES_S3_ACCESS_KEY")
            .filter(|value| !value.is_empty())
            .ok_or(SafeError("files_missing_s3_credentials"))?;
        let secret_key = get("SYNCWAVE_FILES_S3_SECRET_KEY")
            .filter(|value| !value.is_empty())
            .ok_or(SafeError("files_missing_s3_credentials"))?;
        if !valid_s3_credential(&access_key, 3, 128) || !valid_s3_credential(&secret_key, 8, 256) {
            return Err(SafeError("files_invalid_s3_credentials"));
        }
        let force_path_style = get("SYNCWAVE_FILES_S3_FORCE_PATH_STYLE")
            .filter(|value| !value.is_empty())
            .ok_or(SafeError("files_invalid_s3_path_style"))?;
        if force_path_style != "true" {
            return Err(SafeError("files_invalid_s3_path_style"));
        }
        Ok(Self {
            endpoint: endpoint.trim_end_matches('/').to_string(),
            region,
            bucket,
            access_key,
            secret_key,
            force_path_style: true,
        })
    }
}

impl FilesSettings {
    pub fn from_env() -> Result<Self, SafeError> {
        Self::load(|name| std::env::var(name).ok())
    }

    pub fn load(get: impl Fn(&str) -> Option<String>) -> Result<Self, SafeError> {
        let identity_internal_url = get("SYNCWAVE_IDENTITY_INTERNAL_URL")
            .filter(|value| !value.is_empty())
            .ok_or(SafeError("files_missing_identity_url"))?;
        if !valid_root_url(&identity_internal_url, &["http", "https"]) {
            return Err(SafeError("files_invalid_identity_url"));
        }
        let identity_service_token = get("SYNCWAVE_IDENTITY_SERVICE_TOKEN")
            .filter(|value| !value.is_empty())
            .ok_or(SafeError("files_missing_identity_service_token"))?;
        if !valid_token(&identity_service_token) {
            return Err(SafeError("files_invalid_identity_service_token"));
        }
        let read_grant_secret = get("SYNCWAVE_FILES_READ_GRANT_SECRET")
            .filter(|value| !value.is_empty())
            .ok_or(SafeError("files_missing_read_grant_secret"))?;
        if !valid_token(&read_grant_secret) {
            return Err(SafeError("files_invalid_read_grant_secret"));
        }
        let collaboration_service_token = get("SYNCWAVE_FILES_SERVICE_COLLABORATION_TOKEN")
            .filter(|value| !value.is_empty())
            .ok_or(SafeError("files_missing_collaboration_service_token"))?;
        if !valid_token(&collaboration_service_token) {
            return Err(SafeError("files_invalid_collaboration_service_token"));
        }
        let social_service_token = get("SYNCWAVE_FILES_SERVICE_SOCIAL_TOKEN")
            .filter(|value| !value.is_empty())
            .ok_or(SafeError("files_missing_social_service_token"))?;
        if !valid_token(&social_service_token) {
            return Err(SafeError("files_invalid_social_service_token"));
        }
        if identity_service_token == collaboration_service_token
            || identity_service_token == read_grant_secret
            || collaboration_service_token == read_grant_secret
            || social_service_token == identity_service_token
            || social_service_token == collaboration_service_token
            || social_service_token == read_grant_secret
        {
            return Err(SafeError("files_duplicate_credentials"));
        }
        let raw = get(INSTANCE_ENV)
            .filter(|value| !value.is_empty())
            .ok_or(SafeError("files_missing_snowflake_instance_id"))?;
        let snowflake_instance_id = parse_instance_id(&raw)
            .map_err(|_| SafeError("files_invalid_snowflake_instance_id"))?;
        let s3 = S3Settings::load(&get)?;
        Ok(Self {
            identity_internal_url: identity_internal_url.trim_end_matches('/').to_string(),
            identity_service_token,
            read_grant_secret,
            collaboration_service_token,
            social_service_token,
            s3,
            snowflake_instance_id,
        })
    }
}

/// Background worker settings. No Debug implementation: credentials inside.
#[derive(Clone)]
pub struct WorkerConfig {
    pub postgres_url: String,
    pub s3: S3Settings,
    pub nats_url: String,
    pub nats_user: String,
    pub nats_password: String,
    pub ref_stream: String,
    pub ref_consumer: String,
    pub dlq_subject: String,
    pub collaboration_internal_url: String,
    pub collaboration_service_token: String,
    pub social_internal_url: String,
    pub social_service_token: String,
    pub upload_grace: Duration,
    pub unbound_grace: Duration,
    pub released_grace: Duration,
    pub gc_interval: Duration,
    pub reconcile_after: Duration,
    pub gc_batch: i64,
    pub reconcile_batch: i64,
}

impl WorkerConfig {
    pub fn from_env() -> Result<Self, SafeError> {
        Self::load(|name| std::env::var(name).ok())
    }

    pub fn load(get: impl Fn(&str) -> Option<String>) -> Result<Self, SafeError> {
        let postgres_url = get("SYNCWAVE_POSTGRES_URL")
            .filter(|value| !value.is_empty())
            .ok_or(SafeError("files_worker_missing_postgres"))?;
        if !valid_worker_postgres_url(&postgres_url) {
            return Err(SafeError("files_worker_invalid_postgres_url"));
        }
        let s3 = S3Settings::load(&get)?;
        let nats_url = get("SYNCWAVE_NATS_URL")
            .filter(|value| !value.is_empty())
            .ok_or(SafeError("files_worker_missing_nats"))?;
        if !valid_nats_url(&nats_url) {
            return Err(SafeError("files_worker_invalid_nats_url"));
        }
        let nats_user = get("SYNCWAVE_FILES_NATS_USER")
            .filter(|value| !value.is_empty())
            .ok_or(SafeError("files_worker_missing_nats_credentials"))?;
        if nats_user != "files" {
            return Err(SafeError("files_worker_nats_user_mismatch"));
        }
        let nats_password = get("SYNCWAVE_FILES_NATS_PASSWORD")
            .filter(|value| !value.is_empty())
            .ok_or(SafeError("files_worker_missing_nats_credentials"))?;
        let ref_stream = get("SYNCWAVE_FILES_REF_STREAM")
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| DEFAULT_REF_STREAM.to_string());
        if !valid_stream_or_consumer_name(&ref_stream) {
            return Err(SafeError("files_worker_invalid_stream_config"));
        }
        let ref_consumer = get("SYNCWAVE_FILES_REF_CONSUMER")
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| DEFAULT_REF_CONSUMER.to_string());
        if !valid_stream_or_consumer_name(&ref_consumer) {
            return Err(SafeError("files_worker_invalid_consumer_config"));
        }
        let dlq_subject = get("SYNCWAVE_FILES_REF_DLQ_SUBJECT")
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| DEFAULT_DLQ_SUBJECT.to_string());
        if !valid_dlq_subject(&dlq_subject) {
            return Err(SafeError("files_worker_invalid_dlq_subject"));
        }
        let collaboration_internal_url = get("SYNCWAVE_COLLABORATION_INTERNAL_URL")
            .filter(|value| !value.is_empty())
            .ok_or(SafeError("files_worker_missing_collaboration_url"))?;
        if !valid_root_url(&collaboration_internal_url, &["http", "https"]) {
            return Err(SafeError("files_worker_invalid_collaboration_url"));
        }
        let collaboration_service_token = get("SYNCWAVE_COLLABORATION_SERVICE_TOKEN")
            .filter(|value| !value.is_empty())
            .ok_or(SafeError(
                "files_worker_missing_collaboration_service_token",
            ))?;
        if !valid_token(&collaboration_service_token) {
            return Err(SafeError(
                "files_worker_invalid_collaboration_service_token",
            ));
        }
        if collaboration_service_token == get("SYNCWAVE_FILES_NATS_PASSWORD").unwrap_or_default() {
            return Err(SafeError("files_worker_duplicate_credentials"));
        }
        let social_internal_url = get("SYNCWAVE_SOCIAL_INTERNAL_URL")
            .filter(|value| !value.is_empty())
            .ok_or(SafeError("files_worker_missing_social_url"))?;
        if !valid_root_url(&social_internal_url, &["http", "https"]) {
            return Err(SafeError("files_worker_invalid_social_url"));
        }
        let social_service_token = get("SYNCWAVE_SOCIAL_SERVICE_TOKEN")
            .filter(|value| !value.is_empty())
            .ok_or(SafeError("files_worker_missing_social_service_token"))?;
        if !valid_token(&social_service_token) {
            return Err(SafeError("files_worker_invalid_social_service_token"));
        }
        if social_service_token == get("SYNCWAVE_FILES_NATS_PASSWORD").unwrap_or_default()
            || social_service_token == collaboration_service_token
        {
            return Err(SafeError("files_worker_duplicate_credentials"));
        }
        let upload_grace = bounded_ms(
            &get,
            "SYNCWAVE_FILES_UPLOAD_GRACE_MS",
            DEFAULT_UPLOAD_GRACE_MS,
            0,
            30 * 24 * 60 * 60 * 1000,
        )?;
        let unbound_grace = bounded_ms(
            &get,
            "SYNCWAVE_FILES_UNBOUND_GRACE_MS",
            DEFAULT_UNBOUND_GRACE_MS,
            0,
            30 * 24 * 60 * 60 * 1000,
        )?;
        let released_grace = bounded_ms(
            &get,
            "SYNCWAVE_FILES_RELEASED_GRACE_MS",
            DEFAULT_RELEASED_GRACE_MS,
            0,
            30 * 24 * 60 * 60 * 1000,
        )?;
        let gc_interval = bounded_ms(
            &get,
            "SYNCWAVE_FILES_GC_INTERVAL_MS",
            DEFAULT_GC_INTERVAL_MS,
            10,
            60 * 60 * 1000,
        )?;
        let reconcile_after = bounded_ms(
            &get,
            "SYNCWAVE_FILES_RECONCILE_AFTER_MS",
            DEFAULT_RECONCILE_AFTER_MS,
            0,
            7 * 24 * 60 * 60 * 1000,
        )?;
        let gc_batch = bounded_i64(&get, "SYNCWAVE_FILES_GC_BATCH", DEFAULT_GC_BATCH, 1, 1000)?;
        let reconcile_batch = bounded_i64(
            &get,
            "SYNCWAVE_FILES_RECONCILE_BATCH",
            DEFAULT_RECONCILE_BATCH,
            1,
            50,
        )?;
        Ok(Self {
            postgres_url,
            s3,
            nats_url,
            nats_user,
            nats_password,
            ref_stream,
            ref_consumer,
            dlq_subject,
            collaboration_internal_url: collaboration_internal_url
                .trim_end_matches('/')
                .to_string(),
            collaboration_service_token,
            social_internal_url: social_internal_url.trim_end_matches('/').to_string(),
            social_service_token,
            upload_grace,
            unbound_grace,
            released_grace,
            gc_interval,
            reconcile_after,
            gc_batch,
            reconcile_batch,
        })
    }
}

pub(crate) fn valid_token(value: &str) -> bool {
    (32..=256).contains(&value.len())
        && value
            .bytes()
            .all(|byte| byte.is_ascii_graphic() && !byte.is_ascii_whitespace())
}

fn valid_root_url(raw: &str, schemes: &[&str]) -> bool {
    let Ok(url) = Url::parse(raw) else {
        return false;
    };
    schemes.contains(&url.scheme())
        && url.host_str().is_some()
        && url.username().is_empty()
        && url.password().is_none()
        && url.query().is_none()
        && url.fragment().is_none()
        && matches!(url.path(), "" | "/")
}

fn valid_bucket(value: &str) -> bool {
    if !(3..=63).contains(&value.len()) {
        return false;
    }
    let bytes = value.as_bytes();
    let alnum = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit();
    alnum(bytes[0])
        && alnum(bytes[bytes.len() - 1])
        && bytes
            .iter()
            .all(|byte| alnum(*byte) || *byte == b'-' || *byte == b'.')
}

fn valid_s3_credential(value: &str, min: usize, max: usize) -> bool {
    (min..=max).contains(&value.len())
        && value
            .bytes()
            .all(|byte| byte.is_ascii_graphic() && !byte.is_ascii_whitespace())
}

fn valid_worker_postgres_url(raw: &str) -> bool {
    let Ok(url) = Url::parse(raw) else {
        return false;
    };
    matches!(url.scheme(), "postgres" | "postgresql")
        && url.host_str().is_some()
        && url.username() == "syncwave_files_runtime"
        && url.password().is_some()
        && url.path() == "/syncwave_files"
        && url.query().is_none()
        && url.fragment().is_none()
}

fn valid_nats_url(raw: &str) -> bool {
    let Ok(url) = Url::parse(raw) else {
        return false;
    };
    url.scheme() == "nats"
        && url.host_str().is_some()
        && url.username().is_empty()
        && url.password().is_none()
        && url.query().is_none()
        && url.fragment().is_none()
}

fn valid_stream_or_consumer_name(value: &str) -> bool {
    (1..=64).contains(&value.len())
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
}

fn valid_dlq_subject(value: &str) -> bool {
    value.len() <= 128
        && value.starts_with("events.files.")
        && value.bytes().all(|byte| {
            byte.is_ascii_alphanumeric() || byte == b'.' || byte == b'_' || byte == b'-'
        })
}

fn bounded_ms(
    get: &impl Fn(&str) -> Option<String>,
    key: &str,
    default: u64,
    min: u64,
    max: u64,
) -> Result<Duration, SafeError> {
    let value = match get(key) {
        Some(raw) => raw
            .parse::<u64>()
            .map_err(|_| SafeError("files_invalid_timing_config"))?,
        None => default,
    };
    if !(min..=max).contains(&value) {
        return Err(SafeError("files_invalid_timing_config"));
    }
    Ok(Duration::from_millis(value))
}

fn bounded_i64(
    get: &impl Fn(&str) -> Option<String>,
    key: &str,
    default: i64,
    min: i64,
    max: i64,
) -> Result<i64, SafeError> {
    let value = match get(key) {
        Some(raw) => raw
            .parse::<i64>()
            .map_err(|_| SafeError("files_invalid_batch_config"))?,
        None => default,
    };
    if !(min..=max).contains(&value) {
        return Err(SafeError("files_invalid_batch_config"));
    }
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn base() -> BTreeMap<&'static str, String> {
        BTreeMap::from([
            (
                "SYNCWAVE_IDENTITY_INTERNAL_URL",
                "http://identity.internal:17001".to_string(),
            ),
            ("SYNCWAVE_IDENTITY_SERVICE_TOKEN", "a".repeat(40)),
            ("SYNCWAVE_FILES_READ_GRANT_SECRET", "b".repeat(40)),
            ("SYNCWAVE_FILES_SERVICE_COLLABORATION_TOKEN", "c".repeat(40)),
            ("SYNCWAVE_FILES_SERVICE_SOCIAL_TOKEN", "f".repeat(40)),
            ("SYNCWAVE_SNOWFLAKE_INSTANCE_ID", "7".to_string()),
            (
                "SYNCWAVE_FILES_S3_ENDPOINT",
                "http://minio:9000".to_string(),
            ),
            ("SYNCWAVE_FILES_S3_REGION", "us-east-1".to_string()),
            ("SYNCWAVE_FILES_S3_BUCKET", "syncwave-files".to_string()),
            ("SYNCWAVE_FILES_S3_ACCESS_KEY", "filesaccess".to_string()),
            ("SYNCWAVE_FILES_S3_SECRET_KEY", "filessecret123".to_string()),
            ("SYNCWAVE_FILES_S3_FORCE_PATH_STYLE", "true".to_string()),
        ])
    }

    #[test]
    fn valid_settings_and_safe_errors() {
        assert!(FilesSettings::load(|key| base().get(key).cloned()).is_ok());

        let mut values = base();
        values.remove("SYNCWAVE_IDENTITY_SERVICE_TOKEN");
        let Err(error) = FilesSettings::load(|key| values.get(key).cloned()) else {
            panic!("missing identity token must fail");
        };
        assert_eq!(error.0, "files_missing_identity_service_token");
        assert!(!error.to_string().contains(&"a".repeat(40)));

        let mut values = base();
        values.insert(
            "SYNCWAVE_IDENTITY_INTERNAL_URL",
            "http://user:secret@identity.internal:17001".to_string(),
        );
        assert_eq!(
            FilesSettings::load(|key| values.get(key).cloned())
                .unwrap_err()
                .0,
            "files_invalid_identity_url"
        );

        let mut values = base();
        values.insert("SYNCWAVE_FILES_SERVICE_COLLABORATION_TOKEN", "a".repeat(40));
        assert_eq!(
            FilesSettings::load(|key| values.get(key).cloned())
                .unwrap_err()
                .0,
            "files_duplicate_credentials"
        );

        let mut values = base();
        values.insert("SYNCWAVE_FILES_S3_BUCKET", "Bad_Bucket".to_string());
        assert_eq!(
            FilesSettings::load(|key| values.get(key).cloned())
                .unwrap_err()
                .0,
            "files_invalid_s3_bucket"
        );

        let mut values = base();
        values.insert("SYNCWAVE_FILES_S3_FORCE_PATH_STYLE", "false".to_string());
        assert_eq!(
            FilesSettings::load(|key| values.get(key).cloned())
                .unwrap_err()
                .0,
            "files_invalid_s3_path_style"
        );

        let mut values = base();
        values.insert("SYNCWAVE_SNOWFLAKE_INSTANCE_ID", "8192".to_string());
        assert_eq!(
            FilesSettings::load(|key| values.get(key).cloned())
                .unwrap_err()
                .0,
            "files_invalid_snowflake_instance_id"
        );
    }

    fn worker_base() -> BTreeMap<&'static str, String> {
        let mut values = base();
        values.insert(
            "SYNCWAVE_POSTGRES_URL",
            "postgres://syncwave_files_runtime:secret@postgres:5432/syncwave_files".to_string(),
        );
        values.insert("SYNCWAVE_NATS_URL", "nats://nats:4222".to_string());
        values.insert("SYNCWAVE_FILES_NATS_USER", "files".to_string());
        values.insert("SYNCWAVE_FILES_NATS_PASSWORD", "d".repeat(40));
        values.insert(
            "SYNCWAVE_COLLABORATION_INTERNAL_URL",
            "http://syncwave-s1-collaboration-app:17002".to_string(),
        );
        values.insert("SYNCWAVE_COLLABORATION_SERVICE_TOKEN", "e".repeat(40));
        values.insert(
            "SYNCWAVE_SOCIAL_INTERNAL_URL",
            "http://syncwave-social:17006".to_string(),
        );
        values.insert("SYNCWAVE_SOCIAL_SERVICE_TOKEN", "g".repeat(40));
        values
    }

    #[test]
    fn worker_defaults_are_frozen() {
        let config = WorkerConfig::load(|key| worker_base().get(key).cloned()).unwrap();
        assert_eq!(config.ref_stream, DEFAULT_REF_STREAM);
        assert_eq!(config.ref_consumer, DEFAULT_REF_CONSUMER);
        assert_eq!(config.dlq_subject, DEFAULT_DLQ_SUBJECT);
        assert_eq!(
            config.upload_grace,
            Duration::from_millis(DEFAULT_UPLOAD_GRACE_MS)
        );
        assert_eq!(
            config.unbound_grace,
            Duration::from_millis(DEFAULT_UNBOUND_GRACE_MS)
        );
        assert_eq!(
            config.released_grace,
            Duration::from_millis(DEFAULT_RELEASED_GRACE_MS)
        );
        assert_eq!(
            config.gc_interval,
            Duration::from_millis(DEFAULT_GC_INTERVAL_MS)
        );
        assert_eq!(
            config.reconcile_after,
            Duration::from_millis(DEFAULT_RECONCILE_AFTER_MS)
        );
        assert_eq!(config.gc_batch, DEFAULT_GC_BATCH);
        assert_eq!(config.reconcile_batch, DEFAULT_RECONCILE_BATCH);
    }

    #[test]
    fn worker_rejects_wrong_roles_and_bad_bounds() {
        let mut values = worker_base();
        values.insert(
            "SYNCWAVE_POSTGRES_URL",
            "postgres://syncwave_files_migrator:secret@postgres:5432/syncwave_files".to_string(),
        );
        assert_eq!(
            WorkerConfig::load(|key| values.get(key).cloned())
                .unwrap_err()
                .0,
            "files_worker_invalid_postgres_url"
        );

        let mut values = worker_base();
        values.insert("SYNCWAVE_FILES_NATS_USER", "health".to_string());
        assert_eq!(
            WorkerConfig::load(|key| values.get(key).cloned())
                .unwrap_err()
                .0,
            "files_worker_nats_user_mismatch"
        );

        let mut values = worker_base();
        values.insert("SYNCWAVE_FILES_GC_BATCH", "0".to_string());
        assert_eq!(
            WorkerConfig::load(|key| values.get(key).cloned())
                .unwrap_err()
                .0,
            "files_invalid_batch_config"
        );

        let mut values = worker_base();
        values.insert("SYNCWAVE_FILES_RECONCILE_BATCH", "51".to_string());
        assert_eq!(
            WorkerConfig::load(|key| values.get(key).cloned())
                .unwrap_err()
                .0,
            "files_invalid_batch_config"
        );

        let mut values = worker_base();
        values.insert("SYNCWAVE_FILES_GC_INTERVAL_MS", "5".to_string());
        assert_eq!(
            WorkerConfig::load(|key| values.get(key).cloned())
                .unwrap_err()
                .0,
            "files_invalid_timing_config"
        );

        let mut values = worker_base();
        values.remove("SYNCWAVE_FILES_REF_CONSUMER");
        values.insert("SYNCWAVE_FILES_REF_CONSUMER", "bad name".to_string());
        assert_eq!(
            WorkerConfig::load(|key| values.get(key).cloned())
                .unwrap_err()
                .0,
            "files_worker_invalid_consumer_config"
        );
    }
}
