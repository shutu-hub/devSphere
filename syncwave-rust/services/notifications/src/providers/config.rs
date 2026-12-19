//! Push-provider configuration for task 9.7.
//!
//! Only enabled providers require complete configuration. Credentials are
//! validated when provider clients are initialized; configuration errors use
//! fixed safe codes and never include credential values.

use super::EnabledProviders;
use std::fmt;
use syncwave_platform::SafeError;
use url::Url;

const MISSING_PROVIDER_VALUE: &str = "config_missing_notifications_provider_value";
const INVALID_PROVIDER_VALUE: &str = "config_invalid_notifications_provider_value";
const INVALID_PROVIDER_URL: &str = "config_invalid_notifications_provider_url";
const INVALID_IOS_PRODUCTION: &str = "config_invalid_notifications_ios_push_production";

pub(crate) const FCM_CREDENTIALS_FILE_ENV: &str = "SYNCWAVE_NOTIFICATIONS_FCM_CREDENTIALS_FILE";
pub(crate) const FCM_AUTH_URL_ENV: &str = "SYNCWAVE_NOTIFICATIONS_FCM_AUTH_URL";
pub(crate) const GETUI_PUSH_URL_ENV: &str = "SYNCWAVE_NOTIFICATIONS_GETUI_PUSH_URL";
pub(crate) const GETUI_APP_KEY_ENV: &str = "SYNCWAVE_NOTIFICATIONS_GETUI_APP_KEY";
pub(crate) const GETUI_MASTER_SECRET_ENV: &str = "SYNCWAVE_NOTIFICATIONS_GETUI_MASTER_SECRET";
pub(crate) const GETUI_INTENT_ENV: &str = "SYNCWAVE_NOTIFICATIONS_GETUI_INTENT";
pub(crate) const GETUI_CHANNEL_ID_ENV: &str = "SYNCWAVE_NOTIFICATIONS_GETUI_CHANNEL_ID";
pub(crate) const GETUI_CHANNEL_NAME_ENV: &str = "SYNCWAVE_NOTIFICATIONS_GETUI_CHANNEL_NAME";
pub(crate) const JPUSH_PUSH_URL_ENV: &str = "SYNCWAVE_NOTIFICATIONS_JPUSH_PUSH_URL";
pub(crate) const JPUSH_APP_KEY_ENV: &str = "SYNCWAVE_NOTIFICATIONS_JPUSH_APP_KEY";
pub(crate) const JPUSH_MASTER_SECRET_ENV: &str = "SYNCWAVE_NOTIFICATIONS_JPUSH_MASTER_SECRET";
pub(crate) const JPUSH_PUSH_INTENT_ENV: &str = "SYNCWAVE_NOTIFICATIONS_JPUSH_PUSH_INTENT";
pub(crate) const IOS_PUSH_PRODUCTION_ENV: &str = "SYNCWAVE_NOTIFICATIONS_IOS_PUSH_PRODUCTION";
pub(crate) const IOS_PUSH_SOUND_ENV: &str = "SYNCWAVE_NOTIFICATIONS_IOS_PUSH_SOUND";

#[derive(Clone)]
pub(crate) struct ProviderSettings {
    pub(crate) enabled: EnabledProviders,
    pub(crate) fcm: Option<FcmSettings>,
    pub(crate) getui: Option<GetuiSettings>,
    pub(crate) jpush: Option<JpushSettings>,
    pub(crate) ios: IosPushSettings,
}

#[derive(Clone)]
pub(crate) struct FcmSettings {
    pub(crate) credentials_file: Option<String>,
    pub(crate) auth_url: Option<String>,
}

#[derive(Clone)]
pub(crate) struct GetuiSettings {
    pub(crate) push_url: String,
    pub(crate) app_key: String,
    pub(crate) master_secret: String,
    pub(crate) intent: String,
    pub(crate) channel_id: String,
    pub(crate) channel_name: String,
}

#[derive(Clone)]
pub(crate) struct JpushSettings {
    pub(crate) push_url: String,
    pub(crate) app_key: String,
    pub(crate) master_secret: String,
    pub(crate) push_intent: String,
}

#[derive(Clone)]
pub(crate) struct IosPushSettings {
    pub(crate) production: bool,
    pub(crate) fallback_sound: String,
}

impl Default for IosPushSettings {
    fn default() -> Self {
        Self {
            production: false,
            fallback_sound: "default".to_string(),
        }
    }
}

impl fmt::Debug for ProviderSettings {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ProviderSettings")
            .field("enabled", &self.enabled_names())
            .field("fcm_configured", &self.fcm.is_some())
            .field("getui_configured", &self.getui.is_some())
            .field("jpush_configured", &self.jpush.is_some())
            .field("ios_production", &self.ios.production)
            .finish()
    }
}

impl ProviderSettings {
    pub(crate) fn load(get: impl Fn(&str) -> Option<String>) -> Result<Self, SafeError> {
        let enabled = EnabledProviders::load(&get)?;
        let fcm = if enabled.is_enabled("fcm") {
            Some(FcmSettings::load(&get)?)
        } else {
            None
        };
        let getui = if enabled.is_enabled("getui") {
            Some(GetuiSettings::load(&get)?)
        } else {
            None
        };
        let jpush = if enabled.is_enabled("jpush") {
            Some(JpushSettings::load(&get)?)
        } else {
            None
        };
        let ios = if enabled.any() {
            IosPushSettings::load(&get)?
        } else {
            IosPushSettings::default()
        };
        Ok(Self {
            enabled,
            fcm,
            getui,
            jpush,
            ios,
        })
    }

    pub(crate) fn enabled_names(&self) -> Vec<&'static str> {
        self.enabled.names()
    }
}

impl FcmSettings {
    fn load(get: impl Fn(&str) -> Option<String>) -> Result<Self, SafeError> {
        let credentials_file = optional_value(&get, FCM_CREDENTIALS_FILE_ENV, 4096)?;
        let auth_url = optional_value(&get, FCM_AUTH_URL_ENV, 4096)?;
        if credentials_file.is_none() && auth_url.is_none() {
            return Err(SafeError(MISSING_PROVIDER_VALUE));
        }
        if credentials_file.is_none() {
            if let Some(url) = auth_url.as_deref() {
                if !valid_auth_url(url) {
                    return Err(SafeError(INVALID_PROVIDER_URL));
                }
            }
        }
        Ok(Self {
            credentials_file,
            auth_url,
        })
    }
}

impl GetuiSettings {
    fn load(get: impl Fn(&str) -> Option<String>) -> Result<Self, SafeError> {
        let push_url = required_value(&get, GETUI_PUSH_URL_ENV, 2048)?;
        if !valid_provider_url(&push_url) {
            return Err(SafeError(INVALID_PROVIDER_URL));
        }
        Ok(Self {
            push_url,
            app_key: required_value(&get, GETUI_APP_KEY_ENV, 512)?,
            master_secret: required_value(&get, GETUI_MASTER_SECRET_ENV, 1024)?,
            intent: required_value(&get, GETUI_INTENT_ENV, 2048)?,
            channel_id: required_value(&get, GETUI_CHANNEL_ID_ENV, 256)?,
            channel_name: required_value(&get, GETUI_CHANNEL_NAME_ENV, 256)?,
        })
    }
}

impl JpushSettings {
    fn load(get: impl Fn(&str) -> Option<String>) -> Result<Self, SafeError> {
        let push_url = required_value(&get, JPUSH_PUSH_URL_ENV, 2048)?;
        if !valid_provider_url(&push_url) {
            return Err(SafeError(INVALID_PROVIDER_URL));
        }
        Ok(Self {
            push_url,
            app_key: required_value(&get, JPUSH_APP_KEY_ENV, 512)?,
            master_secret: required_value(&get, JPUSH_MASTER_SECRET_ENV, 1024)?,
            push_intent: required_value(&get, JPUSH_PUSH_INTENT_ENV, 2048)?,
        })
    }
}

impl IosPushSettings {
    fn load(get: impl Fn(&str) -> Option<String>) -> Result<Self, SafeError> {
        let production = match optional_value(&get, IOS_PUSH_PRODUCTION_ENV, 16)? {
            Some(raw) => match raw.to_ascii_lowercase().as_str() {
                "true" | "1" => true,
                "false" | "0" => false,
                _ => return Err(SafeError(INVALID_IOS_PRODUCTION)),
            },
            None => false,
        };
        let fallback_sound =
            optional_value(&get, IOS_PUSH_SOUND_ENV, 128)?.unwrap_or_else(|| "default".into());
        Ok(Self {
            production,
            fallback_sound,
        })
    }
}

fn optional_value(
    get: &impl Fn(&str) -> Option<String>,
    name: &str,
    max_chars: usize,
) -> Result<Option<String>, SafeError> {
    let Some(raw) = get(name) else {
        return Ok(None);
    };
    let value = raw.trim();
    if value.is_empty() {
        return Ok(None);
    }
    if value.chars().any(char::is_control) || value.chars().count() > max_chars {
        return Err(SafeError(INVALID_PROVIDER_VALUE));
    }
    Ok(Some(value.to_string()))
}

fn required_value(
    get: &impl Fn(&str) -> Option<String>,
    name: &str,
    max_chars: usize,
) -> Result<String, SafeError> {
    optional_value(get, name, max_chars)?.ok_or(SafeError(MISSING_PROVIDER_VALUE))
}

fn valid_provider_url(raw: &str) -> bool {
    let Ok(url) = Url::parse(raw) else {
        return false;
    };
    matches!(url.scheme(), "http" | "https")
        && url.host_str().is_some()
        && url.username().is_empty()
        && url.password().is_none()
        && url.query().is_none()
        && url.fragment().is_none()
}

fn valid_auth_url(raw: &str) -> bool {
    let Ok(url) = Url::parse(raw) else {
        return false;
    };
    matches!(url.scheme(), "http" | "https")
        && url.host_str().is_some()
        && url.username().is_empty()
        && url.password().is_none()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn enabled(values: &mut BTreeMap<String, String>, providers: &str) {
        values.insert(
            "SYNCWAVE_NOTIFICATIONS_ENABLED_PROVIDERS".into(),
            providers.into(),
        );
    }

    fn full(values: &mut BTreeMap<String, String>) {
        values.insert(
            "SYNCWAVE_NOTIFICATIONS_ENABLED_PROVIDERS".into(),
            "fcm,getui,jpush".into(),
        );
        values.insert(
            "SYNCWAVE_NOTIFICATIONS_FCM_CREDENTIALS_FILE".into(),
            "/tmp/fcm.json".into(),
        );
        for (key, value) in [
            (
                "SYNCWAVE_NOTIFICATIONS_GETUI_PUSH_URL",
                "https://getui.example/v2/app",
            ),
            ("SYNCWAVE_NOTIFICATIONS_GETUI_APP_KEY", "getui-app"),
            ("SYNCWAVE_NOTIFICATIONS_GETUI_MASTER_SECRET", "getui-secret"),
            ("SYNCWAVE_NOTIFICATIONS_GETUI_INTENT", "intent:#Intent;end"),
            ("SYNCWAVE_NOTIFICATIONS_GETUI_CHANNEL_ID", "channel"),
            ("SYNCWAVE_NOTIFICATIONS_GETUI_CHANNEL_NAME", "Channel"),
            (
                "SYNCWAVE_NOTIFICATIONS_JPUSH_PUSH_URL",
                "https://jpush.example/v3/push",
            ),
            ("SYNCWAVE_NOTIFICATIONS_JPUSH_APP_KEY", "jpush-app"),
            ("SYNCWAVE_NOTIFICATIONS_JPUSH_MASTER_SECRET", "jpush-secret"),
            (
                "SYNCWAVE_NOTIFICATIONS_JPUSH_PUSH_INTENT",
                "intent:#Intent;end",
            ),
        ] {
            values.insert(key.into(), value.into());
        }
    }

    fn load(values: &BTreeMap<String, String>) -> Result<ProviderSettings, SafeError> {
        ProviderSettings::load(|key| values.get(key).cloned())
    }

    #[test]
    fn disabled_providers_do_not_require_credentials() {
        let settings = load(&BTreeMap::new()).expect("default settings");
        assert!(settings.fcm.is_none());
        assert!(settings.getui.is_none());
        assert!(settings.jpush.is_none());
        assert_eq!(settings.enabled_names(), Vec::<&str>::new());

        let mut values = BTreeMap::new();
        enabled(&mut values, "fcm");
        assert_eq!(
            load(&values).expect_err("missing FCM credentials").0,
            MISSING_PROVIDER_VALUE
        );
    }

    #[test]
    fn enabled_providers_require_all_fields_and_valid_urls() {
        let mut values = BTreeMap::new();
        full(&mut values);
        let settings = load(&values).expect("complete provider settings");
        assert_eq!(settings.enabled_names(), vec!["fcm", "getui", "jpush"]);
        assert!(settings.fcm.is_some());
        assert!(settings.getui.is_some());
        assert!(settings.jpush.is_some());
        assert!(!settings.ios.production);
        assert_eq!(settings.ios.fallback_sound, "default");

        for key in [
            GETUI_PUSH_URL_ENV,
            GETUI_APP_KEY_ENV,
            GETUI_MASTER_SECRET_ENV,
            GETUI_INTENT_ENV,
            GETUI_CHANNEL_ID_ENV,
            GETUI_CHANNEL_NAME_ENV,
            JPUSH_PUSH_URL_ENV,
            JPUSH_APP_KEY_ENV,
            JPUSH_MASTER_SECRET_ENV,
            JPUSH_PUSH_INTENT_ENV,
        ] {
            let mut missing = values.clone();
            missing.remove(key);
            assert_eq!(
                load(&missing)
                    .expect_err("missing enabled provider value")
                    .0,
                MISSING_PROVIDER_VALUE,
                "{key}"
            );
        }

        let mut invalid_url = values.clone();
        invalid_url.insert(
            GETUI_PUSH_URL_ENV.into(),
            "https://user:pass@getui.example/v2/app".into(),
        );
        assert_eq!(
            load(&invalid_url).expect_err("URL with credentials").0,
            INVALID_PROVIDER_URL
        );
        let mut invalid_auth_url = values.clone();
        invalid_auth_url.remove("SYNCWAVE_NOTIFICATIONS_FCM_CREDENTIALS_FILE");
        invalid_auth_url.insert(
            "SYNCWAVE_NOTIFICATIONS_FCM_AUTH_URL".into(),
            "ftp://credentials.example/file".into(),
        );
        assert_eq!(
            load(&invalid_auth_url).expect_err("non-HTTP auth URL").0,
            INVALID_PROVIDER_URL
        );
        let mut invalid_ios = values;
        invalid_ios.insert(IOS_PUSH_PRODUCTION_ENV.into(), "sometimes".into());
        assert_eq!(
            load(&invalid_ios).expect_err("invalid iOS production").0,
            INVALID_IOS_PRODUCTION
        );
    }

    #[test]
    fn provider_settings_debug_redacts_secrets() {
        let mut values = BTreeMap::new();
        full(&mut values);
        let settings = load(&values).expect("settings");
        let rendered = format!("{settings:?}");
        assert!(rendered.contains("fcm_configured: true"));
        assert!(!rendered.contains("getui-secret"));
        assert!(!rendered.contains("jpush-secret"));
        assert!(!rendered.contains("credentials_file"));
    }
}
