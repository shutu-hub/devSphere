#!/usr/bin/env bash
# Real S4 DLQ failure fixture: remove the DLQ stream, inject a poison event,
# prove Router does not ACK before DLQ publish, restore provisioning and verify
# eventual durable DLQ transfer.
set -euo pipefail
OUT="${1:-/tmp/syncwave-s4-dlq}"
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
RUST="$ROOT/syncwave-rust"
IMG="rust:1.93.0-slim-bookworm@sha256:776861219cd851131c1cec3bbd7cbeb16b99a794048097eb69ad9682a8ed0d57"
NET="syncwave-s1-20261215_default"
mkdir -p "$OUT"
cd "$RUST"
set -a
. ./.env
set +a

setup() {
  docker run --rm --network "$NET" --env-file "$RUST/.env" \
    -e SYNCWAVE_NATS_URL=nats://nats:4222 \
    --mount type=volume,source=syncwave-s1-target,target=/target \
    "$IMG" /target/debug/examples/nats_p1_setup
}
restore() {
  setup >/dev/null 2>&1 || true
}
trap restore EXIT

# Explicit legal positive 63-bit decimal test IDs for the SQL-injected poison
# event. No service worker generates these IDs.
SNOWFLAKE_SEQ=0
snowflake_fixture_id() {
  SNOWFLAKE_SEQ=$((SNOWFLAKE_SEQ + 1))
  printf '%s%03d' "$(date +%s%N | cut -c1-16)" "$SNOWFLAKE_SEQ"
}

docker start syncwave-s1-outbox-app >/dev/null 2>&1 || true
docker run --rm --network "$NET" --env-file "$RUST/.env" \
  -e SYNCWAVE_NATS_URL=nats://nats:4222 \
  --mount type=volume,source=syncwave-s1-target,target=/target \
  "$IMG" /target/debug/examples/nats_p1_delete_stream SYNCWAVE_REALTIME_DLQ

TRACE="s4-dlq-failure-$(date +%s)"
EVENT_ID="$(snowflake_fixture_id)"
AGGREGATE_ID="$(snowflake_fixture_id)"
docker exec -e PGPASSWORD="$PG_ADMIN_PASSWORD" syncwave-s1-20261215-postgres-1 \
  psql -X -At -U syncwave_fixture_admin -d syncwave_collaboration -c \
  "INSERT INTO outbox_events \
   (id,event_type,schema_version,aggregate_type,aggregate_id,aggregate_version,trace_id,payload) \
   VALUES ('$EVENT_ID','message.created',2,'room','$AGGREGATE_ID',1,'$TRACE','{}'::jsonb)" >/dev/null
sleep 8
echo "trace=$TRACE"
echo "router_logs_without_dlq"
docker logs --tail 25 syncwave-s1-router-app 2>&1
setup >/dev/null
sleep 8
echo "router_logs_after_restore"
docker logs --tail 25 syncwave-s1-router-app 2>&1
echo "dlq_after_restore"
docker run --rm --network "$NET" --env-file "$RUST/.env" \
  -e SYNCWAVE_NATS_URL=nats://nats:4222 \
  --mount type=volume,source=syncwave-s1-target,target=/target \
  "$IMG" /target/debug/examples/nats_p1_inspect SYNCWAVE_REALTIME_DLQ 1
