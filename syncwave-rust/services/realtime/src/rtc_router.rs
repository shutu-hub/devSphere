use crate::{config::RouterConfig, internal::CollaborationClient, lease::LeaseStore};
use async_nats::jetstream::{
    self,
    consumer::{pull, AckPolicy},
    AckKind,
};
use chrono::{DateTime, Utc};
use futures_util::StreamExt;
use serde::Deserialize;
use serde_json::json;
use std::{collections::BTreeMap, time::Duration};
use syncwave_platform::{
    config::{Config, Service},
    health::Dependencies,
    id::SnowflakeId,
    rtc_delivery::{self, CallScope, DeliveryRequest, RtcHint, RtcTarget},
    SafeError,
};
use tokio_util::sync::CancellationToken;

const DELIVERY_TIMEOUT: Duration = Duration::from_secs(4);
const MAX_ATTEMPTS: i64 = 8;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CallEvent {
    event_id: SnowflakeId,
    event_type: String,
    schema_version: i32,
    aggregate_id: SnowflakeId,
    aggregate_version: i64,
    #[serde(rename = "occurred_at")]
    _occurred_at: DateTime<Utc>,
    trace_id: String,
    data: CallEventData,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CallEventData {
    room_id: SnowflakeId,
}

impl CallEvent {
    fn parse(message: &jetstream::Message) -> Result<Self, &'static str> {
        if message.subject.as_str() != rtc_delivery::SUBJECT || message.payload.len() > 2048 {
            return Err("invalid_rtc_event_subject_or_size");
        }
        let event: Self =
            serde_json::from_slice(&message.payload).map_err(|_| "invalid_rtc_event")?;
        if event.event_type != "call.changed"
            || event.schema_version != 2
            || event.aggregate_version <= 0
            || event.trace_id.is_empty()
            || event.trace_id.len() > 64
        {
            return Err("invalid_rtc_event_envelope");
        }
        Ok(event)
    }
}

struct Router {
    collaboration: CollaborationClient,
    leases: LeaseStore,
    nats: async_nats::Client,
    js: jetstream::Context,
}

impl Router {
    async fn route(&self, event: CallEvent) -> Result<(), SafeError> {
        let scope = CallScope {
            room_id: event.data.room_id,
            min_version: event.aggregate_version,
        };
        let users = self
            .collaboration
            .rtc_audience(event.aggregate_id, scope)
            .await
            .map_err(|_| SafeError("rtc_audience_unavailable"))?;
        if users.is_empty() {
            return Ok(());
        }
        let mut by_node: BTreeMap<String, Vec<RtcTarget>> = BTreeMap::new();
        for lease in self.leases.load_targets(&users).await? {
            if !crate::config::valid_id(&lease.node_id) {
                continue;
            }
            by_node.entry(lease.node_id).or_default().push(RtcTarget {
                connection_id: lease.connection_id,
                user_id: lease.user_id,
                device_id: lease.device_id,
                session_id: lease.session_id,
                node_generation: lease.node_generation,
                platform: lease.platform,
            });
        }
        for (node_id, targets) in by_node {
            let subject = rtc_delivery::node_subject(&node_id);
            for batch in targets.chunks(rtc_delivery::MAX_TARGETS) {
                let hint = RtcHint {
                    node_id: node_id.clone(),
                    event_id: event.event_id,
                    call_id: event.aggregate_id,
                    request: DeliveryRequest {
                        scope,
                        targets: batch.to_vec(),
                    },
                };
                let body =
                    serde_json::to_vec(&hint).map_err(|_| SafeError("rtc_hint_encode_failed"))?;
                self.nats
                    .publish(subject.clone(), body.into())
                    .await
                    .map_err(|_| SafeError("rtc_hint_publish_failed"))?;
            }
        }
        self.nats
            .flush()
            .await
            .map_err(|_| SafeError("rtc_hint_flush_failed"))
    }

    async fn dead_letter(
        &self,
        message: &jetstream::Message,
        reason: &'static str,
    ) -> Result<(), SafeError> {
        let sequence = message
            .info()
            .map_err(|_| SafeError("rtc_message_info_invalid"))?
            .stream_sequence;
        let body = json!({"source_stream": rtc_delivery::STREAM, "source_sequence": sequence, "reason": reason});
        let mut headers = async_nats::HeaderMap::new();
        headers.insert(
            async_nats::header::NATS_MESSAGE_ID,
            format!("rtc-dlq-{sequence}"),
        );
        self.js
            .publish_with_headers(rtc_delivery::DLQ_SUBJECT, headers, body.to_string().into())
            .await
            .map_err(|_| SafeError("rtc_dlq_publish_failed"))?
            .await
            .map_err(|_| SafeError("rtc_dlq_ack_failed"))?;
        Ok(())
    }

    async fn handle(&self, message: jetstream::Message) -> Result<(), SafeError> {
        let error = match CallEvent::parse(&message) {
            Ok(event) => match tokio::time::timeout(DELIVERY_TIMEOUT, self.route(event)).await {
                Ok(Ok(())) => {
                    return message
                        .ack()
                        .await
                        .map_err(|_| SafeError("rtc_event_ack_failed"))
                }
                Ok(Err(error)) => error.0,
                Err(_) => "rtc_route_timed_out",
            },
            Err(reason) => {
                tokio::time::timeout(DELIVERY_TIMEOUT, self.dead_letter(&message, reason))
                    .await
                    .map_err(|_| SafeError("rtc_dlq_timed_out"))??;
                return message
                    .ack()
                    .await
                    .map_err(|_| SafeError("rtc_event_ack_failed"));
            }
        };
        let attempts = message
            .info()
            .map_err(|_| SafeError("rtc_message_info_invalid"))?
            .delivered;
        if attempts >= MAX_ATTEMPTS {
            tokio::time::timeout(DELIVERY_TIMEOUT, self.dead_letter(&message, error))
                .await
                .map_err(|_| SafeError("rtc_dlq_timed_out"))??;
            message
                .ack()
                .await
                .map_err(|_| SafeError("rtc_event_ack_failed"))
        } else {
            tracing::warn!(code = "rtc_route_retry", reason = error);
            message
                .ack_with(AckKind::Nak(Some(Duration::from_millis(300))))
                .await
                .map_err(|_| SafeError("rtc_event_nak_failed"))
        }
    }
}

pub async fn serve() -> Result<(), SafeError> {
    let settings = RouterConfig::rtc_from_env()?;
    let config = Config::from_env(Service::Realtime)?;
    let deps = Dependencies::start(&config).await?;
    let nats = async_nats::ConnectOptions::new()
        .user_and_password(settings.nats_user, settings.nats_password)
        .connection_timeout(Duration::from_secs(5))
        .request_timeout(Some(Duration::from_secs(5)))
        .connect(&settings.nats_url)
        .await
        .map_err(|_| SafeError("rtc_router_nats_unavailable"))?;
    let js = jetstream::new(nats.clone());
    js.get_stream(rtc_delivery::DLQ_STREAM)
        .await
        .map_err(|_| SafeError("rtc_dlq_stream_unavailable"))?;
    let consumer = js
        .get_stream(rtc_delivery::STREAM)
        .await
        .map_err(|_| SafeError("rtc_events_stream_unavailable"))?
        .get_consumer::<pull::Config>(rtc_delivery::CONSUMER)
        .await
        .map_err(|_| SafeError("rtc_event_consumer_unavailable"))?;
    let current = &consumer.cached_info().config;
    if current.durable_name.as_deref() != Some(rtc_delivery::CONSUMER)
        || current.filter_subject != rtc_delivery::SUBJECT
        || !current.filter_subjects.is_empty()
        || current.ack_policy != AckPolicy::Explicit
        || current.max_deliver != -1
        || current.max_ack_pending != 1
        || current.ack_wait < Duration::from_secs(10)
    {
        return Err(SafeError("rtc_event_consumer_config_invalid"));
    }
    let router = Router {
        collaboration: CollaborationClient::new(
            &settings.collaboration_internal_url,
            &settings.collaboration_service_token,
        )?,
        leases: LeaseStore::new(deps.clone()),
        nats,
        js,
    };
    let stop = CancellationToken::new();
    let signal = stop.clone();
    tokio::spawn(async move {
        syncwave_platform::shutdown::wait_for_signal().await;
        signal.cancel();
    });
    let mut messages = consumer
        .messages()
        .await
        .map_err(|_| SafeError("rtc_consumer_pull_failed"))?;
    tracing::info!(code = "rtc_router_started");
    loop {
        tokio::select! {
            _ = stop.cancelled() => break,
            item = messages.next() => match item {
                Some(Ok(message)) => {
                    if let Err(error) = router.handle(message).await { tracing::warn!(code = error.0); }
                }
                Some(Err(_)) => tracing::warn!(code = "rtc_consumer_pull_failed"),
                None => return Err(SafeError("rtc_consumer_closed")),
            }
        }
    }
    let _ = router.nats.flush().await;
    deps.close().await;
    Ok(())
}
