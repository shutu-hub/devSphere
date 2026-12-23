//! Dedicated Redis client for the `realtime-push` worker credential.
//!
//! The worker credential is limited to `syncwave:realtime:*` (online leases)
//! and `syncwave:message:owner:*` (shard ownership). Nothing here reads or
//! writes Collaboration message state.

use crate::lease::{
    decode_user_indexes, LeaseFuture, LeasePrefetch, LeaseRead, REDIS_LEASE_BATCH,
    USER_INDEX_MUTATION,
};
use redis::aio::MultiplexedConnection;
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc,
};
use std::time::Instant;
use syncwave_platform::SafeError;
use tokio::sync::Mutex;

const OWNER_RENEW_SCRIPT: &str = "if redis.call('GET', KEYS[1]) == ARGV[1] then \
    return redis.call('PEXPIRE', KEYS[1], ARGV[2]) else return 0 end";
const OWNER_RELEASE_SCRIPT: &str = "if redis.call('GET', KEYS[1]) == ARGV[1] then \
    return redis.call('DEL', KEYS[1]) else return 0 end";

#[derive(Default)]
struct LeaseQueryMetrics {
    indexes: AtomicU64,
    indexes_us: AtomicU64,
    values: AtomicU64,
    values_us: AtomicU64,
    paired: AtomicU64,
    paired_us: AtomicU64,
}

fn record_query(start: Instant, count: &AtomicU64, micros: &AtomicU64) {
    count.fetch_add(1, Ordering::Relaxed);
    micros.fetch_add(start.elapsed().as_micros() as u64, Ordering::Relaxed);
}

#[derive(Clone)]
pub(crate) struct PushRedis {
    client: redis::Client,
    connection: Arc<Mutex<Option<MultiplexedConnection>>>,
    lease_queries: Arc<LeaseQueryMetrics>,
}

impl PushRedis {
    pub(crate) fn new(url: &str) -> Result<Self, SafeError> {
        let client =
            redis::Client::open(url).map_err(|_| SafeError("message_push_redis_config_failed"))?;
        Ok(Self {
            client,
            connection: Arc::new(Mutex::new(None)),
            lease_queries: Arc::new(LeaseQueryMetrics::default()),
        })
    }

    pub(crate) fn log_lease_queries(&self) {
        let queries = &self.lease_queries;
        tracing::info!(
            code = "message_push_redis_metrics",
            index_reads = queries.indexes.load(Ordering::Relaxed),
            index_read_us = queries.indexes_us.load(Ordering::Relaxed),
            lease_reads = queries.values.load(Ordering::Relaxed),
            lease_read_us = queries.values_us.load(Ordering::Relaxed),
            paired_reads = queries.paired.load(Ordering::Relaxed),
            paired_read_us = queries.paired_us.load(Ordering::Relaxed),
        );
    }

    async fn connection(&self) -> Result<MultiplexedConnection, SafeError> {
        let mut slot = self.connection.lock().await;
        if let Some(connection) = slot.as_ref() {
            return Ok(connection.clone());
        }
        let connection = self
            .client
            .get_multiplexed_async_connection()
            .await
            .map_err(|error| {
                tracing::warn!(code = "message_push_redis_connect_failed", kind = ?error.kind());
                SafeError("message_push_redis_unavailable")
            })?;
        *slot = Some(connection.clone());
        Ok(connection)
    }

    async fn reset(&self) {
        *self.connection.lock().await = None;
    }

    async fn query<T: redis::FromRedisValue>(&self, command: redis::Cmd) -> Result<T, SafeError> {
        let mut connection = self.connection().await?;
        match command.query_async::<T>(&mut connection).await {
            Ok(value) => Ok(value),
            Err(_) => {
                self.reset().await;
                Err(SafeError("message_push_redis_unavailable"))
            }
        }
    }

    async fn read_values<T: redis::FromRedisValue>(
        &self,
        keys: &[String],
    ) -> Result<Vec<Option<T>>, SafeError> {
        let mut values = Vec::with_capacity(keys.len());
        for batch in keys.chunks(REDIS_LEASE_BATCH) {
            let mut command = redis::cmd("MGET");
            command.arg(batch);
            let response: Vec<Option<T>> = self.query(command).await?;
            if response.len() != batch.len() {
                return Err(SafeError("realtime_lease_incomplete_batch"));
            }
            values.extend(response);
        }
        Ok(values)
    }

    pub(crate) async fn ping(&self) -> Result<(), SafeError> {
        let mut connection = self.connection().await?;
        let result: Result<String, redis::RedisError> =
            redis::cmd("PING").query_async(&mut connection).await;
        if let Err(error) = &result {
            tracing::warn!(code = "message_push_redis_ping_failed", kind = ?error.kind());
        }
        match result {
            Ok(value) if value == "PONG" => Ok(()),
            _ => {
                self.reset().await;
                Err(SafeError("message_push_redis_unavailable"))
            }
        }
    }

    /// `SET key value PX ttl NX`: true only when this worker created the key.
    pub(crate) async fn acquire_owner(
        &self,
        key: &str,
        value: &str,
        ttl_ms: u64,
    ) -> Result<bool, SafeError> {
        let mut command = redis::cmd("SET");
        command.arg(key).arg(value).arg("PX").arg(ttl_ms).arg("NX");
        let result: Option<String> = self.query(command).await?;
        Ok(result.is_some())
    }

    /// Token-CAS TTL renewal. Returns false when the key vanished or now
    /// belongs to another value; the caller must stop pulling that shard.
    pub(crate) async fn renew_owner(
        &self,
        key: &str,
        value: &str,
        ttl_ms: u64,
    ) -> Result<bool, SafeError> {
        let mut command = redis::cmd("EVAL");
        command
            .arg(OWNER_RENEW_SCRIPT)
            .arg(1)
            .arg(key)
            .arg(value)
            .arg(ttl_ms);
        let result: i64 = self.query(command).await?;
        Ok(result == 1)
    }

    /// Best-effort compare-and-delete on graceful shutdown. A lost owner never
    /// deletes another worker's registration.
    pub(crate) async fn release_owner(&self, key: &str, value: &str) -> Result<bool, SafeError> {
        let mut command = redis::cmd("EVAL");
        command.arg(OWNER_RELEASE_SCRIPT).arg(1).arg(key).arg(value);
        let result: i64 = self.query(command).await?;
        Ok(result == 1)
    }

    /// Reads the raw owner value for diagnostics (never logged verbatim).
    pub(crate) async fn owner_value(&self, key: &str) -> Result<Option<String>, SafeError> {
        let mut command = redis::cmd("GET");
        command.arg(key);
        self.query(command).await
    }
}

impl LeaseRead for PushRedis {
    fn prefetch_leases<'a>(
        &'a self,
        user_keys: &'a [String],
        lease_keys: &'a [String],
    ) -> LeaseFuture<'a, Result<Option<LeasePrefetch>, SafeError>> {
        Box::pin(async move {
            if user_keys.is_empty()
                || user_keys.len() > REDIS_LEASE_BATCH
                || lease_keys.is_empty()
                || lease_keys.len() > REDIS_LEASE_BATCH
            {
                return Ok(None);
            }
            let started = Instant::now();
            let mut connection = self.connection().await?;
            let (indexes, lease_values): (Vec<Option<String>>, Vec<Option<Vec<u8>>>) =
                match redis::pipe()
                    .cmd("MGET")
                    .arg(user_keys)
                    .cmd("MGET")
                    .arg(lease_keys)
                    .query_async(&mut connection)
                    .await
                {
                    Ok(value) => value,
                    Err(_) => {
                        self.reset().await;
                        return Err(SafeError("message_push_redis_unavailable"));
                    }
                };
            if indexes.len() != user_keys.len() || lease_values.len() != lease_keys.len() {
                return Err(SafeError("realtime_lease_incomplete_batch"));
            }
            let user_members = decode_user_indexes(indexes)?;
            record_query(
                started,
                &self.lease_queries.paired,
                &self.lease_queries.paired_us,
            );
            Ok(Some(LeasePrefetch {
                user_members,
                lease_values,
            }))
        })
    }

    fn remove_user_member<'a>(
        &'a self,
        key: &'a str,
        member: &'a str,
    ) -> LeaseFuture<'a, Result<(), SafeError>> {
        Box::pin(async move {
            let mut command = redis::cmd("EVAL");
            command
                .arg(USER_INDEX_MUTATION)
                .arg(1)
                .arg(key)
                .arg(member)
                .arg("0");
            let _: i64 = self.query(command).await?;
            Ok(())
        })
    }

    fn user_members<'a>(
        &'a self,
        keys: &'a [String],
    ) -> LeaseFuture<'a, Result<Vec<Vec<String>>, SafeError>> {
        Box::pin(async move {
            let started = Instant::now();
            let members = decode_user_indexes(self.read_values(keys).await?)?;
            record_query(
                started,
                &self.lease_queries.indexes,
                &self.lease_queries.indexes_us,
            );
            Ok(members)
        })
    }

    fn lease_values<'a>(
        &'a self,
        keys: &'a [String],
    ) -> LeaseFuture<'a, Result<Vec<Option<Vec<u8>>>, SafeError>> {
        Box::pin(async move {
            let started = Instant::now();
            let values = self.read_values(keys).await?;
            record_query(
                started,
                &self.lease_queries.values,
                &self.lease_queries.values_us,
            );
            Ok(values)
        })
    }
}
