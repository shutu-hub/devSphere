mod config;
mod error;
mod gateway;
mod internal;
mod lease;
mod message_metadata;
mod offline_intent;
mod presence;
mod protocol;
pub mod protocol_v5;
mod push;
mod push_redis;
mod router;
mod shard;

use syncwave_platform::SafeError;

pub async fn serve_gateway() -> Result<(), SafeError> {
    gateway::serve().await
}

pub async fn serve_router() -> Result<(), SafeError> {
    router::serve().await
}

pub async fn serve_push() -> Result<(), SafeError> {
    push::serve().await
}
