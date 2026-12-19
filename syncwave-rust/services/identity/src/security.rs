use argon2::{
    password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString},
    Algorithm, Argon2, Params, Version,
};
use hmac::{Hmac, Mac};
use rand::{rngs::OsRng, RngCore};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use syncwave_platform::{id::SnowflakeId, SafeError};

pub const ACCESS_TTL_SECONDS: i64 = 900;
pub const REFRESH_TTL_SECONDS: i64 = 30 * 24 * 60 * 60;
pub const WS_TICKET_TTL_SECONDS: u64 = 60;
const ACCESS_PREFIX: &str = "swa2";
const REFRESH_PREFIX: &str = "swr2";
const WS_TICKET_PREFIX: &str = "wst2";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenKind {
    Access,
    Refresh,
}

impl TokenKind {
    fn prefix(self) -> &'static str {
        match self {
            Self::Access => ACCESS_PREFIX,
            Self::Refresh => REFRESH_PREFIX,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedToken {
    pub session_id: SnowflakeId,
    pub secret: String,
}

fn random_hex() -> String {
    let mut bytes = [0u8; 32];
    let mut rng = OsRng;
    rng.fill_bytes(&mut bytes);
    hex::encode(bytes)
}

pub fn issue_token_and_hash(kind: TokenKind, session_id: SnowflakeId) -> (String, [u8; 32]) {
    let secret = random_hex();
    let token = format!("{}.{}.{}", kind.prefix(), session_id, secret);
    let hash = hash_secret(&secret);
    (token, hash)
}

pub fn parse_token(raw: &str, expected: TokenKind) -> Option<ParsedToken> {
    let prefix = format!("{}.", expected.prefix());
    let rest = raw.strip_prefix(&prefix)?;
    let (session, secret) = rest.split_once('.')?;
    if secret.len() != 64 || !secret.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    Some(ParsedToken {
        session_id: session.parse::<SnowflakeId>().ok()?,
        secret: secret.to_string(),
    })
}

pub fn hash_secret(secret: &str) -> [u8; 32] {
    Sha256::digest(secret.as_bytes()).into()
}

pub fn hmac_sha256(key: &[u8], data: &[u8]) -> [u8; 32] {
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("HMAC accepts any key length");
    mac.update(data);
    mac.finalize().into_bytes().into()
}

pub fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    left.ct_eq(right).into()
}

pub fn issue_ws_ticket() -> String {
    format!("{WS_TICKET_PREFIX}.{}", random_hex())
}

pub fn valid_ws_ticket(ticket: &str) -> bool {
    ticket
        .strip_prefix(&format!("{WS_TICKET_PREFIX}."))
        .is_some_and(|secret| {
            secret.len() == 64 && secret.bytes().all(|byte| byte.is_ascii_hexdigit())
        })
}

/// Normalizes the externally visible device platform using the same rule as
/// the v5 sender_platform contract. Device rows keep their raw client input;
/// only outward projections and force-logout matching use this value.
pub fn normalize_platform(raw: &str) -> String {
    if raw.is_empty() || raw.chars().count() > 32 || raw.len() > 128 {
        "unknown".to_owned()
    } else {
        raw.to_owned()
    }
}

/// Validates an already-normalized platform selector supplied to force-logout.
pub fn valid_platform(value: &str) -> bool {
    !value.is_empty() && value.chars().count() <= 32 && value.len() <= 128
}

pub fn ticket_hash_key(ticket: &str) -> String {
    format!(
        "syncwave:identity:ws_ticket:{}",
        hex::encode(hash_secret(ticket))
    )
}

fn argon2() -> Argon2<'static> {
    let params =
        Params::new(65_536, 3, 1, Some(32)).expect("static Argon2id parameters must be valid");
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
}

pub fn password_length_valid(password: &str) -> bool {
    (8..=128).contains(&password.chars().count())
}

pub fn hash_password(password: &str) -> Result<String, SafeError> {
    let mut salt = [0u8; 16];
    let mut rng = OsRng;
    rng.fill_bytes(&mut salt);
    let salt = SaltString::encode_b64(&salt).map_err(|_| SafeError("password_hash_failed"))?;
    argon2()
        .hash_password(password.as_bytes(), &salt)
        .map(|hash| hash.to_string())
        .map_err(|_| SafeError("password_hash_failed"))
}

pub fn verify_password(password: &str, encoded: &str) -> bool {
    let Ok(parsed) = PasswordHash::new(encoded) else {
        return false;
    };
    Argon2::default()
        .verify_password(password.as_bytes(), &parsed)
        .is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use syncwave_platform::id::{IdGenerator, IdNamespace};

    fn test_generator() -> IdGenerator {
        IdGenerator::new(IdNamespace::Test, 1).expect("test id generator")
    }

    #[test]
    fn token_roundtrip_and_kind_separation() {
        let session = test_generator().next().expect("test session id");
        let access = issue_token_and_hash(TokenKind::Access, session).0;
        let refresh = issue_token_and_hash(TokenKind::Refresh, session).0;
        assert!(access.starts_with("swa2."));
        assert!(refresh.starts_with("swr2."));
        assert!(access.contains(&format!(".{session}.")));
        assert_eq!(
            parse_token(&access, TokenKind::Access),
            Some(ParsedToken {
                session_id: session,
                secret: access.rsplit_once('.').unwrap().1.to_string()
            })
        );
        assert!(parse_token(&refresh, TokenKind::Access).is_none());
        assert!(parse_token(&access, TokenKind::Refresh).is_none());
        assert!(parse_token("swa2.not-a-snowflake.abc", TokenKind::Access).is_none());
        assert!(parse_token(&access, TokenKind::Access).is_some());
    }

    #[test]
    fn legacy_token_prefix_and_uuid_sessions_are_rejected() {
        let session = test_generator().next().expect("test session id");
        let secret = "a".repeat(64);
        let uuid = "00000000-0000-0000-0000-000000001001";
        for token in [
            format!("swa1.{session}.{secret}"),
            format!("swr1.{session}.{secret}"),
            format!("swa2.{uuid}.{secret}"),
            format!("swr2.{uuid}.{secret}"),
            format!("swa2.0.{secret}"),
            format!("swa2.01.{secret}"),
            format!("swa2.{session}.{}", "a".repeat(63)),
        ] {
            assert!(parse_token(&token, TokenKind::Access).is_none(), "{token}");
            assert!(parse_token(&token, TokenKind::Refresh).is_none(), "{token}");
        }
    }

    #[test]
    fn ticket_format_and_hash_key_are_not_raw_ticket() {
        let ticket = issue_ws_ticket();
        assert!(valid_ws_ticket(&ticket));
        assert!(ticket.starts_with("wst2."));
        assert!(!valid_ws_ticket("wst2.zzzz"));
        assert!(!valid_ws_ticket(&format!("wst1.{}", "a".repeat(64))));
        let key = ticket_hash_key(&ticket);
        assert!(key.starts_with("syncwave:identity:ws_ticket:"));
        assert!(!key.contains(&ticket));
    }

    #[test]
    fn platform_normalization_matches_v5_rules() {
        assert_eq!(normalize_platform(""), "unknown");
        assert_eq!(normalize_platform(&"x".repeat(33)), "unknown");
        assert_eq!(normalize_platform("win32"), "win32");
        let max_four_byte_chars = "😀".repeat(32);
        assert_eq!(
            normalize_platform(&max_four_byte_chars),
            max_four_byte_chars
        );
        assert!(valid_platform("win32"));
        assert!(valid_platform("unknown"));
        assert!(!valid_platform(""));
        assert!(!valid_platform(&"x".repeat(33)));
    }

    #[test]
    fn password_hash_uses_argon2id_parameters_and_verifies() {
        let hash = hash_password("correct horse battery").unwrap();
        assert!(hash.starts_with("$argon2id$v=19$m=65536,t=3,p=1$"));
        assert!(verify_password("correct horse battery", &hash));
        assert!(!verify_password("wrong password", &hash));
        assert!(!verify_password("anything", "not-a-phc-string"));
    }

    #[test]
    fn password_length_boundaries() {
        assert!(!password_length_valid("1234567"));
        assert!(password_length_valid("12345678"));
        assert!(password_length_valid(&"x".repeat(128)));
        assert!(!password_length_valid(&"x".repeat(129)));
        let unicode = "密".repeat(8);
        assert!(password_length_valid(&unicode));
    }

    #[test]
    fn hashes_and_constant_time_compare() {
        assert_eq!(hash_secret("one"), hash_secret("one"));
        assert_ne!(hash_secret("one"), hash_secret("two"));
        assert!(constant_time_eq(&hash_secret("x"), &hash_secret("x")));
        assert!(!constant_time_eq(&hash_secret("x"), &hash_secret("y")));
        assert!(!constant_time_eq(&[1], &[1, 2]));
    }

    #[test]
    fn hmac_sha256_matches_rfc_4231_vector() {
        let key = [0x0b_u8; 20];
        let mac = hmac_sha256(&key, b"Hi There");
        assert_eq!(
            hex::encode(mac),
            "b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7"
        );
    }
}
