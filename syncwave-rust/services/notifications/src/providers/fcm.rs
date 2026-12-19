//! Google Firebase Cloud Messaging HTTP v1 adapter (task 9.7).
//!
//! Credentials are loaded from an OpenIM-style service-account file or an
//! auth URL. The service-account JWT is signed locally with RS256 and
//! exchanged for a short-lived OAuth token. No credential or destination
//! token is logged.

use super::config::{FcmSettings, IosPushSettings};
use super::delivery::{
    transport_outcome, DeliveryOutcome, ProviderMessage, PROVIDER_AUTH_FAILED,
    PROVIDER_RATE_LIMITED, PROVIDER_REJECTED, PROVIDER_UNAVAILABLE,
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine as _};
use chrono::Utc;
use reqwest::{header::CONTENT_TYPE, Client, StatusCode};
use ring::{
    rand::SystemRandom,
    signature::{RsaKeyPair, RSA_PKCS1_SHA256},
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    fs,
    sync::Arc,
    time::{Duration, Instant},
};
use syncwave_platform::SafeError;
use tokio::sync::Mutex;
use url::Url;

const FCM_SCOPE: &str = "https://www.googleapis.com/auth/firebase.messaging";
const DEFAULT_TOKEN_URI: &str = "https://oauth2.googleapis.com/token";
const MAX_CREDENTIAL_BYTES: usize = 64 * 1024;

#[derive(Clone)]
pub(crate) struct FcmClient {
    http: Client,
    service: Arc<FcmService>,
    send_url: String,
    ios: IosPushSettings,
    token_cache: Arc<Mutex<Option<CachedAccessToken>>>,
}

struct FcmService {
    client_email: String,
    token_uri: String,
    key_id: Option<String>,
    key_pair: RsaKeyPair,
}

struct CachedAccessToken {
    value: String,
    expires_at: Instant,
}

#[derive(Deserialize)]
struct ServiceAccountJson {
    #[serde(rename = "type")]
    kind: Option<String>,
    project_id: String,
    private_key_id: Option<String>,
    private_key: String,
    client_email: String,
    token_uri: Option<String>,
}

#[derive(Deserialize)]
struct OAuthTokenResponse {
    access_token: String,
    expires_in: i64,
}

impl FcmClient {
    pub(crate) async fn connect(
        settings: &FcmSettings,
        ios: IosPushSettings,
        http: Client,
    ) -> Result<Self, SafeError> {
        let credentials = load_credentials(settings, &http).await?;
        let (service, project_id) = FcmService::from_json(&credentials)?;
        Ok(Self {
            http,
            service: Arc::new(service),
            send_url: format!("https://fcm.googleapis.com/v1/projects/{project_id}/messages:send"),
            ios,
            token_cache: Arc::new(Mutex::new(None)),
        })
    }

    pub(crate) async fn send(&self, message: &ProviderMessage) -> DeliveryOutcome {
        let payload = build_request(message, &self.ios);
        for attempt in 0..2 {
            let access_token = match self.access_token().await {
                Ok(token) => token,
                Err(outcome) => return outcome,
            };
            let response = self
                .http
                .post(&self.send_url)
                .bearer_auth(access_token)
                .json(&payload)
                .send()
                .await;
            let response = match response {
                Ok(response) => response,
                Err(error) => return transport_outcome(&error),
            };
            let status = response.status();
            if status == StatusCode::UNAUTHORIZED && attempt == 0 {
                self.clear_access_token().await;
                continue;
            }
            let body = match response.bytes().await {
                Ok(body) => body,
                Err(error) => return transport_outcome(&error),
            };
            return classify_fcm_response(status, &body);
        }
        DeliveryOutcome::permanent(PROVIDER_AUTH_FAILED, Some("unauthenticated"))
    }

    async fn access_token(&self) -> Result<String, DeliveryOutcome> {
        {
            let cached = self.token_cache.lock().await;
            if let Some(cached) = cached.as_ref() {
                if cached.expires_at > Instant::now() + Duration::from_secs(60) {
                    return Ok(cached.value.clone());
                }
            }
        }
        let assertion = build_assertion(&self.service).map_err(|_| {
            DeliveryOutcome::permanent(PROVIDER_AUTH_FAILED, Some("assertion_build_failed"))
        })?;
        let form = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("grant_type", "urn:ietf:params:oauth:grant-type:jwt-bearer")
            .append_pair("assertion", &assertion)
            .finish();
        let response = self
            .http
            .post(&self.service.token_uri)
            .header(CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body(form)
            .send()
            .await
            .map_err(|error| transport_outcome(&error))?;
        let status = response.status();
        let body = response
            .bytes()
            .await
            .map_err(|error| transport_outcome(&error))?;
        if !status.is_success() {
            return Err(classify_oauth_error(status, &body));
        }
        let parsed: OAuthTokenResponse = serde_json::from_slice(&body)
            .map_err(|_| DeliveryOutcome::unknown(Some("oauth_json")))?;
        if parsed.access_token.is_empty() || parsed.expires_in <= 0 {
            return Err(DeliveryOutcome::unknown(Some("oauth_response")));
        }
        let lifetime = Duration::from_secs(parsed.expires_in as u64);
        let expires_at = Instant::now() + lifetime.saturating_sub(Duration::from_secs(60));
        let value = parsed.access_token;
        {
            let mut cached = self.token_cache.lock().await;
            *cached = Some(CachedAccessToken {
                value: value.clone(),
                expires_at,
            });
        }
        Ok(value)
    }

    async fn clear_access_token(&self) {
        *self.token_cache.lock().await = None;
    }
}

impl FcmService {
    fn from_json(raw: &str) -> Result<(Self, String), SafeError> {
        let credentials: ServiceAccountJson = serde_json::from_str(raw)
            .map_err(|_| SafeError("notifications_fcm_credentials_invalid"))?;
        if credentials
            .kind
            .as_deref()
            .is_some_and(|kind| kind != "service_account")
        {
            return Err(SafeError("notifications_fcm_credentials_invalid"));
        }
        let project_id = valid_project_id(&credentials.project_id)
            .ok_or(SafeError("notifications_fcm_credentials_invalid"))?;
        if !valid_client_email(&credentials.client_email) {
            return Err(SafeError("notifications_fcm_credentials_invalid"));
        }
        let token_uri = credentials
            .token_uri
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .unwrap_or(DEFAULT_TOKEN_URI);
        if !valid_token_uri(token_uri) {
            return Err(SafeError("notifications_fcm_credentials_invalid"));
        }
        let key_der = decode_private_key(&credentials.private_key)?;
        let key_pair = RsaKeyPair::from_pkcs8(&key_der)
            .map_err(|_| SafeError("notifications_fcm_private_key_invalid"))?;
        let key_id = credentials
            .private_key_id
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty());
        Ok((
            Self {
                client_email: credentials.client_email.trim().to_string(),
                token_uri: token_uri.to_string(),
                key_id,
                key_pair,
            },
            project_id,
        ))
    }
}

async fn load_credentials(settings: &FcmSettings, http: &Client) -> Result<String, SafeError> {
    if let Some(path) = settings.credentials_file.as_deref() {
        let metadata = fs::metadata(path)
            .map_err(|_| SafeError("notifications_fcm_credentials_unavailable"))?;
        if metadata.len() > MAX_CREDENTIAL_BYTES as u64 {
            return Err(SafeError("notifications_fcm_credentials_invalid"));
        }
        return fs::read_to_string(path)
            .map_err(|_| SafeError("notifications_fcm_credentials_unavailable"));
    }
    let Some(url) = settings.auth_url.as_deref() else {
        return Err(SafeError("config_missing_notifications_provider_value"));
    };
    let response = http
        .get(url)
        .send()
        .await
        .map_err(|_| SafeError("notifications_fcm_credentials_unavailable"))?;
    if !response.status().is_success()
        || response
            .content_length()
            .is_some_and(|length| length > MAX_CREDENTIAL_BYTES as u64)
    {
        return Err(SafeError("notifications_fcm_credentials_unavailable"));
    }
    let body = response
        .bytes()
        .await
        .map_err(|_| SafeError("notifications_fcm_credentials_unavailable"))?;
    if body.len() > MAX_CREDENTIAL_BYTES {
        return Err(SafeError("notifications_fcm_credentials_invalid"));
    }
    String::from_utf8(body.to_vec()).map_err(|_| SafeError("notifications_fcm_credentials_invalid"))
}

fn decode_private_key(pem: &str) -> Result<Vec<u8>, SafeError> {
    const BEGIN: &str = "-----BEGIN PRIVATE KEY-----";
    const END: &str = "-----END PRIVATE KEY-----";
    let normalized = pem.trim().replace("\r\n", "\n");
    let Some(rest) = normalized.strip_prefix(BEGIN) else {
        return Err(SafeError("notifications_fcm_private_key_invalid"));
    };
    let Some(inner) = rest.strip_suffix(END) else {
        return Err(SafeError("notifications_fcm_private_key_invalid"));
    };
    let body: String = inner
        .chars()
        .filter(|character| !character.is_whitespace())
        .collect();
    base64::engine::general_purpose::STANDARD
        .decode(body)
        .map_err(|_| SafeError("notifications_fcm_private_key_invalid"))
}

fn build_assertion(service: &FcmService) -> Result<String, SafeError> {
    let now = Utc::now().timestamp();
    if now <= 0 {
        return Err(SafeError("notifications_fcm_assertion_clock_invalid"));
    }
    let mut header = serde_json::Map::new();
    header.insert("alg".into(), json!("RS256"));
    header.insert("typ".into(), json!("JWT"));
    if let Some(key_id) = service.key_id.as_deref() {
        header.insert("kid".into(), json!(key_id));
    }
    let claims = json!({
        "iss": service.client_email,
        "scope": FCM_SCOPE,
        "aud": service.token_uri,
        "iat": now,
        "exp": now + 3600,
    });
    let header_json =
        serde_json::to_vec(&header).map_err(|_| SafeError("notifications_fcm_assertion_failed"))?;
    let claims_json =
        serde_json::to_vec(&claims).map_err(|_| SafeError("notifications_fcm_assertion_failed"))?;
    let header = URL_SAFE_NO_PAD.encode(header_json);
    let claims = URL_SAFE_NO_PAD.encode(claims_json);
    let signing_input = format!("{header}.{claims}");
    let rng = SystemRandom::new();
    let mut signature = vec![0u8; service.key_pair.public().modulus_len()];
    service
        .key_pair
        .sign(
            &RSA_PKCS1_SHA256,
            &rng,
            signing_input.as_bytes(),
            &mut signature,
        )
        .map_err(|_| SafeError("notifications_fcm_assertion_failed"))?;
    Ok(format!(
        "{signing_input}.{}",
        URL_SAFE_NO_PAD.encode(signature)
    ))
}

fn build_request(message: &ProviderMessage, ios: &IosPushSettings) -> Value {
    let mut data = json!({
        "ex": message.ex,
        "intent_id": message.intent_id.to_string(),
        "task_id": message.task_id.to_string(),
    });
    if data["ex"].as_str().is_some_and(str::is_empty) {
        data.as_object_mut().expect("data object").remove("ex");
    }
    let mut payload = json!({
        "token": message.token,
        "notification": {
            "title": message.title,
            "body": message.body,
        },
        "data": data,
    });
    if message.platform == "ios" {
        let sound = if message.ios_push_sound.is_empty() {
            ios.fallback_sound.as_str()
        } else {
            message.ios_push_sound.as_str()
        };
        let mut aps = serde_json::Map::new();
        if !sound.is_empty() {
            aps.insert("sound".into(), json!(sound));
        }
        if let Some(badge) = message.badge {
            aps.insert("badge".into(), json!(badge));
        }
        if !aps.is_empty() {
            payload["apns"] = json!({ "payload": { "aps": aps } });
        }
    }
    json!({ "message": payload })
}

fn classify_fcm_response(status: StatusCode, body: &[u8]) -> DeliveryOutcome {
    let parsed = serde_json::from_slice::<Value>(body).ok();
    if status.is_success() {
        return parsed
            .as_ref()
            .and_then(|value| value.get("name"))
            .and_then(Value::as_str)
            .filter(|name| !name.is_empty())
            .map(|name| DeliveryOutcome::success(Some(name)))
            .unwrap_or_else(|| DeliveryOutcome::unknown(Some("response_json")));
    }
    classify_fcm_error(status, parsed.as_ref())
}

fn classify_fcm_error(status: StatusCode, parsed: Option<&Value>) -> DeliveryOutcome {
    let status_code = fcm_error_status(parsed);
    let detail_code = fcm_error_code(parsed);
    let message_mismatch = parsed
        .and_then(|value| value.pointer("/error/message"))
        .and_then(Value::as_str)
        .is_some_and(|message| message.to_ascii_lowercase().contains("sender id mismatch"));
    let provider_code = detail_code.as_deref().or(status_code).map(str::to_string);
    let provider_code = provider_code.as_deref();
    if status == StatusCode::NOT_FOUND
        || detail_code.as_deref() == Some("UNREGISTERED")
        || status_code == Some("UNREGISTERED")
        || detail_code.as_deref() == Some("SENDER_ID_MISMATCH")
        || status_code == Some("SENDER_ID_MISMATCH")
        || message_mismatch
    {
        return DeliveryOutcome::invalid_token(provider_code);
    }
    match status.as_u16() {
        401 | 403 => DeliveryOutcome::permanent(PROVIDER_AUTH_FAILED, provider_code),
        429 => DeliveryOutcome::retryable(PROVIDER_RATE_LIMITED, provider_code),
        500..=599 => DeliveryOutcome::retryable(PROVIDER_UNAVAILABLE, provider_code),
        400..=499 => DeliveryOutcome::permanent(PROVIDER_REJECTED, provider_code),
        _ => DeliveryOutcome::unknown(provider_code),
    }
}

fn classify_oauth_error(status: StatusCode, body: &[u8]) -> DeliveryOutcome {
    let parsed = serde_json::from_slice::<Value>(body).ok();
    let provider_code = parsed
        .as_ref()
        .and_then(|value| value.get("error"))
        .and_then(Value::as_str)
        .map(str::to_string);
    let provider_code = provider_code.as_deref();
    match status.as_u16() {
        429 => DeliveryOutcome::retryable(PROVIDER_RATE_LIMITED, provider_code),
        500..=599 => DeliveryOutcome::retryable(PROVIDER_UNAVAILABLE, provider_code),
        400..=499 => DeliveryOutcome::permanent(PROVIDER_AUTH_FAILED, provider_code),
        _ => DeliveryOutcome::unknown(provider_code),
    }
}

fn fcm_error_status(parsed: Option<&Value>) -> Option<&str> {
    parsed?.pointer("/error/status").and_then(Value::as_str)
}

fn fcm_error_code(parsed: Option<&Value>) -> Option<String> {
    let details = parsed?.pointer("/error/details")?.as_array()?;
    details.iter().find_map(|detail| {
        detail
            .get("errorCode")
            .and_then(Value::as_str)
            .map(str::to_string)
    })
}

fn valid_project_id(value: &str) -> Option<String> {
    let value = value.trim();
    if value.is_empty()
        || value.len() > 128
        || value == "."
        || value == ".."
        || !value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_'))
    {
        return None;
    }
    Some(value.to_string())
}

fn valid_client_email(value: &str) -> bool {
    let value = value.trim();
    !value.is_empty()
        && value.len() <= 320
        && value.contains('@')
        && !value
            .chars()
            .any(|character| character.is_control() || character.is_whitespace())
}

fn valid_token_uri(value: &str) -> bool {
    let Ok(url) = Url::parse(value) else {
        return false;
    };
    url.scheme() == "https"
        && url.host_str().is_some()
        && url.username().is_empty()
        && url.password().is_none()
        && url.fragment().is_none()
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;
    use std::path::PathBuf;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    fn fixture() -> String {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/fcm-test-service-account.json");
        fs::read_to_string(path).expect("test FCM service-account fixture")
    }

    fn message() -> ProviderMessage {
        ProviderMessage {
            token: "fcm-test-token".into(),
            platform: "ios".into(),
            title: "title".into(),
            body: "body".into(),
            ex: "ex".into(),
            ios_push_sound: "default".into(),
            badge: Some(7),
            intent_id: "1".parse().unwrap(),
            task_id: "2".parse().unwrap(),
        }
    }

    #[test]
    fn service_account_jwt_is_rs256_and_has_google_claims() {
        let (service, project_id) = FcmService::from_json(&fixture()).expect("valid fixture");
        assert_eq!(project_id, "syncwave-test-project");
        let assertion = build_assertion(&service).expect("assertion");
        let parts: Vec<&str> = assertion.split('.').collect();
        assert_eq!(parts.len(), 3);
        let header: Value =
            serde_json::from_slice(&URL_SAFE_NO_PAD.decode(parts[0]).expect("header segment"))
                .expect("header JSON");
        assert_eq!(header["alg"], "RS256");
        assert_eq!(header["typ"], "JWT");
        let claims: Value =
            serde_json::from_slice(&URL_SAFE_NO_PAD.decode(parts[1]).expect("claims segment"))
                .expect("claims JSON");
        assert_eq!(
            claims["iss"],
            "syncwave-test@syncwave-test-project.iam.gserviceaccount.com"
        );
        assert_eq!(claims["scope"], FCM_SCOPE);
        assert_eq!(claims["aud"], "https://oauth2.googleapis.com/token");
        assert!(claims["exp"].as_i64().unwrap() > claims["iat"].as_i64().unwrap());
        assert!(!URL_SAFE_NO_PAD
            .decode(parts[2])
            .expect("signature")
            .is_empty());
    }

    #[tokio::test]
    async fn credentials_file_is_validated_and_loaded() {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/fcm-test-service-account.json");
        let settings = FcmSettings {
            credentials_file: Some(path.to_string_lossy().into_owned()),
            auth_url: None,
        };
        let http = Client::builder()
            .no_proxy()
            .build()
            .expect("test HTTP client");
        let client = FcmClient::connect(&settings, IosPushSettings::default(), http)
            .await
            .expect("valid FCM credentials");
        assert!(client.service.token_uri.contains("oauth2.googleapis.com"));

        let bad = FcmSettings {
            credentials_file: Some("/definitely/missing/fcm.json".into()),
            auth_url: None,
        };
        let http = Client::builder()
            .no_proxy()
            .build()
            .expect("test HTTP client");
        let error = match FcmClient::connect(&bad, IosPushSettings::default(), http).await {
            Ok(_) => panic!("missing FCM credentials file must fail"),
            Err(error) => error,
        };
        assert_eq!(error.0, "notifications_fcm_credentials_unavailable");
        let error = match FcmService::from_json("{") {
            Ok(_) => panic!("malformed FCM credentials JSON must fail"),
            Err(error) => error,
        };
        assert_eq!(error.0, "notifications_fcm_credentials_invalid");
    }

    #[tokio::test]
    async fn credentials_can_be_loaded_from_auth_url() {
        let body = fixture();
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind test credentials server");
        let address = listener.local_addr().expect("test credentials address");
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.expect("accept credentials request");
            let mut request = vec![0u8; 4096];
            let read = stream
                .read(&mut request)
                .await
                .expect("read credentials request");
            assert!(read > 0);
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            stream
                .write_all(response.as_bytes())
                .await
                .expect("write credentials response");
            let _ = stream.shutdown().await;
        });
        let settings = FcmSettings {
            credentials_file: None,
            auth_url: Some(format!("http://{address}/credentials.json")),
        };
        let http = Client::builder()
            .no_proxy()
            .build()
            .expect("test HTTP client");
        let client = FcmClient::connect(&settings, IosPushSettings::default(), http)
            .await
            .expect("auth URL credentials");
        assert!(client.service.token_uri.contains("oauth2.googleapis.com"));
        server.await.expect("credentials server task");
    }

    #[test]
    fn request_contains_notification_data_and_ios_apns_values() {
        let payload = build_request(&message(), &IosPushSettings::default());
        assert_eq!(payload["message"]["token"], "fcm-test-token");
        assert_eq!(payload["message"]["notification"]["title"], "title");
        assert_eq!(payload["message"]["data"]["ex"], "ex");
        assert_eq!(payload["message"]["data"]["intent_id"], "1");
        assert_eq!(payload["message"]["data"]["task_id"], "2");
        assert_eq!(
            payload["message"]["apns"]["payload"]["aps"]["sound"],
            "default"
        );
        assert_eq!(payload["message"]["apns"]["payload"]["aps"]["badge"], 7);

        let mut android = message();
        android.platform = "android".into();
        let payload = build_request(&android, &IosPushSettings::default());
        assert!(payload["message"].get("apns").is_none());
    }

    #[test]
    fn fcm_response_classification_maps_token_and_retry_errors() {
        let success = classify_fcm_response(StatusCode::OK, br#"{"name":"projects/p/messages/1"}"#);
        assert_eq!(success.class, super::super::DeliveryClass::Success);
        assert_eq!(
            success.provider_message_id.as_deref(),
            Some("projects/p/messages/1")
        );

        let unregistered = classify_fcm_response(
            StatusCode::NOT_FOUND,
            br#"{"error":{"status":"UNREGISTERED","message":"unregistered"}}"#,
        );
        assert_eq!(
            unregistered.class,
            super::super::DeliveryClass::InvalidToken
        );
        assert_eq!(unregistered.error_code, Some("push_token_invalid"));

        let mismatch = classify_fcm_response(
            StatusCode::FORBIDDEN,
            br#"{"error":{"status":"PERMISSION_DENIED","details":[{"errorCode":"SENDER_ID_MISMATCH"}]}}"#,
        );
        assert_eq!(mismatch.class, super::super::DeliveryClass::InvalidToken);

        let bad_request = classify_fcm_response(
            StatusCode::BAD_REQUEST,
            br#"{"error":{"status":"INVALID_ARGUMENT","message":"bad payload"}}"#,
        );
        assert_eq!(bad_request.class, super::super::DeliveryClass::Permanent);
        assert_eq!(bad_request.error_code, Some("provider_rejected"));

        let unauthorized = classify_fcm_response(
            StatusCode::UNAUTHORIZED,
            br#"{"error":{"status":"UNAUTHENTICATED"}}"#,
        );
        assert_eq!(unauthorized.class, super::super::DeliveryClass::Permanent);
        assert_eq!(unauthorized.error_code, Some("provider_auth_failed"));

        let rate_limited = classify_fcm_response(
            StatusCode::TOO_MANY_REQUESTS,
            br#"{"error":{"status":"RESOURCE_EXHAUSTED"}}"#,
        );
        assert_eq!(rate_limited.class, super::super::DeliveryClass::Retryable);
        assert_eq!(rate_limited.error_code, Some("provider_rate_limited"));

        let unavailable = classify_fcm_response(
            StatusCode::SERVICE_UNAVAILABLE,
            br#"{"error":{"status":"UNAVAILABLE"}}"#,
        );
        assert_eq!(unavailable.class, super::super::DeliveryClass::Retryable);
        assert_eq!(unavailable.error_code, Some("provider_unavailable"));

        let unknown = classify_fcm_response(StatusCode::OK, br#"{}"#);
        assert_eq!(unknown.class, super::super::DeliveryClass::Unknown);
        assert_eq!(unknown.error_code, Some("provider_unknown_outcome"));

        let oauth_invalid = classify_oauth_error(
            StatusCode::BAD_REQUEST,
            br#"{"error":"invalid_grant","error_description":"bad key"}"#,
        );
        assert_eq!(oauth_invalid.class, super::super::DeliveryClass::Permanent);
        assert_eq!(oauth_invalid.error_code, Some("provider_auth_failed"));
        assert_eq!(
            oauth_invalid.provider_code.as_deref(),
            Some("invalid_grant")
        );
    }
}
