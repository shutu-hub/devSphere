use crate::error::ServiceError;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use chrono::{DateTime, Utc};
use hmac::{Hmac, Mac};
use reqwest::{redirect::Policy, StatusCode};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use std::time::Duration;
use syncwave_platform::{id::SnowflakeId, SafeError};

type HmacSha256 = Hmac<Sha256>;

const MAX_RESPONSE_BYTES: usize = 256 * 1024;
pub const MAX_REFERENCE_FILES_PER_CALL: usize = 8;
pub const MAX_VERIFY_ITEMS: usize = 50;
pub const FILE_GRANT_TTL_SECONDS: i64 = 30;
const GRANT_VERSION: u32 = 1;
const GRANT_ISSUER: &str = "social";
const GRANT_AUDIENCE: &str = "files";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilesReserveError {
    Rejected,
    Unavailable,
}

impl From<FilesReserveError> for ServiceError {
    fn from(error: FilesReserveError) -> Self {
        match error {
            FilesReserveError::Rejected => ServiceError::FileUnavailable,
            FilesReserveError::Unavailable => ServiceError::DependencyUnavailable,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ReserveItem {
    pub file_id: SnowflakeId,
    pub use_kind: String,
}

#[derive(Serialize)]
struct ReserveRequest<'a> {
    ref_type: &'a str,
    ref_id: SnowflakeId,
    scope_id: Option<SnowflakeId>,
    ref_version: i64,
    actor_user_id: SnowflakeId,
    items: Vec<ReserveItemRequest<'a>>,
}

#[derive(Serialize)]
struct ReserveItemRequest<'a> {
    file_id: SnowflakeId,
    #[serde(rename = "use")]
    use_kind: &'a str,
    use_basis: &'a str,
}

#[derive(Deserialize)]
struct ReserveResponse {
    references: Vec<serde_json::Value>,
}

#[derive(Clone)]
pub struct FilesClient {
    client: reqwest::Client,
    base_url: String,
    service_token: String,
}

impl FilesClient {
    pub fn new(base_url: &str, service_token: &str) -> Result<Self, SafeError> {
        let client = reqwest::Client::builder()
            .redirect(Policy::none())
            .no_proxy()
            .connect_timeout(Duration::from_secs(2))
            .timeout(Duration::from_secs(10))
            .build()
            .map_err(|_| SafeError("social_files_client_build_failed"))?;
        Ok(Self {
            client,
            base_url: base_url.trim_end_matches('/').to_string(),
            service_token: service_token.to_string(),
        })
    }

    /// Reserves at most eight file references. The caller is responsible for
    /// chunking larger moment media sets; the Files contract has a fixed
    /// per-call cap.
    pub async fn reserve(
        &self,
        ref_type: &str,
        ref_id: SnowflakeId,
        ref_version: i64,
        actor_user_id: SnowflakeId,
        items: &[ReserveItem],
    ) -> Result<(), FilesReserveError> {
        if items.is_empty() || items.len() > MAX_REFERENCE_FILES_PER_CALL {
            tracing::warn!(code = "social_files_reserve_rejected", reason = "shape");
            return Err(FilesReserveError::Rejected);
        }
        let request = ReserveRequest {
            ref_type,
            ref_id,
            scope_id: None,
            ref_version,
            actor_user_id,
            items: items
                .iter()
                .map(|item| ReserveItemRequest {
                    file_id: item.file_id,
                    use_kind: item.use_kind.as_str(),
                    use_basis: "owner",
                })
                .collect(),
        };
        let response = self
            .client
            .post(format!(
                "{}/internal/v1/files/references/reserve",
                self.base_url
            ))
            .bearer_auth(&self.service_token)
            .json(&request)
            .send()
            .await
            .map_err(|_| {
                tracing::error!(
                    code = "social_files_reserve_unavailable",
                    reason = "network"
                );
                FilesReserveError::Unavailable
            })?;
        let status = response.status();
        if status.is_client_error() {
            tracing::warn!(
                code = "social_files_reserve_rejected",
                status = status.as_u16()
            );
            return Err(FilesReserveError::Rejected);
        }
        if status != StatusCode::OK {
            tracing::error!(
                code = "social_files_reserve_unavailable",
                status = status.as_u16()
            );
            return Err(FilesReserveError::Unavailable);
        }
        if response
            .content_length()
            .is_some_and(|length| length > MAX_RESPONSE_BYTES as u64)
        {
            tracing::error!(
                code = "social_files_reserve_unavailable",
                reason = "response_size"
            );
            return Err(FilesReserveError::Unavailable);
        }
        let bytes = response.bytes().await.map_err(|_| {
            tracing::error!(
                code = "social_files_reserve_unavailable",
                reason = "response_body"
            );
            FilesReserveError::Unavailable
        })?;
        if bytes.len() > MAX_RESPONSE_BYTES {
            tracing::error!(
                code = "social_files_reserve_unavailable",
                reason = "response_size"
            );
            return Err(FilesReserveError::Unavailable);
        }
        let parsed: ReserveResponse = serde_json::from_slice(&bytes).map_err(|_| {
            tracing::error!(
                code = "social_files_reserve_unavailable",
                reason = "response_json"
            );
            FilesReserveError::Unavailable
        })?;
        if parsed.references.len() != items.len() {
            tracing::error!(
                code = "social_files_reserve_unavailable",
                reason = "response_shape"
            );
            return Err(FilesReserveError::Unavailable);
        }
        Ok(())
    }
}

#[derive(Serialize)]
struct GrantClaims<'a> {
    v: u32,
    iss: &'a str,
    aud: &'a str,
    sub: SnowflakeId,
    sid: SnowflakeId,
    fid: SnowflakeId,
    purpose: &'a str,
    iat: i64,
    exp: i64,
}

#[derive(Debug, Serialize)]
pub struct IssuedFileGrant {
    pub file_id: SnowflakeId,
    pub grant: String,
    pub expires_at: DateTime<Utc>,
}

#[derive(Clone)]
pub struct FileGrantSigner {
    key: Vec<u8>,
}

impl FileGrantSigner {
    pub fn new(secret: &str) -> Self {
        Self {
            key: secret.as_bytes().to_vec(),
        }
    }

    pub fn sign(
        &self,
        user_id: SnowflakeId,
        session_id: SnowflakeId,
        file_id: SnowflakeId,
        now: DateTime<Utc>,
    ) -> Result<IssuedFileGrant, SafeError> {
        let iat = now.timestamp();
        let exp = iat + FILE_GRANT_TTL_SECONDS;
        let claims = GrantClaims {
            v: GRANT_VERSION,
            iss: GRANT_ISSUER,
            aud: GRANT_AUDIENCE,
            sub: user_id,
            sid: session_id,
            fid: file_id,
            purpose: "moment",
            iat,
            exp,
        };
        let payload =
            serde_json::to_vec(&claims).map_err(|_| SafeError("social_file_grant_sign_failed"))?;
        let mut mac = HmacSha256::new_from_slice(&self.key)
            .map_err(|_| SafeError("social_file_grant_sign_failed"))?;
        mac.update(&payload);
        let signature = URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes());
        let expires_at = DateTime::<Utc>::from_timestamp(exp, 0)
            .ok_or(SafeError("social_file_grant_sign_failed"))?;
        Ok(IssuedFileGrant {
            file_id,
            grant: format!("v1.{}.{}", URL_SAFE_NO_PAD.encode(&payload), signature),
            expires_at,
        })
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VerifyInput {
    pub items: Vec<VerifyInputItem>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VerifyInputItem {
    pub file_id: SnowflakeId,
    pub ref_type: String,
    pub ref_id: SnowflakeId,
    #[serde(default)]
    pub scope_id: Option<SnowflakeId>,
    pub ref_version: i64,
}

#[derive(Debug, Serialize)]
pub struct VerifyResponse {
    pub items: Vec<VerifyResultItem>,
}

#[derive(Debug, Serialize)]
pub struct VerifyResultItem {
    pub file_id: SnowflakeId,
    pub ref_type: String,
    pub ref_id: SnowflakeId,
    pub active: bool,
    pub current_version: i64,
}
