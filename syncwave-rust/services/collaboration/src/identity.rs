use crate::config::CollaborationSettings;
use chrono::{DateTime, Utc};
use reqwest::{redirect::Policy, StatusCode};
use serde::{Deserialize, Serialize};
use std::time::Duration;
use syncwave_platform::{id::SnowflakeId, SafeError};

const MAX_RESPONSE_BYTES: usize = 256 * 1024;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AuthenticatedUser {
    pub user_id: SnowflakeId,
    pub device_id: SnowflakeId,
    pub session_id: SnowflakeId,
    pub access_expires_at: DateTime<Utc>,
    #[serde(default)]
    pub platform: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct BatchUser {
    id: SnowflakeId,
}

#[derive(Debug, Serialize, Deserialize)]
struct BatchResponse {
    users: Vec<BatchUser>,
}

#[derive(Debug, Serialize)]
struct PlatformAdminVerifyRequest {
    user_id: SnowflakeId,
}

#[derive(Debug, Deserialize)]
struct PlatformAdminVerifyResponse {
    is_platform_admin: bool,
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

    async fn read_limited(
        &self,
        response: reqwest::Response,
    ) -> Result<Vec<u8>, IdentityCallError> {
        if response
            .content_length()
            .is_some_and(|length| length > MAX_RESPONSE_BYTES as u64)
        {
            return Err(IdentityCallError::Unavailable);
        }
        let bytes = response
            .bytes()
            .await
            .map_err(|_| IdentityCallError::Unavailable)?;
        if bytes.len() > MAX_RESPONSE_BYTES {
            return Err(IdentityCallError::Unavailable);
        }
        Ok(bytes.to_vec())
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
}
