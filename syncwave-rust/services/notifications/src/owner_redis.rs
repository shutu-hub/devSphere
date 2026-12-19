//! Notifications Redis client for offline-intent shard ownership.
//!
//! The credential is restricted to ownership keys under
//! `syncwave:notification:*`; intent/task facts remain in PostgreSQL.

use redis::aio::MultiplexedConnection;
use std::sync::Arc;
use syncwave_platform::SafeError;
use tokio::sync::Mutex;

const OWNER_RENEW_SCRIPT: &str = "if redis.call('GET', KEYS[1]) == ARGV[1] then \
    return redis.call('PEXPIRE', KEYS[1], ARGV[2]) else return 0 end";
const OWNER_RELEASE_SCRIPT: &str = "if redis.call('GET', KEYS[1]) == ARGV[1] then \
    return redis.call('DEL', KEYS[1]) else return 0 end";

#[derive(Clone)]
pub(crate) struct OwnerRedis {
    client: redis::Client,
    connection: Arc<Mutex<Option<MultiplexedConnection>>>,
}

impl OwnerRedis {
    pub(crate) fn new(url: &str) -> Result<Self, SafeError> {
        let client =
            redis::Client::open(url).map_err(|_| SafeError("notifications_redis_config_failed"))?;
        Ok(Self {
            client,
            connection: Arc::new(Mutex::new(None)),
        })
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
            .map_err(|_| SafeError("notifications_redis_unavailable"))?;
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
                Err(SafeError("notifications_redis_unavailable"))
            }
        }
    }

    pub(crate) async fn ping(&self) -> Result<(), SafeError> {
        let mut connection = self.connection().await?;
        let result = redis::cmd("PING")
            .query_async::<String>(&mut connection)
            .await;
        match result {
            Ok(value) if value == "PONG" => Ok(()),
            _ => {
                self.reset().await;
                Err(SafeError("notifications_redis_unavailable"))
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

    /// Token-CAS TTL renewal. False means this worker no longer owns the key.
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

    pub(crate) async fn release_owner(&self, key: &str, value: &str) -> Result<bool, SafeError> {
        let mut command = redis::cmd("EVAL");
        command.arg(OWNER_RELEASE_SCRIPT).arg(1).arg(key).arg(value);
        let result: i64 = self.query(command).await?;
        Ok(result == 1)
    }
}
