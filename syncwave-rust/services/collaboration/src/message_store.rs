//! Redis-backed message state for the delivery pipeline:
//! per-room sequence authority, short-lived prepared/cached messages, the
//! idempotency state machine, and worker shard ownership.
//!
//! Redis is never the durable message owner. Every absence/corruption case is
//! fail-closed; callers must not fall back to a different sequence source.

use crate::message_config::MessageStoreConfig;
use crate::message_pipeline::{owner_key, MessageStage};
use chrono::{DateTime, Utc};
use redis::{FromRedisValue, RedisError};
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, fmt, sync::Arc, time::Duration};
use syncwave_platform::id::SnowflakeId;
use tokio::sync::Mutex;

const CAS_REPLACE_SCRIPT: &str = r#"
if redis.call('GET', KEYS[1]) == ARGV[1] then
    redis.call('SET', KEYS[1], ARGV[2], 'PX', ARGV[3])
    return 1
end
return 0
"#;

const CAS_RELEASE_SCRIPT: &str = r#"
if redis.call('GET', KEYS[1]) == ARGV[1] then
    redis.call('DEL', KEYS[1])
    return 1
end
return 0
"#;

const CLAIM_SEND_SCRIPT: &str = r#"
local current = redis.call('GET', KEYS[1])
if ARGV[1] == '' then
    if current then return 0 end
elseif current ~= ARGV[1] then
    return 0
end
redis.call('SET', KEYS[1], ARGV[2], 'PX', ARGV[4])
redis.call('SET', KEYS[2], ARGV[3], 'PX', ARGV[4])
return 1
"#;

const RELEASE_SEND_CLAIM_SCRIPT: &str = r#"
if redis.call('GET', KEYS[1]) ~= ARGV[1] then
    return 0
end
redis.call('DEL', KEYS[1], KEYS[2])
return 1
"#;

const OWNER_RENEW_SCRIPT: &str = r#"
if redis.call('GET', KEYS[1]) == ARGV[1] then
    redis.call('PEXPIRE', KEYS[1], ARGV[2])
    return 1
end
return 0
"#;

const OWNER_RELEASE_SCRIPT: &str = r#"
if redis.call('GET', KEYS[1]) == ARGV[1] then
    redis.call('DEL', KEYS[1])
    return 1
end
return 0
"#;

const STREAM_STATE_INSERT_SCRIPT: &str = r#"
local inserted = redis.call('SET', KEYS[1], ARGV[1], 'PX', ARGV[2], 'NX')
if inserted then
    redis.call('HSET', KEYS[2], ARGV[3], ARGV[4])
    return 1
end
return 0
"#;

const STREAM_STATE_CAS_SCRIPT: &str = r#"
if redis.call('GET', KEYS[1]) == ARGV[1] then
    redis.call('SET', KEYS[1], ARGV[2], 'PX', ARGV[3])
    redis.call('HSET', KEYS[2], ARGV[4], ARGV[5])
    return 1
end
return 0
"#;

const STREAM_SCHEDULE_DELETE_SCRIPT: &str = r#"
if redis.call('HGET', KEYS[1], ARGV[1]) == ARGV[2] then
    redis.call('HDEL', KEYS[1], ARGV[1])
    return 1
end
return 0
"#;

const PREPARE_SEQUENCE_SCRIPT: &str = r#"
if redis.call('GET', KEYS[3]) ~= ARGV[5] then
    return ''
end
redis.call('PEXPIRE', KEYS[3], ARGV[6])
local existing = redis.call('GET', KEYS[1])
if existing then
    return existing
end
if redis.call('EXISTS', KEYS[2]) == 0 then
    return false
end
local seq = redis.call('INCR', KEYS[2])
local value = cjson.encode({room_id = ARGV[1], message_id = ARGV[2], event_id = ARGV[3], room_seq = seq})
redis.call('SET', KEYS[1], value, 'PX', ARGV[4])
return value
"#;

const CACHE_MESSAGE_SCRIPT: &str = r#"
if redis.call('GET', KEYS[3]) ~= ARGV[4] then
    return 0
end
redis.call('PEXPIRE', KEYS[3], ARGV[5])
redis.call('SET', KEYS[1], ARGV[1], 'PX', ARGV[3])
redis.call('SET', KEYS[2], ARGV[2], 'PX', ARGV[3])
return 1
"#;

const PREPARE_CACHED_NEXT_SCRIPT: &str = r#"
if redis.call('GET', KEYS[3]) ~= ARGV[1] then
    return -1
end
if redis.call('EXISTS', KEYS[1]) ~= 0 or redis.call('GET', KEYS[2]) ~= ARGV[3] then
    return 0
end
redis.call('PEXPIRE', KEYS[3], ARGV[2])
redis.call('INCR', KEYS[2])
redis.call('SET', KEYS[1], ARGV[4], 'PX', ARGV[5])
redis.call('SET', KEYS[4], ARGV[6], 'PX', ARGV[8])
redis.call('SET', KEYS[5], ARGV[7], 'PX', ARGV[8])
return 1
"#;

const CLEANUP_PERSISTED_SCRIPT: &str = r#"
local function decoded(raw)
    local ok, value = pcall(cjson.decode, raw)
    if ok and type(value) == 'table' then
        return value
    end
    return nil
end
local prepare = redis.call('GET', KEYS[1])
if prepare then
    local v = decoded(prepare)
    if v and v.message_id == ARGV[3] and tonumber(v.room_seq) == tonumber(ARGV[2]) and v.room_id == ARGV[1] then
        redis.call('DEL', KEYS[1])
    end
end
local cached = redis.call('GET', KEYS[2])
if cached then
    local v = decoded(cached)
    if v and v.id == ARGV[3] and tonumber(v.room_seq) == tonumber(ARGV[2]) and v.room_id == ARGV[1] then
        redis.call('DEL', KEYS[2])
    end
end
local index = redis.call('GET', KEYS[3])
if index then
    local v = decoded(index)
    if v and tonumber(v.room_seq) == tonumber(ARGV[2]) and v.room_id == ARGV[1] then
        redis.call('DEL', KEYS[3])
    end
end
redis.call('DEL', KEYS[5])
redis.call('PEXPIRE', KEYS[4], ARGV[4])
return 1
"#;

const RECORD_TERMINAL_FAILURE_SCRIPT: &str = r#"
redis.call('SET', KEYS[1], ARGV[1], 'PX', ARGV[2])
redis.call('DEL', KEYS[2])
return 1
"#;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MessageStoreError {
    Unavailable,
    OwnerLost,
    MissingSequence,
    MissingCachedMessage,
    CorruptState,
}

impl fmt::Display for MessageStoreError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Unavailable => "message_state_unavailable",
            Self::OwnerLost => "message_owner_lost",
            Self::MissingSequence => "message_sequence_missing",
            Self::MissingCachedMessage => "message_cache_missing",
            Self::CorruptState => "message_state_corrupt",
        })
    }
}

impl std::error::Error for MessageStoreError {}

#[derive(Clone)]
pub struct MessageStore {
    client: redis::Client,
    connection: Arc<Mutex<Option<redis::aio::MultiplexedConnection>>>,
    config: MessageStoreConfig,
}

impl MessageStore {
    pub const STREAM_SCHEDULE_KEY: &'static str = "syncwave:message:stream:active";

    pub fn from_env(
        expected_user: &str,
        config: MessageStoreConfig,
    ) -> Result<Self, syncwave_platform::SafeError> {
        let raw = crate::message_config::load_redis_url_from_env(expected_user)?;
        Self::from_url(&raw, config)
    }

    pub fn from_url(
        raw: &str,
        config: MessageStoreConfig,
    ) -> Result<Self, syncwave_platform::SafeError> {
        let client = redis::Client::open(raw)
            .map_err(|_| syncwave_platform::SafeError("message_redis_configuration_failed"))?;
        Ok(Self {
            client,
            connection: Arc::new(Mutex::new(None)),
            config,
        })
    }

    pub fn config(&self) -> &MessageStoreConfig {
        &self.config
    }

    async fn connection(&self) -> Result<redis::aio::MultiplexedConnection, MessageStoreError> {
        let mut slot = self.connection.lock().await;
        if slot.is_none() {
            *slot = Some(
                self.client
                    .get_multiplexed_async_connection()
                    .await
                    .map_err(|_| MessageStoreError::Unavailable)?,
            );
        }
        Ok(slot.as_ref().ok_or(MessageStoreError::Unavailable)?.clone())
    }

    async fn invalidate(&self) {
        *self.connection.lock().await = None;
    }

    async fn query<T: FromRedisValue>(&self, command: redis::Cmd) -> Result<T, MessageStoreError> {
        let mut connection = self.connection().await?;
        let result: Result<T, RedisError> = command.query_async(&mut connection).await;
        match result {
            Ok(value) => Ok(value),
            Err(_) => {
                self.invalidate().await;
                Err(MessageStoreError::Unavailable)
            }
        }
    }

    async fn eval<T: FromRedisValue>(
        &self,
        script: &str,
        keys: &[String],
        args: &[String],
    ) -> Result<T, MessageStoreError> {
        let mut command = redis::cmd("EVAL");
        command.arg(script).arg(keys.len());
        for key in keys {
            command.arg(key);
        }
        for arg in args {
            command.arg(arg);
        }
        self.query(command).await
    }

    pub async fn ping(&self) -> Result<(), MessageStoreError> {
        let _: String = self.query(redis::cmd("PING")).await?;
        Ok(())
    }

    pub async fn get_raw(&self, key: &str) -> Result<Option<String>, MessageStoreError> {
        let mut command = redis::cmd("GET");
        command.arg(key);
        self.query(command).await
    }

    async fn mget(&self, keys: &[String]) -> Result<Vec<Option<String>>, MessageStoreError> {
        if keys.is_empty() {
            return Ok(Vec::new());
        }
        let mut command = redis::cmd("MGET");
        for key in keys {
            command.arg(key);
        }
        self.query(command).await
    }

    pub async fn set_if_absent(
        &self,
        key: &str,
        value: &str,
        ttl: Duration,
    ) -> Result<bool, MessageStoreError> {
        let mut command = redis::cmd("SET");
        command
            .arg(key)
            .arg(value)
            .arg("PX")
            .arg(ttl_ms(ttl))
            .arg("NX");
        let result: Option<String> = self.query(command).await?;
        Ok(result.is_some())
    }

    pub async fn set_ex(
        &self,
        key: &str,
        value: &str,
        ttl: Duration,
    ) -> Result<(), MessageStoreError> {
        let mut command = redis::cmd("SET");
        command.arg(key).arg(value).arg("PX").arg(ttl_ms(ttl));
        let _: String = self.query(command).await?;
        Ok(())
    }

    pub async fn set_if_absent_permanent(
        &self,
        key: &str,
        value: &str,
    ) -> Result<bool, MessageStoreError> {
        let mut command = redis::cmd("SET");
        command.arg(key).arg(value).arg("NX");
        let result: Option<String> = self.query(command).await?;
        Ok(result.is_some())
    }

    pub async fn delete_exact(&self, key: &str, expected: &str) -> Result<bool, MessageStoreError> {
        let result: i64 = self
            .eval(
                CAS_RELEASE_SCRIPT,
                &[key.to_string()],
                &[expected.to_string()],
            )
            .await?;
        Ok(result == 1)
    }

    pub async fn cas_replace(
        &self,
        key: &str,
        expected: &str,
        replacement: &str,
        ttl: Duration,
    ) -> Result<bool, MessageStoreError> {
        let result: i64 = self
            .eval(
                CAS_REPLACE_SCRIPT,
                &[key.to_string()],
                &[
                    expected.to_string(),
                    replacement.to_string(),
                    ttl_ms(ttl).to_string(),
                ],
            )
            .await?;
        Ok(result == 1)
    }

    pub async fn set_if_absent_stream_state(
        &self,
        state_key: &str,
        value: &str,
        ttl: Duration,
        schedule_field: &str,
        schedule_value: &str,
    ) -> Result<bool, MessageStoreError> {
        let result: i64 = self
            .eval(
                STREAM_STATE_INSERT_SCRIPT,
                &[state_key.to_string(), Self::STREAM_SCHEDULE_KEY.to_string()],
                &[
                    value.to_string(),
                    ttl_ms(ttl).to_string(),
                    schedule_field.to_string(),
                    schedule_value.to_string(),
                ],
            )
            .await?;
        Ok(result == 1)
    }

    pub async fn cas_replace_stream_state(
        &self,
        state_key: &str,
        expected: &str,
        replacement: &str,
        ttl: Duration,
        schedule_field: &str,
        schedule_value: &str,
    ) -> Result<bool, MessageStoreError> {
        let result: i64 = self
            .eval(
                STREAM_STATE_CAS_SCRIPT,
                &[state_key.to_string(), Self::STREAM_SCHEDULE_KEY.to_string()],
                &[
                    expected.to_string(),
                    replacement.to_string(),
                    ttl_ms(ttl).to_string(),
                    schedule_field.to_string(),
                    schedule_value.to_string(),
                ],
            )
            .await?;
        Ok(result == 1)
    }

    pub async fn stream_schedule_entries(
        &self,
    ) -> Result<Vec<(String, String)>, MessageStoreError> {
        let mut command = redis::cmd("HGETALL");
        command.arg(Self::STREAM_SCHEDULE_KEY);
        let raw: Vec<String> = self.query(command).await?;
        Ok(raw
            .chunks_exact(2)
            .map(|pair| (pair[0].clone(), pair[1].clone()))
            .collect())
    }

    pub async fn delete_stream_schedule_if_value(
        &self,
        schedule_field: &str,
        expected: &str,
    ) -> Result<bool, MessageStoreError> {
        let result: i64 = self
            .eval(
                STREAM_SCHEDULE_DELETE_SCRIPT,
                &[Self::STREAM_SCHEDULE_KEY.to_string()],
                &[schedule_field.to_string(), expected.to_string()],
            )
            .await?;
        Ok(result == 1)
    }

    // -- idempotency -------------------------------------------------------

    pub fn idempotency_key(
        room_id: SnowflakeId,
        sender_id: SnowflakeId,
        client_msg_id: &str,
    ) -> String {
        format!("syncwave:message:idem:{room_id}:{sender_id}:{client_msg_id}")
    }

    pub async fn read_idempotency(
        &self,
        key: &str,
    ) -> Result<Option<(String, IdempotencyRecord)>, MessageStoreError> {
        let Some(raw) = self.get_raw(key).await? else {
            return Ok(None);
        };
        let record: IdempotencyRecord =
            serde_json::from_str(&raw).map_err(|_| MessageStoreError::CorruptState)?;
        if record.version != 1 {
            return Err(MessageStoreError::CorruptState);
        }
        Ok(Some((raw, record)))
    }

    pub async fn write_claim_if_absent(
        &self,
        key: &str,
        record: &IdempotencyRecord,
    ) -> Result<bool, MessageStoreError> {
        let raw = serde_json::to_string(record).map_err(|_| MessageStoreError::CorruptState)?;
        self.set_if_absent(key, &raw, self.config.idempotency_ttl)
            .await
    }

    pub async fn cas_idempotency(
        &self,
        key: &str,
        expected_raw: &str,
        record: &IdempotencyRecord,
    ) -> Result<bool, MessageStoreError> {
        let raw = serde_json::to_string(record).map_err(|_| MessageStoreError::CorruptState)?;
        self.cas_replace(key, expected_raw, &raw, self.config.idempotency_ttl)
            .await
    }

    pub async fn release_idempotency(
        &self,
        key: &str,
        expected_raw: &str,
    ) -> Result<bool, MessageStoreError> {
        self.delete_exact(key, expected_raw).await
    }

    pub async fn claim_send(
        &self,
        key: &str,
        expected_raw: Option<&str>,
        record: &IdempotencyRecord,
        marker: &AcceptedMarker,
    ) -> Result<Option<String>, MessageStoreError> {
        let raw = serde_json::to_string(record).map_err(|_| MessageStoreError::CorruptState)?;
        let marker = serde_json::to_string(marker).map_err(|_| MessageStoreError::CorruptState)?;
        let acquired: i64 = self
            .eval(
                CLAIM_SEND_SCRIPT,
                &[key.to_owned(), Self::accepted_marker_key(record.message_id)],
                &[
                    expected_raw.unwrap_or_default().to_owned(),
                    raw.clone(),
                    marker,
                    ttl_ms(self.config.idempotency_ttl).to_string(),
                ],
            )
            .await?;
        Ok((acquired == 1).then_some(raw))
    }

    pub async fn release_send_claim(
        &self,
        key: &str,
        expected_raw: &str,
        message_id: SnowflakeId,
    ) -> Result<bool, MessageStoreError> {
        let released: i64 = self
            .eval(
                RELEASE_SEND_CLAIM_SCRIPT,
                &[key.to_owned(), Self::accepted_marker_key(message_id)],
                &[expected_raw.to_owned()],
            )
            .await?;
        Ok(released == 1)
    }

    pub fn failure_key(
        room_id: SnowflakeId,
        sender_id: SnowflakeId,
        client_msg_id: &str,
    ) -> String {
        format!("syncwave:message:failed:{room_id}:{sender_id}:{client_msg_id}")
    }

    /// Record a worker terminal failure before its DLQ message is acknowledged.
    /// The durable DLQ payload remains the historical failure record; this
    /// idempotency-scoped marker exposes the same terminal fact to send-status.
    /// The accepted read-through marker is removed atomically with the failure
    /// marker so a failed send no longer masquerades as pending read-through.
    pub async fn record_terminal_failure(
        &self,
        failure: &MessageFailureContext,
        failure_code: &str,
    ) -> Result<(), MessageStoreError> {
        if failure_code.is_empty()
            || failure_code.len() > 64
            || !failure_code
                .bytes()
                .all(|byte| byte.is_ascii_graphic() && !byte.is_ascii_whitespace())
        {
            return Err(MessageStoreError::CorruptState);
        }
        let record = MessageTerminalFailure {
            version: 1,
            message_id: failure.message_id,
            failure_code: failure_code.to_string(),
            failed_at: Utc::now(),
        };
        let raw = serde_json::to_string(&record).map_err(|_| MessageStoreError::CorruptState)?;
        let _: i64 = self
            .eval(
                RECORD_TERMINAL_FAILURE_SCRIPT,
                &[
                    Self::failure_key(failure.room_id, failure.sender_id, &failure.client_msg_id),
                    Self::accepted_marker_key(failure.message_id),
                ],
                &[raw, ttl_ms(self.config.idempotency_ttl).to_string()],
            )
            .await?;
        Ok(())
    }

    pub async fn terminal_failure(
        &self,
        room_id: SnowflakeId,
        sender_id: SnowflakeId,
        client_msg_id: &str,
    ) -> Result<Option<MessageTerminalFailure>, MessageStoreError> {
        let Some(raw) = self
            .get_raw(&Self::failure_key(room_id, sender_id, client_msg_id))
            .await?
        else {
            return Ok(None);
        };
        let record: MessageTerminalFailure =
            serde_json::from_str(&raw).map_err(|_| MessageStoreError::CorruptState)?;
        if record.version != 1
            || record.failure_code.is_empty()
            || record.failure_code.len() > 64
            || !record
                .failure_code
                .bytes()
                .all(|byte| byte.is_ascii_graphic() && !byte.is_ascii_whitespace())
        {
            return Err(MessageStoreError::CorruptState);
        }
        Ok(Some(record))
    }

    // -- room sequence and prepared/cached messages -----------------------

    pub fn sequence_key(room_id: SnowflakeId) -> String {
        format!("syncwave:message:room:{room_id}:seq")
    }

    pub fn room_message_key(room_id: SnowflakeId, room_seq: i64) -> String {
        format!("syncwave:message:room:{room_id}:msg:{room_seq}")
    }

    pub fn message_id_key(message_id: SnowflakeId) -> String {
        format!("syncwave:message:id:{message_id}")
    }

    pub fn prepare_key(message_id: SnowflakeId) -> String {
        format!("syncwave:message:prepare:{message_id}")
    }

    pub fn accepted_marker_key(message_id: SnowflakeId) -> String {
        format!("syncwave:message:accepted:{message_id}")
    }

    /// Written before queue publication so read-through/authorization callers
    /// can distinguish a not-yet-sequenced accepted message from an absent
    /// message. Removed only after persistence commits.
    pub async fn write_accepted_marker(
        &self,
        message_id: SnowflakeId,
        marker: &AcceptedMarker,
    ) -> Result<(), MessageStoreError> {
        let raw = serde_json::to_string(marker).map_err(|_| MessageStoreError::CorruptState)?;
        self.set_ex(
            &Self::accepted_marker_key(message_id),
            &raw,
            self.config.idempotency_ttl,
        )
        .await
    }

    pub async fn accepted_marker(
        &self,
        message_id: SnowflakeId,
    ) -> Result<Option<AcceptedMarker>, MessageStoreError> {
        let Some(raw) = self.get_raw(&Self::accepted_marker_key(message_id)).await? else {
            return Ok(None);
        };
        serde_json::from_str(&raw)
            .map(Some)
            .map_err(|_| MessageStoreError::CorruptState)
    }

    pub async fn accepted_markers(
        &self,
        ids: &[SnowflakeId],
    ) -> Result<HashMap<SnowflakeId, AcceptedMarker>, MessageStoreError> {
        if ids.is_empty() {
            return Ok(HashMap::new());
        }
        let keys: Vec<String> = ids
            .iter()
            .map(|id| Self::accepted_marker_key(*id))
            .collect();
        let values = self.mget(&keys).await?;
        let mut markers = HashMap::new();
        for (id, value) in ids.iter().zip(values.into_iter()) {
            let Some(raw) = value else {
                continue;
            };
            let marker: AcceptedMarker =
                serde_json::from_str(&raw).map_err(|_| MessageStoreError::CorruptState)?;
            markers.insert(*id, marker);
        }
        Ok(markers)
    }

    pub async fn delete_accepted_marker(
        &self,
        message_id: SnowflakeId,
    ) -> Result<(), MessageStoreError> {
        let mut command = redis::cmd("DEL");
        command.arg(Self::accepted_marker_key(message_id));
        let _: i64 = self.query(command).await?;
        Ok(())
    }

    pub async fn current_sequence(&self, room_id: SnowflakeId) -> Result<i64, MessageStoreError> {
        let key = Self::sequence_key(room_id);
        let raw = self
            .get_raw(&key)
            .await?
            .ok_or(MessageStoreError::MissingSequence)?;
        let value = raw
            .parse::<i64>()
            .map_err(|_| MessageStoreError::CorruptState)?;
        if value < 0 {
            return Err(MessageStoreError::CorruptState);
        }
        Ok(value)
    }

    pub async fn initialize_sequence(&self, room_id: SnowflakeId) -> Result<(), MessageStoreError> {
        let key = Self::sequence_key(room_id);
        if !self.set_if_absent_permanent(&key, "0").await? {
            // A new room must start at zero. An already-existing nonzero key
            // means an ID/state collision and must not silently skip sequence
            // values.
            if self.current_sequence(room_id).await? != 0 {
                return Err(MessageStoreError::CorruptState);
            }
        }
        Ok(())
    }

    /// Used by the one-shot cutover/backfill command. Existing lower sequence
    /// values are reported rather than silently repaired.
    pub async fn seed_sequence_at_least(
        &self,
        room_id: SnowflakeId,
        target: i64,
    ) -> Result<SequenceSeedOutcome, MessageStoreError> {
        if target < 0 {
            return Err(MessageStoreError::CorruptState);
        }
        let key = Self::sequence_key(room_id);
        match self.get_raw(&key).await? {
            Some(raw) => {
                let current = raw
                    .parse::<i64>()
                    .map_err(|_| MessageStoreError::CorruptState)?;
                if current < 0 {
                    return Err(MessageStoreError::CorruptState);
                }
                if current < target {
                    Ok(SequenceSeedOutcome::ExistingLower {
                        current,
                        expected: target,
                    })
                } else {
                    Ok(SequenceSeedOutcome::AlreadyAtLeast(current))
                }
            }
            None => {
                if self
                    .set_if_absent_permanent(&key, &target.to_string())
                    .await?
                {
                    Ok(SequenceSeedOutcome::Seeded(target))
                } else {
                    Ok(SequenceSeedOutcome::NeedsRetry)
                }
            }
        }
    }

    pub async fn prepare_sequence(
        &self,
        room_id: SnowflakeId,
        message_id: SnowflakeId,
        event_id: SnowflakeId,
        shard: u32,
        worker_id: &str,
    ) -> Result<SequencePreparation, MessageStoreError> {
        let prepare_key = Self::prepare_key(message_id);
        let seq_key = Self::sequence_key(room_id);
        let result: Option<String> = self
            .eval(
                PREPARE_SEQUENCE_SCRIPT,
                &[prepare_key, seq_key, owner_key(MessageStage::Seq, shard)],
                &[
                    room_id.to_string(),
                    message_id.to_string(),
                    event_id.to_string(),
                    ttl_ms(self.config.prepare_ttl).to_string(),
                    worker_id.to_string(),
                    ttl_ms(self.config.owner_ttl).to_string(),
                ],
            )
            .await?;
        let raw = result.ok_or(MessageStoreError::MissingSequence)?;
        if raw.is_empty() {
            return Err(MessageStoreError::OwnerLost);
        }
        let preparation: SequencePreparation =
            serde_json::from_str(&raw).map_err(|_| MessageStoreError::CorruptState)?;
        if preparation.room_id != room_id
            || preparation.message_id != message_id
            || preparation.event_id != event_id
            || preparation.room_seq <= 0
        {
            return Err(MessageStoreError::CorruptState);
        }
        Ok(preparation)
    }

    pub async fn has_preparation(
        &self,
        message_id: SnowflakeId,
    ) -> Result<bool, MessageStoreError> {
        Ok(self
            .get_raw(&Self::prepare_key(message_id))
            .await?
            .is_some())
    }

    pub async fn cache_message(
        &self,
        message: &CachedMessage,
        shard: u32,
        worker_id: &str,
    ) -> Result<(), MessageStoreError> {
        if message.room_seq <= 0 {
            return Err(MessageStoreError::CorruptState);
        }
        let (raw_message, raw_index) = message.redis_values()?;
        let written: i64 = self
            .eval(
                CACHE_MESSAGE_SCRIPT,
                &[
                    Self::room_message_key(message.room_id, message.room_seq),
                    Self::message_id_key(message.id),
                    owner_key(MessageStage::Seq, shard),
                ],
                &[
                    raw_message,
                    raw_index,
                    ttl_ms(self.config.cache_ttl).to_string(),
                    worker_id.to_string(),
                    ttl_ms(self.config.owner_ttl).to_string(),
                ],
            )
            .await?;
        if written == 1 {
            Ok(())
        } else {
            Err(MessageStoreError::OwnerLost)
        }
    }

    pub async fn prepare_cached_next(
        &self,
        message: &CachedMessage,
        event_id: SnowflakeId,
        shard: u32,
        worker_id: &str,
    ) -> Result<bool, MessageStoreError> {
        if message.room_seq <= 0 {
            return Err(MessageStoreError::CorruptState);
        }
        let preparation = SequencePreparation {
            room_id: message.room_id,
            message_id: message.id,
            event_id,
            room_seq: message.room_seq,
        };
        let raw_preparation =
            serde_json::to_string(&preparation).map_err(|_| MessageStoreError::CorruptState)?;
        let (raw_message, raw_index) = message.redis_values()?;
        let result: i64 = self
            .eval(
                PREPARE_CACHED_NEXT_SCRIPT,
                &[
                    Self::prepare_key(message.id),
                    Self::sequence_key(message.room_id),
                    owner_key(MessageStage::Seq, shard),
                    Self::room_message_key(message.room_id, message.room_seq),
                    Self::message_id_key(message.id),
                ],
                &[
                    worker_id.to_owned(),
                    ttl_ms(self.config.owner_ttl).to_string(),
                    (message.room_seq - 1).to_string(),
                    raw_preparation,
                    ttl_ms(self.config.prepare_ttl).to_string(),
                    raw_message,
                    raw_index,
                    ttl_ms(self.config.cache_ttl).to_string(),
                ],
            )
            .await?;
        match result {
            1 => Ok(true),
            0 => Ok(false),
            -1 => Err(MessageStoreError::OwnerLost),
            _ => Err(MessageStoreError::CorruptState),
        }
    }

    pub async fn cached_message(
        &self,
        room_id: SnowflakeId,
        room_seq: i64,
    ) -> Result<Option<CachedMessage>, MessageStoreError> {
        let key = Self::room_message_key(room_id, room_seq);
        let Some(raw) = self.get_raw(&key).await? else {
            return Ok(None);
        };
        let message: CachedMessage =
            serde_json::from_str(&raw).map_err(|_| MessageStoreError::CorruptState)?;
        if message.room_id != room_id || message.room_seq != room_seq {
            return Err(MessageStoreError::CorruptState);
        }
        Ok(Some(message))
    }

    /// Cache read by message id. A missing index/cache is a miss; a malformed
    /// or inconsistent index/cache is a hard consistency error.
    pub async fn cached_message_by_id(
        &self,
        message_id: SnowflakeId,
    ) -> Result<Option<CachedMessage>, MessageStoreError> {
        let index_key = Self::message_id_key(message_id);
        let Some(raw_index) = self.get_raw(&index_key).await? else {
            return Ok(None);
        };
        let index: CachedMessageIndex =
            serde_json::from_str(&raw_index).map_err(|_| MessageStoreError::CorruptState)?;
        let Some(raw_message) = self
            .get_raw(&Self::room_message_key(index.room_id, index.room_seq))
            .await?
        else {
            // The id index is not authoritative; a missing short-lived cache
            // entry is treated as a read-through miss.
            return Ok(None);
        };
        let message: CachedMessage =
            serde_json::from_str(&raw_message).map_err(|_| MessageStoreError::CorruptState)?;
        if message.id != message_id
            || message.room_id != index.room_id
            || message.room_seq != index.room_seq
        {
            return Err(MessageStoreError::CorruptState);
        }
        Ok(Some(message))
    }

    /// Batch read by message id: one MGET for id indexes and one MGET for the
    /// cached message bodies. Missing indexes/bodies are cache misses; corrupt
    /// or inconsistent entries are consistency errors.
    pub async fn cached_messages_by_ids(
        &self,
        ids: &[SnowflakeId],
    ) -> Result<HashMap<SnowflakeId, CachedMessage>, MessageStoreError> {
        if ids.is_empty() {
            return Ok(HashMap::new());
        }
        let index_keys: Vec<String> = ids.iter().map(|id| Self::message_id_key(*id)).collect();
        let index_values = self.mget(&index_keys).await?;
        let mut lookups = Vec::new();
        for (id, value) in ids.iter().zip(index_values.into_iter()) {
            let Some(raw) = value else {
                continue;
            };
            let index: CachedMessageIndex =
                serde_json::from_str(&raw).map_err(|_| MessageStoreError::CorruptState)?;
            lookups.push((*id, index));
        }
        if lookups.is_empty() {
            return Ok(HashMap::new());
        }
        let message_keys: Vec<String> = lookups
            .iter()
            .map(|(_, index)| Self::room_message_key(index.room_id, index.room_seq))
            .collect();
        let message_values = self.mget(&message_keys).await?;
        let mut messages = HashMap::new();
        for ((id, index), value) in lookups.into_iter().zip(message_values.into_iter()) {
            let Some(raw) = value else {
                continue;
            };
            let message: CachedMessage =
                serde_json::from_str(&raw).map_err(|_| MessageStoreError::CorruptState)?;
            if message.id != id
                || message.room_id != index.room_id
                || message.room_seq != index.room_seq
            {
                return Err(MessageStoreError::CorruptState);
            }
            messages.insert(id, message);
        }
        Ok(messages)
    }

    /// Fetch every present cached message in an inclusive room sequence range.
    /// Callers must bound the range so this cannot become an unbounded read.
    pub async fn cached_messages_in_range(
        &self,
        room_id: SnowflakeId,
        start_inclusive: i64,
        end_inclusive: i64,
    ) -> Result<Vec<CachedMessage>, MessageStoreError> {
        if start_inclusive > end_inclusive {
            return Ok(Vec::new());
        }
        let keys: Vec<String> = (start_inclusive..=end_inclusive)
            .map(|seq| Self::room_message_key(room_id, seq))
            .collect();
        let values = self.mget(&keys).await?;
        let mut messages = Vec::new();
        for (offset, value) in values.into_iter().enumerate() {
            let raw = value.ok_or(MessageStoreError::MissingCachedMessage)?;
            let message: CachedMessage =
                serde_json::from_str(&raw).map_err(|_| MessageStoreError::CorruptState)?;
            let expected_seq = start_inclusive + offset as i64;
            if message.room_id != room_id || message.room_seq != expected_seq {
                return Err(MessageStoreError::CorruptState);
            }
            messages.push(message);
        }
        Ok(messages)
    }

    pub async fn cleanup_after_persisted(
        &self,
        room_id: SnowflakeId,
        room_seq: i64,
        message_id: SnowflakeId,
        idempotency_key: &str,
    ) -> Result<(), MessageStoreError> {
        let _: i64 = self
            .eval(
                CLEANUP_PERSISTED_SCRIPT,
                &[
                    Self::prepare_key(message_id),
                    Self::room_message_key(room_id, room_seq),
                    Self::message_id_key(message_id),
                    idempotency_key.to_string(),
                    Self::accepted_marker_key(message_id),
                ],
                &[
                    room_id.to_string(),
                    room_seq.to_string(),
                    message_id.to_string(),
                    ttl_ms(self.config.persisted_idempotency_ttl).to_string(),
                ],
            )
            .await?;
        Ok(())
    }

    // -- shard ownership ---------------------------------------------------

    pub async fn acquire_owner(
        &self,
        stage: MessageStage,
        shard: u32,
        owner: &str,
    ) -> Result<bool, MessageStoreError> {
        let key = owner_key(stage, shard);
        self.set_if_absent(&key, owner, self.config.owner_ttl).await
    }

    pub async fn renew_owner(
        &self,
        stage: MessageStage,
        shard: u32,
        owner: &str,
    ) -> Result<bool, MessageStoreError> {
        let key = owner_key(stage, shard);
        let result: i64 = self
            .eval(
                OWNER_RENEW_SCRIPT,
                &[key],
                &[owner.to_string(), ttl_ms(self.config.owner_ttl).to_string()],
            )
            .await?;
        Ok(result == 1)
    }

    pub async fn release_owner(
        &self,
        stage: MessageStage,
        shard: u32,
        owner: &str,
    ) -> Result<bool, MessageStoreError> {
        let key = owner_key(stage, shard);
        let result: i64 = self
            .eval(OWNER_RELEASE_SCRIPT, &[key], &[owner.to_string()])
            .await?;
        Ok(result == 1)
    }
}

fn ttl_ms(ttl: Duration) -> u64 {
    u64::try_from(ttl.as_millis()).unwrap_or(u64::MAX)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IdempotencyRecord {
    pub version: u8,
    pub state: IdempotencyState,
    pub request_fingerprint_version: u8,
    pub request_hash: String,
    #[serde(default)]
    pub notification_policy_hash: Option<String>,
    pub message_id: SnowflakeId,
    pub event_id: SnowflakeId,
    pub created_at: DateTime<Utc>,
    pub claim_token: String,
    pub claim_until_ms: i64,
    pub room_acl_version: Option<i64>,
    pub sender_membership_epoch: Option<i64>,
    #[serde(default)]
    pub private_chat: Option<bool>,
    pub accepted_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AcceptedMarker {
    pub room_id: SnowflakeId,
    pub sender_id: SnowflakeId,
    pub client_msg_id: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone)]
pub struct MessageFailureContext {
    pub message_id: SnowflakeId,
    pub room_id: SnowflakeId,
    pub sender_id: SnowflakeId,
    pub client_msg_id: String,
}

impl MessageFailureContext {
    pub fn new(
        message_id: SnowflakeId,
        room_id: SnowflakeId,
        sender_id: SnowflakeId,
        client_msg_id: &str,
    ) -> Self {
        Self {
            message_id,
            room_id,
            sender_id,
            client_msg_id: client_msg_id.to_string(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MessageTerminalFailure {
    pub version: u8,
    pub message_id: SnowflakeId,
    pub failure_code: String,
    pub failed_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IdempotencyState {
    Claimed,
    Ready,
    Accepted,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SequencePreparation {
    pub room_id: SnowflakeId,
    pub message_id: SnowflakeId,
    pub event_id: SnowflakeId,
    pub room_seq: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CachedMessage {
    pub id: SnowflakeId,
    pub room_id: SnowflakeId,
    pub room_seq: i64,
    pub sender_id: SnowflakeId,
    pub client_msg_id: String,
    pub content_type: String,
    pub content: String,
    pub version: i32,
    pub recalled_at: Option<DateTime<Utc>>,
    pub recalled_by: Option<SnowflakeId>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl CachedMessage {
    fn redis_values(&self) -> Result<(String, String), MessageStoreError> {
        let index = CachedMessageIndex {
            room_id: self.room_id,
            room_seq: self.room_seq,
        };
        Ok((
            serde_json::to_string(self).map_err(|_| MessageStoreError::CorruptState)?,
            serde_json::to_string(&index).map_err(|_| MessageStoreError::CorruptState)?,
        ))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CachedMessageIndex {
    room_id: SnowflakeId,
    room_seq: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SequenceSeedOutcome {
    Seeded(i64),
    AlreadyAtLeast(i64),
    ExistingLower { current: i64, expected: i64 },
    NeedsRetry,
}

#[cfg(all(test, feature = "integration"))]
mod send_claim_integration {
    use super::*;
    use syncwave_platform::id::{random_correlation_id, IdGenerator, IdNamespace};

    #[tokio::test]
    async fn real_cached_sequence_checks_owner_and_reuses_prepared_message() {
        let store =
            MessageStore::from_env("collaboration", MessageStoreConfig::from_env().unwrap())
                .expect("real Redis fixture");
        let ids = IdGenerator::new(IdNamespace::Test, 6402).unwrap();
        let time = Utc::now();
        let room_id = ids.next().unwrap();
        let mut message = CachedMessage {
            id: ids.next().unwrap(),
            room_id,
            room_seq: 2,
            sender_id: ids.next().unwrap(),
            client_msg_id: random_correlation_id(),
            content_type: "text/plain".into(),
            content: "original synthetic cached text".into(),
            version: 1,
            recalled_at: None,
            recalled_by: None,
            created_at: time,
            updated_at: time,
        };
        let event_id = ids.next().unwrap();
        let owner = random_correlation_id();
        let shard = 901;
        store.initialize_sequence(room_id).await.unwrap();
        assert!(store
            .acquire_owner(MessageStage::Seq, shard, &owner)
            .await
            .unwrap());
        assert!(!store
            .prepare_cached_next(&message, event_id, shard, &owner)
            .await
            .unwrap());
        assert_eq!(store.current_sequence(room_id).await.unwrap(), 0);
        assert!(!store.has_preparation(message.id).await.unwrap());

        message.room_seq = 1;
        assert_eq!(
            store
                .prepare_cached_next(&message, event_id, shard, "displaced")
                .await
                .unwrap_err(),
            MessageStoreError::OwnerLost,
        );
        assert!(store
            .prepare_cached_next(&message, event_id, shard, &owner)
            .await
            .unwrap());
        assert_eq!(store.current_sequence(room_id).await.unwrap(), 1);
        let recovered = store
            .prepare_sequence(room_id, message.id, event_id, shard, &owner)
            .await
            .unwrap();
        assert_eq!(recovered.room_seq, 1);
        message.room_seq = 2;
        message.content = "an attempted overwrite".into();
        assert!(!store
            .prepare_cached_next(&message, event_id, shard, &owner)
            .await
            .unwrap());
        assert_eq!(store.current_sequence(room_id).await.unwrap(), 1);
        assert_eq!(
            store
                .cached_message_by_id(message.id)
                .await
                .unwrap()
                .unwrap()
                .content,
            "original synthetic cached text",
        );
        assert!(store
            .release_owner(MessageStage::Seq, shard, &owner)
            .await
            .unwrap());
        assert!(store
            .delete_exact(&MessageStore::sequence_key(room_id), "1")
            .await
            .unwrap());
    }

    #[tokio::test]
    async fn real_send_claim_keeps_the_marker_owned_by_the_current_claim() {
        let store =
            MessageStore::from_env("collaboration", MessageStoreConfig::from_env().unwrap())
                .expect("real Redis fixture");
        let ids = IdGenerator::new(IdNamespace::Test, 6401).unwrap();
        let marker = AcceptedMarker {
            room_id: ids.next().unwrap(),
            sender_id: ids.next().unwrap(),
            client_msg_id: random_correlation_id(),
            created_at: Utc::now(),
        };
        let key =
            MessageStore::idempotency_key(marker.room_id, marker.sender_id, &marker.client_msg_id);
        let mut claim = IdempotencyRecord {
            version: 1,
            state: IdempotencyState::Claimed,
            request_fingerprint_version: 2,
            request_hash: "00".repeat(32),
            notification_policy_hash: None,
            message_id: ids.next().unwrap(),
            event_id: ids.next().unwrap(),
            created_at: marker.created_at,
            claim_token: random_correlation_id(),
            claim_until_ms: Utc::now().timestamp_millis() - 1,
            room_acl_version: None,
            sender_membership_epoch: None,
            private_chat: None,
            accepted_at: None,
        };
        let original = store
            .claim_send(&key, None, &claim, &marker)
            .await
            .unwrap()
            .unwrap();
        let mut competing = claim.clone();
        competing.message_id = ids.next().unwrap();
        assert!(store
            .claim_send(&key, None, &competing, &marker)
            .await
            .unwrap()
            .is_none());
        assert!(store
            .accepted_marker(competing.message_id)
            .await
            .unwrap()
            .is_none());

        claim.claim_token = random_correlation_id();
        claim.claim_until_ms = Utc::now().timestamp_millis() + 10_000;
        let renewed = store
            .claim_send(&key, Some(&original), &claim, &marker)
            .await
            .unwrap()
            .unwrap();
        assert!(!store
            .release_send_claim(&key, &original, claim.message_id)
            .await
            .unwrap());
        assert_eq!(
            store.read_idempotency(&key).await.unwrap().unwrap().0,
            renewed
        );
        assert_eq!(
            store
                .accepted_marker(claim.message_id)
                .await
                .unwrap()
                .unwrap()
                .client_msg_id,
            marker.client_msg_id,
        );
        assert!(store
            .release_send_claim(&key, &renewed, claim.message_id)
            .await
            .unwrap());
        assert!(store.read_idempotency(&key).await.unwrap().is_none());
        assert!(store
            .accepted_marker(claim.message_id)
            .await
            .unwrap()
            .is_none());
    }
}
