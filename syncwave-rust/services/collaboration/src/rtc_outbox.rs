use crate::service::{add_outbox_event, ServiceError};
use serde_json::json;
use sqlx::{Postgres, Transaction};
use syncwave_platform::id::{IdGenerator, SnowflakeId};

pub(crate) const CALL_CHANGED: &str = "call.changed";

pub(crate) async fn enqueue_change(
    tx: &mut Transaction<'_, Postgres>,
    ids: &IdGenerator,
    call: SnowflakeId,
    room: SnowflakeId,
    version: i64,
) -> Result<(), ServiceError> {
    add_outbox_event(
        tx,
        ids,
        CALL_CHANGED,
        "rtc_call",
        call,
        version,
        json!({"room_id": room}),
    )
    .await
}
