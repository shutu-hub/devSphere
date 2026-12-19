//! Collaboration's narrow JetStream publisher. It uses the dedicated
//! `message-api` NATS user and only publishes to the message input streams;
//! it never creates streams/consumers and never reuses the platform health
//! or Outbox credentials.

use crate::{
    message_config::{load_nats_credentials_from_env, load_nats_url},
    message_pipeline::{
        shard_for_room, subject_for, MessageEnvelope, MessageStage, STREAM_MESSAGE_TO_PUSH,
        STREAM_MESSAGE_TO_REDIS,
    },
};
use async_nats::{jetstream, HeaderMap};
use serde::Serialize;
use std::sync::Arc;
use std::time::Duration;
use syncwave_platform::{id::SnowflakeId, SafeError};
use tokio::sync::Mutex;

const NATS_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MessagePublishError {
    Unavailable,
}

pub struct MessagePublisher {
    nats_url: String,
    nats_user: String,
    nats_password: String,
    shards: u32,
    client: Arc<Mutex<Option<async_nats::Client>>>,
}

impl MessagePublisher {
    pub fn from_env(shards: u32) -> Result<Self, SafeError> {
        let nats_url = load_nats_url(|name| std::env::var(name).ok())?;
        let (nats_user, nats_password) = load_nats_credentials_from_env(
            "SYNCWAVE_MESSAGE_NATS_USER",
            "SYNCWAVE_MESSAGE_NATS_PASSWORD",
            "message-api",
        )?;
        Ok(Self {
            nats_url,
            nats_user,
            nats_password,
            shards,
            client: Arc::new(Mutex::new(None)),
        })
    }

    async fn connect(&self) -> Result<async_nats::Client, MessagePublishError> {
        async_nats::ConnectOptions::new()
            .user_and_password(self.nats_user.clone(), self.nats_password.clone())
            .connection_timeout(NATS_TIMEOUT)
            .request_timeout(Some(NATS_TIMEOUT))
            .connect(&self.nats_url)
            .await
            .map_err(|_| MessagePublishError::Unavailable)
    }

    async fn client(&self) -> Result<async_nats::Client, MessagePublishError> {
        let mut slot = self.client.lock().await;
        if slot.is_none() {
            *slot = Some(self.connect().await?);
        }
        Ok(slot
            .as_ref()
            .ok_or(MessagePublishError::Unavailable)?
            .clone())
    }

    async fn invalidate(&self) {
        *self.client.lock().await = None;
    }

    pub async fn ensure_ready(&self) -> Result<(), SafeError> {
        let client = self
            .client()
            .await
            .map_err(|_| SafeError("message_nats_unavailable"))?;
        let js = jetstream::new(client);
        for stream in [STREAM_MESSAGE_TO_REDIS, STREAM_MESSAGE_TO_PUSH] {
            if js.get_stream(stream).await.is_err() {
                self.invalidate().await;
                return Err(SafeError("message_stream_unavailable"));
            }
        }
        Ok(())
    }

    async fn publish_json<T: Serialize>(
        &self,
        room_id: SnowflakeId,
        stage: MessageStage,
        nats_msg_id: SnowflakeId,
        envelope: &MessageEnvelope<T>,
    ) -> Result<(), MessagePublishError> {
        let subject = subject_for(stage, shard_for_room(room_id, self.shards));
        let payload = serde_json::to_vec(envelope).map_err(|_| MessagePublishError::Unavailable)?;
        let mut headers = HeaderMap::new();
        headers.insert("Nats-Msg-Id", nats_msg_id.to_string());
        let client = self.client().await?;
        let js = jetstream::new(client);
        let result = tokio::time::timeout(NATS_TIMEOUT, async {
            let ack_future = js
                .publish_with_headers(subject, headers, payload.into())
                .await
                .map_err(|_| MessagePublishError::Unavailable)?;
            ack_future
                .await
                .map_err(|_| MessagePublishError::Unavailable)?;
            Ok::<(), MessagePublishError>(())
        })
        .await;
        if matches!(result, Ok(Ok(()))) {
            Ok(())
        } else {
            self.invalidate().await;
            Err(MessagePublishError::Unavailable)
        }
    }

    pub async fn publish_accepted<T: Serialize>(
        &self,
        room_id: SnowflakeId,
        message_id: SnowflakeId,
        envelope: &MessageEnvelope<T>,
    ) -> Result<(), MessagePublishError> {
        self.publish_json(room_id, MessageStage::Seq, message_id, envelope)
            .await
    }

    pub async fn publish_updated<T: Serialize>(
        &self,
        room_id: SnowflakeId,
        envelope: &MessageEnvelope<T>,
    ) -> Result<(), MessagePublishError> {
        self.publish_json(room_id, MessageStage::Push, envelope.event_id, envelope)
            .await
    }

    /// Publishes an event to the online push stage. Callers use this only
    /// after their durable state/transaction has succeeded; the online frame
    /// is an acceleration path and its failure is recovered through history or
    /// the HTTP stream read.
    pub async fn publish_push<T: Serialize>(
        &self,
        room_id: SnowflakeId,
        envelope: &MessageEnvelope<T>,
    ) -> Result<(), MessagePublishError> {
        self.publish_json(room_id, MessageStage::Push, envelope.event_id, envelope)
            .await
    }
}
