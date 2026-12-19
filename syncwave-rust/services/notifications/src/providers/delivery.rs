//! Provider delivery outcomes and safe error classification for task 9.7.
//!
//! Provider adapters never log tokens or raw provider error messages. The
//! worker will persist the stable result class and bounded provider code on
//! notification attempts in task 9.8.

use syncwave_platform::id::SnowflakeId;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeliveryClass {
    Success,
    Retryable,
    Permanent,
    InvalidToken,
    Unknown,
}

impl DeliveryClass {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Success => "success",
            Self::Retryable => "retryable",
            Self::Permanent => "permanent",
            Self::InvalidToken => "invalid_token",
            Self::Unknown => "unknown",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeliveryOutcome {
    pub class: DeliveryClass,
    pub error_code: Option<&'static str>,
    pub provider_code: Option<String>,
    pub provider_message_id: Option<String>,
}

impl DeliveryOutcome {
    pub fn success(provider_message_id: Option<&str>) -> Self {
        Self {
            class: DeliveryClass::Success,
            error_code: None,
            provider_code: None,
            provider_message_id: safe_value(provider_message_id, 256),
        }
    }

    pub fn invalid_token(provider_code: Option<&str>) -> Self {
        Self {
            class: DeliveryClass::InvalidToken,
            error_code: Some("push_token_invalid"),
            provider_code: safe_value(provider_code, 128),
            provider_message_id: None,
        }
    }

    pub fn retryable(error_code: &'static str, provider_code: Option<&str>) -> Self {
        Self {
            class: DeliveryClass::Retryable,
            error_code: Some(error_code),
            provider_code: safe_value(provider_code, 128),
            provider_message_id: None,
        }
    }

    pub fn permanent(error_code: &'static str, provider_code: Option<&str>) -> Self {
        Self {
            class: DeliveryClass::Permanent,
            error_code: Some(error_code),
            provider_code: safe_value(provider_code, 128),
            provider_message_id: None,
        }
    }

    pub fn unknown(provider_code: Option<&str>) -> Self {
        Self {
            class: DeliveryClass::Unknown,
            error_code: Some("provider_unknown_outcome"),
            provider_code: safe_value(provider_code, 128),
            provider_message_id: None,
        }
    }
}

pub fn safe_value(value: Option<&str>, max_chars: usize) -> Option<String> {
    let value: String = value?
        .chars()
        .filter(|character| !character.is_control())
        .take(max_chars)
        .collect();
    let value = value.trim();
    if value.is_empty() {
        None
    } else {
        Some(value.to_string())
    }
}

/// Message passed to one provider adapter. The token is intentionally not
/// `Debug`; callers must not log this value.
#[derive(Clone)]
pub struct ProviderMessage {
    pub token: String,
    pub platform: String,
    pub title: String,
    pub body: String,
    pub ex: String,
    pub ios_push_sound: String,
    pub badge: Option<i32>,
    pub intent_id: SnowflakeId,
    pub task_id: SnowflakeId,
}

pub(crate) fn transport_outcome(error: &reqwest::Error) -> DeliveryOutcome {
    if error.is_connect() {
        DeliveryOutcome::retryable("provider_unavailable", Some("connect"))
    } else if error.is_timeout() {
        // The request may have reached the provider; the result is not known.
        DeliveryOutcome::retryable("provider_unknown_outcome", Some("timeout"))
    } else {
        DeliveryOutcome::unknown(Some("transport"))
    }
}

pub(crate) const PROVIDER_NOT_CONFIGURED: &str = "provider_not_configured";
pub(crate) const PROVIDER_AUTH_FAILED: &str = "provider_auth_failed";
pub(crate) const PROVIDER_REJECTED: &str = "provider_rejected";
pub(crate) const PROVIDER_RATE_LIMITED: &str = "provider_rate_limited";
pub(crate) const PROVIDER_UNAVAILABLE: &str = "provider_unavailable";
