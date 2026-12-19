//! Environment validation for the new message pipeline. All failures are
//! stable, secret-free codes; endpoint URLs are never logged.

use crate::message_pipeline::{valid_shard_count, DEFAULT_MESSAGE_SHARDS};
use std::time::Duration;
use syncwave_platform::SafeError;
use url::Url;

const MAX_STATE_TTL_MS: u64 = 90 * 24 * 60 * 60 * 1000;
const MAX_CACHE_TTL_MS: u64 = 7 * 24 * 60 * 60 * 1000;
const MAX_OWNER_TTL_MS: u64 = 5 * 60 * 1000;

fn bounded_u64(
    get: &impl Fn(&str) -> Option<String>,
    key: &str,
    default: u64,
    min: u64,
    max: u64,
    error: &'static str,
) -> Result<u64, SafeError> {
    let Some(raw) = get(key).filter(|value| !value.is_empty()) else {
        return Ok(default);
    };
    if !raw.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(SafeError(error));
    }
    let value = raw.parse::<u64>().map_err(|_| SafeError(error))?;
    if !(min..=max).contains(&value) {
        return Err(SafeError(error));
    }
    Ok(value)
}

#[derive(Clone, Debug)]
pub struct MessageStoreConfig {
    pub idempotency_ttl: Duration,
    pub prepare_ttl: Duration,
    pub cache_ttl: Duration,
    pub claim_lease: Duration,
    pub persisted_idempotency_ttl: Duration,
    pub owner_ttl: Duration,
    pub owner_heartbeat: Duration,
}

impl MessageStoreConfig {
    pub fn from_env() -> Result<Self, SafeError> {
        Self::load(|name| std::env::var(name).ok())
    }

    pub fn load(get: impl Fn(&str) -> Option<String>) -> Result<Self, SafeError> {
        let idempotency_ttl_ms = bounded_u64(
            &get,
            "SYNCWAVE_MESSAGE_IDEMPOTENCY_TTL_MS",
            7 * 24 * 60 * 60 * 1000,
            1_000,
            MAX_STATE_TTL_MS,
            "config_invalid_message_idempotency_ttl",
        )?;
        let prepare_ttl_ms = bounded_u64(
            &get,
            "SYNCWAVE_MESSAGE_PREPARE_TTL_MS",
            7 * 24 * 60 * 60 * 1000,
            1_000,
            MAX_STATE_TTL_MS,
            "config_invalid_message_prepare_ttl",
        )?;
        let cache_ttl_ms = bounded_u64(
            &get,
            "SYNCWAVE_MESSAGE_CACHE_TTL_MS",
            24 * 60 * 60 * 1000,
            1_000,
            MAX_CACHE_TTL_MS,
            "config_invalid_message_cache_ttl",
        )?;
        let claim_lease_ms = bounded_u64(
            &get,
            "SYNCWAVE_MESSAGE_CLAIM_LEASE_MS",
            30_000,
            100,
            MAX_OWNER_TTL_MS,
            "config_invalid_message_claim_lease",
        )?;
        let persisted_idem_ttl_ms = bounded_u64(
            &get,
            "SYNCWAVE_MESSAGE_PERSISTED_IDEM_TTL_MS",
            5 * 60 * 1000,
            1_000,
            idempotency_ttl_ms,
            "config_invalid_message_persisted_idem_ttl",
        )?;
        let owner_ttl_ms = bounded_u64(
            &get,
            "SYNCWAVE_MESSAGE_OWNER_TTL_MS",
            30_000,
            1_000,
            MAX_OWNER_TTL_MS,
            "config_invalid_message_owner_ttl",
        )?;
        let owner_heartbeat_ms = bounded_u64(
            &get,
            "SYNCWAVE_MESSAGE_OWNER_HEARTBEAT_MS",
            10_000,
            100,
            owner_ttl_ms.saturating_sub(1),
            "config_invalid_message_owner_heartbeat",
        )?;
        Ok(Self {
            idempotency_ttl: Duration::from_millis(idempotency_ttl_ms),
            prepare_ttl: Duration::from_millis(prepare_ttl_ms),
            cache_ttl: Duration::from_millis(cache_ttl_ms),
            claim_lease: Duration::from_millis(claim_lease_ms),
            persisted_idempotency_ttl: Duration::from_millis(persisted_idem_ttl_ms),
            owner_ttl: Duration::from_millis(owner_ttl_ms),
            owner_heartbeat: Duration::from_millis(owner_heartbeat_ms),
        })
    }
}

pub fn load_shards(get: impl Fn(&str) -> Option<String>) -> Result<u32, SafeError> {
    let Some(raw) = get("SYNCWAVE_MESSAGE_SHARDS").filter(|value| !value.is_empty()) else {
        return Ok(DEFAULT_MESSAGE_SHARDS);
    };
    if !raw.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(SafeError("config_invalid_message_shards"));
    }
    let shards = raw
        .parse::<u32>()
        .map_err(|_| SafeError("config_invalid_message_shards"))?;
    if !valid_shard_count(shards) {
        return Err(SafeError("config_invalid_message_shards"));
    }
    Ok(shards)
}

pub fn load_shard_range(
    get: impl Fn(&str) -> Option<String>,
    shards: u32,
) -> Result<(u32, u32), SafeError> {
    fn parse(value: Option<String>, error: &'static str) -> Result<Option<u32>, SafeError> {
        let Some(raw) = value.filter(|value| !value.is_empty()) else {
            return Ok(None);
        };
        if !raw.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err(SafeError(error));
        }
        raw.parse::<u32>().map(Some).map_err(|_| SafeError(error))
    }
    let start = parse(
        get("SYNCWAVE_MESSAGE_SHARD_START"),
        "config_invalid_message_shard_range",
    )?
    .unwrap_or(0);
    let end = parse(
        get("SYNCWAVE_MESSAGE_SHARD_END"),
        "config_invalid_message_shard_range",
    )?
    .unwrap_or(shards);
    if start >= end || end > shards {
        return Err(SafeError("config_invalid_message_shard_range"));
    }
    Ok((start, end))
}

pub fn load_shards_from_env() -> Result<u32, SafeError> {
    load_shards(|name| std::env::var(name).ok())
}

pub fn load_redis_url(
    get: impl Fn(&str) -> Option<String>,
    expected_user: &str,
) -> Result<String, SafeError> {
    let raw = get("SYNCWAVE_MESSAGE_REDIS_URL")
        .filter(|value| !value.is_empty())
        .ok_or(SafeError("config_missing_message_redis_url"))?;
    let url = Url::parse(&raw).map_err(|_| SafeError("config_invalid_message_redis_url"))?;
    if url.scheme() != "redis"
        || url.host_str().is_none()
        || url.username() != expected_user
        || url.password().is_none()
        || url.query().is_some()
        || url.fragment().is_some()
        || !matches!(url.path(), "" | "/")
    {
        return Err(SafeError("config_invalid_message_redis_url"));
    }
    Ok(raw)
}

pub fn load_redis_url_from_env(expected_user: &str) -> Result<String, SafeError> {
    load_redis_url(|name| std::env::var(name).ok(), expected_user)
}

pub fn load_nats_url(get: impl Fn(&str) -> Option<String>) -> Result<String, SafeError> {
    let raw = get("SYNCWAVE_NATS_URL")
        .filter(|value| !value.is_empty())
        .ok_or(SafeError("config_missing_nats_url"))?;
    let url = Url::parse(&raw).map_err(|_| SafeError("config_invalid_nats_url"))?;
    if url.scheme() != "nats"
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(SafeError("config_invalid_nats_url"));
    }
    Ok(raw)
}

fn valid_password(value: &str) -> bool {
    (8..=256).contains(&value.len())
        && value
            .bytes()
            .all(|byte| byte.is_ascii_graphic() && !byte.is_ascii_whitespace())
}

pub fn load_nats_credentials(
    get: impl Fn(&str) -> Option<String>,
    user_key: &str,
    password_key: &str,
    expected_user: &str,
) -> Result<(String, String), SafeError> {
    let user = get(user_key)
        .filter(|value| !value.is_empty())
        .ok_or(SafeError("config_missing_message_nats_user"))?;
    if user != expected_user {
        return Err(SafeError("config_message_nats_user_mismatch"));
    }
    let password = get(password_key)
        .filter(|value| !value.is_empty())
        .ok_or(SafeError("config_missing_message_nats_password"))?;
    if !valid_password(&password) {
        return Err(SafeError("config_invalid_message_nats_password"));
    }
    Ok((user, password))
}

pub fn load_nats_credentials_from_env(
    user_key: &str,
    password_key: &str,
    expected_user: &str,
) -> Result<(String, String), SafeError> {
    load_nats_credentials(
        |name| std::env::var(name).ok(),
        user_key,
        password_key,
        expected_user,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn values() -> std::collections::BTreeMap<&'static str, String> {
        std::collections::BTreeMap::from([
            (
                "SYNCWAVE_MESSAGE_REDIS_URL",
                "redis://collaboration:password@redis:6379/".to_string(),
            ),
            ("SYNCWAVE_NATS_URL", "nats://nats:4222".to_string()),
            ("SYNCWAVE_MESSAGE_NATS_USER", "message-api".to_string()),
            ("SYNCWAVE_MESSAGE_NATS_PASSWORD", "a".repeat(32)),
            ("SYNCWAVE_MESSAGE_SHARDS", "16".to_string()),
        ])
    }

    #[test]
    fn defaults_and_ranges_are_validated() {
        let get = |_key: &str| None;
        assert_eq!(load_shards(&get).expect("default shards"), 16);
        let config = MessageStoreConfig::load(&get).expect("defaults");
        assert_eq!(
            config.idempotency_ttl,
            Duration::from_secs(7 * 24 * 60 * 60)
        );
        let custom = |key: &str| match key {
            "SYNCWAVE_MESSAGE_SHARDS" => Some("0".to_string()),
            _ => None,
        };
        assert_eq!(
            load_shards(custom).expect_err("zero shards").0,
            "config_invalid_message_shards"
        );
    }

    #[test]
    fn redis_url_requires_expected_user() {
        let values = values();
        let get = |key: &str| values.get(key).cloned();
        assert!(load_redis_url(get, "collaboration").is_ok());
        assert_eq!(
            load_redis_url(
                |key| {
                    if key == "SYNCWAVE_MESSAGE_REDIS_URL" {
                        Some("redis://identity:password@redis:6379/".to_string())
                    } else {
                        None
                    }
                },
                "collaboration"
            )
            .expect_err("wrong user")
            .0,
            "config_invalid_message_redis_url"
        );
    }

    #[test]
    fn nats_credentials_require_exact_runtime_user() {
        let values = values();
        let get = |key: &str| values.get(key).cloned();
        assert!(load_nats_credentials(
            get,
            "SYNCWAVE_MESSAGE_NATS_USER",
            "SYNCWAVE_MESSAGE_NATS_PASSWORD",
            "message-api"
        )
        .is_ok());
        let wrong = |key: &str| match key {
            "SYNCWAVE_MESSAGE_NATS_USER" => Some("realtime".to_string()),
            "SYNCWAVE_MESSAGE_NATS_PASSWORD" => Some("a".repeat(32)),
            _ => None,
        };
        assert_eq!(
            load_nats_credentials(
                wrong,
                "SYNCWAVE_MESSAGE_NATS_USER",
                "SYNCWAVE_MESSAGE_NATS_PASSWORD",
                "message-api"
            )
            .expect_err("wrong user")
            .0,
            "config_message_nats_user_mismatch"
        );
    }
}
