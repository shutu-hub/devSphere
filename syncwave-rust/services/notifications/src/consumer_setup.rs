use crate::topology::{
    consumer_name, fanout_subject, DLQ_SUBJECT_PREFIX, FANOUT_SUBJECT_PREFIX,
    STREAM_NOTIFICATION_DLQ, STREAM_NOTIFICATION_FANOUT,
};
use async_nats::jetstream::{
    self,
    consumer::{pull, AckPolicy, DeliverPolicy},
    stream::{DiscardPolicy, RetentionPolicy, StorageType},
};
use std::time::Duration;
use syncwave_platform::SafeError;

const CONSUMER_ACK_WAIT: Duration = Duration::from_secs(30);
const CONSUMER_MAX_DELIVER: i64 = -1;
const CONSUMER_MAX_ACK_PENDING: i64 = 1;

/// Validates the durable offline-intent infrastructure before a worker owns a
/// shard or the HTTP service reports ready. The setup user creates these
/// objects; runtime credentials only read and consume them.
pub(crate) async fn validate_notification_setup(
    js: &jetstream::Context,
    shards: u32,
) -> Result<(), SafeError> {
    let intents = js
        .get_stream(STREAM_NOTIFICATION_FANOUT)
        .await
        .map_err(|_| SafeError("notifications_intent_stream_unavailable"))?;
    let dlq = js
        .get_stream(STREAM_NOTIFICATION_DLQ)
        .await
        .map_err(|_| SafeError("notifications_dlq_stream_unavailable"))?;

    let intent_config = &intents.cached_info().config;
    if intent_config.subjects != [format!("{FANOUT_SUBJECT_PREFIX}.>")]
        || intent_config.retention != RetentionPolicy::WorkQueue
        || intent_config.discard != DiscardPolicy::New
        || intent_config.storage != StorageType::File
    {
        return Err(SafeError("notifications_intent_stream_config_invalid"));
    }
    let dlq_config = &dlq.cached_info().config;
    if dlq_config.subjects != [format!("{DLQ_SUBJECT_PREFIX}.>")]
        || dlq_config.retention != RetentionPolicy::WorkQueue
        || dlq_config.discard != DiscardPolicy::New
        || dlq_config.storage != StorageType::File
    {
        return Err(SafeError("notifications_dlq_stream_config_invalid"));
    }

    for shard in 0..shards {
        let name = consumer_name(shard);
        let consumer = intents
            .get_consumer::<pull::Config>(&name)
            .await
            .map_err(|_| SafeError("notifications_intent_consumer_unavailable"))?;
        let config = &consumer.cached_info().config;
        if config.durable_name.as_deref() != Some(name.as_str())
            || config.ack_policy != AckPolicy::Explicit
            || config.ack_wait != CONSUMER_ACK_WAIT
            || config.max_deliver != CONSUMER_MAX_DELIVER
            || config.max_ack_pending != CONSUMER_MAX_ACK_PENDING
            || config.deliver_policy != DeliverPolicy::All
            || config.filter_subject != fanout_subject(shard)
            || !config.filter_subjects.is_empty()
        {
            return Err(SafeError("notifications_intent_consumer_config_invalid"));
        }
    }
    Ok(())
}
