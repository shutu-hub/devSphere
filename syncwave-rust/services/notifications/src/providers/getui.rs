//! GeTui REST API v2 adapter (task 9.7).
//!
//! GeTui uses a daily auth token signed with SHA-256 and a per-CID push.
//! This implementation follows the OpenIM baseline fields while keeping each
//! target device/session independent (audience is the bounded CID).

use super::config::{GetuiSettings, IosPushSettings};
use super::delivery::{
    transport_outcome, DeliveryOutcome, ProviderMessage, PROVIDER_AUTH_FAILED,
    PROVIDER_RATE_LIMITED, PROVIDER_REJECTED, PROVIDER_UNAVAILABLE,
};
use chrono::Utc;
use reqwest::{header::CONTENT_TYPE, Client, StatusCode};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::Mutex;

const AUTH_TOKEN_INVALID_CODE: i64 = 10001;
const TARGET_INVALID_CODE: i64 = 20001;
const AUTH_PERMISSION_MIN: i64 = 10000;
const AUTH_PERMISSION_MAX: i64 = 10002;
const MAX_AUTH_LIFETIME: Duration = Duration::from_secs(23 * 60 * 60);

#[derive(Clone)]
pub(crate) struct GetuiClient {
    http: Client,
    settings: Arc<GetuiSettings>,
    ios: IosPushSettings,
    auth_cache: Arc<Mutex<Option<CachedAuth>>>,
}

struct CachedAuth {
    token: String,
    expires_at: Instant,
}

impl GetuiClient {
    pub(crate) fn new(settings: &GetuiSettings, ios: IosPushSettings, http: Client) -> Self {
        Self {
            http,
            settings: Arc::new(settings.clone()),
            ios,
            auth_cache: Arc::new(Mutex::new(None)),
        }
    }

    pub(crate) async fn send(&self, message: &ProviderMessage) -> DeliveryOutcome {
        let payload = build_push_request(&self.settings, &self.ios, message);
        let url = format!(
            "{}/push/single/cid",
            self.settings.push_url.trim_end_matches('/')
        );
        for attempt in 0..2 {
            let token = match self.auth_token().await {
                Ok(token) => token,
                Err(outcome) => return outcome,
            };
            let response = self
                .http
                .post(&url)
                .header("token", token)
                .header(CONTENT_TYPE, "application/json;charset=utf-8")
                .json(&payload)
                .send()
                .await;
            let response = match response {
                Ok(response) => response,
                Err(error) => return transport_outcome(&error),
            };
            let status = response.status();
            let body = match response.bytes().await {
                Ok(body) => body,
                Err(error) => return transport_outcome(&error),
            };
            let parsed = serde_json::from_slice::<Value>(&body).ok();
            if GetuiEnvelope::from_value(parsed.as_ref())
                .is_some_and(|envelope| envelope.code == AUTH_TOKEN_INVALID_CODE)
                && attempt == 0
            {
                self.clear_auth().await;
                continue;
            }
            return classify_getui_response(status, parsed.as_ref());
        }
        DeliveryOutcome::permanent(PROVIDER_AUTH_FAILED, Some("auth_token_expired"))
    }

    async fn auth_token(&self) -> Result<String, DeliveryOutcome> {
        {
            let cached = self.auth_cache.lock().await;
            if let Some(cached) = cached.as_ref() {
                if cached.expires_at > Instant::now() + Duration::from_secs(300) {
                    return Ok(cached.token.clone());
                }
            }
        }
        let timestamp = Utc::now().timestamp_millis().to_string();
        let sign = hex::encode(Sha256::digest(
            format!(
                "{}{}{}",
                self.settings.app_key, timestamp, self.settings.master_secret
            )
            .as_bytes(),
        ));
        let response = self
            .http
            .post(format!(
                "{}/auth",
                self.settings.push_url.trim_end_matches('/')
            ))
            .header(CONTENT_TYPE, "application/json;charset=utf-8")
            .json(&json!({
                "sign": sign,
                "timestamp": timestamp,
                "appkey": self.settings.app_key,
            }))
            .send()
            .await
            .map_err(|error| transport_outcome(&error))?;
        let status = response.status();
        let body = response
            .bytes()
            .await
            .map_err(|error| transport_outcome(&error))?;
        let parsed = serde_json::from_slice::<Value>(&body).ok();
        let envelope = GetuiEnvelope::from_value(parsed.as_ref())
            .ok_or_else(|| DeliveryOutcome::unknown(Some("auth_response")))?;
        if !status.is_success() || envelope.code != 0 {
            return Err(classify_getui_auth(status, envelope));
        }
        let data = parsed
            .as_ref()
            .and_then(|value| value.get("data"))
            .ok_or_else(|| DeliveryOutcome::unknown(Some("auth_data")))?;
        let token = data
            .get("token")
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty())
            .ok_or_else(|| DeliveryOutcome::unknown(Some("auth_token")))?;
        let lifetime = data
            .get("expire_time")
            .and_then(Value::as_str)
            .and_then(|value| value.parse::<i64>().ok())
            .and_then(|expire_ms| expire_ms.checked_sub(Utc::now().timestamp_millis()))
            .filter(|lifetime| *lifetime > 0)
            .map(|lifetime| Duration::from_millis(lifetime as u64))
            .unwrap_or(MAX_AUTH_LIFETIME)
            .min(MAX_AUTH_LIFETIME)
            .saturating_sub(Duration::from_secs(300));
        let token = token.to_string();
        {
            let mut cached = self.auth_cache.lock().await;
            *cached = Some(CachedAuth {
                token: token.clone(),
                expires_at: Instant::now() + lifetime,
            });
        }
        Ok(token)
    }

    async fn clear_auth(&self) {
        *self.auth_cache.lock().await = None;
    }
}

struct GetuiEnvelope {
    code: i64,
}

impl GetuiEnvelope {
    fn from_value(value: Option<&Value>) -> Option<Self> {
        let code = value?.get("code")?.as_i64()?;
        Some(Self { code })
    }
}

fn build_push_request(
    settings: &GetuiSettings,
    ios: &IosPushSettings,
    message: &ProviderMessage,
) -> Value {
    let sound = if message.ios_push_sound.is_empty() {
        ios.fallback_sound.as_str()
    } else {
        message.ios_push_sound.as_str()
    };
    let mut notification = json!({
        "title": message.title,
        "body": message.body,
        "click_type": "intent",
        "intent": settings.intent,
        "channel_id": settings.channel_id,
        "channel_name": settings.channel_name,
    });
    if message.platform == "android" {
        notification["channel_id"] = json!(settings.channel_id);
        notification["channel_name"] = json!(settings.channel_name);
    }
    let mut request = json!({
        "request_id": message.task_id.to_string(),
        "audience": { "cid": [message.token] },
        "push_message": { "notification": notification },
    });
    if message.platform == "ios" {
        let mut ios_channel = json!({
            "type": "notify",
            "aps": {
                "sound": sound,
                "alert": {
                    "title": message.title,
                    "body": message.body,
                }
            }
        });
        if let Some(badge) = message.badge {
            ios_channel["auto_badge"] = json!(badge.to_string());
        }
        request["push_channel"] = json!({ "ios": ios_channel });
    } else {
        request["push_channel"] = json!({
            "android": {
                "ups": {
                    "notification": {
                        "title": message.title,
                        "body": message.body,
                        "click_type": "intent",
                        "intent": settings.intent,
                        "channel_id": settings.channel_id,
                        "channel_name": settings.channel_name,
                    }
                }
            }
        });
    }
    request
}

fn classify_getui_response(status: StatusCode, parsed: Option<&Value>) -> DeliveryOutcome {
    let envelope = GetuiEnvelope::from_value(parsed);
    let provider_code = envelope
        .as_ref()
        .map(|envelope| envelope.code.to_string())
        .unwrap_or_else(|| status.as_u16().to_string());
    let provider_code = Some(provider_code.as_str());
    if let Some(envelope) = envelope {
        if envelope.code == TARGET_INVALID_CODE {
            return DeliveryOutcome::invalid_token(provider_code);
        }
        if (AUTH_PERMISSION_MIN..=AUTH_PERMISSION_MAX).contains(&envelope.code) {
            return DeliveryOutcome::permanent(PROVIDER_AUTH_FAILED, provider_code);
        }
        if status.is_success() && envelope.code == 0 {
            let message_id = parsed
                .and_then(|value| value.get("data"))
                .and_then(|data| {
                    data.get("taskid")
                        .or_else(|| data.get("taskId"))
                        .or_else(|| data.get("task_id"))
                })
                .and_then(Value::as_str);
            return DeliveryOutcome::success(message_id);
        }
        if status == StatusCode::TOO_MANY_REQUESTS {
            return DeliveryOutcome::retryable(PROVIDER_RATE_LIMITED, provider_code);
        }
        if status.is_server_error() {
            return DeliveryOutcome::retryable(PROVIDER_UNAVAILABLE, provider_code);
        }
        if status.is_client_error() || envelope.code != 0 {
            return DeliveryOutcome::permanent(PROVIDER_REJECTED, provider_code);
        }
    }
    match status.as_u16() {
        401 | 403 => DeliveryOutcome::permanent(PROVIDER_AUTH_FAILED, provider_code),
        429 => DeliveryOutcome::retryable(PROVIDER_RATE_LIMITED, provider_code),
        500..=599 => DeliveryOutcome::retryable(PROVIDER_UNAVAILABLE, provider_code),
        400..=499 => DeliveryOutcome::permanent(PROVIDER_REJECTED, provider_code),
        _ => DeliveryOutcome::unknown(provider_code),
    }
}

fn classify_getui_auth(status: StatusCode, envelope: GetuiEnvelope) -> DeliveryOutcome {
    let provider_code = envelope.code.to_string();
    if status == StatusCode::TOO_MANY_REQUESTS {
        return DeliveryOutcome::retryable(PROVIDER_RATE_LIMITED, Some(&provider_code));
    }
    if status.is_server_error() {
        return DeliveryOutcome::retryable(PROVIDER_UNAVAILABLE, Some(&provider_code));
    }
    if (AUTH_PERMISSION_MIN..=AUTH_PERMISSION_MAX).contains(&envelope.code)
        || status == StatusCode::UNAUTHORIZED
        || status == StatusCode::FORBIDDEN
    {
        return DeliveryOutcome::permanent(PROVIDER_AUTH_FAILED, Some(&provider_code));
    }
    if envelope.code != 0 {
        return DeliveryOutcome::permanent(PROVIDER_REJECTED, Some(&provider_code));
    }
    DeliveryOutcome::unknown(Some(&provider_code))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings() -> GetuiSettings {
        GetuiSettings {
            push_url: "https://getui.example/v2/app".into(),
            app_key: "app-key".into(),
            master_secret: "master-secret".into(),
            intent: "intent:#Intent;end".into(),
            channel_id: "channel".into(),
            channel_name: "Channel".into(),
        }
    }

    fn message(platform: &str) -> ProviderMessage {
        ProviderMessage {
            token: "getui-cid".into(),
            platform: platform.into(),
            title: "title".into(),
            body: "body".into(),
            ex: "ex".into(),
            ios_push_sound: "sound".into(),
            badge: Some(3),
            intent_id: "1".parse().unwrap(),
            task_id: "2".parse().unwrap(),
        }
    }

    #[test]
    fn request_targets_a_single_cid_and_platform_channel() {
        let request = build_push_request(
            &settings(),
            &IosPushSettings::default(),
            &message("android"),
        );
        assert_eq!(request["audience"]["cid"][0], "getui-cid");
        assert_eq!(request["push_message"]["notification"]["title"], "title");
        assert_eq!(
            request["push_message"]["notification"]["click_type"],
            "intent"
        );
        assert_eq!(
            request["push_message"]["notification"]["intent"],
            "intent:#Intent;end"
        );
        assert_eq!(
            request["push_channel"]["android"]["ups"]["notification"]["channel_id"],
            "channel"
        );
        assert!(request["push_channel"].get("ios").is_none());

        let request = build_push_request(&settings(), &IosPushSettings::default(), &message("ios"));
        assert!(request["push_channel"].get("android").is_none());
        assert_eq!(request["push_channel"]["ios"]["aps"]["sound"], "sound");
        assert_eq!(request["push_channel"]["ios"]["auto_badge"], "3");
        assert_eq!(
            request["push_channel"]["ios"]["aps"]["alert"]["title"],
            "title"
        );
    }

    #[test]
    fn response_classification_maps_auth_target_and_retry_errors() {
        let invalid = classify_getui_response(
            StatusCode::OK,
            Some(&json!({"code": 20001, "msg": "target invalid"})),
        );
        assert_eq!(invalid.class, super::super::DeliveryClass::InvalidToken);
        assert_eq!(invalid.error_code, Some("push_token_invalid"));

        let auth = classify_getui_response(
            StatusCode::OK,
            Some(&json!({"code": 10002, "msg": "blacklisted"})),
        );
        assert_eq!(auth.class, super::super::DeliveryClass::Permanent);
        assert_eq!(auth.error_code, Some("provider_auth_failed"));

        let success = classify_getui_response(
            StatusCode::OK,
            Some(&json!({"code": 0, "data": {"taskid": "task-1"}})),
        );
        assert_eq!(success.class, super::super::DeliveryClass::Success);
        assert_eq!(success.provider_message_id.as_deref(), Some("task-1"));

        let limited =
            classify_getui_response(StatusCode::TOO_MANY_REQUESTS, Some(&json!({"code": 0})));
        assert_eq!(limited.class, super::super::DeliveryClass::Retryable);
        assert_eq!(limited.error_code, Some("provider_rate_limited"));

        let unavailable =
            classify_getui_response(StatusCode::SERVICE_UNAVAILABLE, Some(&json!({"code": 0})));
        assert_eq!(unavailable.class, super::super::DeliveryClass::Retryable);
        assert_eq!(unavailable.error_code, Some("provider_unavailable"));
    }

    #[test]
    fn auth_failures_are_permanent_and_server_errors_are_retryable() {
        let auth = classify_getui_auth(
            StatusCode::UNAUTHORIZED,
            GetuiEnvelope::from_value(Some(&json!({"code": 10001}))).expect("envelope"),
        );
        assert_eq!(auth.class, super::super::DeliveryClass::Permanent);
        assert_eq!(auth.error_code, Some("provider_auth_failed"));
        let unavailable = classify_getui_auth(
            StatusCode::SERVICE_UNAVAILABLE,
            GetuiEnvelope::from_value(Some(&json!({"code": 0}))).expect("envelope"),
        );
        assert_eq!(unavailable.class, super::super::DeliveryClass::Retryable);
        assert_eq!(unavailable.error_code, Some("provider_unavailable"));
    }
}
