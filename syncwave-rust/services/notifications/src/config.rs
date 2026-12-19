use crate::providers::{EnabledProviders, ProviderSettings};
use crate::topology;
use std::time::Duration;
use syncwave_platform::{
    id::{parse_instance_id, INSTANCE_ENV},
    SafeError,
};
use url::Url;

const MAX_OWNER_TTL_MS: u64 = 600_000;
const MAX_OWNER_HEARTBEAT_MS: u64 = 60_000;

#[derive(Clone, Debug)]
pub(crate) struct NotificationsRuntimeConfig {
    pub nats_url: String,
    pub nats_user: String,
    pub nats_password: String,
    pub redis_url: String,
    pub shards: u32,
    pub owner_ttl: Duration,
    pub owner_heartbeat: Duration,
}

impl NotificationsRuntimeConfig {
    pub(crate) fn load(get: impl Fn(&str) -> Option<String>) -> Result<Self, SafeError> {
        let nats_url = required_trimmed(&get, "SYNCWAVE_NATS_URL")?;
        let parsed = Url::parse(&nats_url)
            .map_err(|_| SafeError("config_invalid_notifications_nats_url"))?;
        if parsed.scheme() != "nats"
            || parsed.host_str().is_none()
            || !parsed.username().is_empty()
            || parsed.password().is_some()
            || parsed.query().is_some()
            || parsed.fragment().is_some()
            || !matches!(parsed.path(), "" | "/")
        {
            return Err(SafeError("config_invalid_notifications_nats_url"));
        }

        let nats_user = required_trimmed(&get, "SYNCWAVE_NOTIFICATIONS_NATS_USER")?;
        if nats_user != "notifications" {
            return Err(SafeError("config_notifications_nats_user_mismatch"));
        }
        let nats_password = required_trimmed(&get, "SYNCWAVE_NOTIFICATIONS_NATS_PASSWORD")?;

        let redis_url = required_trimmed(&get, "SYNCWAVE_NOTIFICATIONS_REDIS_URL")?;
        let redis = Url::parse(&redis_url)
            .map_err(|_| SafeError("config_invalid_notifications_redis_url"))?;
        if redis.scheme() != "redis"
            || redis.host_str().is_none()
            || redis.username() != "notifications"
            || redis.password().is_none()
            || redis.query().is_some()
            || redis.fragment().is_some()
            || !matches!(redis.path(), "" | "/")
        {
            return Err(SafeError("config_invalid_notifications_redis_url"));
        }

        let shards = match get("SYNCWAVE_MESSAGE_SHARDS").filter(|value| !value.is_empty()) {
            Some(raw) => raw
                .parse::<u32>()
                .map_err(|_| SafeError("config_invalid_notifications_shards"))?,
            None => topology::DEFAULT_NOTIFICATION_SHARDS,
        };
        if !topology::valid_shard_count(shards) {
            return Err(SafeError("config_invalid_notifications_shards"));
        }

        let owner_ttl_ms = bounded_u64(
            &get,
            "SYNCWAVE_NOTIFICATIONS_OWNER_TTL_MS",
            30_000,
            1_000,
            MAX_OWNER_TTL_MS,
            "config_invalid_notifications_owner_ttl",
        )?;
        let owner_heartbeat_ms = bounded_u64(
            &get,
            "SYNCWAVE_NOTIFICATIONS_OWNER_HEARTBEAT_MS",
            10_000,
            100,
            MAX_OWNER_HEARTBEAT_MS,
            "config_invalid_notifications_owner_heartbeat",
        )?;
        if owner_heartbeat_ms >= owner_ttl_ms || owner_ttl_ms > owner_heartbeat_ms.saturating_mul(3)
        {
            return Err(SafeError("config_invalid_notifications_owner_lease"));
        }

        Ok(Self {
            nats_url,
            nats_user,
            nats_password,
            redis_url,
            shards,
            owner_ttl: Duration::from_millis(owner_ttl_ms),
            owner_heartbeat: Duration::from_millis(owner_heartbeat_ms),
        })
    }
}

#[derive(Clone, Debug)]
pub(crate) struct NotificationsServerConfig {
    pub runtime: NotificationsRuntimeConfig,
    pub snowflake_instance_id: u16,
    pub identity_internal_url: String,
    pub identity_service_token: String,
    pub enabled_providers: EnabledProviders,
    pub provider_settings: ProviderSettings,
}

impl NotificationsServerConfig {
    pub(crate) fn from_env() -> Result<Self, SafeError> {
        Self::load(|name| std::env::var(name).ok())
    }

    pub(crate) fn load(get: impl Fn(&str) -> Option<String>) -> Result<Self, SafeError> {
        let runtime = NotificationsRuntimeConfig::load(&get)?;
        let snowflake_raw = required_trimmed(&get, INSTANCE_ENV)?;
        let snowflake_instance_id = parse_instance_id(&snowflake_raw)
            .map_err(|_| SafeError("config_invalid_snowflake_instance_id"))?;
        let identity_internal_url = required_trimmed(&get, "SYNCWAVE_IDENTITY_INTERNAL_URL")?;
        if !valid_root_url(&identity_internal_url) {
            return Err(SafeError("config_invalid_notifications_dependency_url"));
        }
        let identity_service_token = required_trimmed(&get, "SYNCWAVE_IDENTITY_SERVICE_TOKEN")?;
        if !valid_token(&identity_service_token) {
            return Err(SafeError("config_invalid_notifications_service_token"));
        }
        let provider_settings = ProviderSettings::load(&get)?;
        let enabled_providers = provider_settings.enabled;
        Ok(Self {
            runtime,
            snowflake_instance_id,
            identity_internal_url: identity_internal_url
                .trim()
                .trim_end_matches('/')
                .to_string(),
            identity_service_token,
            enabled_providers,
            provider_settings,
        })
    }
}

#[derive(Clone)]
pub(crate) struct NotificationsWorkerConfig {
    pub runtime: NotificationsRuntimeConfig,
    pub postgres_url: String,
    pub snowflake_instance_id: u16,
    pub identity_internal_url: String,
    pub identity_service_token: String,
    pub collaboration_internal_url: String,
    pub collaboration_service_token: String,
    pub realtime_internal_url: String,
    pub realtime_service_token: String,
    pub precheck_window: Duration,
    pub sweep_interval: Duration,
    pub http_timeout: Duration,
    pub provider_settings: ProviderSettings,
    pub task_max_attempts: i32,
    pub task_initial_backoff: Duration,
    pub task_max_backoff: Duration,
    pub task_lease: Duration,
    pub task_dispatch_interval: Duration,
}

impl NotificationsWorkerConfig {
    pub(crate) fn from_env() -> Result<Self, SafeError> {
        Self::load(|name| std::env::var(name).ok())
    }

    pub(crate) fn load(get: impl Fn(&str) -> Option<String>) -> Result<Self, SafeError> {
        let runtime = NotificationsRuntimeConfig::load(&get)?;
        let postgres_url = required_trimmed(&get, "SYNCWAVE_POSTGRES_URL")?;
        if !valid_notifications_postgres_url(&postgres_url) {
            return Err(SafeError("config_invalid_notifications_postgres_url"));
        }
        let snowflake_raw = required_trimmed(&get, INSTANCE_ENV)?;
        let snowflake_instance_id = parse_instance_id(&snowflake_raw)
            .map_err(|_| SafeError("config_invalid_snowflake_instance_id"))?;

        let identity_internal_url = required_trimmed(&get, "SYNCWAVE_IDENTITY_INTERNAL_URL")?;
        let collaboration_internal_url =
            required_trimmed(&get, "SYNCWAVE_COLLABORATION_INTERNAL_URL")?;
        let realtime_internal_url = required_trimmed(&get, "SYNCWAVE_REALTIME_INTERNAL_URL")?;
        for url in [
            &identity_internal_url,
            &collaboration_internal_url,
            &realtime_internal_url,
        ] {
            if !valid_root_url(url) {
                return Err(SafeError("config_invalid_notifications_dependency_url"));
            }
        }
        let identity_service_token = required_trimmed(&get, "SYNCWAVE_IDENTITY_SERVICE_TOKEN")?;
        let collaboration_service_token =
            required_trimmed(&get, "SYNCWAVE_COLLABORATION_SERVICE_TOKEN")?;
        let realtime_service_token = required_trimmed(&get, "SYNCWAVE_REALTIME_SERVICE_TOKEN")?;
        let tokens = [
            identity_service_token.as_str(),
            collaboration_service_token.as_str(),
            realtime_service_token.as_str(),
        ];
        if tokens.iter().any(|token| !valid_token(token)) {
            return Err(SafeError("config_invalid_notifications_service_token"));
        }
        if tokens[0] == tokens[1] || tokens[0] == tokens[2] || tokens[1] == tokens[2] {
            return Err(SafeError("config_duplicate_notifications_service_tokens"));
        }
        let provider_settings = ProviderSettings::load(&get)?;

        let precheck_window_ms = bounded_u64(
            &get,
            "SYNCWAVE_NOTIFICATIONS_PRECHECK_WINDOW_MS",
            600_000,
            100,
            3_600_000,
            "config_invalid_notifications_precheck_window",
        )?;
        let sweep_interval_ms = bounded_u64(
            &get,
            "SYNCWAVE_NOTIFICATIONS_SWEEP_INTERVAL_MS",
            1_000,
            50,
            60_000,
            "config_invalid_notifications_sweep_interval",
        )?;
        if sweep_interval_ms > precheck_window_ms {
            return Err(SafeError("config_invalid_notifications_sweep_interval"));
        }
        let http_timeout_ms = bounded_u64(
            &get,
            "SYNCWAVE_NOTIFICATIONS_HTTP_TIMEOUT_MS",
            5_000,
            100,
            30_000,
            "config_invalid_notifications_http_timeout",
        )?;
        let task_max_attempts = bounded_u64(
            &get,
            "SYNCWAVE_NOTIFICATIONS_TASK_MAX_ATTEMPTS",
            6,
            1,
            20,
            "config_invalid_notifications_task_max_attempts",
        )? as i32;
        let task_initial_backoff_ms = bounded_u64(
            &get,
            "SYNCWAVE_NOTIFICATIONS_TASK_INITIAL_BACKOFF_MS",
            5_000,
            50,
            600_000,
            "config_invalid_notifications_task_backoff",
        )?;
        let task_max_backoff_ms = bounded_u64(
            &get,
            "SYNCWAVE_NOTIFICATIONS_TASK_MAX_BACKOFF_MS",
            3_600_000,
            50,
            3_600_000,
            "config_invalid_notifications_task_backoff",
        )?;
        if task_initial_backoff_ms > task_max_backoff_ms {
            return Err(SafeError("config_invalid_notifications_task_backoff"));
        }
        let task_lease_ms = bounded_u64(
            &get,
            "SYNCWAVE_NOTIFICATIONS_TASK_LEASE_MS",
            30_000,
            1_000,
            600_000,
            "config_invalid_notifications_task_lease",
        )?;
        if task_lease_ms <= http_timeout_ms {
            return Err(SafeError("config_invalid_notifications_task_lease"));
        }
        let task_dispatch_interval_ms = bounded_u64(
            &get,
            "SYNCWAVE_NOTIFICATIONS_TASK_DISPATCH_INTERVAL_MS",
            500,
            50,
            3_600_000,
            "config_invalid_notifications_task_dispatch_interval",
        )?;

        Ok(Self {
            runtime,
            postgres_url: postgres_url.trim().to_string(),
            snowflake_instance_id,
            identity_internal_url: identity_internal_url
                .trim()
                .trim_end_matches('/')
                .to_string(),
            identity_service_token,
            collaboration_internal_url: collaboration_internal_url
                .trim()
                .trim_end_matches('/')
                .to_string(),
            collaboration_service_token,
            realtime_internal_url: realtime_internal_url
                .trim()
                .trim_end_matches('/')
                .to_string(),
            realtime_service_token,
            precheck_window: Duration::from_millis(precheck_window_ms),
            sweep_interval: Duration::from_millis(sweep_interval_ms),
            http_timeout: Duration::from_millis(http_timeout_ms),
            provider_settings,
            task_max_attempts,
            task_initial_backoff: Duration::from_millis(task_initial_backoff_ms),
            task_max_backoff: Duration::from_millis(task_max_backoff_ms),
            task_lease: Duration::from_millis(task_lease_ms),
            task_dispatch_interval: Duration::from_millis(task_dispatch_interval_ms),
        })
    }
}

pub(crate) struct NotificationsOpsConfig {
    pub postgres_url: String,
}

impl NotificationsOpsConfig {
    pub(crate) fn from_env() -> Result<Self, SafeError> {
        Self::load(|name| std::env::var(name).ok())
    }

    pub(crate) fn load(get: impl Fn(&str) -> Option<String>) -> Result<Self, SafeError> {
        let postgres_url = required_trimmed(&get, "SYNCWAVE_POSTGRES_URL")?;
        if !valid_notifications_postgres_url(&postgres_url) {
            return Err(SafeError("config_invalid_notifications_postgres_url"));
        }
        Ok(Self { postgres_url })
    }
}

fn valid_token(value: &str) -> bool {
    (32..=256).contains(&value.len())
        && value
            .bytes()
            .all(|byte| byte.is_ascii_graphic() && !byte.is_ascii_whitespace())
}

fn valid_root_url(raw: &str) -> bool {
    let Ok(url) = Url::parse(raw) else {
        return false;
    };
    matches!(url.scheme(), "http" | "https")
        && url.host_str().is_some()
        && url.username().is_empty()
        && url.password().is_none()
        && url.query().is_none()
        && url.fragment().is_none()
        && matches!(url.path(), "" | "/")
}

fn valid_notifications_postgres_url(raw: &str) -> bool {
    let Ok(url) = Url::parse(raw) else {
        return false;
    };
    matches!(url.scheme(), "postgres" | "postgresql")
        && url.host_str().is_some()
        && url.username() == "syncwave_notifications_runtime"
        && url.password().is_some_and(|password| !password.is_empty())
        && url.query().is_none()
        && url.fragment().is_none()
        && url.path() == "/syncwave_notifications"
}

fn required_trimmed(
    get: &impl Fn(&str) -> Option<String>,
    name: &str,
) -> Result<String, SafeError> {
    get(name)
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
        .ok_or(SafeError("config_missing_notifications_value"))
}

fn bounded_u64(
    get: &impl Fn(&str) -> Option<String>,
    name: &str,
    default: u64,
    min: u64,
    max: u64,
    error: &'static str,
) -> Result<u64, SafeError> {
    let value = match get(name).filter(|value| !value.is_empty()) {
        Some(raw) => raw.parse::<u64>().map_err(|_| SafeError(error))?,
        None => default,
    };
    if !(min..=max).contains(&value) {
        return Err(SafeError(error));
    }
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn base_values() -> BTreeMap<&'static str, String> {
        BTreeMap::from([
            ("SYNCWAVE_NATS_URL", "nats://nats:4222".to_string()),
            (
                "SYNCWAVE_NOTIFICATIONS_NATS_USER",
                "notifications".to_string(),
            ),
            ("SYNCWAVE_NOTIFICATIONS_NATS_PASSWORD", "secret".to_string()),
            (
                "SYNCWAVE_NOTIFICATIONS_REDIS_URL",
                "redis://notifications:secret@redis:6379/".to_string(),
            ),
        ])
    }

    fn load(
        values: &BTreeMap<&'static str, String>,
    ) -> Result<NotificationsRuntimeConfig, SafeError> {
        NotificationsRuntimeConfig::load(|key| values.get(key).cloned())
    }

    fn server_values() -> BTreeMap<&'static str, String> {
        let mut values = base_values();
        values.insert("SYNCWAVE_SNOWFLAKE_INSTANCE_ID", "10".to_string());
        values.insert(
            "SYNCWAVE_IDENTITY_INTERNAL_URL",
            "http://identity:17001".to_string(),
        );
        values.insert("SYNCWAVE_IDENTITY_SERVICE_TOKEN", "n".repeat(40));
        values
    }

    fn worker_error(values: &BTreeMap<&'static str, String>) -> SafeError {
        match NotificationsWorkerConfig::load(|key| values.get(key).cloned()) {
            Ok(_) => panic!("expected worker config error"),
            Err(error) => error,
        }
    }

    fn worker_values() -> BTreeMap<&'static str, String> {
        let mut values = base_values();
        values.insert(
            "SYNCWAVE_POSTGRES_URL",
            "postgres://syncwave_notifications_runtime:secret@postgres:5432/syncwave_notifications"
                .to_string(),
        );
        values.insert("SYNCWAVE_SNOWFLAKE_INSTANCE_ID", "9".to_string());
        values.insert(
            "SYNCWAVE_IDENTITY_INTERNAL_URL",
            "http://identity:17001".to_string(),
        );
        values.insert(
            "SYNCWAVE_COLLABORATION_INTERNAL_URL",
            "http://collaboration:17002".to_string(),
        );
        values.insert(
            "SYNCWAVE_REALTIME_INTERNAL_URL",
            "http://realtime:17003".to_string(),
        );
        values.insert(
            "SYNCWAVE_IDENTITY_SERVICE_TOKEN",
            "iiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiii".to_string(),
        );
        values.insert(
            "SYNCWAVE_COLLABORATION_SERVICE_TOKEN",
            "cccccccccccccccccccccccccccccccccccccccc".to_string(),
        );
        values.insert(
            "SYNCWAVE_REALTIME_SERVICE_TOKEN",
            "rrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrrr".to_string(),
        );
        values
    }

    #[test]
    fn defaults_are_bounded_and_lease_rule_holds() {
        let values = base_values();
        let config = load(&values).expect("default config");
        assert_eq!(config.nats_user, "notifications");
        assert_eq!(config.shards, 16);
        assert_eq!(config.owner_ttl, Duration::from_secs(30));
        assert_eq!(config.owner_heartbeat, Duration::from_secs(10));
        assert_eq!(config.nats_url, "nats://nats:4222");
    }

    #[test]
    fn server_config_requires_identity_and_snowflake_and_parses_providers() {
        let values = server_values();
        let config =
            NotificationsServerConfig::load(|key| values.get(key).cloned()).expect("server config");
        assert_eq!(config.snowflake_instance_id, 10);
        assert_eq!(config.identity_internal_url, "http://identity:17001");
        assert!(!config.enabled_providers.is_enabled("fcm"));

        let mut with_providers = server_values();
        with_providers.insert(
            "SYNCWAVE_NOTIFICATIONS_ENABLED_PROVIDERS",
            "fcm,jpush".to_string(),
        );
        with_providers.insert(
            "SYNCWAVE_NOTIFICATIONS_FCM_CREDENTIALS_FILE",
            "/tmp/syncwave-test-fcm.json".to_string(),
        );
        for (key, value) in [
            (
                "SYNCWAVE_NOTIFICATIONS_JPUSH_PUSH_URL",
                "https://jpush.example/v3/push",
            ),
            ("SYNCWAVE_NOTIFICATIONS_JPUSH_APP_KEY", "jpush-app"),
            ("SYNCWAVE_NOTIFICATIONS_JPUSH_MASTER_SECRET", "jpush-secret"),
            (
                "SYNCWAVE_NOTIFICATIONS_JPUSH_PUSH_INTENT",
                "intent:#Intent;end",
            ),
        ] {
            with_providers.insert(key, value.to_string());
        }
        let config = NotificationsServerConfig::load(|key| with_providers.get(key).cloned())
            .expect("server config with providers");
        assert!(config.enabled_providers.is_enabled("fcm"));
        assert!(config.enabled_providers.is_enabled("jpush"));
        assert!(!config.enabled_providers.is_enabled("getui"));

        for key in [
            "SYNCWAVE_SNOWFLAKE_INSTANCE_ID",
            "SYNCWAVE_IDENTITY_INTERNAL_URL",
            "SYNCWAVE_IDENTITY_SERVICE_TOKEN",
        ] {
            let mut values = server_values();
            values.remove(key);
            let error = NotificationsServerConfig::load(|key| values.get(key).cloned())
                .expect_err("missing server value must fail");
            assert_eq!(error.0, "config_missing_notifications_value", "{key}");
        }

        let mut invalid_snowflake = server_values();
        invalid_snowflake.insert("SYNCWAVE_SNOWFLAKE_INSTANCE_ID", "8192".to_string());
        assert_eq!(
            NotificationsServerConfig::load(|key| invalid_snowflake.get(key).cloned())
                .expect_err("out-of-range instance")
                .0,
            "config_invalid_snowflake_instance_id"
        );
        let mut invalid_url = server_values();
        invalid_url.insert(
            "SYNCWAVE_IDENTITY_INTERNAL_URL",
            "http://identity:17001/internal".to_string(),
        );
        assert_eq!(
            NotificationsServerConfig::load(|key| invalid_url.get(key).cloned())
                .expect_err("identity URL path")
                .0,
            "config_invalid_notifications_dependency_url"
        );
        let mut invalid_token = server_values();
        invalid_token.insert("SYNCWAVE_IDENTITY_SERVICE_TOKEN", "short".to_string());
        assert_eq!(
            NotificationsServerConfig::load(|key| invalid_token.get(key).cloned())
                .expect_err("short token")
                .0,
            "config_invalid_notifications_service_token"
        );
    }

    #[test]
    fn rejects_wrong_users_and_unsafe_urls() {
        let mut wrong_nats = base_values();
        wrong_nats.insert("SYNCWAVE_NOTIFICATIONS_NATS_USER", "health".to_string());
        assert_eq!(
            load(&wrong_nats).unwrap_err().0,
            "config_notifications_nats_user_mismatch"
        );
        let mut wrong_redis = base_values();
        wrong_redis.insert(
            "SYNCWAVE_NOTIFICATIONS_REDIS_URL",
            "redis://real-time:secret@redis:6379/".to_string(),
        );
        assert_eq!(
            load(&wrong_redis).unwrap_err().0,
            "config_invalid_notifications_redis_url"
        );
        let mut credential_nats = base_values();
        credential_nats.insert(
            "SYNCWAVE_NATS_URL",
            "nats://health:secret@nats:4222".to_string(),
        );
        assert_eq!(
            load(&credential_nats).unwrap_err().0,
            "config_invalid_notifications_nats_url"
        );
        let mut query_redis = base_values();
        query_redis.insert(
            "SYNCWAVE_NOTIFICATIONS_REDIS_URL",
            "redis://notifications:secret@redis:6379/?db=1".to_string(),
        );
        assert_eq!(
            load(&query_redis).unwrap_err().0,
            "config_invalid_notifications_redis_url"
        );
    }

    #[test]
    fn worker_config_defaults_and_required_dependencies() {
        let values = worker_values();
        let config =
            NotificationsWorkerConfig::load(|key| values.get(key).cloned()).expect("worker config");
        assert_eq!(config.snowflake_instance_id, 9);
        assert_eq!(config.precheck_window, Duration::from_secs(600));
        assert_eq!(config.sweep_interval, Duration::from_secs(1));
        assert_eq!(config.http_timeout, Duration::from_secs(5));
        assert_eq!(config.runtime.shards, 16);
        assert_eq!(config.task_max_attempts, 6);
        assert_eq!(config.task_initial_backoff, Duration::from_secs(5));
        assert_eq!(config.task_max_backoff, Duration::from_secs(3_600));
        assert_eq!(config.task_lease, Duration::from_secs(30));
        assert_eq!(config.task_dispatch_interval, Duration::from_millis(500));
        for key in [
            "SYNCWAVE_POSTGRES_URL",
            "SYNCWAVE_SNOWFLAKE_INSTANCE_ID",
            "SYNCWAVE_IDENTITY_INTERNAL_URL",
            "SYNCWAVE_COLLABORATION_INTERNAL_URL",
            "SYNCWAVE_REALTIME_INTERNAL_URL",
            "SYNCWAVE_IDENTITY_SERVICE_TOKEN",
            "SYNCWAVE_COLLABORATION_SERVICE_TOKEN",
            "SYNCWAVE_REALTIME_SERVICE_TOKEN",
        ] {
            let mut values = worker_values();
            values.remove(key);
            let Err(error) = NotificationsWorkerConfig::load(|key| values.get(key).cloned()) else {
                panic!("missing {key} must fail");
            };
            assert_eq!(error.0, "config_missing_notifications_value", "{key}");
        }
    }

    #[test]
    fn worker_config_rejects_invalid_credentials_and_postgres_urls() {
        for url in [
            "postgres://syncwave_identity_runtime:secret@postgres:5432/syncwave_notifications",
            "postgres://syncwave_notifications_runtime:secret@postgres:5432/other",
            "postgres://syncwave_notifications_runtime@postgres:5432/syncwave_notifications",
            "postgres://syncwave_notifications_runtime:secret@postgres:5432/syncwave_notifications?sslmode=disable",
        ] {
            let mut values = worker_values();
            values.insert("SYNCWAVE_POSTGRES_URL", url.to_string());
            assert_eq!(
                worker_error(&values).0,
                "config_invalid_notifications_postgres_url",
                "{url}"
            );
        }
        let mut values = worker_values();
        values.insert("SYNCWAVE_IDENTITY_SERVICE_TOKEN", "short".to_string());
        assert_eq!(
            worker_error(&values).0,
            "config_invalid_notifications_service_token"
        );
        let mut values = worker_values();
        values.insert(
            "SYNCWAVE_COLLABORATION_SERVICE_TOKEN",
            "iiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiiii".to_string(),
        );
        assert_eq!(
            worker_error(&values).0,
            "config_duplicate_notifications_service_tokens"
        );
        let mut values = worker_values();
        values.insert(
            "SYNCWAVE_IDENTITY_INTERNAL_URL",
            "http://identity:17001/internal".to_string(),
        );
        assert_eq!(
            worker_error(&values).0,
            "config_invalid_notifications_dependency_url"
        );
    }

    #[test]
    fn worker_config_bounds_precheck_interval_and_timeout() {
        for (key, value, code) in [
            (
                "SYNCWAVE_NOTIFICATIONS_PRECHECK_WINDOW_MS",
                "99",
                "config_invalid_notifications_precheck_window",
            ),
            (
                "SYNCWAVE_NOTIFICATIONS_PRECHECK_WINDOW_MS",
                "3600001",
                "config_invalid_notifications_precheck_window",
            ),
            (
                "SYNCWAVE_NOTIFICATIONS_SWEEP_INTERVAL_MS",
                "49",
                "config_invalid_notifications_sweep_interval",
            ),
            (
                "SYNCWAVE_NOTIFICATIONS_HTTP_TIMEOUT_MS",
                "30001",
                "config_invalid_notifications_http_timeout",
            ),
        ] {
            let mut values = worker_values();
            values.insert(key, value.to_string());
            assert_eq!(worker_error(&values).0, code, "{key}={value}");
        }
        let mut values = worker_values();
        values.insert(
            "SYNCWAVE_NOTIFICATIONS_PRECHECK_WINDOW_MS",
            "100".to_string(),
        );
        values.insert(
            "SYNCWAVE_NOTIFICATIONS_SWEEP_INTERVAL_MS",
            "200".to_string(),
        );
        assert_eq!(
            worker_error(&values).0,
            "config_invalid_notifications_sweep_interval"
        );
    }

    #[test]
    fn worker_config_bounds_task_attempts_backoff_lease_and_dispatch() {
        for (key, value, code) in [
            (
                "SYNCWAVE_NOTIFICATIONS_TASK_MAX_ATTEMPTS",
                "0",
                "config_invalid_notifications_task_max_attempts",
            ),
            (
                "SYNCWAVE_NOTIFICATIONS_TASK_MAX_ATTEMPTS",
                "21",
                "config_invalid_notifications_task_max_attempts",
            ),
            (
                "SYNCWAVE_NOTIFICATIONS_TASK_INITIAL_BACKOFF_MS",
                "49",
                "config_invalid_notifications_task_backoff",
            ),
            (
                "SYNCWAVE_NOTIFICATIONS_TASK_MAX_BACKOFF_MS",
                "3600001",
                "config_invalid_notifications_task_backoff",
            ),
            (
                "SYNCWAVE_NOTIFICATIONS_TASK_LEASE_MS",
                "999",
                "config_invalid_notifications_task_lease",
            ),
            (
                "SYNCWAVE_NOTIFICATIONS_TASK_DISPATCH_INTERVAL_MS",
                "49",
                "config_invalid_notifications_task_dispatch_interval",
            ),
            (
                "SYNCWAVE_NOTIFICATIONS_TASK_DISPATCH_INTERVAL_MS",
                "3600001",
                "config_invalid_notifications_task_dispatch_interval",
            ),
        ] {
            let mut values = worker_values();
            values.insert(key, value.to_string());
            assert_eq!(worker_error(&values).0, code, "{key}={value}");
        }

        let mut backoff_order = worker_values();
        backoff_order.insert(
            "SYNCWAVE_NOTIFICATIONS_TASK_INITIAL_BACKOFF_MS",
            "600000".to_string(),
        );
        backoff_order.insert(
            "SYNCWAVE_NOTIFICATIONS_TASK_MAX_BACKOFF_MS",
            "599999".to_string(),
        );
        assert_eq!(
            worker_error(&backoff_order).0,
            "config_invalid_notifications_task_backoff"
        );

        let mut lease_boundary = worker_values();
        lease_boundary.insert("SYNCWAVE_NOTIFICATIONS_HTTP_TIMEOUT_MS", "5000".to_string());
        lease_boundary.insert("SYNCWAVE_NOTIFICATIONS_TASK_LEASE_MS", "5000".to_string());
        assert_eq!(
            worker_error(&lease_boundary).0,
            "config_invalid_notifications_task_lease"
        );

        let mut valid = worker_values();
        valid.insert(
            "SYNCWAVE_NOTIFICATIONS_TASK_DISPATCH_INTERVAL_MS",
            "3600000".to_string(),
        );
        valid.insert(
            "SYNCWAVE_NOTIFICATIONS_TASK_INITIAL_BACKOFF_MS",
            "50".to_string(),
        );
        valid.insert(
            "SYNCWAVE_NOTIFICATIONS_TASK_MAX_BACKOFF_MS",
            "50".to_string(),
        );
        valid.insert("SYNCWAVE_NOTIFICATIONS_HTTP_TIMEOUT_MS", "1000".to_string());
        valid.insert("SYNCWAVE_NOTIFICATIONS_TASK_LEASE_MS", "1001".to_string());
        let config = NotificationsWorkerConfig::load(|key| valid.get(key).cloned())
            .expect("valid task config");
        assert_eq!(config.task_max_attempts, 6);
        assert_eq!(config.task_initial_backoff, Duration::from_millis(50));
        assert_eq!(config.task_max_backoff, Duration::from_millis(50));
        assert_eq!(config.task_lease, Duration::from_millis(1001));
        assert_eq!(
            config.task_dispatch_interval,
            Duration::from_millis(3_600_000)
        );
    }

    #[test]
    fn ops_config_requires_the_notifications_runtime_database() {
        let values = worker_values();
        let config =
            NotificationsOpsConfig::load(|key| values.get(key).cloned()).expect("ops config");
        assert_eq!(
            config.postgres_url,
            "postgres://syncwave_notifications_runtime:secret@postgres:5432/syncwave_notifications"
        );

        for url in [
            "postgres://syncwave_identity_runtime:secret@postgres:5432/syncwave_notifications",
            "postgres://syncwave_notifications_runtime:secret@postgres:5432/other",
            "postgres://syncwave_notifications_runtime:secret@postgres:5432/syncwave_notifications?sslmode=disable",
        ] {
            let mut values = worker_values();
            values.insert("SYNCWAVE_POSTGRES_URL", url.to_string());
            let error = match NotificationsOpsConfig::load(|key| values.get(key).cloned()) {
                Ok(_) => panic!("invalid ops database must fail"),
                Err(error) => error,
            };
            assert_eq!(
                error.0,
                "config_invalid_notifications_postgres_url",
                "{url}"
            );
        }
        let mut missing = worker_values();
        missing.remove("SYNCWAVE_POSTGRES_URL");
        let error = match NotificationsOpsConfig::load(|key| missing.get(key).cloned()) {
            Ok(_) => panic!("missing ops database must fail"),
            Err(error) => error,
        };
        assert_eq!(error.0, "config_missing_notifications_value");
    }

    #[test]
    fn shard_and_owner_lease_bounds_are_enforced() {
        let mut values = base_values();
        values.insert("SYNCWAVE_MESSAGE_SHARDS", "1024".to_string());
        assert_eq!(load(&values).expect("max shards").shards, 1024);
        for shards in ["0", "1025", "many"] {
            let mut bad = values.clone();
            bad.insert("SYNCWAVE_MESSAGE_SHARDS", shards.to_string());
            assert_eq!(
                load(&bad).unwrap_err().0,
                "config_invalid_notifications_shards"
            );
        }

        let mut good_lease = base_values();
        good_lease.insert("SYNCWAVE_NOTIFICATIONS_OWNER_TTL_MS", "3000".to_string());
        good_lease.insert(
            "SYNCWAVE_NOTIFICATIONS_OWNER_HEARTBEAT_MS",
            "1000".to_string(),
        );
        let config = load(&good_lease).expect("short test lease");
        assert_eq!(config.owner_ttl, Duration::from_secs(3));
        assert_eq!(config.owner_heartbeat, Duration::from_secs(1));

        let mut too_long = base_values();
        too_long.insert("SYNCWAVE_NOTIFICATIONS_OWNER_TTL_MS", "3001".to_string());
        too_long.insert(
            "SYNCWAVE_NOTIFICATIONS_OWNER_HEARTBEAT_MS",
            "1000".to_string(),
        );
        assert_eq!(
            load(&too_long).unwrap_err().0,
            "config_invalid_notifications_owner_lease"
        );
        let mut heartbeat_not_below_ttl = base_values();
        heartbeat_not_below_ttl.insert("SYNCWAVE_NOTIFICATIONS_OWNER_TTL_MS", "1000".to_string());
        heartbeat_not_below_ttl.insert(
            "SYNCWAVE_NOTIFICATIONS_OWNER_HEARTBEAT_MS",
            "1000".to_string(),
        );
        assert_eq!(
            load(&heartbeat_not_below_ttl).unwrap_err().0,
            "config_invalid_notifications_owner_lease"
        );
    }
}
