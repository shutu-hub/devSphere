use crate::protocol_v5::MAX_FRAME_BYTES;
use crate::shard::{valid_shard_count, DEFAULT_MESSAGE_SHARDS};
use std::time::Duration;
use syncwave_platform::{
    id::{parse_instance_id, INSTANCE_ENV},
    SafeError,
};
use url::Url;

#[derive(Clone, Debug)]
pub struct GatewayConfig {
    pub node_id: String,
    pub snowflake_instance_id: u16,
    pub identity_internal_url: String,
    pub identity_service_token: String,
    pub identity_query_token: String,
    pub notifications_query_token: String,
    pub collaboration_internal_url: String,
    pub collaboration_service_token: String,
    pub nats_url: String,
    pub nats_user: String,
    pub nats_password: String,
    pub lease: Duration,
    pub heartbeat: Duration,
    pub session_check: Duration,
    pub idle_timeout: Duration,
    pub write_timeout: Duration,
    pub input_frame_bytes: usize,
    pub queue_frames: usize,
    pub queue_bytes: usize,
    pub allowed_origins: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct RouterConfig {
    pub collaboration_internal_url: String,
    pub collaboration_service_token: String,
    pub nats_url: String,
    pub nats_user: String,
    pub nats_password: String,
    pub membership_cache: Duration,
}

#[derive(Clone, Debug)]
pub struct PushConfig {
    pub snowflake_instance_id: u16,
    pub nats_url: String,
    pub nats_user: String,
    pub nats_password: String,
    pub redis_url: String,
    pub collaboration_internal_url: String,
    pub collaboration_service_token: String,
    pub membership_cache: Duration,
    pub owner_ttl: Duration,
    pub owner_heartbeat: Duration,
    pub shards: u32,
    pub shard_start: u32,
    pub shard_end: u32,
    pub max_attempts: usize,
}

fn required(
    get: &impl Fn(&str) -> Option<String>,
    key: &str,
    code: &'static str,
) -> Result<String, SafeError> {
    get(key)
        .filter(|value| !value.is_empty())
        .ok_or(SafeError(code))
}

fn valid_service_token(value: &str) -> bool {
    (32..=256).contains(&value.len())
        && value
            .bytes()
            .all(|byte| byte.is_ascii_graphic() && !byte.is_ascii_whitespace())
}

fn valid_base_url(raw: &str) -> bool {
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

fn valid_worker_redis_url(raw: &str) -> bool {
    let Ok(url) = Url::parse(raw) else {
        return false;
    };
    url.scheme() == "redis"
        && url.host_str().is_some()
        && url.username() == "realtime-push"
        && url.password().is_some_and(|password| !password.is_empty())
        && url.query().is_none()
        && url.fragment().is_none()
}

fn valid_id(value: &str) -> bool {
    (1..=64).contains(&value.len())
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
}

fn valid_loopback_origin(raw: &str) -> bool {
    let Ok(url) = Url::parse(raw) else {
        return false;
    };
    matches!(url.scheme(), "http" | "https")
        && url.username().is_empty()
        && url.password().is_none()
        && url.query().is_none()
        && url.fragment().is_none()
        && matches!(url.path(), "" | "/")
        && matches!(url.host_str(), Some("127.0.0.1" | "localhost" | "::1"))
}

fn bounded_ms(
    get: &impl Fn(&str) -> Option<String>,
    key: &str,
    default: u64,
    min: u64,
    max: u64,
    code: &'static str,
) -> Result<Duration, SafeError> {
    let value = match get(key) {
        Some(raw) => raw.parse::<u64>().map_err(|_| SafeError(code))?,
        None => default,
    };
    if !(min..=max).contains(&value) {
        return Err(SafeError(code));
    }
    Ok(Duration::from_millis(value))
}

fn bounded_usize(
    get: &impl Fn(&str) -> Option<String>,
    key: &str,
    default: usize,
    min: usize,
    max: usize,
    code: &'static str,
) -> Result<usize, SafeError> {
    let value = match get(key) {
        Some(raw) => raw.parse::<usize>().map_err(|_| SafeError(code))?,
        None => default,
    };
    if !(min..=max).contains(&value) {
        return Err(SafeError(code));
    }
    Ok(value)
}

type CommonHttpConfig = (
    String,
    String,
    String,
    String,
    Option<(String, String, String)>,
);

fn common_http_config(
    get: &impl Fn(&str) -> Option<String>,
    nats_required: bool,
) -> Result<CommonHttpConfig, SafeError> {
    let identity_url = required(
        get,
        "SYNCWAVE_IDENTITY_INTERNAL_URL",
        "realtime_missing_identity_url",
    )?;
    let identity_token = required(
        get,
        "SYNCWAVE_IDENTITY_SERVICE_TOKEN",
        "realtime_missing_identity_service_token",
    )?;
    let collab_url = required(
        get,
        "SYNCWAVE_COLLABORATION_INTERNAL_URL",
        "realtime_missing_collaboration_url",
    )?;
    let collab_token = required(
        get,
        "SYNCWAVE_COLLABORATION_SERVICE_TOKEN",
        "realtime_missing_collaboration_service_token",
    )?;
    if !valid_base_url(&identity_url)
        || !valid_base_url(&collab_url)
        || !valid_service_token(&identity_token)
        || !valid_service_token(&collab_token)
        || identity_token == collab_token
    {
        return Err(SafeError("realtime_invalid_internal_http_config"));
    }
    let nats = if nats_required {
        let url = required(get, "SYNCWAVE_NATS_URL", "realtime_missing_nats_url")?;
        let user = required(
            get,
            "SYNCWAVE_REALTIME_NATS_USER",
            "realtime_missing_nats_credentials",
        )?;
        let password = required(
            get,
            "SYNCWAVE_REALTIME_NATS_PASSWORD",
            "realtime_missing_nats_credentials",
        )?;
        if !valid_nats_url(&url) || user != "realtime" || password.is_empty() {
            return Err(SafeError("realtime_invalid_nats_credentials"));
        }
        Some((url, user, password))
    } else {
        None
    };
    Ok((identity_url, identity_token, collab_url, collab_token, nats))
}

impl GatewayConfig {
    pub fn from_env() -> Result<Self, SafeError> {
        Self::load(|key| std::env::var(key).ok())
    }

    pub fn load(get: impl Fn(&str) -> Option<String>) -> Result<Self, SafeError> {
        let node_id = required(&get, "SYNCWAVE_NODE_ID", "gateway_missing_node_id")?;
        if !valid_id(&node_id) {
            return Err(SafeError("gateway_invalid_node_id"));
        }
        let instance_raw = required(&get, INSTANCE_ENV, "gateway_missing_snowflake_instance_id")?;
        let snowflake_instance_id = parse_instance_id(&instance_raw)
            .map_err(|_| SafeError("gateway_invalid_snowflake_instance_id"))?;
        let (identity_url, identity_token, collab_url, collab_token, nats) =
            common_http_config(&get, true)?;
        let identity_query_token = required(
            &get,
            "SYNCWAVE_REALTIME_SERVICE_IDENTITY_TOKEN",
            "gateway_missing_identity_service_token",
        )?;
        if !valid_service_token(&identity_query_token)
            || identity_query_token == identity_token
            || identity_query_token == collab_token
        {
            return Err(SafeError("realtime_invalid_internal_http_config"));
        }
        let notifications_query_token = required(
            &get,
            "SYNCWAVE_REALTIME_SERVICE_NOTIFICATIONS_TOKEN",
            "gateway_missing_notifications_service_token",
        )?;
        if !valid_service_token(&notifications_query_token)
            || notifications_query_token == identity_query_token
            || notifications_query_token == identity_token
            || notifications_query_token == collab_token
        {
            return Err(SafeError("realtime_invalid_internal_http_config"));
        }
        let (nats_url, nats_user, nats_password) =
            nats.ok_or(SafeError("realtime_missing_nats_credentials"))?;
        let lease = bounded_ms(
            &get,
            "SYNCWAVE_WS_LEASE_MS",
            60_000,
            1_000,
            600_000,
            "gateway_invalid_ws_config",
        )?;
        let heartbeat = bounded_ms(
            &get,
            "SYNCWAVE_WS_HEARTBEAT_MS",
            20_000,
            100,
            60_000,
            "gateway_invalid_ws_config",
        )?;
        let session_check = bounded_ms(
            &get,
            "SYNCWAVE_WS_SESSION_CHECK_MS",
            20_000,
            100,
            30_000,
            "gateway_invalid_ws_config",
        )?;
        let idle_timeout = bounded_ms(
            &get,
            "SYNCWAVE_WS_IDLE_TIMEOUT_MS",
            90_000,
            1_000,
            600_000,
            "gateway_invalid_ws_config",
        )?;
        let write_timeout = bounded_ms(
            &get,
            "SYNCWAVE_WS_WRITE_TIMEOUT_MS",
            5_000,
            100,
            60_000,
            "gateway_invalid_ws_config",
        )?;
        if heartbeat >= lease || session_check > Duration::from_secs(30) {
            return Err(SafeError("gateway_invalid_ws_config"));
        }
        let input_frame_bytes = bounded_usize(
            &get,
            "SYNCWAVE_WS_INPUT_FRAME_BYTES",
            MAX_FRAME_BYTES,
            1_024,
            MAX_FRAME_BYTES,
            "gateway_invalid_ws_config",
        )?;
        let queue_frames = bounded_usize(
            &get,
            "SYNCWAVE_WS_QUEUE_FRAMES",
            256,
            1,
            4_096,
            "gateway_invalid_ws_config",
        )?;
        let queue_bytes = bounded_usize(
            &get,
            "SYNCWAVE_WS_QUEUE_BYTES",
            1_048_576,
            1_024,
            16_777_216,
            "gateway_invalid_ws_config",
        )?;
        let allowed_origins = match get("SYNCWAVE_WS_ALLOWED_ORIGINS") {
            Some(raw) if !raw.trim().is_empty() => {
                let origins: Vec<String> = raw
                    .split(',')
                    .map(str::trim)
                    .filter(|value| !value.is_empty())
                    .map(str::to_string)
                    .collect();
                if origins.iter().any(|origin| !valid_loopback_origin(origin)) {
                    return Err(SafeError("gateway_invalid_origin_config"));
                }
                origins
            }
            _ => Vec::new(),
        };
        Ok(Self {
            node_id,
            snowflake_instance_id,
            identity_internal_url: identity_url,
            identity_service_token: identity_token,
            identity_query_token,
            notifications_query_token,
            collaboration_internal_url: collab_url,
            collaboration_service_token: collab_token,
            nats_url,
            nats_user,
            nats_password,
            lease,
            heartbeat,
            session_check,
            idle_timeout,
            write_timeout,
            input_frame_bytes,
            queue_frames,
            queue_bytes,
            allowed_origins,
        })
    }
}

impl RouterConfig {
    pub fn from_env() -> Result<Self, SafeError> {
        Self::load(|key| std::env::var(key).ok())
    }

    pub fn load(get: impl Fn(&str) -> Option<String>) -> Result<Self, SafeError> {
        let collab_url = required(
            &get,
            "SYNCWAVE_COLLABORATION_INTERNAL_URL",
            "router_missing_collaboration_url",
        )?;
        let collab_token = required(
            &get,
            "SYNCWAVE_COLLABORATION_SERVICE_TOKEN",
            "router_missing_collaboration_service_token",
        )?;
        if !valid_base_url(&collab_url) || !valid_service_token(&collab_token) {
            return Err(SafeError("router_invalid_internal_http_config"));
        }
        let nats_url = required(&get, "SYNCWAVE_NATS_URL", "router_missing_nats_url")?;
        let nats_user = required(
            &get,
            "SYNCWAVE_REALTIME_NATS_USER",
            "router_missing_nats_credentials",
        )?;
        let nats_password = required(
            &get,
            "SYNCWAVE_REALTIME_NATS_PASSWORD",
            "router_missing_nats_credentials",
        )?;
        if !valid_nats_url(&nats_url) || nats_user != "realtime" || nats_password.is_empty() {
            return Err(SafeError("router_invalid_nats_credentials"));
        }
        let membership_cache = bounded_ms(
            &get,
            "SYNCWAVE_MEMBERSHIP_CACHE_MS",
            5_000,
            100,
            60_000,
            "router_invalid_cache_config",
        )?;
        Ok(Self {
            collaboration_internal_url: collab_url,
            collaboration_service_token: collab_token,
            nats_url,
            nats_user,
            nats_password,
            membership_cache,
        })
    }
}

impl PushConfig {
    pub fn from_env() -> Result<Self, SafeError> {
        Self::load(|key| std::env::var(key).ok())
    }

    pub fn load(get: impl Fn(&str) -> Option<String>) -> Result<Self, SafeError> {
        let instance_raw = required(
            &get,
            INSTANCE_ENV,
            "message_push_missing_snowflake_instance_id",
        )?;
        let snowflake_instance_id = parse_instance_id(&instance_raw)
            .map_err(|_| SafeError("message_push_invalid_snowflake_instance_id"))?;
        let nats_url = required(&get, "SYNCWAVE_NATS_URL", "message_push_missing_nats_url")?;
        let nats_user = required(
            &get,
            "SYNCWAVE_MESSAGE_PUSH_NATS_USER",
            "message_push_missing_nats_credentials",
        )?;
        let nats_password = required(
            &get,
            "SYNCWAVE_MESSAGE_PUSH_NATS_PASSWORD",
            "message_push_missing_nats_credentials",
        )?;
        if !valid_nats_url(&nats_url) || nats_user != "realtime-push" || nats_password.is_empty() {
            return Err(SafeError("message_push_invalid_nats_credentials"));
        }
        let redis_url = required(
            &get,
            "SYNCWAVE_MESSAGE_REDIS_URL",
            "message_push_missing_redis_url",
        )?;
        if !valid_worker_redis_url(&redis_url) {
            return Err(SafeError("message_push_invalid_redis_url"));
        }
        let collab_url = required(
            &get,
            "SYNCWAVE_COLLABORATION_INTERNAL_URL",
            "message_push_missing_collaboration_url",
        )?;
        let collab_token = required(
            &get,
            "SYNCWAVE_COLLABORATION_SERVICE_TOKEN",
            "message_push_missing_collaboration_service_token",
        )?;
        if !valid_base_url(&collab_url) || !valid_service_token(&collab_token) {
            return Err(SafeError("message_push_invalid_internal_http_config"));
        }
        let shards = match get("SYNCWAVE_MESSAGE_SHARDS") {
            Some(raw) => raw
                .parse::<u32>()
                .map_err(|_| SafeError("message_push_invalid_shard_range"))?,
            None => DEFAULT_MESSAGE_SHARDS,
        };
        if !valid_shard_count(shards) {
            return Err(SafeError("message_push_invalid_shard_range"));
        }
        let shard_start = match get("SYNCWAVE_MESSAGE_SHARD_START") {
            Some(raw) => raw
                .parse::<u32>()
                .map_err(|_| SafeError("message_push_invalid_shard_range"))?,
            None => 0,
        };
        let shard_end = match get("SYNCWAVE_MESSAGE_SHARD_END") {
            Some(raw) => raw
                .parse::<u32>()
                .map_err(|_| SafeError("message_push_invalid_shard_range"))?,
            None => shards,
        };
        if shard_start >= shard_end || shard_end > shards {
            return Err(SafeError("message_push_invalid_shard_range"));
        }
        let membership_cache = bounded_ms(
            &get,
            "SYNCWAVE_MEMBERSHIP_CACHE_MS",
            5_000,
            100,
            5_000,
            "message_push_invalid_cache_config",
        )?;
        let owner_ttl = bounded_ms(
            &get,
            "SYNCWAVE_MESSAGE_OWNER_TTL_MS",
            30_000,
            1_000,
            600_000,
            "message_push_invalid_owner_config",
        )?;
        let owner_heartbeat = bounded_ms(
            &get,
            "SYNCWAVE_MESSAGE_OWNER_HEARTBEAT_MS",
            10_000,
            100,
            60_000,
            "message_push_invalid_owner_config",
        )?;
        if owner_heartbeat >= owner_ttl {
            return Err(SafeError("message_push_invalid_owner_config"));
        }
        let max_attempts = bounded_usize(
            &get,
            "SYNCWAVE_MESSAGE_PUSH_MAX_ATTEMPTS",
            10,
            1,
            100,
            "message_push_invalid_retry_config",
        )?;
        Ok(Self {
            snowflake_instance_id,
            nats_url,
            nats_user,
            nats_password,
            redis_url,
            collaboration_internal_url: collab_url,
            collaboration_service_token: collab_token,
            membership_cache,
            owner_ttl,
            owner_heartbeat,
            shards,
            shard_start,
            shard_end,
            max_attempts,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn gateway_values() -> BTreeMap<String, String> {
        BTreeMap::from([
            ("SYNCWAVE_NODE_ID".into(), "node-a".into()),
            ("SYNCWAVE_SNOWFLAKE_INSTANCE_ID".into(), "3".into()),
            (
                "SYNCWAVE_IDENTITY_INTERNAL_URL".into(),
                "http://127.0.0.1:17001".into(),
            ),
            ("SYNCWAVE_IDENTITY_SERVICE_TOKEN".into(), "i".repeat(48)),
            (
                "SYNCWAVE_REALTIME_SERVICE_IDENTITY_TOKEN".into(),
                "q".repeat(48),
            ),
            (
                "SYNCWAVE_REALTIME_SERVICE_NOTIFICATIONS_TOKEN".into(),
                "n".repeat(48),
            ),
            (
                "SYNCWAVE_COLLABORATION_INTERNAL_URL".into(),
                "http://127.0.0.1:17002".into(),
            ),
            (
                "SYNCWAVE_COLLABORATION_SERVICE_TOKEN".into(),
                "c".repeat(48),
            ),
            ("SYNCWAVE_NATS_URL".into(), "nats://127.0.0.1:14222".into()),
            ("SYNCWAVE_REALTIME_NATS_USER".into(), "realtime".into()),
            ("SYNCWAVE_REALTIME_NATS_PASSWORD".into(), "secret".into()),
        ])
    }

    fn router_values() -> BTreeMap<String, String> {
        BTreeMap::from([
            (
                "SYNCWAVE_COLLABORATION_INTERNAL_URL".into(),
                "http://127.0.0.1:17002".into(),
            ),
            (
                "SYNCWAVE_COLLABORATION_SERVICE_TOKEN".into(),
                "c".repeat(48),
            ),
            ("SYNCWAVE_NATS_URL".into(), "nats://127.0.0.1:14222".into()),
            ("SYNCWAVE_REALTIME_NATS_USER".into(), "realtime".into()),
            ("SYNCWAVE_REALTIME_NATS_PASSWORD".into(), "secret".into()),
        ])
    }

    fn push_values() -> BTreeMap<String, String> {
        BTreeMap::from([
            ("SYNCWAVE_SNOWFLAKE_INSTANCE_ID".into(), "7".into()),
            ("SYNCWAVE_NATS_URL".into(), "nats://127.0.0.1:14222".into()),
            (
                "SYNCWAVE_MESSAGE_PUSH_NATS_USER".into(),
                "realtime-push".into(),
            ),
            (
                "SYNCWAVE_MESSAGE_PUSH_NATS_PASSWORD".into(),
                "nats-worker-secret".into(),
            ),
            (
                "SYNCWAVE_MESSAGE_REDIS_URL".into(),
                "redis://realtime-push:redis-worker-secret@127.0.0.1:16379/".into(),
            ),
            (
                "SYNCWAVE_COLLABORATION_INTERNAL_URL".into(),
                "http://127.0.0.1:17002".into(),
            ),
            (
                "SYNCWAVE_COLLABORATION_SERVICE_TOKEN".into(),
                "c".repeat(48),
            ),
        ])
    }

    fn load_push(values: &BTreeMap<String, String>) -> Result<PushConfig, SafeError> {
        PushConfig::load(|key| values.get(key).cloned())
    }

    fn load(values: &BTreeMap<String, String>) -> Result<GatewayConfig, SafeError> {
        GatewayConfig::load(|key| values.get(key).cloned())
    }

    #[test]
    fn gateway_defaults_are_frozen_and_validated() {
        let config = load(&gateway_values()).expect("valid gateway config");
        assert_eq!(config.node_id, "node-a");
        assert_eq!(config.snowflake_instance_id, 3);
        assert_eq!(config.lease, Duration::from_secs(60));
        assert_eq!(config.heartbeat, Duration::from_secs(20));
        assert_eq!(config.session_check, Duration::from_secs(20));
        assert_eq!(config.idle_timeout, Duration::from_secs(90));
        assert_eq!(config.write_timeout, Duration::from_secs(5));
        assert_eq!(config.input_frame_bytes, MAX_FRAME_BYTES);
        assert_eq!(config.queue_frames, 256);
        assert_eq!(config.queue_bytes, 1_048_576);
        assert_eq!(config.identity_query_token, "q".repeat(48));
        assert!(config.allowed_origins.is_empty());
    }

    #[test]
    fn gateway_missing_or_invalid_shape_fails_safely() {
        let mut values = gateway_values();
        values.remove("SYNCWAVE_NODE_ID");
        assert_eq!(load(&values).unwrap_err().0, "gateway_missing_node_id");

        let mut values = gateway_values();
        values.insert("SYNCWAVE_NODE_ID".into(), "bad.node".into());
        assert_eq!(load(&values).unwrap_err().0, "gateway_invalid_node_id");

        let mut values = gateway_values();
        values.remove("SYNCWAVE_SNOWFLAKE_INSTANCE_ID");
        assert_eq!(
            load(&values).unwrap_err().0,
            "gateway_missing_snowflake_instance_id"
        );

        let mut values = gateway_values();
        values.insert("SYNCWAVE_SNOWFLAKE_INSTANCE_ID".into(), "8192".into());
        assert_eq!(
            load(&values).unwrap_err().0,
            "gateway_invalid_snowflake_instance_id"
        );

        let mut values = gateway_values();
        values.insert("SYNCWAVE_SNOWFLAKE_INSTANCE_ID".into(), "01".into());
        assert_eq!(
            load(&values).unwrap_err().0,
            "gateway_invalid_snowflake_instance_id"
        );

        let mut values = gateway_values();
        values.insert("SYNCWAVE_SNOWFLAKE_INSTANCE_ID".into(), "-1".into());
        assert_eq!(
            load(&values).unwrap_err().0,
            "gateway_invalid_snowflake_instance_id"
        );

        let mut values = gateway_values();
        values.insert("SYNCWAVE_IDENTITY_SERVICE_TOKEN".into(), "short".into());
        assert_eq!(
            load(&values).unwrap_err().0,
            "realtime_invalid_internal_http_config"
        );

        let mut values = gateway_values();
        values.insert(
            "SYNCWAVE_COLLABORATION_SERVICE_TOKEN".into(),
            "i".repeat(48),
        );
        assert_eq!(
            load(&values).unwrap_err().0,
            "realtime_invalid_internal_http_config"
        );

        let mut values = gateway_values();
        values.remove("SYNCWAVE_REALTIME_SERVICE_IDENTITY_TOKEN");
        assert_eq!(
            load(&values).unwrap_err().0,
            "gateway_missing_identity_service_token"
        );

        let mut values = gateway_values();
        values.insert(
            "SYNCWAVE_REALTIME_SERVICE_IDENTITY_TOKEN".into(),
            "short".into(),
        );
        assert_eq!(
            load(&values).unwrap_err().0,
            "realtime_invalid_internal_http_config"
        );

        let mut values = gateway_values();
        values.insert(
            "SYNCWAVE_REALTIME_SERVICE_IDENTITY_TOKEN".into(),
            "i".repeat(48),
        );
        assert_eq!(
            load(&values).unwrap_err().0,
            "realtime_invalid_internal_http_config"
        );

        let mut values = gateway_values();
        values.remove("SYNCWAVE_REALTIME_SERVICE_NOTIFICATIONS_TOKEN");
        assert_eq!(
            load(&values).unwrap_err().0,
            "gateway_missing_notifications_service_token"
        );

        let mut values = gateway_values();
        values.insert(
            "SYNCWAVE_REALTIME_SERVICE_NOTIFICATIONS_TOKEN".into(),
            "short".into(),
        );
        assert_eq!(
            load(&values).unwrap_err().0,
            "realtime_invalid_internal_http_config"
        );

        for key in [
            "SYNCWAVE_REALTIME_SERVICE_IDENTITY_TOKEN",
            "SYNCWAVE_IDENTITY_SERVICE_TOKEN",
            "SYNCWAVE_COLLABORATION_SERVICE_TOKEN",
        ] {
            let mut values = gateway_values();
            let duplicate = values[key].clone();
            values.insert(
                "SYNCWAVE_REALTIME_SERVICE_NOTIFICATIONS_TOKEN".into(),
                duplicate,
            );
            assert_eq!(
                load(&values).unwrap_err().0,
                "realtime_invalid_internal_http_config",
                "duplicate notifications token from {key}"
            );
        }

        let mut values = gateway_values();
        values.insert("SYNCWAVE_REALTIME_NATS_USER".into(), "health".into());
        assert_eq!(
            load(&values).unwrap_err().0,
            "realtime_invalid_nats_credentials"
        );
    }

    #[test]
    fn gateway_timeout_queue_and_origin_bounds_are_enforced() {
        let mut values = gateway_values();
        values.insert("SYNCWAVE_WS_LEASE_MS".into(), "1000".into());
        values.insert("SYNCWAVE_WS_HEARTBEAT_MS".into(), "1000".into());
        assert_eq!(load(&values).unwrap_err().0, "gateway_invalid_ws_config");

        let mut values = gateway_values();
        values.insert("SYNCWAVE_WS_QUEUE_FRAMES".into(), "0".into());
        assert_eq!(load(&values).unwrap_err().0, "gateway_invalid_ws_config");

        let mut values = gateway_values();
        values.insert("SYNCWAVE_WS_QUEUE_BYTES".into(), "512".into());
        assert_eq!(load(&values).unwrap_err().0, "gateway_invalid_ws_config");

        let mut values = gateway_values();
        values.insert(
            "SYNCWAVE_WS_ALLOWED_ORIGINS".into(),
            "http://evil.example".into(),
        );
        assert_eq!(
            load(&values).unwrap_err().0,
            "gateway_invalid_origin_config"
        );

        let mut values = gateway_values();
        values.insert(
            "SYNCWAVE_WS_ALLOWED_ORIGINS".into(),
            "http://127.0.0.1:5173, http://localhost:5174".into(),
        );
        assert_eq!(load(&values).unwrap().allowed_origins.len(), 2);
    }

    #[test]
    fn router_config_requires_real_service_and_nats_credentials() {
        let config = RouterConfig::load(|key| router_values().get(key).cloned())
            .expect("valid router config");
        assert_eq!(config.membership_cache, Duration::from_secs(5));

        let mut values = router_values();
        values.remove("SYNCWAVE_COLLABORATION_SERVICE_TOKEN");
        assert_eq!(
            RouterConfig::load(|key| values.get(key).cloned())
                .unwrap_err()
                .0,
            "router_missing_collaboration_service_token"
        );

        let mut values = router_values();
        values.insert("SYNCWAVE_REALTIME_NATS_USER".into(), "outbox".into());
        assert_eq!(
            RouterConfig::load(|key| values.get(key).cloned())
                .unwrap_err()
                .0,
            "router_invalid_nats_credentials"
        );

        let mut values = router_values();
        values.insert("SYNCWAVE_MEMBERSHIP_CACHE_MS".into(), "50".into());
        assert_eq!(
            RouterConfig::load(|key| values.get(key).cloned())
                .unwrap_err()
                .0,
            "router_invalid_cache_config"
        );
    }

    #[test]
    fn push_defaults_are_frozen_and_do_not_need_router_or_identity_env() {
        let config = load_push(&push_values()).expect("valid push config");
        assert_eq!(config.snowflake_instance_id, 7);
        assert_eq!(config.nats_user, "realtime-push");
        assert_eq!(config.shards, 16);
        assert_eq!(config.shard_start, 0);
        assert_eq!(config.shard_end, 16);
        assert_eq!(config.membership_cache, Duration::from_millis(5_000));
        assert_eq!(config.owner_ttl, Duration::from_millis(30_000));
        assert_eq!(config.owner_heartbeat, Duration::from_millis(10_000));
        assert_eq!(config.max_attempts, 10);

        let mut values = push_values();
        values.insert("SYNCWAVE_MESSAGE_SHARDS".into(), "17".into());
        values.insert("SYNCWAVE_MESSAGE_SHARD_START".into(), "4".into());
        values.insert("SYNCWAVE_MESSAGE_SHARD_END".into(), "8".into());
        let config = load_push(&values).expect("explicit shard range");
        assert_eq!(config.shards, 17);
        assert_eq!(config.shard_start, 4);
        assert_eq!(config.shard_end, 8);
    }

    #[test]
    fn push_missing_or_invalid_dependencies_fail_safely() {
        for (key, expected) in [
            (
                "SYNCWAVE_SNOWFLAKE_INSTANCE_ID",
                "message_push_missing_snowflake_instance_id",
            ),
            ("SYNCWAVE_NATS_URL", "message_push_missing_nats_url"),
            (
                "SYNCWAVE_MESSAGE_PUSH_NATS_USER",
                "message_push_missing_nats_credentials",
            ),
            (
                "SYNCWAVE_MESSAGE_PUSH_NATS_PASSWORD",
                "message_push_missing_nats_credentials",
            ),
            (
                "SYNCWAVE_MESSAGE_REDIS_URL",
                "message_push_missing_redis_url",
            ),
            (
                "SYNCWAVE_COLLABORATION_INTERNAL_URL",
                "message_push_missing_collaboration_url",
            ),
            (
                "SYNCWAVE_COLLABORATION_SERVICE_TOKEN",
                "message_push_missing_collaboration_service_token",
            ),
        ] {
            let mut values = push_values();
            values.remove(key);
            assert_eq!(
                load_push(&values).expect_err("missing dependency").0,
                expected,
                "missing {key}"
            );
        }

        for invalid in ["8192", "01", "-1"] {
            let mut values = push_values();
            values.insert("SYNCWAVE_SNOWFLAKE_INSTANCE_ID".into(), invalid.into());
            assert_eq!(
                load_push(&values).unwrap_err().0,
                "message_push_invalid_snowflake_instance_id",
                "instance {invalid}"
            );
        }

        let mut values = push_values();
        values.insert("SYNCWAVE_MESSAGE_PUSH_NATS_USER".into(), "realtime".into());
        assert_eq!(
            load_push(&values).unwrap_err().0,
            "message_push_invalid_nats_credentials"
        );

        let mut values = push_values();
        values.insert(
            "SYNCWAVE_NATS_URL".into(),
            "nats://user:pass@127.0.0.1:4222".into(),
        );
        assert_eq!(
            load_push(&values).unwrap_err().0,
            "message_push_invalid_nats_credentials"
        );

        for bad_redis in [
            "redis://realtime:secret@127.0.0.1:16379/",
            "redis://realtime-push@127.0.0.1:16379/",
            "redis://realtime-push:secret@127.0.0.1:16379/?x=1",
            "rediss://realtime-push:secret@127.0.0.1:16379/",
        ] {
            let mut values = push_values();
            values.insert("SYNCWAVE_MESSAGE_REDIS_URL".into(), bad_redis.into());
            assert_eq!(
                load_push(&values).unwrap_err().0,
                "message_push_invalid_redis_url",
                "{bad_redis}"
            );
        }

        let mut values = push_values();
        values.insert(
            "SYNCWAVE_COLLABORATION_SERVICE_TOKEN".into(),
            "short".into(),
        );
        assert_eq!(
            load_push(&values).unwrap_err().0,
            "message_push_invalid_internal_http_config"
        );
    }

    #[test]
    fn push_shard_owner_cache_and_retry_bounds_are_enforced() {
        for (key, value, expected) in [
            (
                "SYNCWAVE_MESSAGE_SHARDS",
                "0",
                "message_push_invalid_shard_range",
            ),
            (
                "SYNCWAVE_MESSAGE_SHARDS",
                "1025",
                "message_push_invalid_shard_range",
            ),
            (
                "SYNCWAVE_MESSAGE_SHARDS",
                "abc",
                "message_push_invalid_shard_range",
            ),
            (
                "SYNCWAVE_MESSAGE_SHARD_START",
                "16",
                "message_push_invalid_shard_range",
            ),
            (
                "SYNCWAVE_MESSAGE_SHARD_END",
                "17",
                "message_push_invalid_shard_range",
            ),
            (
                "SYNCWAVE_MESSAGE_SHARD_START",
                "8",
                "message_push_invalid_shard_range",
            ),
        ] {
            let mut values = push_values();
            values.insert(key.into(), value.into());
            if key == "SYNCWAVE_MESSAGE_SHARD_START" && value == "8" {
                values.insert("SYNCWAVE_MESSAGE_SHARD_END".into(), "8".into());
            }
            assert_eq!(load_push(&values).unwrap_err().0, expected, "{key}={value}");
        }

        let mut values = push_values();
        values.insert("SYNCWAVE_MEMBERSHIP_CACHE_MS".into(), "5001".into());
        assert_eq!(
            load_push(&values).unwrap_err().0,
            "message_push_invalid_cache_config"
        );

        let mut values = push_values();
        values.insert("SYNCWAVE_MEMBERSHIP_CACHE_MS".into(), "99".into());
        assert_eq!(
            load_push(&values).unwrap_err().0,
            "message_push_invalid_cache_config"
        );

        let mut values = push_values();
        values.insert("SYNCWAVE_MESSAGE_OWNER_TTL_MS".into(), "1000".into());
        values.insert("SYNCWAVE_MESSAGE_OWNER_HEARTBEAT_MS".into(), "1000".into());
        assert_eq!(
            load_push(&values).unwrap_err().0,
            "message_push_invalid_owner_config"
        );

        let mut values = push_values();
        values.insert("SYNCWAVE_MESSAGE_OWNER_HEARTBEAT_MS".into(), "60001".into());
        assert_eq!(
            load_push(&values).unwrap_err().0,
            "message_push_invalid_owner_config"
        );

        let mut values = push_values();
        values.insert("SYNCWAVE_MESSAGE_PUSH_MAX_ATTEMPTS".into(), "0".into());
        assert_eq!(
            load_push(&values).unwrap_err().0,
            "message_push_invalid_retry_config"
        );
    }
}
