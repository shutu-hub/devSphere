use crate::config::CollaborationSettings;
use chrono::{DateTime, Utc};
use reqwest::{redirect::Policy, StatusCode};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::time::Duration;
use syncwave_platform::{id::SnowflakeId, SafeError};

const MAX_RESPONSE_BYTES: usize = 256 * 1024;
const MAX_SYNC_RESPONSE_BYTES: usize = 2 * 1024 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AuthenticatedUser {
    pub user_id: SnowflakeId,
    pub device_id: SnowflakeId,
    pub session_id: SnowflakeId,
    pub access_expires_at: DateTime<Utc>,
    #[serde(default)]
    pub platform: String,
}

#[derive(Serialize)]
pub(crate) struct RtcSessionBinding {
    pub user_id: SnowflakeId,
    pub device_id: SnowflakeId,
    pub session_id: SnowflakeId,
    pub platform: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RtcSessionStatuses {
    sessions: Vec<RtcSessionStatus>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RtcSessionStatus {
    session_id: SnowflakeId,
    active: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct BatchUser {
    id: SnowflakeId,
}

#[derive(Debug, Serialize, Deserialize)]
struct BatchResponse {
    users: Vec<BatchUser>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct IdentityProfile {
    pub id: SnowflakeId,
    pub username: String,
    pub display_name: String,
    pub bio: String,
    pub avatar_url: Option<String>,
    pub ex: String,
    pub global_recv_msg_opt: i16,
    pub app_manager_level: i16,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct IdentityCommand {
    #[serde(rename = "type")]
    pub command_type: i32,
    #[serde(rename = "uuid")]
    pub command_uuid: String,
    pub value: String,
    pub ex: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct IdentityClientConfig {
    #[serde(rename = "key")]
    pub config_key: String,
    #[serde(rename = "value")]
    pub config_value: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Deserialize)]
struct ProfileBatchResponse {
    users: Vec<IdentityProfile>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct IdentityCommandPage {
    pub commands: Vec<IdentityCommand>,
    pub has_more: bool,
    pub next_after_type: Option<i32>,
    pub next_after_uuid: Option<String>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct IdentityClientConfigPage {
    pub configs: Vec<IdentityClientConfig>,
    pub has_more: bool,
    pub next_after_key: Option<String>,
}

#[derive(Debug, Serialize)]
struct PlatformAdminVerifyRequest {
    user_id: SnowflakeId,
}

#[derive(Debug, Deserialize)]
struct PlatformAdminVerifyResponse {
    is_platform_admin: bool,
}

#[derive(Debug, Deserialize)]
struct NotificationSenderResult {
    user_id: SnowflakeId,
    eligible: bool,
}

#[derive(Debug, Deserialize)]
struct NotificationSenderVerifyResponse {
    results: Vec<NotificationSenderResult>,
}

#[derive(Debug)]
pub enum IdentityCallError {
    Unauthorized,
    Unavailable,
}

#[derive(Clone)]
pub struct IdentityClient {
    client: reqwest::Client,
    base_url: String,
    service_token: String,
}

impl IdentityClient {
    pub fn from_settings(config: &CollaborationSettings) -> Result<Self, SafeError> {
        let client = reqwest::Client::builder()
            .redirect(Policy::none())
            .no_proxy()
            .connect_timeout(Duration::from_secs(2))
            .timeout(Duration::from_secs(5))
            .build()
            .map_err(|_| SafeError("identity_client_build_failed"))?;
        Ok(Self {
            client,
            base_url: config.identity_internal_url.clone(),
            service_token: config.identity_service_token.clone(),
        })
    }

    fn url(&self, path: &str) -> String {
        format!("{}{}", self.base_url, path)
    }

    async fn read_limited_with_cap(
        &self,
        mut response: reqwest::Response,
        cap: usize,
    ) -> Result<Vec<u8>, IdentityCallError> {
        if response
            .content_length()
            .is_some_and(|length| length > cap as u64)
        {
            return Err(IdentityCallError::Unavailable);
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|_| IdentityCallError::Unavailable)?
        {
            if chunk.len() > cap - bytes.len() {
                return Err(IdentityCallError::Unavailable);
            }
            bytes.extend_from_slice(&chunk);
        }
        Ok(bytes)
    }

    async fn read_limited(
        &self,
        response: reqwest::Response,
    ) -> Result<Vec<u8>, IdentityCallError> {
        self.read_limited_with_cap(response, MAX_RESPONSE_BYTES)
            .await
    }

    pub async fn verify_session(
        &self,
        access_token: &str,
    ) -> Result<AuthenticatedUser, IdentityCallError> {
        let response = self
            .client
            .post(self.url("/internal/v1/auth/sessions/verify"))
            .bearer_auth(&self.service_token)
            .json(&serde_json::json!({"access_token": access_token}))
            .send()
            .await
            .map_err(|_| IdentityCallError::Unavailable)?;
        if response.status() == StatusCode::UNAUTHORIZED {
            return Err(IdentityCallError::Unauthorized);
        }
        if response.status() != StatusCode::OK {
            return Err(IdentityCallError::Unavailable);
        }
        let bytes = self.read_limited(response).await?;
        serde_json::from_slice::<AuthenticatedUser>(&bytes)
            .map_err(|_| IdentityCallError::Unavailable)
    }

    pub(crate) async fn active_rtc_sessions(
        &self,
        sessions: &[RtcSessionBinding],
    ) -> Result<HashSet<SnowflakeId>, IdentityCallError> {
        let response = self
            .client
            .post(self.url("/internal/v1/auth/sessions/rtc-status-batch"))
            .bearer_auth(&self.service_token)
            .json(&serde_json::json!({"sessions": sessions}))
            .send()
            .await
            .map_err(|_| IdentityCallError::Unavailable)?;
        if response.status() != StatusCode::OK {
            return Err(IdentityCallError::Unavailable);
        }
        let bytes = self.read_limited(response).await?;
        let statuses = serde_json::from_slice::<RtcSessionStatuses>(&bytes)
            .map_err(|_| IdentityCallError::Unavailable)?
            .sessions;
        if sessions.len() != statuses.len()
            || sessions
                .iter()
                .zip(&statuses)
                .any(|(expected, status)| expected.session_id != status.session_id)
        {
            return Err(IdentityCallError::Unavailable);
        }
        Ok(statuses
            .into_iter()
            .filter(|status| status.active)
            .map(|status| status.session_id)
            .collect())
    }

    /// Returns the subset of requested user IDs that really exist in Identity.
    pub async fn existing_users(
        &self,
        ids: &[SnowflakeId],
    ) -> Result<Vec<SnowflakeId>, IdentityCallError> {
        let mut unique = Vec::new();
        for id in ids {
            if !unique.contains(id) {
                unique.push(*id);
            }
        }
        let mut found = Vec::new();
        for chunk in unique.chunks(100) {
            let response = self
                .client
                .post(self.url("/internal/v1/users/batch"))
                .bearer_auth(&self.service_token)
                .json(&serde_json::json!({"user_ids": chunk}))
                .send()
                .await
                .map_err(|_| IdentityCallError::Unavailable)?;
            if response.status() != StatusCode::OK {
                return Err(IdentityCallError::Unavailable);
            }
            let bytes = self.read_limited(response).await?;
            let batch: BatchResponse =
                serde_json::from_slice(&bytes).map_err(|_| IdentityCallError::Unavailable)?;
            found.extend(batch.users.into_iter().map(|user| user.id));
        }
        found.retain(|id| unique.contains(id));
        Ok(found)
    }

    /// Performs the narrow platform-admin allowlist check owned by Identity.
    pub async fn is_platform_admin(&self, user_id: SnowflakeId) -> Result<bool, IdentityCallError> {
        let response = self
            .client
            .post(self.url("/internal/v1/auth/platform-admin/verify"))
            .bearer_auth(&self.service_token)
            .json(&PlatformAdminVerifyRequest { user_id })
            .send()
            .await
            .map_err(|_| IdentityCallError::Unavailable)?;
        if response.status() != StatusCode::OK {
            return Err(IdentityCallError::Unavailable);
        }
        let bytes = self.read_limited(response).await?;
        let body: PlatformAdminVerifyResponse =
            serde_json::from_slice(&bytes).map_err(|_| IdentityCallError::Unavailable)?;
        Ok(body.is_platform_admin)
    }

    /// Verifies the real Identity notification-account qualification for the
    /// business-notification sender. A missing user is an ineligible sender;
    /// transport/contract failures stay unavailable/fail-closed.
    pub(crate) async fn notification_sender_eligible(
        &self,
        user_id: SnowflakeId,
    ) -> Result<bool, IdentityCallError> {
        let response = self
            .client
            .post(self.url("/internal/v1/users/notification-senders/verify"))
            .bearer_auth(&self.service_token)
            .json(&serde_json::json!({"user_ids": [user_id]}))
            .send()
            .await
            .map_err(|_| IdentityCallError::Unavailable)?;
        if response.status() == StatusCode::NOT_FOUND {
            return Ok(false);
        }
        if response.status() != StatusCode::OK {
            return Err(IdentityCallError::Unavailable);
        }
        let bytes = self.read_limited(response).await?;
        let body: NotificationSenderVerifyResponse =
            serde_json::from_slice(&bytes).map_err(|_| IdentityCallError::Unavailable)?;
        if body.results.len() != 1 || body.results[0].user_id != user_id {
            return Err(IdentityCallError::Unavailable);
        }
        Ok(body.results[0].eligible)
    }

    /// Reads the current private profile snapshot for the sync authority.
    pub async fn sync_profile(
        &self,
        user_id: SnowflakeId,
    ) -> Result<IdentityProfile, IdentityCallError> {
        let response = self
            .client
            .post(self.url("/internal/v1/users/batch"))
            .bearer_auth(&self.service_token)
            .json(&serde_json::json!({"user_ids": [user_id]}))
            .send()
            .await
            .map_err(|_| IdentityCallError::Unavailable)?;
        if response.status() != StatusCode::OK {
            return Err(IdentityCallError::Unavailable);
        }
        let bytes = self
            .read_limited_with_cap(response, MAX_SYNC_RESPONSE_BYTES)
            .await?;
        let batch: ProfileBatchResponse =
            serde_json::from_slice(&bytes).map_err(|_| IdentityCallError::Unavailable)?;
        batch
            .users
            .into_iter()
            .find(|user| user.id == user_id)
            .ok_or(IdentityCallError::Unavailable)
    }

    /// Reads one keyset page of the user's commands for the sync authority.
    pub async fn sync_commands(
        &self,
        user_id: SnowflakeId,
        after: Option<(i32, &str)>,
        limit: i64,
    ) -> Result<IdentityCommandPage, IdentityCallError> {
        let mut query: Vec<(&str, String)> = vec![("limit", limit.to_string())];
        if let Some((command_type, command_uuid)) = after {
            query.push(("after_type", command_type.to_string()));
            query.push(("after_uuid", command_uuid.to_string()));
        }
        let response = self
            .client
            .get(self.url(&format!("/internal/v1/users/{user_id}/commands")))
            .bearer_auth(&self.service_token)
            .query(&query)
            .send()
            .await
            .map_err(|_| IdentityCallError::Unavailable)?;
        if response.status() != StatusCode::OK {
            return Err(IdentityCallError::Unavailable);
        }
        let bytes = self
            .read_limited_with_cap(response, MAX_SYNC_RESPONSE_BYTES)
            .await?;
        let page: IdentityCommandPage =
            serde_json::from_slice(&bytes).map_err(|_| IdentityCallError::Unavailable)?;
        if page.has_more
            && (page.commands.is_empty()
                || page.next_after_type.is_none()
                || page.next_after_uuid.is_none())
        {
            return Err(IdentityCallError::Unavailable);
        }
        Ok(page)
    }

    /// Reads one keyset page of the user's client configs for the sync authority.
    pub async fn sync_client_configs(
        &self,
        user_id: SnowflakeId,
        after: Option<&str>,
        limit: i64,
    ) -> Result<IdentityClientConfigPage, IdentityCallError> {
        let mut query: Vec<(&str, String)> = vec![("limit", limit.to_string())];
        if let Some(after) = after {
            query.push(("after_key", after.to_string()));
        }
        let response = self
            .client
            .get(self.url(&format!("/internal/v1/users/{user_id}/client-configs")))
            .bearer_auth(&self.service_token)
            .query(&query)
            .send()
            .await
            .map_err(|_| IdentityCallError::Unavailable)?;
        if response.status() != StatusCode::OK {
            return Err(IdentityCallError::Unavailable);
        }
        let bytes = self
            .read_limited_with_cap(response, MAX_SYNC_RESPONSE_BYTES)
            .await?;
        let page: IdentityClientConfigPage =
            serde_json::from_slice(&bytes).map_err(|_| IdentityCallError::Unavailable)?;
        if page.has_more && (page.configs.is_empty() || page.next_after_key.is_none()) {
            return Err(IdentityCallError::Unavailable);
        }
        Ok(page)
    }
}
