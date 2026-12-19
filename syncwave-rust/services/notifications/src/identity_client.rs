//! Notifications server -> Identity internal client for task 9.6.
//!
//! Public push APIs verify the caller's access token through Identity and
//! never trust client-provided user/device/session fields. Token rebinding uses
//! the current session-status batch only to decide whether an existing binding
//! belongs to a still-active session.

use reqwest::{redirect::Policy, StatusCode};
use serde::Deserialize;
use std::time::Duration;
use syncwave_platform::{id::SnowflakeId, SafeError};

const MAX_RESPONSE_BYTES: usize = 256 * 1024;

#[derive(Clone, Debug, Deserialize)]
pub(crate) struct AuthenticatedUser {
    pub user_id: SnowflakeId,
    pub device_id: SnowflakeId,
    pub session_id: SnowflakeId,
    pub platform: String,
}

#[derive(Clone, Debug)]
pub(crate) struct SessionBinding {
    pub user_id: SnowflakeId,
    pub device_id: SnowflakeId,
    pub session_id: SnowflakeId,
    pub platform: String,
}

#[derive(Debug)]
pub(crate) enum IdentityCallError {
    Unauthorized,
    Unavailable,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SessionStatusBatchResponse {
    sessions: Vec<SessionStatusResult>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SessionStatusResult {
    session_id: SnowflakeId,
    active: bool,
}

#[derive(Clone)]
pub(crate) struct IdentityClient {
    client: reqwest::Client,
    base_url: String,
    service_token: String,
}

impl IdentityClient {
    pub(crate) fn new(base_url: &str, service_token: &str) -> Result<Self, SafeError> {
        let client = reqwest::Client::builder()
            .redirect(Policy::none())
            .no_proxy()
            .connect_timeout(Duration::from_secs(2))
            .timeout(Duration::from_secs(5))
            .build()
            .map_err(|_| SafeError("notifications_identity_client_build_failed"))?;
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

    pub(crate) async fn verify_session(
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
        let body = self.read_limited(response).await?;
        serde_json::from_slice::<AuthenticatedUser>(&body)
            .map_err(|_| IdentityCallError::Unavailable)
    }

    pub(crate) async fn session_is_active(
        &self,
        binding: &SessionBinding,
    ) -> Result<bool, IdentityCallError> {
        let response = self
            .client
            .post(format!(
                "{}/internal/v1/auth/sessions/status-batch",
                self.base_url
            ))
            .bearer_auth(&self.service_token)
            .json(&serde_json::json!({
                "sessions": [{
                    "user_id": binding.user_id,
                    "device_id": binding.device_id,
                    "session_id": binding.session_id,
                    "platform": binding.platform,
                }]
            }))
            .send()
            .await
            .map_err(|_| IdentityCallError::Unavailable)?;
        if response.status() != StatusCode::OK {
            return Err(IdentityCallError::Unavailable);
        }
        let body = self.read_limited(response).await?;
        let parsed: SessionStatusBatchResponse =
            serde_json::from_slice(&body).map_err(|_| IdentityCallError::Unavailable)?;
        if parsed.sessions.len() != 1 || parsed.sessions[0].session_id != binding.session_id {
            return Err(IdentityCallError::Unavailable);
        }
        Ok(parsed.sessions[0].active)
    }
}
