use crate::{config::valid_id, presence::valid_platform};
use futures_util::{stream, StreamExt};
use std::{collections::HashSet, future::Future, pin::Pin, sync::Arc, time::Duration};
use syncwave_platform::{health::Dependencies, id::SnowflakeId, SafeError};

pub(crate) type LeaseFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;
pub(crate) const REDIS_LEASE_BATCH: usize = 512;

// One key and one atomic operation across gateways. An expiry of zero means
// removal, which must not alter the TTL of the remaining devices' index.
pub(crate) const USER_INDEX_MUTATION: &str = r#"
local raw = redis.call('GET', KEYS[1])
local ttl = tonumber(ARGV[2])
if ttl == 0 and not raw then return 0 end
if raw and not string.match(raw, '^%[') then return redis.error_reply('invalid realtime user index') end
local members = raw and cjson.decode(raw) or {}
local found = false
local next = {}
for _, member in ipairs(members) do
    if type(member) ~= 'string' then return redis.error_reply('invalid realtime user index') end
    if member == ARGV[1] then
        found = true
    else
        next[#next + 1] = member
    end
end
if ttl > 0 then
    next[#next + 1] = ARGV[1]
    redis.call('SET', KEYS[1], cjson.encode(next), 'EX', ttl)
elseif found then
    if #next == 0 then
        redis.call('DEL', KEYS[1])
    else
        redis.call('SET', KEYS[1], cjson.encode(next), 'KEEPTTL')
    end
end
return 1
"#;

/// Read-side Redis operations needed to resolve online leases. Implemented by
/// the platform business Redis for the Gateway/Router and by the dedicated
/// `realtime-push` worker credential. Both read the exact same key families so
/// connection leases remain one source of online truth.
pub(crate) trait LeaseRead: Send + Sync {
    fn remove_user_member<'a>(
        &'a self,
        key: &'a str,
        member: &'a str,
    ) -> LeaseFuture<'a, Result<(), SafeError>>;

    fn user_members<'a>(
        &'a self,
        keys: &'a [String],
    ) -> LeaseFuture<'a, Result<Vec<Vec<String>>, SafeError>>;

    fn lease_values<'a>(
        &'a self,
        keys: &'a [String],
    ) -> LeaseFuture<'a, Result<Vec<Option<Vec<u8>>>, SafeError>>;

    fn prefetch_leases<'a>(
        &'a self,
        _user_keys: &'a [String],
        _lease_keys: &'a [String],
    ) -> LeaseFuture<'a, Result<Option<LeasePrefetch>, SafeError>> {
        Box::pin(async { Ok(None) })
    }
}

pub(crate) struct LeasePrefetch {
    pub user_members: Vec<Vec<String>>,
    pub lease_values: Vec<Option<Vec<u8>>>,
}

pub(crate) fn decode_user_indexes(
    values: Vec<Option<String>>,
) -> Result<Vec<Vec<String>>, SafeError> {
    values
        .into_iter()
        .map(|entry| match entry {
            None => Ok(Vec::new()),
            Some(raw) if raw.starts_with('[') => {
                serde_json::from_str(&raw).map_err(|_| SafeError("realtime_user_index_invalid"))
            }
            Some(_) => Err(SafeError("realtime_user_index_invalid")),
        })
        .collect()
}

impl LeaseRead for Dependencies {
    fn user_members<'a>(
        &'a self,
        keys: &'a [String],
    ) -> LeaseFuture<'a, Result<Vec<Vec<String>>, SafeError>> {
        Box::pin(async move {
            let mut members = Vec::with_capacity(keys.len());
            for batch in keys.chunks(REDIS_LEASE_BATCH) {
                let response = self.redis_business_mget(batch).await?;
                if response.len() != batch.len() {
                    return Err(SafeError("realtime_lease_incomplete_batch"));
                }
                members.extend(decode_user_indexes(response)?);
            }
            Ok(members)
        })
    }

    fn lease_values<'a>(
        &'a self,
        keys: &'a [String],
    ) -> LeaseFuture<'a, Result<Vec<Option<Vec<u8>>>, SafeError>> {
        Box::pin(async move {
            let mut values = Vec::with_capacity(keys.len());
            for batch in keys.chunks(REDIS_LEASE_BATCH) {
                let response = self.redis_business_mget(batch).await?;
                if response.len() != batch.len() {
                    return Err(SafeError("realtime_lease_incomplete_batch"));
                }
                values.extend(response);
            }
            Ok(values)
        })
    }

    fn remove_user_member<'a>(
        &'a self,
        key: &'a str,
        member: &'a str,
    ) -> LeaseFuture<'a, Result<(), SafeError>> {
        Box::pin(async move {
            self.redis_business_eval_single(USER_INDEX_MUTATION, key, &[member, "0"])
                .await?;
            Ok(())
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConnectionLease {
    pub connection_id: SnowflakeId,
    pub user_id: SnowflakeId,
    pub device_id: SnowflakeId,
    pub session_id: SnowflakeId,
    pub node_id: String,
    pub node_generation: SnowflakeId,
    pub platform: String,
    pub background: bool,
}

const LEASE_HEADER_BYTES: usize = 43;

impl ConnectionLease {
    fn encode(&self) -> Result<Vec<u8>, SafeError> {
        if !valid_id(&self.node_id) || !valid_platform(&self.platform) {
            return Err(SafeError("realtime_lease_encoding_failed"));
        }
        let mut value =
            Vec::with_capacity(LEASE_HEADER_BYTES + self.node_id.len() + self.platform.len());
        for id in [
            self.connection_id,
            self.user_id,
            self.device_id,
            self.session_id,
            self.node_generation,
        ] {
            value.extend_from_slice(&id.get().to_be_bytes());
        }
        value.extend_from_slice(&[
            u8::from(self.background),
            self.node_id.len() as u8,
            self.platform.len() as u8,
        ]);
        value.extend_from_slice(self.node_id.as_bytes());
        value.extend_from_slice(self.platform.as_bytes());
        Ok(value)
    }

    fn decode(value: &[u8]) -> Option<Self> {
        let (header, strings) = value.split_at_checked(LEASE_HEADER_BYTES)?;
        let (node, platform) = strings.split_at_checked(usize::from(header[41]))?;
        if platform.len() != usize::from(header[42]) || header[40] > 1 {
            return None;
        }
        let node = std::str::from_utf8(node).ok()?;
        let platform = std::str::from_utf8(platform).ok()?;
        if !valid_id(node) || !valid_platform(platform) {
            return None;
        }
        let read_id = |offset: usize| {
            let bytes = header[offset..offset + 8].try_into().ok()?;
            SnowflakeId::from_raw(i64::from_be_bytes(bytes)).ok()
        };
        Some(Self {
            connection_id: read_id(0)?,
            user_id: read_id(8)?,
            device_id: read_id(16)?,
            session_id: read_id(24)?,
            node_generation: read_id(32)?,
            background: header[40] == 1,
            node_id: node.to_owned(),
            platform: platform.to_owned(),
        })
    }
}

fn seconds(ttl: Duration) -> u64 {
    (ttl.as_millis().saturating_add(999) / 1_000).max(1) as u64
}

pub struct LeaseStore {
    deps: Arc<Dependencies>,
}

impl LeaseStore {
    pub fn new(deps: Arc<Dependencies>) -> Self {
        Self { deps }
    }

    pub(crate) fn lease_key(connection_id: SnowflakeId) -> String {
        format!("syncwave:realtime:lease:{connection_id}")
    }

    pub(crate) fn user_key(user_id: SnowflakeId) -> String {
        format!("syncwave:realtime:user:{user_id}:leases")
    }

    fn node_key(node_id: &str) -> String {
        format!("syncwave:realtime:node:{node_id}:connections")
    }

    async fn write_lease(&self, lease: &ConnectionLease, ttl: Duration) -> Result<(), SafeError> {
        let value = lease.encode()?;
        let ttl_seconds = seconds(ttl);
        let index_ttl = ttl_seconds.saturating_mul(2).max(2);
        self.deps
            .redis_business_set_ex(&Self::lease_key(lease.connection_id), &value, ttl_seconds)
            .await?;
        self.deps
            .redis_business_eval_single(
                USER_INDEX_MUTATION,
                &Self::user_key(lease.user_id),
                &[&lease.connection_id.to_string(), &index_ttl.to_string()],
            )
            .await?;
        self.deps
            .redis_business_sadd(
                &Self::node_key(&lease.node_id),
                &lease.connection_id.to_string(),
            )
            .await?;
        self.deps
            .redis_business_expire(&Self::node_key(&lease.node_id), index_ttl)
            .await?;
        Ok(())
    }

    pub async fn establish(&self, lease: &ConnectionLease, ttl: Duration) -> Result<(), SafeError> {
        if let Err(error) = self.write_lease(lease, ttl).await {
            let _ = self.remove(lease).await;
            return Err(error);
        }
        Ok(())
    }

    pub async fn renew(&self, lease: &ConnectionLease, ttl: Duration) -> Result<(), SafeError> {
        self.write_lease(lease, ttl).await
    }

    pub async fn remove(&self, lease: &ConnectionLease) -> Result<(), SafeError> {
        let _ = self
            .deps
            .redis_business_del(&Self::lease_key(lease.connection_id))
            .await;
        let _ = self
            .deps
            .remove_user_member(
                &Self::user_key(lease.user_id),
                &lease.connection_id.to_string(),
            )
            .await;
        let _ = self
            .deps
            .redis_business_srem(
                &Self::node_key(&lease.node_id),
                &lease.connection_id.to_string(),
            )
            .await;
        Ok(())
    }

    /// Startup cleanup is restricted to this node's index and older
    /// generations. It never scans or deletes another node's presence.
    pub async fn cleanup_node(
        &self,
        node_id: &str,
        generation: SnowflakeId,
    ) -> Result<(), SafeError> {
        let key = Self::node_key(node_id);
        let members = self.deps.redis_business_smembers(&key).await?;
        for member in members {
            let Ok(connection_id) = member.parse::<SnowflakeId>() else {
                continue;
            };
            let lease_key = Self::lease_key(connection_id);
            let parsed = self
                .deps
                .redis_business_get(&lease_key)
                .await?
                .and_then(|value| ConnectionLease::decode(&value));
            if let Some(lease) = parsed {
                if lease.connection_id == connection_id
                    && lease.node_id == node_id
                    && lease.node_generation != generation
                {
                    let _ = self.deps.redis_business_del(&lease_key).await;
                    let _ = self
                        .deps
                        .remove_user_member(&Self::user_key(lease.user_id), &member)
                        .await;
                }
            } else {
                let _ = self.deps.redis_business_del(&lease_key).await;
            }
        }
        let _ = self.deps.redis_business_del(&key).await;
        Ok(())
    }

    pub async fn load_targets(
        &self,
        user_ids: &[SnowflakeId],
    ) -> Result<Vec<ConnectionLease>, SafeError> {
        load_targets_with(self.deps.as_ref(), user_ids, None).await
    }

    pub async fn load_presence(
        &self,
        user_ids: &[SnowflakeId],
    ) -> Result<Vec<crate::presence::PresenceStatus>, SafeError> {
        let targets = self.load_targets(user_ids).await?;
        Ok(crate::presence::aggregate_presence(&targets, user_ids))
    }
}

const LEASE_LOOKUP_CONCURRENCY: usize = 32;

/// Resolves online connection leases for the given users using bounded Redis
/// reads. Any Redis failure aborts the whole resolution so no
/// caller can publish to a partially resolved target set; malformed/stale index
/// entries are removed best-effort and never become targets.
pub(crate) async fn load_targets_with<R: LeaseRead + ?Sized>(
    reader: &R,
    user_ids: &[SnowflakeId],
    last_connections: Option<&mut Vec<SnowflakeId>>,
) -> Result<Vec<ConnectionLease>, SafeError> {
    let mut seen_users = HashSet::new();
    let unique_users: Vec<SnowflakeId> = user_ids
        .iter()
        .copied()
        .filter(|user_id| seen_users.insert(*user_id))
        .collect();

    let user_keys: Vec<_> = unique_users
        .iter()
        .copied()
        .map(LeaseStore::user_key)
        .collect();
    let prefetch = if let Some(previous) = last_connections.as_ref().filter(|ids| !ids.is_empty()) {
        let keys: Vec<_> = previous
            .iter()
            .copied()
            .map(LeaseStore::lease_key)
            .collect();
        reader.prefetch_leases(&user_keys, &keys).await?
    } else {
        None
    };
    let (user_results, prefetched_values) = match prefetch {
        Some(data) => (data.user_members, Some(data.lease_values)),
        None => (reader.user_members(&user_keys).await?, None),
    };
    if user_keys.len() != user_results.len() {
        return Err(SafeError("realtime_lease_incomplete_batch"));
    }

    let mut member_pairs: Vec<(SnowflakeId, SnowflakeId)> = Vec::new();
    let mut stale_members: Vec<(SnowflakeId, String)> = Vec::new();
    for (user_id, members) in unique_users.into_iter().zip(user_results) {
        for member in members {
            match member.parse::<SnowflakeId>() {
                Ok(connection_id) => member_pairs.push((user_id, connection_id)),
                Err(_) => stale_members.push((user_id, member)),
            }
        }
    }

    let current_order_matches = last_connections.as_ref().is_some_and(|previous| {
        previous
            .iter()
            .copied()
            .eq(member_pairs.iter().map(|(_, connection_id)| *connection_id))
    });
    let lease_results = match (prefetched_values, current_order_matches) {
        (Some(values), true) => values,
        _ => {
            let keys: Vec<_> = member_pairs
                .iter()
                .map(|(_, connection_id)| LeaseStore::lease_key(*connection_id))
                .collect();
            reader.lease_values(&keys).await?
        }
    };
    if member_pairs.len() != lease_results.len() {
        return Err(SafeError("realtime_lease_incomplete_batch"));
    }
    if let Some(previous) = last_connections {
        previous.clear();
        if member_pairs.len() <= REDIS_LEASE_BATCH {
            previous.extend(member_pairs.iter().map(|(_, connection_id)| *connection_id));
        }
    }

    let mut targets = Vec::new();
    for ((user_id, connection_id), raw) in member_pairs.into_iter().zip(lease_results) {
        let Some(raw) = raw else {
            stale_members.push((user_id, connection_id.to_string()));
            continue;
        };
        let Some(lease) = ConnectionLease::decode(&raw) else {
            stale_members.push((user_id, connection_id.to_string()));
            continue;
        };
        if lease.user_id != user_id || lease.connection_id != connection_id {
            continue;
        }
        targets.push(lease);
    }

    // Best-effort cleanup of stale index entries; failures never fail lookup.
    let _ = stream::iter(stale_members)
        .map(|(user_id, member)| async move {
            let _ = reader
                .remove_user_member(&LeaseStore::user_key(user_id), &member)
                .await;
        })
        .buffer_unordered(LEASE_LOOKUP_CONCURRENCY)
        .collect::<Vec<()>>()
        .await;

    targets.sort_unstable_by(|left, right| {
        left.node_id
            .cmp(&right.node_id)
            .then_with(|| left.connection_id.cmp(&right.connection_id))
    });
    targets.dedup_by_key(|lease| lease.connection_id);
    Ok(targets)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(raw: i64) -> SnowflakeId {
        SnowflakeId::from_raw(raw).expect("positive snowflake id")
    }

    fn lease() -> ConnectionLease {
        ConnectionLease {
            connection_id: id(9_223_372_036_854_775_001),
            user_id: id(9_007_199_254_740_993),
            device_id: id(9_007_199_254_740_995),
            session_id: id(9_007_199_254_740_997),
            node_id: "node-a".into(),
            node_generation: id(9_223_372_036_854_775_002),
            platform: "win32".into(),
            background: false,
        }
    }

    #[test]
    fn lease_payload_preserves_exact_fields_and_byte_order() {
        let lease = ConnectionLease {
            background: true,
            ..lease()
        };
        let value = lease.encode().expect("lease encoding");
        assert_eq!(&value[0..8], &lease.connection_id.get().to_be_bytes());
        assert_eq!(&value[8..16], &lease.user_id.get().to_be_bytes());
        assert_eq!(&value[16..24], &lease.device_id.get().to_be_bytes());
        assert_eq!(&value[24..32], &lease.session_id.get().to_be_bytes());
        assert_eq!(&value[32..40], &lease.node_generation.get().to_be_bytes());
        assert_eq!(&value[40..], b"\x01\x06\x05node-awin32");
        assert_eq!(ConnectionLease::decode(&value), Some(lease));
    }

    #[test]
    fn lease_payload_rejects_malformed_records() {
        let value = lease().encode().unwrap();
        for end in 0..value.len() {
            assert!(ConnectionLease::decode(&value[..end]).is_none());
        }
        let mut trailing = value.clone();
        trailing.push(0);
        assert!(ConnectionLease::decode(&trailing).is_none());
        for (offset, byte) in [(0, 128), (40, 2), (41, 255), (42, 0), (43, b'.'), (49, 255)] {
            let mut malformed = value.clone();
            malformed[offset] = byte;
            assert!(
                ConnectionLease::decode(&malformed).is_none(),
                "offset {offset}"
            );
        }
        for offset in [0, 8, 16, 24, 32] {
            let mut malformed = value.clone();
            malformed[offset..offset + 8].fill(0);
            assert!(
                ConnectionLease::decode(&malformed).is_none(),
                "offset {offset}"
            );
        }
        let boundary = ConnectionLease {
            node_id: "x".repeat(64),
            platform: "😀".repeat(32),
            ..lease()
        };
        let encoded = boundary.encode().unwrap();
        assert_eq!(ConnectionLease::decode(&encoded), Some(boundary));
        for platform in [String::new(), "x".repeat(33), "😀".repeat(33)] {
            assert!(ConnectionLease {
                platform,
                ..lease()
            }
            .encode()
            .is_err());
        }
        assert!(ConnectionLease {
            node_id: "x".repeat(65),
            ..lease()
        }
        .encode()
        .is_err());
        let mut overlong = value[..49].to_vec();
        overlong[42] = 33;
        overlong.extend_from_slice(&[b'x'; 33]);
        assert!(ConnectionLease::decode(&overlong).is_none());
    }

    #[test]
    fn redis_keys_use_decimal_snowflake_ids() {
        let lease = lease();
        assert_eq!(
            LeaseStore::lease_key(lease.connection_id),
            format!("syncwave:realtime:lease:{}", lease.connection_id.get())
        );
        assert_eq!(
            LeaseStore::user_key(lease.user_id),
            format!("syncwave:realtime:user:{}:leases", lease.user_id.get())
        );
        assert!(!LeaseStore::lease_key(lease.connection_id).contains('-'));
    }

    #[derive(Default)]
    struct FakeLeaseReader {
        users: std::collections::HashMap<String, Vec<String>>,
        leases: std::collections::HashMap<String, Vec<u8>>,
        removed: std::sync::Mutex<Vec<(String, String)>>,
        fail: bool,
    }

    impl LeaseRead for FakeLeaseReader {
        fn user_members<'a>(
            &'a self,
            keys: &'a [String],
        ) -> LeaseFuture<'a, Result<Vec<Vec<String>>, SafeError>> {
            Box::pin(async move {
                if self.fail {
                    return Err(SafeError("test_redis_down"));
                }
                Ok(keys
                    .iter()
                    .map(|key| self.users.get(key).cloned().unwrap_or_default())
                    .collect())
            })
        }

        fn lease_values<'a>(
            &'a self,
            keys: &'a [String],
        ) -> LeaseFuture<'a, Result<Vec<Option<Vec<u8>>>, SafeError>> {
            Box::pin(async move {
                if self.fail {
                    return Err(SafeError("test_redis_down"));
                }
                Ok(keys
                    .iter()
                    .map(|key| self.leases.get(key).cloned())
                    .collect())
            })
        }

        fn remove_user_member<'a>(
            &'a self,
            key: &'a str,
            member: &'a str,
        ) -> LeaseFuture<'a, Result<(), SafeError>> {
            Box::pin(async move {
                self.removed
                    .lock()
                    .expect("removed lock")
                    .push((key.to_string(), member.to_string()));
                Ok(())
            })
        }
    }

    #[test]
    fn string_indexes_decode_in_mget_order_and_reject_invalid_shapes() {
        let indexes = decode_user_indexes(vec![
            Some(r#"["9223372036854775001","9007199254740995"]"#.into()),
            None,
            Some(r#"["9007199254740997"]"#.into()),
        ])
        .expect("indexes");
        assert_eq!(indexes[0], ["9223372036854775001", "9007199254740995"]);
        assert!(indexes[1].is_empty());
        assert_eq!(indexes[2], ["9007199254740997"]);
        assert!(decode_user_indexes(vec![Some("{}".into())]).is_err());
        assert!(decode_user_indexes(vec![Some("[42]".into())]).is_err());
    }

    #[tokio::test]
    async fn shared_loader_reads_the_frozen_redis_lease_keys_and_cleans_stale_entries() {
        let valid = lease();
        let other_user = id(9_007_199_254_740_999);
        let stale_connection = id(9_223_372_036_854_775_010);
        let corrupt_connection = id(9_223_372_036_854_775_012);
        let malformed_member = "not-a-snowflake".to_string();
        let other_lease = ConnectionLease {
            connection_id: id(9_223_372_036_854_775_011),
            user_id: other_user,
            device_id: id(9_007_199_254_740_995),
            session_id: id(9_007_199_254_740_997),
            node_id: "node-b".into(),
            node_generation: id(9_223_372_036_854_775_002),
            platform: "web".into(),
            background: false,
        };
        let mismatched_lease = ConnectionLease {
            connection_id: id(9_223_372_036_854_775_013),
            user_id: other_user,
            device_id: id(9_007_199_254_740_995),
            session_id: id(9_007_199_254_740_997),
            node_id: "node-b".into(),
            node_generation: id(9_223_372_036_854_775_002),
            platform: "web".into(),
            background: false,
        };
        let mut reader = FakeLeaseReader::default();
        reader.users.insert(
            LeaseStore::user_key(valid.user_id),
            vec![
                valid.connection_id.to_string(),
                stale_connection.to_string(),
                corrupt_connection.to_string(),
                malformed_member.clone(),
                valid.connection_id.to_string(),
                mismatched_lease.connection_id.to_string(),
            ],
        );
        reader.users.insert(
            LeaseStore::user_key(other_user),
            vec![other_lease.connection_id.to_string()],
        );
        reader.leases.insert(
            LeaseStore::lease_key(valid.connection_id),
            valid.encode().expect("lease encode"),
        );
        reader.leases.insert(
            LeaseStore::lease_key(other_lease.connection_id),
            other_lease.encode().expect("lease encode"),
        );
        reader.leases.insert(
            LeaseStore::lease_key(mismatched_lease.connection_id),
            mismatched_lease.encode().expect("lease encode"),
        );
        reader
            .leases
            .insert(LeaseStore::lease_key(corrupt_connection), vec![255]);

        let targets = load_targets_with(&reader, &[valid.user_id, valid.user_id, other_user], None)
            .await
            .expect("targets");
        // Duplicated connection ids collapse; the lease whose user_id does not
        // match its user index is never a target.
        assert_eq!(targets.len(), 2);
        assert!(targets
            .iter()
            .any(|lease| lease.connection_id == valid.connection_id && lease.node_id == "node-a"));
        assert!(targets
            .iter()
            .any(|lease| lease.connection_id == other_lease.connection_id
                && lease.node_id == "node-b"));
        assert!(!targets
            .iter()
            .any(|lease| lease.connection_id == mismatched_lease.connection_id));

        let removed = reader.removed.lock().expect("removed lock").clone();
        assert!(removed.contains(&(
            LeaseStore::user_key(valid.user_id),
            stale_connection.to_string()
        )));
        assert!(removed.contains(&(LeaseStore::user_key(valid.user_id), malformed_member)));
        assert!(removed.contains(&(
            LeaseStore::user_key(valid.user_id),
            corrupt_connection.to_string()
        )));

        let failing = FakeLeaseReader {
            fail: true,
            ..Default::default()
        };
        assert!(load_targets_with(&failing, &[valid.user_id], None)
            .await
            .is_err());
    }
}
