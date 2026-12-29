use std::collections::BTreeSet;
use syncwave_platform::{
    id::{parse_instance_id, SnowflakeId, INSTANCE_ENV},
    SafeError,
};

#[derive(Clone)]
pub struct ServiceTokens {
    pub collaboration: String,
    pub realtime: String,
    pub files: String,
    pub social: String,
    pub notifications: String,
    pub dictation: Option<String>,
}

#[derive(Clone)]
pub struct IdentityConfig {
    pub service_tokens: ServiceTokens,
    pub snowflake_instance_id: u16,
    pub admin_user_ids: BTreeSet<SnowflakeId>,
    pub presence: PresenceConfig,
}

#[derive(Clone)]
pub struct PresenceConfig {
    pub internal_url: String,
    pub service_token: String,
}

fn valid_token(value: &str) -> bool {
    (32..=256).contains(&value.len())
        && value
            .bytes()
            .all(|byte| byte.is_ascii_graphic() && !byte.is_ascii_whitespace())
}

fn valid_base_url(raw: &str) -> bool {
    let Ok(url) = reqwest::Url::parse(raw) else {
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

impl IdentityConfig {
    pub fn from_env() -> Result<Self, SafeError> {
        Self::load(|name| std::env::var(name).ok())
    }

    pub fn load(get: impl Fn(&str) -> Option<String>) -> Result<Self, SafeError> {
        let service_tokens = Self::load_service_tokens(&get)?;
        let admin_user_ids = Self::load_admin_user_ids(&get)?;
        let snowflake_instance_id = Self::load_instance_id(&get)?;
        let presence = Self::load_presence(&get, &service_tokens)?;
        Ok(Self {
            service_tokens,
            snowflake_instance_id,
            admin_user_ids,
            presence,
        })
    }

    pub(crate) fn service_tokens_and_presence_from_env(
    ) -> Result<(ServiceTokens, PresenceConfig), SafeError> {
        let service_tokens = Self::load_service_tokens(&|name| std::env::var(name).ok())?;
        let presence = Self::load_presence(&|name| std::env::var(name).ok(), &service_tokens)?;
        Ok((service_tokens, presence))
    }

    pub(crate) fn admin_user_ids_from_env() -> Result<BTreeSet<SnowflakeId>, SafeError> {
        Self::load_admin_user_ids(&|name| std::env::var(name).ok())
    }

    fn load_service_tokens(
        get: &impl Fn(&str) -> Option<String>,
    ) -> Result<ServiceTokens, SafeError> {
        let collaboration = required_token(get, "SYNCWAVE_IDENTITY_SERVICE_COLLABORATION_TOKEN")?;
        let realtime = required_token(get, "SYNCWAVE_IDENTITY_SERVICE_REALTIME_TOKEN")?;
        let files = required_token(get, "SYNCWAVE_IDENTITY_SERVICE_FILES_TOKEN")?;
        let social = required_token(get, "SYNCWAVE_IDENTITY_SERVICE_SOCIAL_TOKEN")?;
        let notifications = required_token(get, "SYNCWAVE_IDENTITY_SERVICE_NOTIFICATIONS_TOKEN")?;
        let dictation = get("SYNCWAVE_IDENTITY_SERVICE_DICTATION_TOKEN");
        if !valid_token(&collaboration)
            || !valid_token(&realtime)
            || !valid_token(&files)
            || !valid_token(&social)
            || !valid_token(&notifications)
            || dictation.as_deref().is_some_and(|value| !valid_token(value))
        {
            return Err(SafeError("config_invalid_service_token"));
        }
        if collaboration == realtime
            || collaboration == files
            || collaboration == social
            || realtime == files
            || realtime == social
            || files == social
            || notifications == collaboration
            || notifications == realtime
            || notifications == files
            || notifications == social
            || dictation.as_ref().is_some_and(|value| {
                [&collaboration, &realtime, &files, &social, &notifications].contains(&value)
            })
        {
            return Err(SafeError("config_duplicate_service_tokens"));
        }
        Ok(ServiceTokens {
            collaboration,
            realtime,
            files,
            social,
            notifications,
            dictation,
        })
    }

    fn load_instance_id(get: &impl Fn(&str) -> Option<String>) -> Result<u16, SafeError> {
        let raw = get(INSTANCE_ENV)
            .filter(|value| !value.is_empty())
            .ok_or(SafeError("config_missing_snowflake_instance_id"))?;
        parse_instance_id(&raw).map_err(|_| SafeError("config_invalid_snowflake_instance_id"))
    }

    fn load_presence(
        get: &impl Fn(&str) -> Option<String>,
        service_tokens: &ServiceTokens,
    ) -> Result<PresenceConfig, SafeError> {
        let internal_url = get("SYNCWAVE_REALTIME_INTERNAL_URL")
            .filter(|value| !value.is_empty())
            .ok_or(SafeError("config_missing_realtime_url"))?;
        let service_token = required_token(get, "SYNCWAVE_REALTIME_SERVICE_TOKEN")?;
        if !valid_base_url(&internal_url) {
            return Err(SafeError("config_invalid_realtime_url"));
        }
        if !valid_token(&service_token)
            || service_token == service_tokens.collaboration
            || service_token == service_tokens.realtime
            || service_token == service_tokens.files
            || service_token == service_tokens.social
            || service_token == service_tokens.notifications
            || service_tokens.dictation.as_ref() == Some(&service_token)
        {
            return Err(SafeError("config_invalid_service_token"));
        }
        Ok(PresenceConfig {
            internal_url: internal_url.trim_end_matches('/').to_string(),
            service_token,
        })
    }

    fn load_admin_user_ids(
        get: &impl Fn(&str) -> Option<String>,
    ) -> Result<BTreeSet<SnowflakeId>, SafeError> {
        let Some(raw) = get("SYNCWAVE_IDENTITY_ADMIN_USER_IDS") else {
            return Ok(BTreeSet::new());
        };
        let raw = raw.trim();
        if raw.is_empty() {
            return Ok(BTreeSet::new());
        }
        let mut ids = BTreeSet::new();
        for value in raw.split(',') {
            let value = value.trim();
            if value.is_empty() {
                return Err(SafeError("config_invalid_admin_user_ids"));
            }
            let id = value
                .parse::<SnowflakeId>()
                .map_err(|_| SafeError("config_invalid_admin_user_ids"))?;
            if !ids.insert(id) {
                return Err(SafeError("config_duplicate_admin_user_ids"));
            }
        }
        Ok(ids)
    }
}

fn required_token(get: &impl Fn(&str) -> Option<String>, name: &str) -> Result<String, SafeError> {
    get(name)
        .filter(|value| !value.is_empty())
        .ok_or(SafeError("config_missing_service_token"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn values() -> BTreeMap<&'static str, String> {
        BTreeMap::from([
            (
                "SYNCWAVE_IDENTITY_SERVICE_COLLABORATION_TOKEN",
                "a".repeat(40),
            ),
            ("SYNCWAVE_IDENTITY_SERVICE_REALTIME_TOKEN", "b".repeat(40)),
            ("SYNCWAVE_IDENTITY_SERVICE_FILES_TOKEN", "c".repeat(40)),
            ("SYNCWAVE_IDENTITY_SERVICE_SOCIAL_TOKEN", "e".repeat(40)),
            (
                "SYNCWAVE_IDENTITY_SERVICE_NOTIFICATIONS_TOKEN",
                "f".repeat(40),
            ),
            ("SYNCWAVE_SNOWFLAKE_INSTANCE_ID", "7".to_string()),
            (
                "SYNCWAVE_REALTIME_INTERNAL_URL",
                "http://127.0.0.1:17003".to_string(),
            ),
            ("SYNCWAVE_REALTIME_SERVICE_TOKEN", "d".repeat(40)),
        ])
    }

    #[test]
    fn required_tokens_and_safe_errors() {
        let empty: BTreeMap<&str, String> = BTreeMap::new();
        let Err(error) = IdentityConfig::load(|key| empty.get(key).cloned()) else {
            panic!("missing token must fail");
        };
        assert!(error.0.starts_with("config_"));
        assert!(!error.to_string().contains(&"a".repeat(40)));

        let mut missing_realtime = values();
        missing_realtime.remove("SYNCWAVE_IDENTITY_SERVICE_REALTIME_TOKEN");
        let Err(error) = IdentityConfig::load(|key| missing_realtime.get(key).cloned()) else {
            panic!("missing realtime token must fail");
        };
        assert_eq!(error.0, "config_missing_service_token");

        let mut missing_files = values();
        missing_files.remove("SYNCWAVE_IDENTITY_SERVICE_FILES_TOKEN");
        let Err(error) = IdentityConfig::load(|key| missing_files.get(key).cloned()) else {
            panic!("missing files token must fail");
        };
        assert_eq!(error.0, "config_missing_service_token");

        let mut empty_files = values();
        empty_files.insert("SYNCWAVE_IDENTITY_SERVICE_FILES_TOKEN", String::new());
        let Err(error) = IdentityConfig::load(|key| empty_files.get(key).cloned()) else {
            panic!("empty files token must fail");
        };
        assert_eq!(error.0, "config_missing_service_token");

        let mut missing_notifications = values();
        missing_notifications.remove("SYNCWAVE_IDENTITY_SERVICE_NOTIFICATIONS_TOKEN");
        let Err(error) = IdentityConfig::load(|key| missing_notifications.get(key).cloned()) else {
            panic!("missing notifications token must fail");
        };
        assert_eq!(error.0, "config_missing_service_token");
    }

    #[test]
    fn invalid_and_duplicate_tokens_rejected() {
        let mut map = values();
        map.insert(
            "SYNCWAVE_IDENTITY_SERVICE_REALTIME_TOKEN",
            "short".to_string(),
        );
        let Err(error) = IdentityConfig::load(|key| map.get(key).cloned()) else {
            panic!("short realtime token must fail");
        };
        assert_eq!(error.0, "config_invalid_service_token");
        let mut map = values();
        map.insert("SYNCWAVE_IDENTITY_SERVICE_REALTIME_TOKEN", "a".repeat(40));
        let Err(error) = IdentityConfig::load(|key| map.get(key).cloned()) else {
            panic!("duplicate tokens must fail");
        };
        assert_eq!(error.0, "config_duplicate_service_tokens");

        for invalid in ["short".to_string(), "x".repeat(257), "x".repeat(40) + " "] {
            let mut map = values();
            map.insert("SYNCWAVE_IDENTITY_SERVICE_FILES_TOKEN", invalid);
            let Err(error) = IdentityConfig::load(|key| map.get(key).cloned()) else {
                panic!("invalid files token must fail");
            };
            assert_eq!(error.0, "config_invalid_service_token");
        }

        for other in [
            "SYNCWAVE_IDENTITY_SERVICE_COLLABORATION_TOKEN",
            "SYNCWAVE_IDENTITY_SERVICE_REALTIME_TOKEN",
            "SYNCWAVE_IDENTITY_SERVICE_NOTIFICATIONS_TOKEN",
        ] {
            let mut map = values();
            let duplicate = map[other].clone();
            map.insert("SYNCWAVE_IDENTITY_SERVICE_FILES_TOKEN", duplicate);
            let Err(error) = IdentityConfig::load(|key| map.get(key).cloned()) else {
                panic!("duplicate files token must fail");
            };
            assert_eq!(error.0, "config_duplicate_service_tokens");
        }

        let map = values();
        let config = IdentityConfig::load(|key| map.get(key).cloned()).expect("valid tokens");
        assert_eq!(config.service_tokens.files, "c".repeat(40));
        assert_ne!(
            config.service_tokens.files,
            config.service_tokens.collaboration
        );
        assert_ne!(config.service_tokens.files, config.service_tokens.realtime);
    }

    #[test]
    fn token_errors_never_contain_secret_values() {
        let base = values();
        let secrets: Vec<&str> = vec![
            base["SYNCWAVE_IDENTITY_SERVICE_COLLABORATION_TOKEN"].as_str(),
            base["SYNCWAVE_IDENTITY_SERVICE_REALTIME_TOKEN"].as_str(),
            base["SYNCWAVE_IDENTITY_SERVICE_FILES_TOKEN"].as_str(),
            base["SYNCWAVE_IDENTITY_SERVICE_NOTIFICATIONS_TOKEN"].as_str(),
            base["SYNCWAVE_REALTIME_SERVICE_TOKEN"].as_str(),
        ];

        let mut missing = values();
        missing.remove("SYNCWAVE_IDENTITY_SERVICE_FILES_TOKEN");
        let cases = [
            missing,
            {
                let mut map = values();
                map.insert("SYNCWAVE_IDENTITY_SERVICE_FILES_TOKEN", "short".to_string());
                map
            },
            {
                let mut map = values();
                map.insert("SYNCWAVE_IDENTITY_SERVICE_FILES_TOKEN", "c".repeat(40));
                map.insert(
                    "SYNCWAVE_IDENTITY_SERVICE_COLLABORATION_TOKEN",
                    "c".repeat(40),
                );
                map
            },
        ];
        for map in cases {
            let Err(error) = IdentityConfig::load(|key| map.get(key).cloned()) else {
                panic!("invalid token configuration must fail");
            };
            for secret in &secrets {
                assert!(!error.to_string().contains(*secret));
            }
        }
        let mut missing_presence = values();
        missing_presence.remove("SYNCWAVE_REALTIME_SERVICE_TOKEN");
        let Err(error) = IdentityConfig::load(|key| missing_presence.get(key).cloned()) else {
            panic!("missing presence token must fail");
        };
        assert_eq!(error.0, "config_missing_service_token");
        assert!(!error.to_string().contains(&"d".repeat(40)));
    }

    #[test]
    fn realtime_presence_url_and_token_are_strict() {
        let map = values();
        let config = IdentityConfig::load(|key| map.get(key).cloned()).expect("valid presence");
        assert_eq!(config.presence.internal_url, "http://127.0.0.1:17003");
        assert_eq!(config.presence.service_token, "d".repeat(40));

        let mut with_slash = values();
        with_slash.insert(
            "SYNCWAVE_REALTIME_INTERNAL_URL",
            "http://127.0.0.1:17003/".to_string(),
        );
        let config =
            IdentityConfig::load(|key| with_slash.get(key).cloned()).expect("slash base url");
        assert_eq!(config.presence.internal_url, "http://127.0.0.1:17003");

        for (key, code) in [
            (
                "SYNCWAVE_REALTIME_INTERNAL_URL",
                "config_missing_realtime_url",
            ),
            (
                "SYNCWAVE_REALTIME_SERVICE_TOKEN",
                "config_missing_service_token",
            ),
        ] {
            let mut map = values();
            map.remove(key);
            let Err(error) = IdentityConfig::load(|key| map.get(key).cloned()) else {
                panic!("missing {key} must fail");
            };
            assert_eq!(error.0, code);
        }

        for invalid in [
            "ftp://127.0.0.1:17003",
            "http://user:pass@127.0.0.1:17003",
            "http://127.0.0.1:17003/?x=1",
            "http://127.0.0.1:17003/#fragment",
            "http://127.0.0.1:17003/internal",
            "not a url",
        ] {
            let mut map = values();
            map.insert("SYNCWAVE_REALTIME_INTERNAL_URL", invalid.to_string());
            let Err(error) = IdentityConfig::load(|key| map.get(key).cloned()) else {
                panic!("invalid realtime url {invalid:?} must fail");
            };
            assert_eq!(error.0, "config_invalid_realtime_url");
        }

        for invalid in ["short".to_string(), "x".repeat(257), "x".repeat(40) + " "] {
            let mut map = values();
            map.insert("SYNCWAVE_REALTIME_SERVICE_TOKEN", invalid);
            let Err(error) = IdentityConfig::load(|key| map.get(key).cloned()) else {
                panic!("invalid presence token must fail");
            };
            assert_eq!(error.0, "config_invalid_service_token");
        }

        for other in [
            "SYNCWAVE_IDENTITY_SERVICE_COLLABORATION_TOKEN",
            "SYNCWAVE_IDENTITY_SERVICE_REALTIME_TOKEN",
            "SYNCWAVE_IDENTITY_SERVICE_FILES_TOKEN",
            "SYNCWAVE_IDENTITY_SERVICE_NOTIFICATIONS_TOKEN",
        ] {
            let mut map = values();
            map.insert("SYNCWAVE_REALTIME_SERVICE_TOKEN", map[other].clone());
            let Err(error) = IdentityConfig::load(|key| map.get(key).cloned()) else {
                panic!("presence token duplicate {other} must fail");
            };
            assert_eq!(error.0, "config_invalid_service_token");
        }
    }

    #[test]
    fn snowflake_instance_id_is_required_and_range_checked() {
        let mut map = values();
        map.remove("SYNCWAVE_SNOWFLAKE_INSTANCE_ID");
        let Err(error) = IdentityConfig::load(|key| map.get(key).cloned()) else {
            panic!("missing instance id must fail");
        };
        assert_eq!(error.0, "config_missing_snowflake_instance_id");

        let mut map = values();
        map.insert("SYNCWAVE_SNOWFLAKE_INSTANCE_ID", String::new());
        let Err(error) = IdentityConfig::load(|key| map.get(key).cloned()) else {
            panic!("empty instance id must fail");
        };
        assert_eq!(error.0, "config_missing_snowflake_instance_id");

        for invalid in ["00", "01", "8192", "-1", "+1", "abc", " 1"] {
            let mut map = values();
            map.insert("SYNCWAVE_SNOWFLAKE_INSTANCE_ID", invalid.to_string());
            let Err(error) = IdentityConfig::load(|key| map.get(key).cloned()) else {
                panic!("invalid instance id {invalid:?} must fail");
            };
            assert_eq!(error.0, "config_invalid_snowflake_instance_id");
        }

        for valid in ["0", "8191"] {
            let mut map = values();
            map.insert("SYNCWAVE_SNOWFLAKE_INSTANCE_ID", valid.to_string());
            let config =
                IdentityConfig::load(|key| map.get(key).cloned()).expect("valid instance id");
            assert_eq!(config.snowflake_instance_id.to_string(), valid);
        }
    }

    #[test]
    fn admin_allowlist_is_optional_and_strict() {
        let map = values();
        let config = IdentityConfig::load(|key| map.get(key).cloned()).expect("valid config");
        assert!(config.admin_user_ids.is_empty());

        for raw in ["", "   "] {
            let mut map = values();
            map.insert("SYNCWAVE_IDENTITY_ADMIN_USER_IDS", raw.to_string());
            let config =
                IdentityConfig::load(|key| map.get(key).cloned()).expect("empty allowlist");
            assert!(config.admin_user_ids.is_empty());
        }

        let mut map = values();
        map.insert(
            "SYNCWAVE_IDENTITY_ADMIN_USER_IDS",
            " 1000000000000001001, 1000000000000001002 ".to_string(),
        );
        let config = IdentityConfig::load(|key| map.get(key).cloned()).expect("valid allowlist");
        let expected = BTreeSet::from([
            "1000000000000001001".parse::<SnowflakeId>().unwrap(),
            "1000000000000001002".parse::<SnowflakeId>().unwrap(),
        ]);
        assert_eq!(config.admin_user_ids, expected);

        for raw in ["not-a-number", "0", "01", "1,,2", "1, 2,", ",1", "1 2"] {
            let mut map = values();
            map.insert("SYNCWAVE_IDENTITY_ADMIN_USER_IDS", raw.to_string());
            let Err(error) = IdentityConfig::load(|key| map.get(key).cloned()) else {
                panic!("invalid admin allowlist {raw:?} must fail");
            };
            assert_eq!(error.0, "config_invalid_admin_user_ids");
        }

        for raw in [
            "1000000000000001001, 1000000000000001001",
            "1000000000000001001,1000000000000001002,1000000000000001001",
        ] {
            let mut map = values();
            map.insert("SYNCWAVE_IDENTITY_ADMIN_USER_IDS", raw.to_string());
            let Err(error) = IdentityConfig::load(|key| map.get(key).cloned()) else {
                panic!("duplicate admin allowlist {raw:?} must fail");
            };
            assert_eq!(error.0, "config_duplicate_admin_user_ids");
        }
    }

    #[test]
    fn social_caller_token_is_required_and_must_be_unique() {
        let mut map = values();
        map.remove("SYNCWAVE_IDENTITY_SERVICE_SOCIAL_TOKEN");
        let Err(error) = IdentityConfig::load(|key| map.get(key).cloned()) else {
            panic!("missing social token must fail");
        };
        assert_eq!(error.0, "config_missing_service_token");

        let mut map = values();
        map.insert("SYNCWAVE_IDENTITY_SERVICE_SOCIAL_TOKEN", "a".repeat(40));
        let Err(error) = IdentityConfig::load(|key| map.get(key).cloned()) else {
            panic!("duplicate social token must fail");
        };
        assert_eq!(error.0, "config_duplicate_service_tokens");
    }

    #[test]
    fn notifications_caller_token_is_required_and_unique() {
        let mut map = values();
        map.remove("SYNCWAVE_IDENTITY_SERVICE_NOTIFICATIONS_TOKEN");
        let Err(error) = IdentityConfig::load(|key| map.get(key).cloned()) else {
            panic!("missing notifications token must fail");
        };
        assert_eq!(error.0, "config_missing_service_token");

        for other in [
            "SYNCWAVE_IDENTITY_SERVICE_COLLABORATION_TOKEN",
            "SYNCWAVE_IDENTITY_SERVICE_REALTIME_TOKEN",
            "SYNCWAVE_IDENTITY_SERVICE_FILES_TOKEN",
            "SYNCWAVE_IDENTITY_SERVICE_SOCIAL_TOKEN",
        ] {
            let mut map = values();
            let duplicate = map[other].clone();
            map.insert("SYNCWAVE_IDENTITY_SERVICE_NOTIFICATIONS_TOKEN", duplicate);
            let Err(error) = IdentityConfig::load(|key| map.get(key).cloned()) else {
                panic!("duplicate notifications token {other} must fail");
            };
            assert_eq!(error.0, "config_duplicate_service_tokens");
        }
    }
}
