mod config;
mod error;
mod gateway;
mod internal;
mod lease;
mod message_metadata;
mod presence;
mod protocol;
pub mod protocol_v5;
mod push;
mod push_redis;
mod router;
mod rtc_router;
mod shard;

use syncwave_platform::SafeError;

pub async fn serve_gateway() -> Result<(), SafeError> {
    gateway::serve().await
}

pub async fn serve_router() -> Result<(), SafeError> {
    router::serve().await
}

pub async fn serve_rtc_router() -> Result<(), SafeError> {
    rtc_router::serve().await
}

pub async fn serve_push() -> Result<(), SafeError> {
    push::serve().await
}
