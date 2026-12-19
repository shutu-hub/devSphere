//! Push provider enablement, configuration and adapters (tasks 9.6/9.7).
//!
//! Only explicitly enabled providers may create token bindings. The provider
//! clients in this module are invoked by the worker dispatch added in task
//! 9.8.

use std::collections::HashSet;
use syncwave_platform::SafeError;

mod clients;
mod config;
mod delivery;
mod fcm;
mod getui;
mod jpush;

pub use clients::ProviderClients;
pub(crate) use config::ProviderSettings;
pub use delivery::{DeliveryClass, DeliveryOutcome, ProviderMessage};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct EnabledProviders {
    fcm: bool,
    getui: bool,
    jpush: bool,
}

impl EnabledProviders {
    pub(crate) fn load(get: impl Fn(&str) -> Option<String>) -> Result<Self, SafeError> {
        Self::parse(get("SYNCWAVE_NOTIFICATIONS_ENABLED_PROVIDERS").as_deref())
    }

    pub(crate) fn parse(raw: Option<&str>) -> Result<Self, SafeError> {
        let mut enabled = Self {
            fcm: false,
            getui: false,
            jpush: false,
        };
        let Some(raw) = raw.map(str::trim).filter(|value| !value.is_empty()) else {
            return Ok(enabled);
        };
        let mut seen = HashSet::new();
        for part in raw.split(',') {
            let provider = part.trim();
            if provider.is_empty() || !seen.insert(provider) {
                return Err(SafeError("config_invalid_notifications_enabled_providers"));
            }
            match provider {
                "fcm" => enabled.fcm = true,
                "getui" => enabled.getui = true,
                "jpush" => enabled.jpush = true,
                _ => {
                    return Err(SafeError("config_invalid_notifications_enabled_providers"));
                }
            }
        }
        Ok(enabled)
    }

    pub(crate) fn is_enabled(self, provider: &str) -> bool {
        match provider {
            "fcm" => self.fcm,
            "getui" => self.getui,
            "jpush" => self.jpush,
            _ => false,
        }
    }

    pub(crate) fn any(self) -> bool {
        self.fcm || self.getui || self.jpush
    }

    pub(crate) fn names(self) -> Vec<&'static str> {
        let mut names = Vec::with_capacity(3);
        if self.fcm {
            names.push("fcm");
        }
        if self.getui {
            names.push("getui");
        }
        if self.jpush {
            names.push("jpush");
        }
        names
    }
}

pub(crate) fn known(provider: &str) -> bool {
    matches!(provider, "fcm" | "getui" | "jpush")
}

pub(crate) fn supports_platform(provider: &str, platform: &str) -> bool {
    match provider {
        "fcm" => matches!(platform, "ios" | "android" | "web"),
        "jpush" => matches!(platform, "ios" | "android"),
        "getui" => platform == "android",
        _ => false,
    }
}

pub(crate) fn valid_provider_token(provider: &str, token: &str) -> bool {
    known(provider)
        && (1..=4096).contains(&token.len())
        && token.bytes().all(|byte| byte.is_ascii_graphic())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provider_support_matrix_is_exact() {
        for (provider, platform, expected) in [
            ("fcm", "ios", true),
            ("fcm", "android", true),
            ("fcm", "web", true),
            ("fcm", "win32", false),
            ("jpush", "ios", true),
            ("jpush", "android", true),
            ("jpush", "web", false),
            ("getui", "android", true),
            ("getui", "ios", false),
            ("getui", "web", false),
            ("unknown", "android", false),
        ] {
            assert_eq!(
                supports_platform(provider, platform),
                expected,
                "{provider}/{platform}"
            );
        }
        assert!(known("fcm"));
        assert!(known("getui"));
        assert!(known("jpush"));
        assert!(!known("apns"));
    }

    #[test]
    fn enabled_providers_are_explicit_and_validated() {
        assert_eq!(
            EnabledProviders::parse(None).expect("unset is disabled"),
            EnabledProviders {
                fcm: false,
                getui: false,
                jpush: false
            }
        );
        assert_eq!(
            EnabledProviders::parse(Some(" fcm, jpush ")).expect("trimmed list"),
            EnabledProviders {
                fcm: true,
                getui: false,
                jpush: true
            }
        );
        assert_eq!(
            EnabledProviders::parse(Some("getui")).expect("single provider"),
            EnabledProviders {
                fcm: false,
                getui: true,
                jpush: false
            }
        );
        for invalid in ["fcm,fcm", "fcm,", "apns", "fcm,apns"] {
            assert_eq!(
                EnabledProviders::parse(Some(invalid))
                    .expect_err("invalid provider list")
                    .0,
                "config_invalid_notifications_enabled_providers",
                "{invalid}"
            );
        }
        assert!(EnabledProviders::parse(Some("fcm"))
            .expect("fcm")
            .is_enabled("fcm"));
        assert!(!EnabledProviders::parse(Some("fcm"))
            .expect("fcm")
            .is_enabled("jpush"));
    }

    #[test]
    fn provider_tokens_are_bounded_printable_ascii() {
        assert!(valid_provider_token("fcm", "opaque-token"));
        assert!(valid_provider_token("jpush", "a_b:c-d.e"));
        assert!(!valid_provider_token("fcm", ""));
        assert!(!valid_provider_token("fcm", "two words"));
        assert!(!valid_provider_token("fcm", "非ascii"));
        assert!(!valid_provider_token("apns", "opaque-token"));
        assert!(!valid_provider_token("fcm", &"x".repeat(4097)));
    }
}
