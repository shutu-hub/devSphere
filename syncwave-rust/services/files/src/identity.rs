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
    pub fn new(base_url: &str, service_token: &str) -> Result<Self, SafeError> {
        let client = reqwest::Client::builder()
            .redirect(Policy::none())
            .no_proxy()
            .connect_timeout(Duration::from_secs(2))
            .timeout(Duration::from_secs(5))
            .build()
            .map_err(|_| SafeError("files_identity_client_build_failed"))?;
        Ok(Self {
            client,
            base_url: base_url.trim_end_matches('/').to_string(),
            service_token: service_token.to_string(),
        })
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
            .post(format!(
                "{}/internal/v1/auth/sessions/verify",
                self.base_url
            ))
            .bearer_auth(&self.service_token)
            .json(&serde_json::json!({ "access_token": access_token }))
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
}
