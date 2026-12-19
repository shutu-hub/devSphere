use reqwest::{redirect::Policy, StatusCode};
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, time::Duration};
use syncwave_platform::{id::SnowflakeId, SafeError};

const MAX_SNAPSHOT_BYTES: usize = 2 * 1024 * 1024;
const MAX_STATUS_BYTES: usize = 256 * 1024;
const STATUS_BATCH: usize = 100;

#[derive(Debug)]
pub enum RelationshipCallError {
    Unavailable,
}

#[derive(Clone, Debug)]
pub struct FriendSnapshot {
    pub friend_ids: Vec<SnowflakeId>,
    pub snapshot_cursor: String,
}

#[derive(Clone)]
pub struct RelationshipsClient {
    client: reqwest::Client,
    base_url: String,
    service_token: String,
}

#[derive(Serialize)]
struct SnapshotRequest {
    user_id: SnowflakeId,
}

#[derive(Deserialize)]
struct SnapshotResponse {
    friend_ids: Vec<SnowflakeId>,
    snapshot_cursor: String,
}

#[derive(Serialize)]
struct StatusRequest<'a> {
    user_id: SnowflakeId,
    target_user_ids: &'a [SnowflakeId],
}

#[derive(Deserialize)]
struct StatusResponse {
    items: Vec<StatusItem>,
}

#[derive(Deserialize)]
struct StatusItem {
    user_id: SnowflakeId,
    is_friend: bool,
}

impl RelationshipsClient {
    pub fn new(base_url: &str, service_token: &str) -> Result<Self, SafeError> {
        let client = reqwest::Client::builder()
            .redirect(Policy::none())
            .no_proxy()
            .connect_timeout(Duration::from_secs(2))
            .timeout(Duration::from_secs(5))
            .build()
            .map_err(|_| SafeError("social_relationships_client_build_failed"))?;
        Ok(Self {
            client,
            base_url: base_url.trim_end_matches('/').to_string(),
            service_token: service_token.to_string(),
        })
    }

    async fn read_limited(
        response: reqwest::Response,
        limit: usize,
    ) -> Result<Vec<u8>, RelationshipCallError> {
        if response
            .content_length()
            .is_some_and(|length| length > limit as u64)
        {
            return Err(RelationshipCallError::Unavailable);
        }
        let bytes = response
            .bytes()
            .await
            .map_err(|_| RelationshipCallError::Unavailable)?;
        if bytes.len() > limit {
            return Err(RelationshipCallError::Unavailable);
        }
        Ok(bytes.to_vec())
    }

    pub async fn friend_snapshot(
        &self,
        user_id: SnowflakeId,
    ) -> Result<FriendSnapshot, RelationshipCallError> {
        let response = self
            .client
            .post(format!(
                "{}/internal/v1/relationships/friend-snapshot",
                self.base_url
            ))
            .bearer_auth(&self.service_token)
            .json(&SnapshotRequest { user_id })
            .send()
            .await
            .map_err(|_| RelationshipCallError::Unavailable)?;
        if response.status() != StatusCode::OK {
            return Err(RelationshipCallError::Unavailable);
        }
        let bytes = Self::read_limited(response, MAX_SNAPSHOT_BYTES).await?;
        let parsed: SnapshotResponse =
            serde_json::from_slice(&bytes).map_err(|_| RelationshipCallError::Unavailable)?;
        Ok(FriendSnapshot {
            friend_ids: parsed.friend_ids,
            snapshot_cursor: parsed.snapshot_cursor,
        })
    }

    /// Returns friendship flags in the same order as `targets`. Every target
    /// must be present and the response must not add unrelated users.
    pub async fn friend_status(
        &self,
        user_id: SnowflakeId,
        targets: &[SnowflakeId],
    ) -> Result<Vec<bool>, RelationshipCallError> {
        let mut results = vec![false; targets.len()];
        for (offset, chunk) in targets.chunks(STATUS_BATCH).enumerate() {
            let response = self
                .client
                .post(format!(
                    "{}/internal/v1/relationships/friend-status",
                    self.base_url
                ))
                .bearer_auth(&self.service_token)
                .json(&StatusRequest {
                    user_id,
                    target_user_ids: chunk,
                })
                .send()
                .await
                .map_err(|_| RelationshipCallError::Unavailable)?;
            if response.status() != StatusCode::OK {
                return Err(RelationshipCallError::Unavailable);
            }
            let bytes = Self::read_limited(response, MAX_STATUS_BYTES).await?;
            let parsed: StatusResponse =
                serde_json::from_slice(&bytes).map_err(|_| RelationshipCallError::Unavailable)?;
            if parsed.items.len() != chunk.len() {
                return Err(RelationshipCallError::Unavailable);
            }
            let mut by_id: HashMap<SnowflakeId, bool> = HashMap::with_capacity(chunk.len());
            for item in parsed.items {
                if by_id.insert(item.user_id, item.is_friend).is_some() {
                    return Err(RelationshipCallError::Unavailable);
                }
            }
            for (index, target) in chunk.iter().enumerate() {
                results[offset * STATUS_BATCH + index] = *by_id
                    .get(target)
                    .ok_or(RelationshipCallError::Unavailable)?;
            }
        }
        Ok(results)
    }
}
