use crate::{
    config::NotificationsRuntimeConfig, consumer_setup::validate_notification_setup,
    owner_redis::OwnerRedis,
};
use async_nats::jetstream;
use std::{sync::Arc, time::Duration};
use syncwave_platform::{
    health::{Dependencies, ExternalProbe, ProbeFuture},
    SafeError,
};

/// Connected Notifications business dependencies. The server uses this for
/// readiness probes; the worker additionally claims shard ownership through
/// the same notification Redis credential.
pub(crate) struct NotificationRuntime {
    pub config: Arc<NotificationsRuntimeConfig>,
    pub js: jetstream::Context,
    pub redis: OwnerRedis,
}

impl NotificationRuntime {
    pub(crate) async fn connect(config: NotificationsRuntimeConfig) -> Result<Self, SafeError> {
        let nats = async_nats::ConnectOptions::new()
            .user_and_password(config.nats_user.clone(), config.nats_password.clone())
            .connection_timeout(Duration::from_secs(5))
            .request_timeout(Some(Duration::from_secs(5)))
            .connect(&config.nats_url)
            .await
            .map_err(|_| SafeError("notifications_nats_unavailable"))?;
        let js = jetstream::new(nats);
        let redis = OwnerRedis::new(&config.redis_url)?;
        redis.ping().await?;
        Ok(Self {
            config: Arc::new(config),
            js,
            redis,
        })
    }

    pub(crate) async fn validate_setup(&self) -> Result<(), SafeError> {
        validate_notification_setup(&self.js, self.config.shards).await
    }

    pub(crate) fn register_readiness_probes(&self, deps: &Dependencies) {
        let js = self.js.clone();
        let shards = self.config.shards;
        deps.register_probe(ExternalProbe {
            name: "notifications_nats_setup",
            required: true,
            probe: Arc::new(move || -> ProbeFuture {
                let js = js.clone();
                Box::pin(async move { validate_notification_setup(&js, shards).await })
            }),
        });

        let redis = self.redis.clone();
        deps.register_probe(ExternalProbe {
            name: "notifications_redis",
            required: true,
            probe: Arc::new(move || -> ProbeFuture {
                let redis = redis.clone();
                Box::pin(async move { redis.ping().await })
            }),
        });
    }
}
