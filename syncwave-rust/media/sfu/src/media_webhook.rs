use std::{
    env,
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::json;
use sha2::{Digest, Sha256};
use syncwave_platform::{id::random_correlation_id, SafeError};
use tokio::task::JoinHandle;
use url::Url;

use crate::signaling::GrantVerifier;

pub(crate) struct MediaWebhook {
    client: reqwest::Client,
    endpoint: Url,
    issuer: String,
    signer: GrantVerifier,
    trace: bool,
}

struct Connection {
    room: String,
    identity: String,
    sid: String,
    joined_ms: i64,
}

pub(crate) struct ConnectedWebhook {
    webhook: Arc<MediaWebhook>,
    connection: Option<Arc<Connection>>,
    joining: Option<JoinHandle<()>>,
}

impl MediaWebhook {
    pub fn configured(
        authority: &str,
        media_key: &str,
        media_secret: &str,
        authority_token: &str,
    ) -> Result<Option<Arc<Self>>, SafeError> {
        let invalid = || SafeError("invalid_sfu_webhook_config");
        let (issuer, secret) = match (
            env::var_os("SYNCWAVE_SFU_WEBHOOK_API_KEY"),
            env::var_os("SYNCWAVE_SFU_WEBHOOK_API_SECRET"),
        ) {
            (None, None) => return Ok(None),
            (Some(issuer), Some(secret)) => (
                issuer.into_string().map_err(|_| invalid())?,
                secret.into_string().map_err(|_| invalid())?,
            ),
            _ => return Err(invalid()),
        };
        if issuer == media_key
            || secret == media_secret
            || secret == authority_token
            || env::var_os("SYNCWAVE_SFU_ROOM_SERVICE_API_KEY").as_deref() == Some(issuer.as_ref())
            || env::var_os("SYNCWAVE_SFU_ROOM_SERVICE_API_SECRET").as_deref()
                == Some(secret.as_ref())
        {
            return Err(invalid());
        }
        let mut endpoint = Url::parse(authority).map_err(|_| invalid())?;
        endpoint.set_path("/internal/v1/rtc/media-events");
        let client = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_millis(1500))
            .build()
            .map_err(|_| invalid())?;
        let signer = GrantVerifier::new(issuer.clone(), &secret).map_err(|_| invalid())?;
        Ok(Some(Arc::new(Self {
            client,
            endpoint,
            issuer,
            signer,
            trace: env::var("SYNCWAVE_SFU_PACING_TRACE").as_deref() == Ok("1"),
        })))
    }

    pub fn connected(
        self: &Arc<Self>,
        room: String,
        identity: String,
        sid: String,
        joined_ms: i64,
    ) -> ConnectedWebhook {
        let connection = Arc::new(Connection {
            room,
            identity,
            sid,
            joined_ms,
        });
        let client = self.clone();
        let joined = connection.clone();
        let joining = tokio::spawn(async move { client.deliver(&joined, true).await });
        ConnectedWebhook {
            webhook: self.clone(),
            connection: Some(connection),
            joining: Some(joining),
        }
    }

    async fn deliver(&self, connection: &Connection, joined: bool) {
        let event = if joined {
            "participant_joined"
        } else {
            "participant_left"
        };
        let now = wall_millis() / 1000;
        let body = json!({
            "id": format!("EV_{}", random_correlation_id()),
            "event": event,
            "createdAt": now,
            "room": {"name": connection.room},
            "participant": {
                "identity": connection.identity,
                "sid": connection.sid,
                "joinedAtMs": connection.joined_ms,
                "state": if joined { "ACTIVE" } else { "DISCONNECTED" }
            }
        })
        .to_string();
        let Ok(token) = self.signer.sign(&json!({
            "iss": self.issuer, "iat": now, "nbf": now, "exp": now + 30,
            "sha256": STANDARD.encode(Sha256::digest(body.as_bytes())),
        })) else {
            eprintln!("sfu_media_event_sign_failed");
            return;
        };
        let request = || {
            self.client
                .post(self.endpoint.clone())
                .header(reqwest::header::CONTENT_TYPE, "application/webhook+json")
                .header(reqwest::header::AUTHORIZATION, &token)
                .body(body.clone())
        };
        for pause in [
            Duration::ZERO,
            Duration::from_millis(100),
            Duration::from_millis(250),
        ] {
            if !pause.is_zero() {
                tokio::time::sleep(pause).await;
            }
            if let Ok(response) = request().send().await {
                let status = response.status();
                if status == reqwest::StatusCode::NO_CONTENT {
                    if self.trace {
                        eprintln!("SYNCWAVE_SFU_MEDIA_WEBHOOK event={event} status=204");
                    }
                    return;
                }
                if !status.is_server_error() && status != reqwest::StatusCode::TOO_MANY_REQUESTS {
                    eprintln!(
                        "sfu_media_event_rejected event={event} status={}",
                        status.as_u16()
                    );
                    return;
                }
            }
        }
        eprintln!("sfu_media_event_unavailable event={event}");
    }
}

impl Drop for ConnectedWebhook {
    fn drop(&mut self) {
        if let (Some(connection), Some(joining)) = (self.connection.take(), self.joining.take()) {
            let webhook = self.webhook.clone();
            tokio::spawn(async move {
                let _ = joining.await;
                webhook.deliver(&connection, false).await;
            });
        }
    }
}

fn wall_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis() as u64)
}
