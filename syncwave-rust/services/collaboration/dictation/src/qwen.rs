use crate::protocol::MAX_TEXT;
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{env, time::Duration};
use tokio::{net::TcpStream, time::timeout};
use tokio_tungstenite::{
    connect_async_with_config,
    tungstenite::{client::IntoClientRequest, protocol::WebSocketConfig, Message},
    MaybeTlsStream, WebSocketStream,
};

const MODEL: &str = "qwen-audio-3.1-asr-flash-message";
const PROVIDER_WRITE_TIMEOUT: Duration = Duration::from_millis(500);
type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

pub struct Channel {
    pub endpoint: String,
    pub key: String,
    pub workspace: Option<String>,
}

impl Channel {
    pub fn from_env() -> Result<Self, &'static str> {
        let endpoint = env::var("SYNCWAVE_DICTATION_QWEN_ENDPOINT")
            .unwrap_or_else(|_| "wss://dashscope.aliyuncs.com/api-ws/v1/inference".into());
        let url = url::Url::parse(&endpoint).map_err(|_| "invalid_qwen_endpoint")?;
        if url.scheme() != "wss"
            || !matches!(
                url.host_str(),
                Some(
                    "dashscope.aliyuncs.com"
                        | "dashscope-intl.aliyuncs.com"
                        | "dashscope-us.aliyuncs.com"
                )
            )
            || url.port().is_some()
            || url.path() != "/api-ws/v1/inference"
            || !url.username().is_empty()
            || url.password().is_some()
            || url.query().is_some()
            || url.fragment().is_some()
        {
            return Err("invalid_qwen_endpoint");
        }
        let key = env::var("SYNCWAVE_DICTATION_QWEN_KEY").map_err(|_| "missing_qwen_key")?;
        if key.is_empty() || key.len() > 512 || !key.bytes().all(|byte| byte.is_ascii_graphic()) {
            return Err("invalid_qwen_key");
        }
        Ok(Self {
            endpoint,
            key,
            workspace: env::var("SYNCWAVE_DICTATION_QWEN_WORKSPACE").ok(),
        })
    }
}

pub struct Upstream {
    socket: Socket,
    id: String,
    transcript: Transcript,
}

#[derive(Default)]
struct Transcript {
    confirmed: String,
}

#[derive(Deserialize)]
struct Event {
    header: Header,
    payload: Option<Payload>,
}

#[derive(Deserialize)]
struct Header {
    event: String,
    task_id: String,
    error_code: Option<String>,
}

#[derive(Deserialize)]
struct Payload {
    output: Option<Output>,
}

#[derive(Deserialize)]
struct Output {
    sentence: Option<Sentence>,
}

#[derive(Deserialize)]
struct Sentence {
    text: Option<String>,
    #[serde(default)]
    sentence_end: bool,
    #[serde(default)]
    heartbeat: bool,
}

pub enum Update {
    Partial(String),
    Final(String),
    Ignored,
}

impl Transcript {
    fn result(&mut self, sentence: Sentence) -> Result<Update, &'static str> {
        let Some(text) = sentence
            .text
            .filter(|text| !text.is_empty() && !sentence.heartbeat)
        else {
            return Ok(Update::Ignored);
        };
        let text: String = text.chars().filter(|ch| !ch.is_control()).collect();
        if self.confirmed.len() + text.len() > MAX_TEXT {
            return Err("transcript_limit");
        }
        if sentence.sentence_end {
            self.confirmed.push_str(&text);
            return Ok(Update::Partial(self.confirmed.clone()));
        }
        let mut preview = self.confirmed.clone();
        preview.push_str(&text);
        Ok(Update::Partial(preview))
    }
}

impl Upstream {
    pub async fn open(channel: &Channel, id: String) -> Result<Self, &'static str> {
        let mut request = channel
            .endpoint
            .as_str()
            .into_client_request()
            .map_err(|_| "asr_unavailable")?;
        let mut auth: tokio_tungstenite::tungstenite::http::HeaderValue =
            format!("Bearer {}", channel.key)
                .parse()
                .map_err(|_| "asr_auth")?;
        auth.set_sensitive(true);
        request.headers_mut().insert("authorization", auth);
        if let Some(workspace) = &channel.workspace {
            request.headers_mut().insert(
                "x-dashscope-workspace",
                workspace.parse().map_err(|_| "asr_auth")?,
            );
        }
        let config = WebSocketConfig::default()
            .write_buffer_size(0)
            .max_write_buffer_size(64 * 1024)
            .max_message_size(Some(128 * 1024))
            .max_frame_size(Some(128 * 1024));
        let (socket, _) = connect_async_with_config(request, Some(config), true)
            .await
            .map_err(|error| match error {
                tokio_tungstenite::tungstenite::Error::Http(response) => {
                    match response.status().as_u16() {
                        401 | 403 => "asr_auth",
                        429 => "asr_quota",
                        _ => "asr_unavailable",
                    }
                }
                _ => "asr_unavailable",
            })?;
        let mut upstream = Self {
            socket,
            id,
            transcript: Transcript::default(),
        };
        upstream
            .control(
                "run-task",
                json!({
                    "task_group":"audio", "task":"asr", "function":"recognition", "model":MODEL,
                    "parameters":{
                        "format":"pcm", "sample_rate":16000, "intermediate_result_enabled":true,
                        "vad_model":"near_meeting_16k"
                    },
                    "input":{}
                }),
            )
            .await?;
        loop {
            let Some(event) = upstream.read().await? else {
                continue;
            };
            match event.header.event.as_str() {
                "task-started" => return Ok(upstream),
                "task-failed" => return Err(provider_error(&event.header)),
                _ => return Err("asr_protocol"),
            }
        }
    }

    async fn control(&mut self, action: &str, payload: Value) -> Result<(), &'static str> {
        let body = json!({
            "header":{"action":action,"task_id":self.id,"streaming":"duplex"},
            "payload":payload,
        });
        self.send(Message::Text(body.to_string().into())).await
    }

    pub async fn audio(&mut self, pcm: axum::body::Bytes) -> Result<(), &'static str> {
        self.send(Message::Binary(pcm)).await
    }

    pub async fn finish(&mut self) -> Result<(), &'static str> {
        self.control("finish-task", json!({"input":{}})).await
    }

    async fn send(&mut self, frame: Message) -> Result<(), &'static str> {
        timeout(PROVIDER_WRITE_TIMEOUT, self.socket.send(frame))
            .await
            .map_err(|_| "asr_backpressure")?
            .map_err(|_| "asr_disconnected")
    }

    async fn read(&mut self) -> Result<Option<Event>, &'static str> {
        match self.socket.next().await {
            Some(Ok(Message::Text(body))) => {
                let event: Event = serde_json::from_str(&body).map_err(|_| "asr_protocol")?;
                if event.header.task_id != self.id {
                    return Err("asr_protocol");
                }
                Ok(Some(event))
            }
            Some(Ok(Message::Ping(_) | Message::Pong(_))) => Ok(None),
            _ => Err("asr_disconnected"),
        }
    }

    pub async fn next(&mut self) -> Result<Update, &'static str> {
        let Some(event) = self.read().await? else {
            return Ok(Update::Ignored);
        };
        match event.header.event.as_str() {
            "result-generated" => {
                match event
                    .payload
                    .and_then(|p| p.output)
                    .and_then(|o| o.sentence)
                {
                    Some(sentence) => self.transcript.result(sentence),
                    None => Ok(Update::Ignored),
                }
            }
            "task-finished" => Ok(Update::Final(std::mem::take(
                &mut self.transcript.confirmed,
            ))),
            "task-failed" => Err(provider_error(&event.header)),
            _ => Err("asr_protocol"),
        }
    }
}

fn provider_error(header: &Header) -> &'static str {
    match header.error_code.as_deref() {
        Some("Throttling" | "Throttling.RateQuota" | "QuotaExceeded") => "asr_quota",
        Some("InvalidApiKey" | "AccessDenied") => "asr_auth",
        _ => "asr_failed",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tentative_text_is_replaced_and_never_promoted_by_disconnect() {
        let mut text = Transcript::default();
        for (value, done, preview) in [
            ("语音。", true, "语音。"),
            ("一百三", false, "语音。一百三"),
            ("一百三十元。", false, "语音。一百三十元。"),
        ] {
            let Update::Partial(got) = text
                .result(Sentence {
                    text: Some(value.into()),
                    sentence_end: done,
                    heartbeat: false,
                })
                .unwrap()
            else {
                panic!("missing preview")
            };
            assert_eq!(got, preview);
        }
        assert_eq!(text.confirmed, "语音。");
    }
}
