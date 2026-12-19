use crate::config::CollaborationSettings;
use crate::service::ServiceError;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use chrono::{DateTime, Utc};
use hmac::{Hmac, Mac};
use reqwest::{redirect::Policy, StatusCode};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use std::time::Duration;
use syncwave_platform::{id::SnowflakeId, SafeError};

type HmacSha256 = Hmac<Sha256>;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(2);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_RESPONSE_BYTES: usize = 64 * 1024;
pub(crate) const FILE_GRANT_TTL_SECONDS: i64 = 30;
const GRANT_VERSION: u32 = 1;
const GRANT_ISSUER: &str = "collaboration";
const GRANT_AUDIENCE: &str = "files";

/// Fixed reserve behavior: 4xx from Files is a business rejection (the caller
/// receives one stable `file_unavailable` error so file existence/ownership is
/// never disclosed); transport failures, timeouts, 5xx and malformed responses
/// are dependency failures. No automatic retry. Secrets and response bodies are
/// never logged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FilesReserveError {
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

#[derive(Serialize)]
struct ReserveRequest<'a> {
    ref_type: &'a str,
    ref_id: SnowflakeId,
    scope_id: Option<SnowflakeId>,
    ref_version: i64,
    actor_user_id: SnowflakeId,
    items: Vec<ReserveItem<'a>>,
}

#[derive(Serialize)]
struct ReserveItem<'a> {
    file_id: SnowflakeId,
    #[serde(rename = "use")]
    use_kind: &'a str,
    use_basis: &'a str,
}

#[derive(Deserialize)]
struct ReserveResponse {
    references: Vec<ReservedReference>,
}

#[derive(Deserialize)]
struct ReservedReference {
    file_id: SnowflakeId,
    ref_type: String,
    ref_id: SnowflakeId,
    scope_id: Option<SnowflakeId>,
    ref_version: i64,
}

#[derive(Clone)]
pub(crate) struct FilesClient {
    client: reqwest::Client,
    base_url: String,
    service_token: String,
}

impl FilesClient {
    pub(crate) fn from_settings(config: &CollaborationSettings) -> Result<Self, SafeError> {
        let client = reqwest::Client::builder()
            .redirect(Policy::none())
            .no_proxy()
            .connect_timeout(CONNECT_TIMEOUT)
            .timeout(REQUEST_TIMEOUT)
            .build()
            .map_err(|_| SafeError("files_client_build_failed"))?;
        Ok(Self {
            client,
            base_url: config.files_internal_url.clone(),
            service_token: config.files_service_token.clone(),
        })
    }

    pub(crate) async fn reserve_message(
        &self,
        message_id: SnowflakeId,
        room_id: SnowflakeId,
        actor_user_id: SnowflakeId,
        use_kind: &str,
        use_basis: &str,
        file_id: SnowflakeId,
    ) -> Result<(), FilesReserveError> {
        let request = ReserveRequest {
            ref_type: "message",
            ref_id: message_id,
            scope_id: Some(room_id),
            ref_version: 1,
            actor_user_id,
            items: vec![ReserveItem {
                file_id,
                use_kind,
                use_basis,
            }],
        };
        self.reserve(&request, "message", message_id, Some(room_id), 1, file_id)
            .await
    }

    pub(crate) async fn reserve_room_avatar(
        &self,
        room_id: SnowflakeId,
        actor_user_id: SnowflakeId,
        file_id: SnowflakeId,
        ref_version: i64,
    ) -> Result<(), FilesReserveError> {
        let request = ReserveRequest {
            ref_type: "room_avatar",
            ref_id: room_id,
            scope_id: Some(room_id),
            ref_version,
            actor_user_id,
            items: vec![ReserveItem {
                file_id,
                use_kind: "room_avatar",
                use_basis: "owner",
            }],
        };
        self.reserve(
            &request,
            "room_avatar",
            room_id,
            Some(room_id),
            ref_version,
            file_id,
        )
        .await
    }

    pub(crate) async fn reserve_sticker_favorite(
        &self,
        user_id: SnowflakeId,
        file_id: SnowflakeId,
        ref_version: i64,
        use_basis: &str,
    ) -> Result<(), FilesReserveError> {
        let request = ReserveRequest {
            ref_type: "sticker_favorite",
            ref_id: user_id,
            scope_id: None,
            ref_version,
            actor_user_id: user_id,
            items: vec![ReserveItem {
                file_id,
                use_kind: "favorite",
                use_basis,
            }],
        };
        self.reserve(
            &request,
            "sticker_favorite",
            user_id,
            None,
            ref_version,
            file_id,
        )
        .await
    }

    async fn reserve(
        &self,
        request: &ReserveRequest<'_>,
        expected_ref_type: &str,
        expected_ref_id: SnowflakeId,
        expected_scope_id: Option<SnowflakeId>,
        expected_ref_version: i64,
        expected_file_id: SnowflakeId,
    ) -> Result<(), FilesReserveError> {
        let url = format!("{}/internal/v1/files/references/reserve", self.base_url);
        let response = self
            .client
            .post(url)
            .bearer_auth(&self.service_token)
            .json(request)
            .send()
            .await
            .map_err(|_| {
                tracing::warn!(code = "collaboration_files_reserve_unavailable");
                FilesReserveError::Unavailable
            })?;
        let status = response.status();
        if status != StatusCode::OK {
            if status.is_client_error() {
                tracing::warn!(
                    code = "collaboration_files_reserve_rejected",
                    status = status.as_u16()
                );
                return Err(FilesReserveError::Rejected);
            }
            tracing::warn!(
                code = "collaboration_files_reserve_unavailable",
                status = status.as_u16()
            );
            return Err(FilesReserveError::Unavailable);
        }
        if response
            .content_length()
            .is_some_and(|length| length > MAX_RESPONSE_BYTES as u64)
        {
            return Err(FilesReserveError::Unavailable);
        }
        let bytes = response.bytes().await.map_err(|_| {
            tracing::warn!(code = "collaboration_files_reserve_unavailable");
            FilesReserveError::Unavailable
        })?;
        if bytes.len() > MAX_RESPONSE_BYTES {
            return Err(FilesReserveError::Unavailable);
        }
        let parsed: ReserveResponse = serde_json::from_slice(&bytes).map_err(|_| {
            tracing::warn!(code = "collaboration_files_reserve_invalid_response");
            FilesReserveError::Unavailable
        })?;
        let matched = parsed.references.iter().any(|reference| {
            reference.file_id == expected_file_id
                && reference.ref_type == expected_ref_type
                && reference.ref_id == expected_ref_id
                && reference.scope_id == expected_scope_id
                && reference.ref_version == expected_ref_version
        });
        if !matched {
            tracing::warn!(code = "collaboration_files_reserve_invalid_response");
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
pub(crate) struct IssuedFileGrant {
    pub file_id: SnowflakeId,
    pub grant: String,
    pub expires_at: DateTime<Utc>,
}

/// Signs file-level read grants shared with Files. The signature covers the
/// raw JSON payload bytes exactly as decoded by Files; the claims carry no
/// message/room context (context is checked at issuing time only).
#[derive(Clone)]
pub(crate) struct FileGrantSigner {
    key: Vec<u8>,
}

impl FileGrantSigner {
    pub(crate) fn new(secret: &str) -> Self {
        Self {
            key: secret.as_bytes().to_vec(),
        }
    }

    pub(crate) fn sign(
        &self,
        user_id: SnowflakeId,
        session_id: SnowflakeId,
        file_id: SnowflakeId,
        purpose: &str,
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
            purpose,
            iat,
            exp,
        };
        let payload =
            serde_json::to_vec(&claims).map_err(|_| SafeError("file_grant_sign_failed"))?;
        let mut mac = HmacSha256::new_from_slice(&self.key)
            .map_err(|_| SafeError("file_grant_sign_failed"))?;
        mac.update(&payload);
        let signature = URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes());
        let expires_at =
            DateTime::<Utc>::from_timestamp(exp, 0).ok_or(SafeError("file_grant_sign_failed"))?;
        Ok(IssuedFileGrant {
            file_id,
            grant: format!("v1.{}.{}", URL_SAFE_NO_PAD.encode(&payload), signature),
            expires_at,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(value: i64) -> SnowflakeId {
        SnowflakeId::from_raw(value).expect("positive id")
    }

    fn secret() -> &'static str {
        "0123456789abcdef0123456789abcdef0123456789abcdef"
    }

    fn decode_claims(
        grant: &str,
        key: &str,
    ) -> (Vec<u8>, Vec<u8>, serde_json::Map<String, serde_json::Value>) {
        let mut parts = grant.split('.');
        assert_eq!(parts.next(), Some("v1"));
        let payload_b64 = parts.next().expect("payload");
        let signature_b64 = parts.next().expect("signature");
        assert!(parts.next().is_none());
        let payload = URL_SAFE_NO_PAD
            .decode(payload_b64)
            .expect("payload base64url");
        let signature = URL_SAFE_NO_PAD
            .decode(signature_b64)
            .expect("signature base64url");
        let mut mac = HmacSha256::new_from_slice(key.as_bytes()).expect("hmac");
        mac.update(&payload);
        assert_eq!(
            mac.finalize().into_bytes().as_slice(),
            signature.as_slice(),
            "HMAC must cover the raw decoded payload bytes"
        );
        let claims: serde_json::Value = serde_json::from_slice(&payload).expect("claims json");
        (
            payload,
            signature,
            claims.as_object().expect("claims object").clone(),
        )
    }

    #[test]
    fn grants_match_the_files_contract_exactly() {
        let now = DateTime::<Utc>::from_timestamp(1_770_000_000, 0).expect("now");
        let signer = FileGrantSigner::new(secret());
        let issued = signer
            .sign(id(101), id(202), id(303), "message", now)
            .expect("sign");
        assert_eq!(issued.file_id, id(303));
        assert_eq!(issued.expires_at.timestamp(), 1_770_000_030);
        assert_eq!(issued.expires_at.timestamp_subsec_nanos(), 0);
        assert!(issued.grant.starts_with("v1."));

        let (payload, _, claims) = decode_claims(&issued.grant, secret());
        // Signature input is the raw payload; the payload is compact JSON with
        // no whitespace (decoded-claims equality, not re-serialized key order).
        assert!(!payload.contains(&b' ') && !payload.contains(&b'\n'));
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&payload).expect("payload json"),
            serde_json::Value::Object(claims.clone())
        );
        let mut keys: Vec<&str> = claims.keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            vec!["aud", "exp", "fid", "iat", "iss", "purpose", "sid", "sub", "v"],
            "claims contain exactly the frozen fields (no context/jti/extra)"
        );
        assert_eq!(claims["v"], 1);
        assert_eq!(claims["iss"], "collaboration");
        assert_eq!(claims["aud"], "files");
        assert_eq!(claims["sub"], "101");
        assert_eq!(claims["sid"], "202");
        assert_eq!(claims["fid"], "303");
        assert_eq!(claims["purpose"], "message");
        assert_eq!(claims["iat"], 1_770_000_000_i64);
        assert_eq!(claims["exp"], 1_770_000_030_i64);
        assert_eq!(
            claims["exp"].as_i64().unwrap() - claims["iat"].as_i64().unwrap(),
            30
        );
        assert!(
            claims["sub"].is_string() && claims["sid"].is_string() && claims["fid"].is_string()
        );

        let room = signer
            .sign(id(101), id(202), id(404), "room_avatar", now)
            .expect("sign avatar");
        let (_, _, claims) = decode_claims(&room.grant, secret());
        assert_eq!(claims["purpose"], "room_avatar");
        assert_eq!(claims["fid"], "404");
    }

    #[test]
    fn grants_are_bound_to_secret_user_session_file_and_purpose() {
        let now = DateTime::<Utc>::from_timestamp(1_770_000_000, 0).expect("now");
        let signer = FileGrantSigner::new(secret());
        let issued = signer
            .sign(id(101), id(202), id(303), "message", now)
            .expect("sign");
        // Another secret/HMAC key must not verify.
        let mut other =
            HmacSha256::new_from_slice(b"ffffffffffffffffffffffffffffffffffffffffffffffff")
                .expect("hmac");
        let payload = URL_SAFE_NO_PAD
            .decode(issued.grant.split('.').nth(1).unwrap())
            .expect("payload");
        other.update(&payload);
        let expected = URL_SAFE_NO_PAD.encode(other.finalize().into_bytes());
        assert_ne!(issued.grant.split('.').nth(2).unwrap(), expected);

        // Tampering with the payload or signature is detected by the raw-byte HMAC.
        let parts: Vec<&str> = issued.grant.split('.').collect();
        let tampered_payload = format!(
            "{}.{}.{}",
            parts[0],
            URL_SAFE_NO_PAD.encode(b"{}"),
            parts[2]
        );
        let mut mac = HmacSha256::new_from_slice(secret().as_bytes()).expect("hmac");
        mac.update(b"{}");
        let sig = URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes());
        assert_ne!(sig, parts[2]);
        assert_ne!(tampered_payload, issued.grant);
    }

    #[test]
    fn reserve_requests_are_minimal_and_strict() {
        let request = ReserveRequest {
            ref_type: "message",
            ref_id: id(303),
            scope_id: Some(id(202)),
            ref_version: 1,
            actor_user_id: id(101),
            items: vec![ReserveItem {
                file_id: id(404),
                use_kind: "image",
                use_basis: "owner",
            }],
        };
        let value = serde_json::to_value(&request).expect("serialize");
        assert_eq!(
            value,
            serde_json::json!({
                "ref_type": "message",
                "ref_id": "303",
                "scope_id": "202",
                "ref_version": 1,
                "actor_user_id": "101",
                "items": [{"file_id": "404", "use": "image", "use_basis": "owner"}]
            })
        );
        let avatar = ReserveRequest {
            ref_type: "room_avatar",
            ref_id: id(202),
            scope_id: Some(id(202)),
            ref_version: 5,
            actor_user_id: id(101),
            items: vec![ReserveItem {
                file_id: id(505),
                use_kind: "room_avatar",
                use_basis: "owner",
            }],
        };
        let value = serde_json::to_value(&avatar).expect("serialize avatar");
        assert_eq!(value["ref_type"], "room_avatar");
        assert_eq!(value["ref_id"], "202");
        assert_eq!(value["scope_id"], "202");
        assert_eq!(value["ref_version"], 5);
        assert_eq!(value["items"][0]["use"], "room_avatar");
        assert_eq!(value["items"][0]["use_basis"], "owner");
    }

    #[test]
    fn reserve_error_mapping_is_stable_and_does_not_echo_details() {
        assert!(matches!(
            ServiceError::from(FilesReserveError::Rejected),
            ServiceError::FileUnavailable
        ));
        assert!(matches!(
            ServiceError::from(FilesReserveError::Unavailable),
            ServiceError::DependencyUnavailable
        ));
        let message = crate::error::ApiError::from(ServiceError::FileUnavailable);
        assert_eq!(message.code, "file_unavailable");
        assert_eq!(message.status, axum::http::StatusCode::CONFLICT);
    }
}
