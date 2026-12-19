use crate::error::ServiceError;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use chrono::{DateTime, Utc};
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use subtle::ConstantTimeEq;
use syncwave_platform::id::SnowflakeId;

type HmacSha256 = Hmac<Sha256>;

const CURSOR_VERSION: u32 = 1;
const CURSOR_PREFIX: &str = "m1";

#[derive(Debug, Serialize, Deserialize)]
struct CursorPayload {
    v: u32,
    scope: String,
    viewer_id: SnowflakeId,
    subject_id: Option<SnowflakeId>,
    after_at: DateTime<Utc>,
    after_id: SnowflakeId,
}

#[derive(Debug, Clone)]
pub struct Cursor {
    pub scope: String,
    pub viewer_id: SnowflakeId,
    pub subject_id: Option<SnowflakeId>,
    pub after_at: DateTime<Utc>,
    pub after_id: SnowflakeId,
}

#[derive(Clone)]
pub struct CursorCodec {
    key: Vec<u8>,
}

impl CursorCodec {
    pub fn new(secret: &str) -> Self {
        Self {
            key: secret.as_bytes().to_vec(),
        }
    }

    pub fn encode(
        &self,
        scope: &str,
        viewer_id: SnowflakeId,
        subject_id: Option<SnowflakeId>,
        after_at: DateTime<Utc>,
        after_id: SnowflakeId,
    ) -> Result<String, ServiceError> {
        let payload = CursorPayload {
            v: CURSOR_VERSION,
            scope: scope.to_string(),
            viewer_id,
            subject_id,
            after_at,
            after_id,
        };
        let bytes = serde_json::to_vec(&payload).map_err(|_| ServiceError::Internal)?;
        let mut mac = HmacSha256::new_from_slice(&self.key).map_err(|_| ServiceError::Internal)?;
        mac.update(&bytes);
        let signature = URL_SAFE_NO_PAD.encode(mac.finalize().into_bytes());
        Ok(format!(
            "{}.{}.{}",
            CURSOR_PREFIX,
            URL_SAFE_NO_PAD.encode(bytes),
            signature
        ))
    }

    pub fn decode(
        &self,
        raw: &str,
        scope: &str,
        viewer_id: SnowflakeId,
        subject_id: Option<SnowflakeId>,
    ) -> Result<Cursor, ServiceError> {
        let mut parts = raw.split('.');
        let prefix = parts.next().ok_or(ServiceError::InvalidCursor)?;
        let payload_b64 = parts.next().ok_or(ServiceError::InvalidCursor)?;
        let signature_b64 = parts.next().ok_or(ServiceError::InvalidCursor)?;
        if parts.next().is_some() || prefix != CURSOR_PREFIX {
            return Err(ServiceError::InvalidCursor);
        }
        if payload_b64.is_empty() || payload_b64.len() > 4096 || signature_b64.len() > 128 {
            return Err(ServiceError::InvalidCursor);
        }
        let payload = URL_SAFE_NO_PAD
            .decode(payload_b64)
            .map_err(|_| ServiceError::InvalidCursor)?;
        if payload.len() > 2048 {
            return Err(ServiceError::InvalidCursor);
        }
        let signature = URL_SAFE_NO_PAD
            .decode(signature_b64)
            .map_err(|_| ServiceError::InvalidCursor)?;
        if signature.len() != 32 {
            return Err(ServiceError::InvalidCursor);
        }
        let mut mac = HmacSha256::new_from_slice(&self.key).map_err(|_| ServiceError::Internal)?;
        mac.update(&payload);
        let expected = mac.finalize().into_bytes();
        if !bool::from(expected.as_slice().ct_eq(&signature)) {
            return Err(ServiceError::InvalidCursor);
        }
        let payload: CursorPayload =
            serde_json::from_slice(&payload).map_err(|_| ServiceError::InvalidCursor)?;
        if payload.v != CURSOR_VERSION
            || payload.scope != scope
            || payload.viewer_id != viewer_id
            || payload.subject_id != subject_id
        {
            return Err(ServiceError::InvalidCursor);
        }
        Ok(Cursor {
            scope: payload.scope,
            viewer_id: payload.viewer_id,
            subject_id: payload.subject_id,
            after_at: payload.after_at,
            after_id: payload.after_id,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(value: i64) -> SnowflakeId {
        SnowflakeId::from_raw(value).expect("positive id")
    }

    #[test]
    fn cursor_is_bound_to_viewer_scope_and_subject() {
        let codec = CursorCodec::new(&"s".repeat(40));
        let now = DateTime::<Utc>::from_timestamp(1_700_000_000, 0).unwrap();
        let raw = codec
            .encode("feed", id(1), None, now, id(2))
            .expect("encode");
        let decoded = codec.decode(&raw, "feed", id(1), None).expect("decode");
        assert_eq!(decoded.after_id, id(2));
        assert_eq!(decoded.after_at, now);
        assert!(codec.decode(&raw, "feed", id(3), None).is_err());
        assert!(codec.decode(&raw, "user", id(1), None).is_err());
        assert!(codec.decode(&raw, "feed", id(1), Some(id(9))).is_err());
        let mut tampered = raw.into_bytes();
        tampered[10] = if tampered[10] == b'A' { b'B' } else { b'A' };
        assert!(codec
            .decode(std::str::from_utf8(&tampered).unwrap(), "feed", id(1), None)
            .is_err());
    }
}
