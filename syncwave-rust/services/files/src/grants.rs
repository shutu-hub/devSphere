use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use subtle::ConstantTimeEq;
use syncwave_platform::id::SnowflakeId;

pub const MAX_GRANT_TTL_SECONDS: i64 = 30;
const MAX_PAYLOAD_BYTES: usize = 2048;
const CLOCK_SKEW_SECONDS: i64 = 5;
const ISSUER: &str = "collaboration";
const SOCIAL_ISSUER: &str = "social";
const AUDIENCE: &str = "files";

type HmacSha256 = Hmac<Sha256>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GrantPurpose {
    Message,
    RoomAvatar,
    StickerFavorite,
    Moment,
}

impl GrantPurpose {
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "message" => Some(Self::Message),
            "room_avatar" => Some(Self::RoomAvatar),
            "sticker_favorite" => Some(Self::StickerFavorite),
            "moment" => Some(Self::Moment),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct GrantClaims {
    pub v: u32,
    pub iss: String,
    pub aud: String,
    pub sub: SnowflakeId,
    pub sid: SnowflakeId,
    pub fid: SnowflakeId,
    pub purpose: String,
    pub iat: i64,
    pub exp: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub jti: Option<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum GrantError {
    Invalid,
    Expired,
}

pub struct VerifiedGrant {
    pub purpose: GrantPurpose,
    pub expires_at: i64,
}

#[derive(Clone)]
pub struct GrantVerifier {
    secret: Vec<u8>,
}

impl GrantVerifier {
    pub fn new(secret: &str) -> Self {
        Self {
            secret: secret.as_bytes().to_vec(),
        }
    }

    /// Verifies `v1.<base64url(payload)>.<base64url(hmac)>`.
    /// Signature input is the decoded raw payload JSON bytes, so signing never
    /// depends on JSON re-serialization. Expiry is reported only after the
    /// signature, claims, TTL and user/session/file binding are valid.
    pub fn verify(
        &self,
        raw: &str,
        user_id: SnowflakeId,
        session_id: SnowflakeId,
        file_id: SnowflakeId,
        now_unix: i64,
    ) -> Result<VerifiedGrant, GrantError> {
        let mut parts = raw.split('.');
        let version = parts.next().ok_or(GrantError::Invalid)?;
        let payload_b64 = parts.next().ok_or(GrantError::Invalid)?;
        let signature_b64 = parts.next().ok_or(GrantError::Invalid)?;
        if parts.next().is_some() || version != "v1" {
            return Err(GrantError::Invalid);
        }
        if payload_b64.is_empty()
            || signature_b64.is_empty()
            || payload_b64.len() > MAX_PAYLOAD_BYTES * 2
        {
            return Err(GrantError::Invalid);
        }
        let payload = URL_SAFE_NO_PAD
            .decode(payload_b64)
            .map_err(|_| GrantError::Invalid)?;
        if payload.len() > MAX_PAYLOAD_BYTES {
            return Err(GrantError::Invalid);
        }
        let signature = URL_SAFE_NO_PAD
            .decode(signature_b64)
            .map_err(|_| GrantError::Invalid)?;
        if signature.len() != 32 {
            return Err(GrantError::Invalid);
        }
        let mut mac = HmacSha256::new_from_slice(&self.secret).map_err(|_| GrantError::Invalid)?;
        mac.update(&payload);
        let expected = mac.finalize().into_bytes();
        if !bool::from(expected.as_slice().ct_eq(&signature)) {
            return Err(GrantError::Invalid);
        }
        let claims: GrantClaims =
            serde_json::from_slice(&payload).map_err(|_| GrantError::Invalid)?;
        if claims.v != 1
            || claims.aud != AUDIENCE
            || claims.exp <= claims.iat
            || claims.exp - claims.iat > MAX_GRANT_TTL_SECONDS
            || claims.iat > now_unix + CLOCK_SKEW_SECONDS
        {
            return Err(GrantError::Invalid);
        }
        let purpose = GrantPurpose::parse(&claims.purpose).ok_or(GrantError::Invalid)?;
        let expected_issuer = match purpose {
            GrantPurpose::Moment => SOCIAL_ISSUER,
            GrantPurpose::Message | GrantPurpose::RoomAvatar | GrantPurpose::StickerFavorite => {
                ISSUER
            }
        };
        if claims.iss != expected_issuer {
            return Err(GrantError::Invalid);
        }
        if claims.sub != user_id || claims.sid != session_id || claims.fid != file_id {
            return Err(GrantError::Invalid);
        }
        if claims.exp <= now_unix {
            return Err(GrantError::Expired);
        }
        Ok(VerifiedGrant {
            purpose,
            expires_at: claims.exp,
        })
    }
}

/// Contract-level signing helper for Files tests and integration fixtures.
/// Never compiled into a release binary (only `test` or the `integration` feature).
#[cfg(any(test, feature = "integration"))]
pub fn sign_grant(secret: &str, claims: &GrantClaims) -> String {
    let payload = serde_json::to_vec(claims).expect("grant claims serialize");
    let mut mac = HmacSha256::new_from_slice(secret.as_bytes()).expect("hmac key");
    mac.update(&payload);
    let signature = mac.finalize().into_bytes();
    format!(
        "v1.{}.{}",
        URL_SAFE_NO_PAD.encode(&payload),
        URL_SAFE_NO_PAD.encode(signature)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secret() -> &'static str {
        "0123456789abcdef0123456789abcdef0123456789abcdef"
    }

    fn claims() -> GrantClaims {
        GrantClaims {
            v: 1,
            iss: "collaboration".into(),
            aud: "files".into(),
            sub: SnowflakeId::from_raw(101).unwrap(),
            sid: SnowflakeId::from_raw(202).unwrap(),
            fid: SnowflakeId::from_raw(303).unwrap(),
            purpose: "message".into(),
            iat: 1_700_000_000,
            exp: 1_700_000_030,
            jti: None,
        }
    }

    fn verify(raw: &str, now: i64) -> Result<VerifiedGrant, GrantError> {
        GrantVerifier::new(secret()).verify(
            raw,
            SnowflakeId::from_raw(101).unwrap(),
            SnowflakeId::from_raw(202).unwrap(),
            SnowflakeId::from_raw(303).unwrap(),
            now,
        )
    }

    #[test]
    fn valid_grant_verifies_with_raw_payload_signature() {
        let raw = sign_grant(secret(), &claims());
        let grant = verify(&raw, 1_700_000_010).expect("valid grant");
        assert_eq!(grant.purpose, GrantPurpose::Message);
        assert_eq!(grant.expires_at, 1_700_000_030);
        assert!(matches!(
            verify(&raw, 1_700_000_030),
            Err(GrantError::Expired)
        ));
    }

    #[test]
    fn tampering_binding_and_ttl_are_rejected() {
        let raw = sign_grant(secret(), &claims());
        assert!(matches!(
            GrantVerifier::new("ffffffffffffffffffffffffffffffffffffffffffffffff").verify(
                &raw,
                SnowflakeId::from_raw(101).unwrap(),
                SnowflakeId::from_raw(202).unwrap(),
                SnowflakeId::from_raw(303).unwrap(),
                1_700_000_010
            ),
            Err(GrantError::Invalid)
        ));
        let wrong_user = GrantVerifier::new(secret()).verify(
            &raw,
            SnowflakeId::from_raw(102).unwrap(),
            SnowflakeId::from_raw(202).unwrap(),
            SnowflakeId::from_raw(303).unwrap(),
            1_700_000_010,
        );
        assert!(matches!(wrong_user, Err(GrantError::Invalid)));
        let wrong_file = GrantVerifier::new(secret()).verify(
            &raw,
            SnowflakeId::from_raw(101).unwrap(),
            SnowflakeId::from_raw(202).unwrap(),
            SnowflakeId::from_raw(304).unwrap(),
            1_700_000_010,
        );
        assert!(matches!(wrong_file, Err(GrantError::Invalid)));

        let mut tampered = raw.clone();
        tampered.push('x');
        assert!(matches!(
            verify(&tampered, 1_700_000_010),
            Err(GrantError::Invalid)
        ));

        let mut long_ttl = claims();
        long_ttl.exp = long_ttl.iat + 31;
        assert!(matches!(
            verify(&sign_grant(secret(), &long_ttl), 1_700_000_010),
            Err(GrantError::Invalid)
        ));

        let mut wrong_aud = claims();
        wrong_aud.aud = "sync".into();
        assert!(matches!(
            verify(&sign_grant(secret(), &wrong_aud), 1_700_000_010),
            Err(GrantError::Invalid)
        ));

        let mut wrong_purpose = claims();
        wrong_purpose.purpose = "admin".into();
        assert!(matches!(
            verify(&sign_grant(secret(), &wrong_purpose), 1_700_000_010),
            Err(GrantError::Invalid)
        ));

        let mut future_iat = claims();
        future_iat.iat = 1_700_000_010;
        future_iat.exp = 1_700_000_040;
        assert!(matches!(
            verify(&sign_grant(secret(), &future_iat), 1_700_000_000),
            Err(GrantError::Invalid)
        ));

        let mut with_jti = claims();
        with_jti.jti = Some("abc".into());
        assert!(verify(&sign_grant(secret(), &with_jti), 1_700_000_010).is_ok());
    }

    #[test]
    fn expiry_requires_valid_binding_first() {
        let raw = sign_grant(secret(), &claims());
        let wrong_user_expired = GrantVerifier::new(secret()).verify(
            &raw,
            SnowflakeId::from_raw(999).unwrap(),
            SnowflakeId::from_raw(202).unwrap(),
            SnowflakeId::from_raw(303).unwrap(),
            1_700_000_100,
        );
        assert!(matches!(wrong_user_expired, Err(GrantError::Invalid)));
        assert!(matches!(
            verify(&raw, 1_700_000_100),
            Err(GrantError::Expired)
        ));
    }

    #[test]
    fn moment_grants_require_the_social_issuer_and_other_purposes_reject_it() {
        let mut moment = claims();
        moment.iss = "social".into();
        moment.purpose = "moment".into();
        let raw = sign_grant(secret(), &moment);
        let grant = verify(&raw, 1_700_000_010).expect("social moment grant");
        assert_eq!(grant.purpose, GrantPurpose::Moment);

        let mut wrong_issuer = moment.clone();
        wrong_issuer.iss = "collaboration".into();
        assert!(matches!(
            verify(&sign_grant(secret(), &wrong_issuer), 1_700_000_010),
            Err(GrantError::Invalid)
        ));

        let mut message_from_social = claims();
        message_from_social.iss = "social".into();
        assert!(matches!(
            verify(&sign_grant(secret(), &message_from_social), 1_700_000_010),
            Err(GrantError::Invalid)
        ));
    }
}
