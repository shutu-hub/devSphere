use crate::rtc::{MediaNodeCredentials, MediaTokenIssuer};
use crate::rtc_media_events::WebhookKeys;
use crate::rtc_media_reconcile::MediaReconciler;
use std::sync::Arc;
use syncwave_platform::{
    id::{parse_instance_id, INSTANCE_ENV},
    SafeError,
};
use url::Url;

#[derive(Clone)]
pub struct CollaborationSettings {
    pub identity_internal_url: String,
    pub identity_service_token: String,
    pub realtime_service_token: String,
    pub sync_token_secret: String,
    pub files_internal_url: String,
    pub files_service_token: String,
    pub files_read_grant_secret: String,
    pub files_caller_token: String,
    pub social_caller_token: String,
    pub notifications_service_token: String,
    pub(crate) rtc_media_nodes: MediaNodeCredentials,
    pub(crate) rtc_issuer: Option<Arc<MediaTokenIssuer>>,
    pub(crate) rtc_webhooks: WebhookKeys,
    pub(crate) rtc_reconciler: Option<MediaReconciler>,
}

#[derive(Clone)]
pub struct CollaborationConfig {
    pub settings: CollaborationSettings,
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

impl CollaborationSettings {
    pub fn from_env() -> Result<Self, SafeError> {
        Self::load(|name| std::env::var(name).ok())
    }

    pub fn load(get: impl Fn(&str) -> Option<String>) -> Result<Self, SafeError> {
        let identity_internal_url = get("SYNCWAVE_IDENTITY_INTERNAL_URL")
            .filter(|value| !value.is_empty())
            .ok_or(SafeError("config_missing_identity_url"))?;
        if !valid_root_url(&identity_internal_url) {
            return Err(SafeError("config_invalid_identity_url"));
        }
        let identity_service_token = get("SYNCWAVE_IDENTITY_SERVICE_TOKEN")
            .filter(|value| !value.is_empty())
            .ok_or(SafeError("config_missing_service_token"))?;
        let realtime_service_token = get("SYNCWAVE_COLLABORATION_SERVICE_REALTIME_TOKEN")
            .filter(|value| !value.is_empty())
            .ok_or(SafeError("config_missing_service_token"))?;
        if !valid_token(&identity_service_token) || !valid_token(&realtime_service_token) {
            return Err(SafeError("config_invalid_service_token"));
        }
        if identity_service_token == realtime_service_token {
            return Err(SafeError("config_duplicate_service_tokens"));
        }
        let sync_token_secret = get("SYNCWAVE_SYNC_TOKEN_SECRET")
            .filter(|value| !value.is_empty())
            .ok_or(SafeError("config_missing_sync_token_secret"))?;
        if !valid_token(&sync_token_secret) {
            return Err(SafeError("config_invalid_sync_token_secret"));
        }
        let files_internal_url = get("SYNCWAVE_FILES_INTERNAL_URL")
            .filter(|value| !value.is_empty())
            .ok_or(SafeError("config_missing_files_url"))?;
        if !valid_root_url(&files_internal_url) {
            return Err(SafeError("config_invalid_files_url"));
        }
        let files_service_token = get("SYNCWAVE_FILES_SERVICE_TOKEN")
            .filter(|value| !value.is_empty())
            .ok_or(SafeError("config_missing_files_service_token"))?;
        if !valid_token(&files_service_token) {
            return Err(SafeError("config_invalid_files_service_token"));
        }
        let files_caller_token = get("SYNCWAVE_COLLABORATION_SERVICE_FILES_TOKEN")
            .filter(|value| !value.is_empty())
            .ok_or(SafeError("config_missing_files_caller_token"))?;
        if !valid_token(&files_caller_token) {
            return Err(SafeError("config_invalid_files_caller_token"));
        }
        let social_caller_token = get("SYNCWAVE_COLLABORATION_SERVICE_SOCIAL_TOKEN")
            .filter(|value| !value.is_empty())
            .ok_or(SafeError("config_missing_social_caller_token"))?;
        if !valid_token(&social_caller_token) {
            return Err(SafeError("config_invalid_social_caller_token"));
        }
        let notifications_service_token = get("SYNCWAVE_COLLABORATION_SERVICE_NOTIFICATIONS_TOKEN")
            .filter(|value| !value.is_empty())
            .ok_or(SafeError("config_missing_notifications_caller_token"))?;
        if !valid_token(&notifications_service_token) {
            return Err(SafeError("config_invalid_notifications_caller_token"));
        }
        let files_read_grant_secret = get("SYNCWAVE_FILES_READ_GRANT_SECRET")
            .filter(|value| !value.is_empty())
            .ok_or(SafeError("config_missing_files_read_grant_secret"))?;
        if !valid_token(&files_read_grant_secret) {
            return Err(SafeError("config_invalid_files_read_grant_secret"));
        }
        let credentials = [
            identity_service_token.as_str(),
            realtime_service_token.as_str(),
            sync_token_secret.as_str(),
            files_service_token.as_str(),
            files_caller_token.as_str(),
            files_read_grant_secret.as_str(),
            social_caller_token.as_str(),
            notifications_service_token.as_str(),
        ];
        for (index, left) in credentials.iter().enumerate() {
            if credentials[index + 1..].contains(left) {
                return Err(SafeError("config_duplicate_credentials"));
            }
        }
        let rtc_media_nodes =
            MediaNodeCredentials::load(get("SYNCWAVE_RTC_MEDIA_NODES").as_deref(), &credentials)?;
        let media_key = get("SYNCWAVE_RTC_LIVEKIT_API_KEY");
        let media_secret = get("SYNCWAVE_RTC_LIVEKIT_API_SECRET");
        let rtc_reconciler = MediaReconciler::load(
            get("SYNCWAVE_RTC_OBSERVATION_NODES").as_deref(),
            &rtc_media_nodes,
            media_secret.as_deref(),
            &credentials,
        )?;
        let mut callback_reserved = credentials.to_vec();
        if let Some(reconciler) = &rtc_reconciler {
            callback_reserved.extend(reconciler.tokens());
        }
        let rtc_webhooks = WebhookKeys::load(
            get("SYNCWAVE_RTC_WEBHOOK_NODES").as_deref(),
            &rtc_media_nodes,
            media_key.as_deref(),
            media_secret.as_deref(),
            &callback_reserved,
        )?;
        let rtc_issuer = MediaTokenIssuer::load(
            media_key,
            media_secret,
            get("SYNCWAVE_RTC_SIGNALING_URLS"),
            &rtc_media_nodes,
            &credentials,
        )?;
        Ok(Self {
            identity_internal_url: identity_internal_url.trim_end_matches('/').to_string(),
            identity_service_token,
            realtime_service_token,
            sync_token_secret,
            files_internal_url: files_internal_url.trim_end_matches('/').to_string(),
            files_service_token,
            files_read_grant_secret,
            files_caller_token,
            social_caller_token,
            notifications_service_token,
            rtc_media_nodes,
            rtc_issuer,
            rtc_webhooks,
            rtc_reconciler,
        })
    }
}

impl CollaborationConfig {
    pub fn from_env() -> Result<Self, SafeError> {
        Self::load(|name| std::env::var(name).ok())
    }

    pub fn load(get: impl Fn(&str) -> Option<String>) -> Result<Self, SafeError> {
        let settings = CollaborationSettings::load(&get)?;
        let raw = get(INSTANCE_ENV)
            .filter(|value| !value.is_empty())
            .ok_or(SafeError("config_missing_snowflake_instance_id"))?;
        let snowflake_instance_id = parse_instance_id(&raw)
            .map_err(|_| SafeError("config_invalid_snowflake_instance_id"))?;
        Ok(Self {
            settings,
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
                "SYNCWAVE_COLLABORATION_SERVICE_REALTIME_TOKEN",
                "b".repeat(40),
            ),
            ("SYNCWAVE_SYNC_TOKEN_SECRET", "c".repeat(40)),
            (
                "SYNCWAVE_FILES_INTERNAL_URL",
                "http://files.internal:17005".to_string(),
            ),
            ("SYNCWAVE_FILES_SERVICE_TOKEN", "d".repeat(40)),
            ("SYNCWAVE_FILES_READ_GRANT_SECRET", "e".repeat(40)),
            ("SYNCWAVE_COLLABORATION_SERVICE_FILES_TOKEN", "f".repeat(40)),
            (
                "SYNCWAVE_COLLABORATION_SERVICE_SOCIAL_TOKEN",
                "g".repeat(40),
            ),
            (
                "SYNCWAVE_COLLABORATION_SERVICE_NOTIFICATIONS_TOKEN",
                "h".repeat(40),
            ),
            (INSTANCE_ENV, "7".to_string()),
        ])
    }

    #[test]
    fn missing_and_invalid_urls_are_safe() {
        let empty: BTreeMap<&str, String> = BTreeMap::new();
        let Err(error) = CollaborationConfig::load(|key| empty.get(key).cloned()) else {
            panic!("missing identity URL must fail");
        };
        assert_eq!(error.0, "config_missing_identity_url");
        assert!(!error.to_string().contains(&"a".repeat(40)));

        let mut map = values();
        map.insert(
            "SYNCWAVE_IDENTITY_INTERNAL_URL",
            "http://user:secret@identity.internal:17001".to_string(),
        );
        let Err(error) = CollaborationConfig::load(|key| map.get(key).cloned()) else {
            panic!("userinfo URL must fail");
        };
        assert_eq!(error.0, "config_invalid_identity_url");

        let mut map = values();
        map.insert(
            "SYNCWAVE_IDENTITY_INTERNAL_URL",
            "http://identity.internal:17001/internal?x=1".to_string(),
        );
        let Err(error) = CollaborationConfig::load(|key| map.get(key).cloned()) else {
            panic!("query/path URL must fail");
        };
        assert_eq!(error.0, "config_invalid_identity_url");
    }

    #[test]
    fn required_tokens_and_duplicates_are_checked() {
        let mut map = values();
        map.remove("SYNCWAVE_IDENTITY_SERVICE_TOKEN");
        let Err(error) = CollaborationConfig::load(|key| map.get(key).cloned()) else {
            panic!("missing identity token must fail");
        };
        assert_eq!(error.0, "config_missing_service_token");

        let mut map = values();
        map.insert(
            "SYNCWAVE_COLLABORATION_SERVICE_REALTIME_TOKEN",
            "short".to_string(),
        );
        let Err(error) = CollaborationConfig::load(|key| map.get(key).cloned()) else {
            panic!("short token must fail");
        };
        assert_eq!(error.0, "config_invalid_service_token");

        let mut map = values();
        map.insert(
            "SYNCWAVE_COLLABORATION_SERVICE_REALTIME_TOKEN",
            "a".repeat(40),
        );
        let Err(error) = CollaborationConfig::load(|key| map.get(key).cloned()) else {
            panic!("duplicate tokens must fail");
        };
        assert_eq!(error.0, "config_duplicate_service_tokens");

        let mut map = values();
        map.remove("SYNCWAVE_SYNC_TOKEN_SECRET");
        let Err(error) = CollaborationConfig::load(|key| map.get(key).cloned()) else {
            panic!("missing sync token secret must fail");
        };
        assert_eq!(error.0, "config_missing_sync_token_secret");

        let mut map = values();
        map.insert("SYNCWAVE_SYNC_TOKEN_SECRET", "short".to_string());
        let Err(error) = CollaborationConfig::load(|key| map.get(key).cloned()) else {
            panic!("short sync token secret must fail");
        };
        assert_eq!(error.0, "config_invalid_sync_token_secret");

        let mut map = values();
        map.remove("SYNCWAVE_FILES_INTERNAL_URL");
        let Err(error) = CollaborationConfig::load(|key| map.get(key).cloned()) else {
            panic!("missing files URL must fail");
        };
        assert_eq!(error.0, "config_missing_files_url");

        let mut map = values();
        map.insert(
            "SYNCWAVE_FILES_INTERNAL_URL",
            "http://files.internal:17005/internal".to_string(),
        );
        let Err(error) = CollaborationConfig::load(|key| map.get(key).cloned()) else {
            panic!("files URL with path must fail");
        };
        assert_eq!(error.0, "config_invalid_files_url");

        for (key, missing, invalid) in [
            (
                "SYNCWAVE_FILES_SERVICE_TOKEN",
                "config_missing_files_service_token",
                "config_invalid_files_service_token",
            ),
            (
                "SYNCWAVE_FILES_READ_GRANT_SECRET",
                "config_missing_files_read_grant_secret",
                "config_invalid_files_read_grant_secret",
            ),
            (
                "SYNCWAVE_COLLABORATION_SERVICE_FILES_TOKEN",
                "config_missing_files_caller_token",
                "config_invalid_files_caller_token",
            ),
            (
                "SYNCWAVE_COLLABORATION_SERVICE_SOCIAL_TOKEN",
                "config_missing_social_caller_token",
                "config_invalid_social_caller_token",
            ),
            (
                "SYNCWAVE_COLLABORATION_SERVICE_NOTIFICATIONS_TOKEN",
                "config_missing_notifications_caller_token",
                "config_invalid_notifications_caller_token",
            ),
        ] {
            let mut map = values();
            map.remove(key);
            let Err(error) = CollaborationConfig::load(|key| map.get(key).cloned()) else {
                panic!("missing {key} must fail");
            };
            assert_eq!(error.0, missing);

            let mut map = values();
            map.insert(key, "short".to_string());
            let Err(error) = CollaborationConfig::load(|key| map.get(key).cloned()) else {
                panic!("short {key} must fail");
            };
            assert_eq!(error.0, invalid);
        }

        for key in [
            "SYNCWAVE_FILES_SERVICE_TOKEN",
            "SYNCWAVE_FILES_READ_GRANT_SECRET",
            "SYNCWAVE_COLLABORATION_SERVICE_FILES_TOKEN",
            "SYNCWAVE_COLLABORATION_SERVICE_SOCIAL_TOKEN",
            "SYNCWAVE_COLLABORATION_SERVICE_NOTIFICATIONS_TOKEN",
        ] {
            let mut map = values();
            map.insert(key, "a".repeat(40));
            let Err(error) = CollaborationConfig::load(|key| map.get(key).cloned()) else {
                panic!("duplicate credential {key} must fail");
            };
            assert_eq!(error.0, "config_duplicate_credentials");
        }

        let mut map = values();
        map.insert("SYNCWAVE_FILES_READ_GRANT_SECRET", "c".repeat(40));
        let Err(error) = CollaborationConfig::load(|key| map.get(key).cloned()) else {
            panic!("grant secret reusing sync secret must fail");
        };
        assert_eq!(error.0, "config_duplicate_credentials");

        let map = values();
        let config = CollaborationConfig::load(|key| map.get(key).cloned()).expect("valid config");
        assert_eq!(
            config.settings.identity_internal_url,
            "http://identity.internal:17001"
        );
        assert_eq!(
            config.settings.files_internal_url,
            "http://files.internal:17005"
        );
    }

    #[test]
    fn snowflake_instance_id_is_required_and_range_checked() {
        let mut map = values();
        map.remove(INSTANCE_ENV);
        let Err(error) = CollaborationConfig::load(|key| map.get(key).cloned()) else {
            panic!("missing instance id must fail");
        };
        assert_eq!(error.0, "config_missing_snowflake_instance_id");

        let mut map = values();
        map.insert(INSTANCE_ENV, String::new());
        let Err(error) = CollaborationConfig::load(|key| map.get(key).cloned()) else {
            panic!("empty instance id must fail");
        };
        assert_eq!(error.0, "config_missing_snowflake_instance_id");

        for invalid in ["00", "01", "8192", "-1", "+1", "abc", " 1"] {
            let mut map = values();
            map.insert(INSTANCE_ENV, invalid.to_string());
            let Err(error) = CollaborationConfig::load(|key| map.get(key).cloned()) else {
                panic!("invalid instance id {invalid:?} must fail");
            };
            assert_eq!(error.0, "config_invalid_snowflake_instance_id");
        }

        for valid in ["0", "8191"] {
            let mut map = values();
            map.insert(INSTANCE_ENV, valid.to_string());
            let config =
                CollaborationConfig::load(|key| map.get(key).cloned()).expect("valid instance id");
            assert_eq!(config.snowflake_instance_id.to_string(), valid);
        }
    }
}
