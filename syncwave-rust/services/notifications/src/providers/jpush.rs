//! JPush REST API v3 adapter (task 9.7).
//!
//! Targets a single JPush registration id and uses the baseline alias-free
//! audience. The adapter returns classified outcomes and never logs the
//! provider token or Basic credential.

use super::config::{IosPushSettings, JpushSettings};
use super::delivery::{
    transport_outcome, DeliveryOutcome, ProviderMessage, PROVIDER_AUTH_FAILED,
    PROVIDER_RATE_LIMITED, PROVIDER_REJECTED, PROVIDER_UNAVAILABLE,
};
use base64::{engine::general_purpose::STANDARD, Engine as _};
use reqwest::{header::AUTHORIZATION, header::CONTENT_TYPE, Client, StatusCode};
use serde_json::{json, Map, Value};
use std::sync::Arc;

const INVALID_TARGET_CODE: i64 = 1011;
const INTERNAL_ERROR_CODE: i64 = 1000;

#[derive(Clone)]
pub(crate) struct JpushClient {
    http: Client,
    settings: Arc<JpushSettings>,
    ios: IosPushSettings,
}

impl JpushClient {
    pub(crate) fn new(settings: &JpushSettings, ios: IosPushSettings, http: Client) -> Self {
        Self {
            http,
            settings: Arc::new(settings.clone()),
            ios,
        }
    }

    pub(crate) async fn send(&self, message: &ProviderMessage) -> DeliveryOutcome {
        let payload = build_push_request(&self.settings, &self.ios, message);
        let authorization = format!(
            "Basic {}",
            STANDARD.encode(format!(
                "{}:{}",
                self.settings.app_key, self.settings.master_secret
            ))
        );
        let response = self
            .http
            .post(&self.settings.push_url)
            .header(AUTHORIZATION, authorization)
            .header(CONTENT_TYPE, "application/json")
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
        classify_jpush_response(status, parsed.as_ref())
    }
}

fn build_push_request(
    settings: &JpushSettings,
    ios: &IosPushSettings,
    message: &ProviderMessage,
) -> Value {
    let sound = if message.ios_push_sound.is_empty() {
        ios.fallback_sound.as_str()
    } else {
        message.ios_push_sound.as_str()
    };
    let mut extras = Map::new();
    if !message.ex.is_empty() {
        extras.insert("ex".into(), json!(message.ex));
    }
    extras.insert("intent_id".into(), json!(message.intent_id.to_string()));
    extras.insert("task_id".into(), json!(message.task_id.to_string()));
    let extras = Value::Object(extras);
    let mut ios_notification = json!({
        "alert": {
            "title": message.title,
            "body": message.body,
        },
        "sound": sound,
        "extras": extras,
        "mutable-content": true,
    });
    if let Some(badge) = message.badge {
        ios_notification["badge"] = json!(badge.to_string());
    }
    let android_notification = json!({
        "alert": message.body,
        "title": message.title,
        "intent": { "url": settings.push_intent },
        "extras": extras,
    });
    json!({
        "platform": [message.platform],
        "audience": { "registration_id": [message.token] },
        "notification": {
            "alert": message.body,
            "android": android_notification,
            "ios": ios_notification,
        },
        "message": {
            "msg_content": message.body,
            "title": message.title,
            "extras": extras,
        },
        "options": {
            "apns_production": ios.production,
        },
    })
}

fn classify_jpush_response(status: StatusCode, parsed: Option<&Value>) -> DeliveryOutcome {
    let error_code = jpush_error_code(parsed);
    let provider_code = error_code
        .map(|code| code.to_string())
        .unwrap_or_else(|| status.as_u16().to_string());
    let provider_code = Some(provider_code.as_str());
    if error_code == Some(INVALID_TARGET_CODE) {
        return DeliveryOutcome::invalid_token(provider_code);
    }
    if status.is_success() {
        if error_code.is_some_and(|code| code != 0) {
            if error_code == Some(INTERNAL_ERROR_CODE) {
                return DeliveryOutcome::retryable(PROVIDER_UNAVAILABLE, provider_code);
            }
            return DeliveryOutcome::permanent(PROVIDER_REJECTED, provider_code);
        }
        if let Some(message_id) = jpush_message_id(parsed) {
            return DeliveryOutcome::success(Some(&message_id));
        }
        if parsed
            .and_then(|value| value.get("sendno"))
            .is_some_and(|value| !value.is_null())
        {
            return DeliveryOutcome::success(None);
        }
        return DeliveryOutcome::unknown(Some("response_json"));
    }
    match status.as_u16() {
        401 | 403 => DeliveryOutcome::permanent(PROVIDER_AUTH_FAILED, provider_code),
        429 => DeliveryOutcome::retryable(PROVIDER_RATE_LIMITED, provider_code),
        500..=599 => DeliveryOutcome::retryable(PROVIDER_UNAVAILABLE, provider_code),
        400..=499 => DeliveryOutcome::permanent(PROVIDER_REJECTED, provider_code),
        _ => DeliveryOutcome::unknown(provider_code),
    }
}

fn jpush_error_code(parsed: Option<&Value>) -> Option<i64> {
    let value = parsed?.get("errcode")?;
    value
        .as_i64()
        .or_else(|| value.as_str().and_then(|raw| raw.parse::<i64>().ok()))
}

fn jpush_message_id(parsed: Option<&Value>) -> Option<String> {
    let value = parsed?.get("msg_id")?;
    let id = value
        .as_str()
        .map(str::to_string)
        .or_else(|| value.as_i64().map(|id| id.to_string()))?;
    if id.is_empty() {
        None
    } else {
        Some(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settings() -> JpushSettings {
        JpushSettings {
            push_url: "https://jpush.example/v3/push".into(),
            app_key: "jpush-app".into(),
            master_secret: "jpush-secret".into(),
            push_intent: "intent:#Intent;end".into(),
        }
    }

    fn message() -> ProviderMessage {
        ProviderMessage {
            token: "jpush-registration".into(),
            platform: "ios".into(),
            title: "title".into(),
            body: "body".into(),
            ex: "ex".into(),
            ios_push_sound: "sound".into(),
            badge: Some(4),
            intent_id: "1".parse().unwrap(),
            task_id: "2".parse().unwrap(),
        }
    }

    #[test]
    fn request_targets_registration_id_and_carries_bounded_fields() {
        let request = build_push_request(&settings(), &IosPushSettings::default(), &message());
        assert_eq!(request["platform"][0], "ios");
        assert_eq!(
            request["audience"]["registration_id"][0],
            "jpush-registration"
        );
        assert_eq!(request["notification"]["ios"]["alert"]["title"], "title");
        assert_eq!(request["notification"]["ios"]["sound"], "sound");
        assert_eq!(request["notification"]["ios"]["badge"], "4");
        assert_eq!(request["notification"]["ios"]["extras"]["ex"], "ex");
        assert_eq!(
            request["notification"]["android"]["intent"]["url"],
            "intent:#Intent;end"
        );
        assert_eq!(request["message"]["extras"]["intent_id"], "1");
        assert_eq!(request["options"]["apns_production"], false);
    }

    #[test]
    fn response_classification_handles_success_target_and_retry_errors() {
        let success =
            classify_jpush_response(StatusCode::OK, Some(&json!({"sendno": 0, "msg_id": 12345})));
        assert_eq!(success.class, super::super::DeliveryClass::Success);
        assert_eq!(success.provider_message_id.as_deref(), Some("12345"));

        let invalid = classify_jpush_response(
            StatusCode::BAD_REQUEST,
            Some(&json!({"errcode": 1011, "errmsg": "no target"})),
        );
        assert_eq!(invalid.class, super::super::DeliveryClass::InvalidToken);
        assert_eq!(invalid.error_code, Some("push_token_invalid"));

        let auth = classify_jpush_response(
            StatusCode::UNAUTHORIZED,
            Some(&json!({"errcode": 1004, "errmsg": "auth"})),
        );
        assert_eq!(auth.class, super::super::DeliveryClass::Permanent);
        assert_eq!(auth.error_code, Some("provider_auth_failed"));

        let limited = classify_jpush_response(StatusCode::TOO_MANY_REQUESTS, None);
        assert_eq!(limited.class, super::super::DeliveryClass::Retryable);
        assert_eq!(limited.error_code, Some("provider_rate_limited"));
    }
}
