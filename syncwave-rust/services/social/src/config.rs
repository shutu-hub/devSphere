use syncwave_platform::{
    id::{parse_instance_id, INSTANCE_ENV},
    SafeError,
};
use url::Url;

#[derive(Clone)]
pub struct SocialSettings {
    pub identity_internal_url: String,
    pub identity_service_token: String,
    pub collaboration_internal_url: String,
    pub collaboration_service_token: String,
    pub files_internal_url: String,
    pub files_service_token: String,
    pub files_caller_token: String,
    pub files_read_grant_secret: String,
    pub cursor_secret: String,
    pub snowflake_instance_id: u16,
}

fn valid_token(value: &str) -> bool {
    (32..=256).contains(&value.len())
        && value
            .bytes()
            .all(|byte| byte.is_ascii_graphic() && !byte.is_ascii_whitespace())
}

fn valid_root_url(raw: &str) -> bool {
    let Ok(url) = Url::parse(raw) else {
        return false;
    };
    matches!(url.scheme(), "http" | "https")
        && url.host_str().is_some()
        && url.username().is_empty()
        && url.password().is_none()
        && url.query().is_none()
        && url.fragment().is_none()
        && matches!(url.path(), "" | "/")
}

fn required_url(
    get: &impl Fn(&str) -> Option<String>,
    key: &str,
    error: &'static str,
) -> Result<String, SafeError> {
    let raw = get(key)
        .filter(|value| !value.is_empty())
        .ok_or(SafeError(error))?;
    if !valid_root_url(&raw) {
        return Err(SafeError(error));
    }
    Ok(raw.trim_end_matches('/').to_string())
}

fn required_secret(
    get: &impl Fn(&str) -> Option<String>,
    key: &str,
    error: &'static str,
) -> Result<String, SafeError> {
    let raw = get(key)
        .filter(|value| !value.is_empty())
        .ok_or(SafeError(error))?;
    if !valid_token(&raw) {
        return Err(SafeError(error));
    }
    Ok(raw)
}

impl SocialSettings {
    pub fn from_env() -> Result<Self, SafeError> {
        Self::load(|name| std::env::var(name).ok())
    }

    pub fn load(get: impl Fn(&str) -> Option<String>) -> Result<Self, SafeError> {
        let identity_internal_url = required_url(
            &get,
            "SYNCWAVE_IDENTITY_INTERNAL_URL",
            "config_invalid_identity_url",
        )?;
        let collaboration_internal_url = required_url(
            &get,
            "SYNCWAVE_COLLABORATION_INTERNAL_URL",
            "config_invalid_collaboration_url",
        )?;
        let files_internal_url = required_url(
            &get,
            "SYNCWAVE_FILES_INTERNAL_URL",
            "config_invalid_files_url",
        )?;
        let identity_service_token = required_secret(
            &get,
            "SYNCWAVE_IDENTITY_SERVICE_TOKEN",
            "config_invalid_identity_token",
        )?;
        let collaboration_service_token = required_secret(
            &get,
            "SYNCWAVE_COLLABORATION_SERVICE_TOKEN",
            "config_invalid_collaboration_token",
        )?;
        let files_service_token = required_secret(
            &get,
            "SYNCWAVE_FILES_SERVICE_TOKEN",
            "config_invalid_files_token",
        )?;
        let files_caller_token = required_secret(
            &get,
            "SYNCWAVE_SOCIAL_SERVICE_FILES_TOKEN",
            "config_invalid_files_caller_token",
        )?;
        let files_read_grant_secret = required_secret(
            &get,
            "SYNCWAVE_FILES_READ_GRANT_SECRET",
            "config_invalid_files_grant_secret",
        )?;
        let cursor_secret = required_secret(
            &get,
            "SYNCWAVE_SOCIAL_CURSOR_SECRET",
            "config_invalid_cursor_secret",
        )?;
        let raw = get(INSTANCE_ENV)
            .filter(|value| !value.is_empty())
            .ok_or(SafeError("config_missing_snowflake_instance_id"))?;
        let snowflake_instance_id = parse_instance_id(&raw)
            .map_err(|_| SafeError("config_invalid_snowflake_instance_id"))?;
        let credentials = [
            identity_service_token.as_str(),
            collaboration_service_token.as_str(),
            files_service_token.as_str(),
            files_caller_token.as_str(),
            files_read_grant_secret.as_str(),
            cursor_secret.as_str(),
        ];
        for (index, left) in credentials.iter().enumerate() {
            if credentials[index + 1..].contains(left) {
                return Err(SafeError("config_duplicate_credentials"));
            }
        }
        Ok(Self {
            identity_internal_url,
            identity_service_token,
            collaboration_internal_url,
            collaboration_service_token,
            files_internal_url,
            files_service_token,
            files_caller_token,
            files_read_grant_secret,
            cursor_secret,
            snowflake_instance_id,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn values() -> BTreeMap<&'static str, String> {
        BTreeMap::from([
            (
                "SYNCWAVE_IDENTITY_INTERNAL_URL",
                "http://identity.internal:17001".to_string(),
            ),
            ("SYNCWAVE_IDENTITY_SERVICE_TOKEN", "a".repeat(40)),
            (
                "SYNCWAVE_COLLABORATION_INTERNAL_URL",
                "http://collaboration.internal:17002".to_string(),
            ),
            ("SYNCWAVE_COLLABORATION_SERVICE_TOKEN", "b".repeat(40)),
            (
                "SYNCWAVE_FILES_INTERNAL_URL",
                "http://files.internal:17005".to_string(),
            ),
            ("SYNCWAVE_FILES_SERVICE_TOKEN", "c".repeat(40)),
            ("SYNCWAVE_SOCIAL_SERVICE_FILES_TOKEN", "d".repeat(40)),
            ("SYNCWAVE_FILES_READ_GRANT_SECRET", "e".repeat(40)),
            ("SYNCWAVE_SOCIAL_CURSOR_SECRET", "f".repeat(40)),
            (INSTANCE_ENV, "7".to_string()),
        ])
    }

    #[test]
    fn missing_values_and_invalid_urls_are_rejected_without_echoing_secrets() {
        let empty: BTreeMap<&str, String> = BTreeMap::new();
        let Err(error) = SocialSettings::load(|key| empty.get(key).cloned()) else {
            panic!("missing settings must fail");
        };
        assert_eq!(error.0, "config_invalid_identity_url");

        let mut map = values();
        map.insert(
            "SYNCWAVE_FILES_INTERNAL_URL",
            "http://user:secret@files.internal:17005".to_string(),
        );
        let Err(error) = SocialSettings::load(|key| map.get(key).cloned()) else {
            panic!("userinfo URL must fail");
        };
        assert_eq!(error.0, "config_invalid_files_url");

        let mut map = values();
        map.insert("SYNCWAVE_SOCIAL_CURSOR_SECRET", "short".to_string());
        let Err(error) = SocialSettings::load(|key| map.get(key).cloned()) else {
            panic!("short secret must fail");
        };
        assert_eq!(error.0, "config_invalid_cursor_secret");
    }

    #[test]
    fn duplicate_credentials_are_rejected() {
        let mut map = values();
        map.insert("SYNCWAVE_FILES_SERVICE_TOKEN", "a".repeat(40));
        let Err(error) = SocialSettings::load(|key| map.get(key).cloned()) else {
            panic!("duplicate token must fail");
        };
        assert_eq!(error.0, "config_duplicate_credentials");
    }
}
