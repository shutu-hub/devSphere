use crate::{
    config::{Config, Service, PG_POOL_MAX, PROBE_TIMEOUT},
    SafeError,
};
use serde::Serialize;
use sqlx::PgPool;
use std::{
    collections::BTreeMap,
    future::Future,
    pin::Pin,
    sync::{Arc, Mutex},
};
use tokio::{sync::Mutex as AsyncMutex, time::timeout};

pub type ProbeFuture = Pin<Box<dyn Future<Output = Result<(), SafeError>> + Send + 'static>>;

/// Service-owned required/optional dependency probe registered after the
/// generic dependencies are built. Platform never interprets the dependency;
/// it only owns the bounded probe lifecycle and health status.
#[derive(Clone)]
pub struct ExternalProbe {
    pub name: &'static str,
    pub required: bool,
    pub probe: Arc<dyn Fn() -> ProbeFuture + Send + Sync>,
}

#[derive(Clone, Copy, Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CheckStatus {
    Ok,
    Unavailable,
    Timeout,
}

#[derive(Clone, Debug, Serialize)]
pub struct Check {
    pub status: CheckStatus,
    pub required: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct Health {
    pub service: &'static str,
    pub status: &'static str,
    pub checks: BTreeMap<&'static str, Check>,
    pub request_id: String,
}

pub fn summarize(service: Service, checks: BTreeMap<&'static str, Check>) -> Health {
    let status = if checks
        .values()
        .any(|c| c.required && c.status != CheckStatus::Ok)
    {
        "unavailable"
    } else if checks.values().any(|c| c.status != CheckStatus::Ok) {
        "degraded"
    } else {
        "ok"
    };
    Health {
        service: service.name(),
        status,
        checks,
        request_id: crate::id::random_correlation_id(),
    }
}

/// One owner per process. Redis stores at most one multiplexed transport; after
/// a failed operation it is discarded, so the next explicit check may reconnect.
/// NATS owns its bounded native reconnect lifecycle; no application request retry.
pub struct Dependencies {
    pub service: Service,
    pub postgres: Option<PgPool>,
    redis_client: Option<redis::Client>,
    redis_connection: AsyncMutex<Option<redis::aio::MultiplexedConnection>>,
    redis_business_client: Option<redis::Client>,
    redis_business_connection: AsyncMutex<Option<redis::aio::MultiplexedConnection>>,
    nats_endpoint: Option<String>,
    nats_user: Option<String>,
    nats_password: Option<String>,
    nats_connection: AsyncMutex<Option<async_nats::Client>>,
    external_probes: Mutex<Vec<ExternalProbe>>,
}

impl Dependencies {
    pub async fn start(config: &Config) -> Result<Arc<Self>, SafeError> {
        let postgres = config
            .postgres
            .as_ref()
            .map(|url| {
                crate::telemetry::postgres_pool_options()
                    .max_connections(PG_POOL_MAX)
                    .min_connections(0)
                    // SQLx validates pooled connections before handing them out; this
                    // lets a restarted PostgreSQL replace stale transports without an
                    // application-level retry or a new query wrapper.
                    .test_before_acquire(true)
                    .acquire_timeout(PROBE_TIMEOUT)
                    .connect_lazy(url)
                    .map_err(|_| SafeError("postgres_configuration_failed"))
            })
            .transpose()?;
        let redis_client = config
            .redis
            .as_ref()
            .map(|url| {
                redis::Client::open(url.as_str())
                    .map_err(|_| SafeError("redis_configuration_failed"))
            })
            .transpose()?;
        let redis_business_client = config
            .redis_business
            .as_ref()
            .map(|url| {
                redis::Client::open(url.as_str())
                    .map_err(|_| SafeError("redis_business_configuration_failed"))
            })
            .transpose()?;
        let deps = Arc::new(Self {
            service: config.service,
            postgres,
            redis_client,
            redis_connection: AsyncMutex::new(None),
            redis_business_client,
            redis_business_connection: AsyncMutex::new(None),
            nats_endpoint: config.nats.clone(),
            nats_user: config.nats_user.clone(),
            nats_password: config.nats_password.clone(),
            nats_connection: AsyncMutex::new(None),
            external_probes: Mutex::new(Vec::new()),
        });
        let initial = deps.check().await;
        if initial.status == "unavailable" {
            deps.close().await;
            return Err(SafeError("required_dependency_initial_connection_failed"));
        }
        if let (Some(pool), Some((database, role))) = (&deps.postgres, config.service.pg_role()) {
            let metadata = timeout(PROBE_TIMEOUT, sqlx::query_as::<_, (String, String, bool, bool, bool)>(
                "SELECT current_database(), current_user, rolsuper, rolcreatedb, rolcreaterole FROM pg_roles WHERE rolname = current_user"
            ).fetch_one(pool)).await;
            let valid = match metadata {
                Ok(Ok((actual_db, actual_role, superuser, create_db, create_role))) => {
                    actual_db == database
                        && actual_role == role
                        && !superuser
                        && !create_db
                        && !create_role
                }
                _ => false,
            };
            if !valid {
                deps.close().await;
                return Err(SafeError("postgres_runtime_metadata_rejected"));
            }
        }
        tracing::info!(
            service = config.service.name(),
            status = initial.status,
            code = "initial_dependency_check"
        );
        Ok(deps)
    }

    /// Registers a service-owned probe before the HTTP listener starts. The
    /// shared `/health/ready` result includes it under its fixed name; a
    /// required probe failure makes the process unavailable (HTTP 503).
    pub fn register_probe(&self, probe: ExternalProbe) {
        if let Ok(mut probes) = self.external_probes.lock() {
            probes.retain(|existing| existing.name != probe.name);
            probes.push(probe);
        }
    }

    async fn postgres_probe(&self) -> Result<(), SafeError> {
        if let Some(pool) = &self.postgres {
            let value: i32 = sqlx::query_scalar("SELECT 1")
                .fetch_one(pool)
                .await
                .map_err(|_| SafeError("postgres_probe_failed"))?;
            if value != 1 {
                return Err(SafeError("postgres_probe_invalid"));
            }
        }
        Ok(())
    }

    async fn redis_probe(&self) -> Result<(), SafeError> {
        if let Some(client) = &self.redis_client {
            let mut slot = self.redis_connection.lock().await;
            if slot.is_none() {
                *slot = Some(
                    client
                        .get_multiplexed_async_connection()
                        .await
                        .map_err(|_| SafeError("redis_connection_failed"))?,
                );
            }
            let result = redis::cmd("PING")
                .query_async::<String>(slot.as_mut().ok_or(SafeError("redis_connection_failed"))?)
                .await;
            match result {
                Ok(value) if value == "PONG" => (),
                _ => {
                    *slot = None;
                    return Err(SafeError("redis_probe_failed"));
                }
            }
        }
        Ok(())
    }

    async fn nats_probe(&self) -> Result<(), SafeError> {
        if let Some(endpoint) = &self.nats_endpoint {
            let client = {
                let mut slot = self.nats_connection.lock().await;
                if slot.is_none() {
                    let options = async_nats::ConnectOptions::new()
                        .user_and_password(
                            self.nats_user
                                .clone()
                                .ok_or(SafeError("nats_credentials_missing"))?,
                            self.nats_password
                                .clone()
                                .ok_or(SafeError("nats_credentials_missing"))?,
                        )
                        .connection_timeout(PROBE_TIMEOUT)
                        .request_timeout(Some(PROBE_TIMEOUT));
                    *slot = Some(
                        options
                            .connect(endpoint.as_str())
                            .await
                            .map_err(|_| SafeError("nats_connection_failed"))?,
                    );
                }
                slot.as_ref()
                    .ok_or(SafeError("nats_connection_failed"))?
                    .clone()
            };
            let response = client
                .request("$JS.API.INFO", "{}".into())
                .await
                .map_err(|_| SafeError("nats_jetstream_probe_failed"))?;
            let info: serde_json::Value = serde_json::from_slice(&response.payload)
                .map_err(|_| SafeError("nats_jetstream_invalid_response"))?;
            if info.get("error").is_some()
                || info.get("type").and_then(|v| v.as_str())
                    != Some("io.nats.jetstream.api.v1.account_info_response")
            {
                return Err(SafeError("nats_jetstream_unavailable"));
            }
        }
        Ok(())
    }

    pub async fn check(&self) -> Health {
        // Concurrent bounded futures, not spawned tasks or an unbounded queue.
        let probes: Vec<ExternalProbe> = self
            .external_probes
            .lock()
            .map(|probes| probes.clone())
            .unwrap_or_default();
        let external = probes
            .iter()
            .map(|probe| async move { timeout(PROBE_TIMEOUT, (probe.probe)()).await });
        let (pg, redis, nats, external) = tokio::join!(
            timeout(PROBE_TIMEOUT, self.postgres_probe()),
            timeout(PROBE_TIMEOUT, self.redis_probe()),
            timeout(PROBE_TIMEOUT, self.nats_probe()),
            futures_util::future::join_all(external),
        );
        fn status(
            result: Result<Result<(), SafeError>, tokio::time::error::Elapsed>,
        ) -> CheckStatus {
            match result {
                Ok(Ok(())) => CheckStatus::Ok,
                Ok(Err(_)) => CheckStatus::Unavailable,
                Err(_) => CheckStatus::Timeout,
            }
        }
        let mut checks = BTreeMap::new();
        if self.postgres.is_some() {
            checks.insert(
                "postgres",
                Check {
                    status: status(pg),
                    required: true,
                },
            );
        }
        if self.redis_client.is_some() {
            checks.insert(
                "redis",
                Check {
                    status: status(redis),
                    required: self.service == Service::Realtime,
                },
            );
        }
        if self.nats_endpoint.is_some() {
            checks.insert(
                "nats",
                Check {
                    status: status(nats),
                    required: matches!(self.service, Service::Realtime | Service::Notifications),
                },
            );
        }
        for (probe, result) in probes.iter().zip(external) {
            checks.insert(
                probe.name,
                Check {
                    status: status(result),
                    required: probe.required,
                },
            );
        }
        summarize(self.service, checks)
    }

    pub async fn close(&self) {
        self.redis_connection.lock().await.take();
        self.redis_business_connection.lock().await.take();
        self.nats_connection.lock().await.take();
        if let Some(pool) = &self.postgres {
            pool.close().await;
        }
    }

    /// Issues a single-use WS ticket in Redis with a bounded TTL. Returns
    /// `Ok(false)` if SET NX found an existing key; errors never include URL/key.
    pub async fn redis_business_set_ex_nx(
        &self,
        key: &str,
        value: &str,
        ttl_seconds: u64,
    ) -> Result<bool, SafeError> {
        let Some(client) = &self.redis_business_client else {
            return Err(SafeError("redis_business_unavailable"));
        };
        let mut slot = self.redis_business_connection.lock().await;
        if slot.is_none() {
            *slot = Some(
                client
                    .get_multiplexed_async_connection()
                    .await
                    .map_err(|_| SafeError("redis_business_unavailable"))?,
            );
        }
        let result: Result<Option<String>, redis::RedisError> = redis::cmd("SET")
            .arg(key)
            .arg(value)
            .arg("EX")
            .arg(ttl_seconds)
            .arg("NX")
            .query_async(
                slot.as_mut()
                    .ok_or(SafeError("redis_business_unavailable"))?,
            )
            .await;
        match result {
            Ok(Some(_)) => Ok(true),
            Ok(None) => Ok(false),
            Err(_) => {
                *slot = None;
                Err(SafeError("redis_business_unavailable"))
            }
        }
    }

    /// Atomically reads and deletes a WS ticket key (Redis GETDEL).
    pub async fn redis_business_get_del(&self, key: &str) -> Result<Option<String>, SafeError> {
        let Some(client) = &self.redis_business_client else {
            return Err(SafeError("redis_business_unavailable"));
        };
        let mut slot = self.redis_business_connection.lock().await;
        if slot.is_none() {
            *slot = Some(
                client
                    .get_multiplexed_async_connection()
                    .await
                    .map_err(|_| SafeError("redis_business_unavailable"))?,
            );
        }
        let result: Result<Option<String>, redis::RedisError> = redis::cmd("GETDEL")
            .arg(key)
            .query_async(
                slot.as_mut()
                    .ok_or(SafeError("redis_business_unavailable"))?,
            )
            .await;
        match result {
            Ok(value) => Ok(value),
            Err(_) => {
                *slot = None;
                Err(SafeError("redis_business_unavailable"))
            }
        }
    }

    async fn acquire_business_redis(
        &self,
    ) -> Result<tokio::sync::MutexGuard<'_, Option<redis::aio::MultiplexedConnection>>, SafeError>
    {
        let Some(client) = &self.redis_business_client else {
            return Err(SafeError("redis_business_unavailable"));
        };
        let mut slot = self.redis_business_connection.lock().await;
        if slot.is_none() {
            *slot = Some(
                client
                    .get_multiplexed_async_connection()
                    .await
                    .map_err(|_| SafeError("redis_business_unavailable"))?,
            );
        }
        Ok(slot)
    }

    /// SET EX used for Realtime connection leases (not the Identity ticket path).
    pub async fn redis_business_set_ex(
        &self,
        key: &str,
        value: &[u8],
        ttl_seconds: u64,
    ) -> Result<(), SafeError> {
        let mut slot = self.acquire_business_redis().await?;
        let result: Result<String, redis::RedisError> = redis::cmd("SET")
            .arg(key)
            .arg(value)
            .arg("EX")
            .arg(ttl_seconds)
            .query_async(
                slot.as_mut()
                    .ok_or(SafeError("redis_business_unavailable"))?,
            )
            .await;
        match result {
            Ok(_) => Ok(()),
            Err(_) => {
                *slot = None;
                Err(SafeError("redis_business_unavailable"))
            }
        }
    }

    pub async fn redis_business_get(&self, key: &str) -> Result<Option<Vec<u8>>, SafeError> {
        let mut slot = self.acquire_business_redis().await?;
        let result: Result<Option<Vec<u8>>, redis::RedisError> = redis::cmd("GET")
            .arg(key)
            .query_async(
                slot.as_mut()
                    .ok_or(SafeError("redis_business_unavailable"))?,
            )
            .await;
        match result {
            Ok(value) => Ok(value),
            Err(_) => {
                *slot = None;
                Err(SafeError("redis_business_unavailable"))
            }
        }
    }

    pub async fn redis_business_mget<T: redis::FromRedisValue>(
        &self,
        keys: &[String],
    ) -> Result<Vec<Option<T>>, SafeError> {
        if keys.is_empty() {
            return Ok(Vec::new());
        }
        let mut slot = self.acquire_business_redis().await?;
        match redis::cmd("MGET")
            .arg(keys)
            .query_async(
                slot.as_mut()
                    .ok_or(SafeError("redis_business_unavailable"))?,
            )
            .await
        {
            Ok(values) => Ok(values),
            Err(_) => {
                *slot = None;
                Err(SafeError("redis_business_unavailable"))
            }
        }
    }

    pub async fn redis_business_eval_single(
        &self,
        script: &'static str,
        key: &str,
        args: &[&str],
    ) -> Result<i64, SafeError> {
        let mut slot = self.acquire_business_redis().await?;
        match redis::cmd("EVAL")
            .arg(script)
            .arg(1)
            .arg(key)
            .arg(args)
            .query_async(
                slot.as_mut()
                    .ok_or(SafeError("redis_business_unavailable"))?,
            )
            .await
        {
            Ok(value) => Ok(value),
            Err(_) => {
                *slot = None;
                Err(SafeError("redis_business_unavailable"))
            }
        }
    }

    pub async fn redis_business_del(&self, key: &str) -> Result<(), SafeError> {
        let mut slot = self.acquire_business_redis().await?;
        let result: Result<i64, redis::RedisError> = redis::cmd("DEL")
            .arg(key)
            .query_async(
                slot.as_mut()
                    .ok_or(SafeError("redis_business_unavailable"))?,
            )
            .await;
        match result {
            Ok(_) => Ok(()),
            Err(_) => {
                *slot = None;
                Err(SafeError("redis_business_unavailable"))
            }
        }
    }

    pub async fn redis_business_sadd(&self, key: &str, member: &str) -> Result<(), SafeError> {
        let mut slot = self.acquire_business_redis().await?;
        let result: Result<i64, redis::RedisError> = redis::cmd("SADD")
            .arg(key)
            .arg(member)
            .query_async(
                slot.as_mut()
                    .ok_or(SafeError("redis_business_unavailable"))?,
            )
            .await;
        match result {
            Ok(_) => Ok(()),
            Err(_) => {
                *slot = None;
                Err(SafeError("redis_business_unavailable"))
            }
        }
    }

    pub async fn redis_business_srem(&self, key: &str, member: &str) -> Result<(), SafeError> {
        let mut slot = self.acquire_business_redis().await?;
        let result: Result<i64, redis::RedisError> = redis::cmd("SREM")
            .arg(key)
            .arg(member)
            .query_async(
                slot.as_mut()
                    .ok_or(SafeError("redis_business_unavailable"))?,
            )
            .await;
        match result {
            Ok(_) => Ok(()),
            Err(_) => {
                *slot = None;
                Err(SafeError("redis_business_unavailable"))
            }
        }
    }

    pub async fn redis_business_smembers(&self, key: &str) -> Result<Vec<String>, SafeError> {
        let mut slot = self.acquire_business_redis().await?;
        let result: Result<Vec<String>, redis::RedisError> = redis::cmd("SMEMBERS")
            .arg(key)
            .query_async(
                slot.as_mut()
                    .ok_or(SafeError("redis_business_unavailable"))?,
            )
            .await;
        match result {
            Ok(members) => Ok(members),
            Err(_) => {
                *slot = None;
                Err(SafeError("redis_business_unavailable"))
            }
        }
    }

    pub async fn redis_business_expire(
        &self,
        key: &str,
        ttl_seconds: u64,
    ) -> Result<(), SafeError> {
        let mut slot = self.acquire_business_redis().await?;
        let result: Result<i64, redis::RedisError> = redis::cmd("EXPIRE")
            .arg(key)
            .arg(ttl_seconds)
            .query_async(
                slot.as_mut()
                    .ok_or(SafeError("redis_business_unavailable"))?,
            )
            .await;
        match result {
            Ok(_) => Ok(()),
            Err(_) => {
                *slot = None;
                Err(SafeError("redis_business_unavailable"))
            }
        }
    }
}
