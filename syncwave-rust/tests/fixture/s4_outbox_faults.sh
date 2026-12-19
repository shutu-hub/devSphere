#!/usr/bin/env bash
# Real S4 Outbox fault fixture. Uses only this project's PostgreSQL/NATS and
# temporary worker containers; restores NATS and the normal Outbox Worker.
set -euo pipefail
OUT="${1:-/tmp/syncwave-s4-outbox}"
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
RUST="$ROOT/syncwave-rust"
IMG="rust:1.93.0-slim-bookworm@sha256:776861219cd851131c1cec3bbd7cbeb16b99a794048097eb69ad9682a8ed0d57"
PROJECT_NET="syncwave-s1-20261215_default"
NATS="syncwave-s1-20261215-nats-1"
APP="syncwave-s1-outbox-app"
mkdir -p "$OUT"
cd "$RUST"
set -a
. ./.env
set +a

q() {
  docker exec -e PGPASSWORD="$PG_ADMIN_PASSWORD" syncwave-s1-20261215-postgres-1 \
    psql -X -At -F '|' -U syncwave_fixture_admin -d syncwave_collaboration -c "$1"
}

ROOM="$(q "SELECT id FROM rooms ORDER BY created_at DESC LIMIT 1")"
ACL="$(q "SELECT acl_version FROM rooms WHERE id = '$ROOM'")"
LAST="$(q "SELECT last_seq FROM rooms WHERE id = '$ROOM'")"
RUN="$(date +%s)"
TRACE_FENCE="s4-fault-fence-$RUN"
TRACE_MAX="s4-fault-max-$RUN"
TRACE_UNKNOWN="s4-fault-unknown-$RUN"
NEXT_SEQ=$((LAST + 1))

# Explicit legal positive 63-bit decimal IDs for fixture rows injected directly
# through SQL. Real service workers generate their own Snowflake IDs.
SNOWFLAKE_SEQ=0
snowflake_fixture_id() {
  SNOWFLAKE_SEQ=$((SNOWFLAKE_SEQ + 1))
  printf '%s%03d' "$(date +%s%N | cut -c1-16)" "$SNOWFLAKE_SEQ"
}

start_worker() {
  local name="$1"
  shift
  docker run -d --name "$name" --network "$PROJECT_NET" \
    --env-file "$RUST/collaboration.local.env" \
    --mount type=volume,source=syncwave-s1-target,target=/target \
    "$@" "$IMG" /target/debug/collaboration-outbox >/dev/null
}

insert_message() {
  local trace="$1"
  local event_id
  event_id="$(snowflake_fixture_id)"
  q "INSERT INTO outbox_events \
     (id,event_type,schema_version,aggregate_type,aggregate_id,aggregate_version,trace_id,payload) \
     VALUES ('$event_id','message.created',2,'room','$ROOM',$NEXT_SEQ,'$trace', \
       jsonb_build_object('room_id','$ROOM','room_seq',$NEXT_SEQ,'room_acl_version',$ACL))" >/dev/null
}

row() {
  q "SELECT status,attempts,claimed_by,claim_generation,last_error, \
     failed_at IS NOT NULL,published_at IS NOT NULL \
     FROM outbox_events WHERE trace_id='$1'"
}

cleanup() {
  docker start "$NATS" >/dev/null 2>&1 || true
  for name in syncwave-s1-outbox-fence-a syncwave-s1-outbox-fence-b syncwave-s1-outbox-max1; do
    docker rm -f "$name" >/dev/null 2>&1 || true
  done
  docker start "$APP" >/dev/null 2>&1 || true
}
trap cleanup EXIT

echo "room=$ROOM acl=$ACL message_seq=$NEXT_SEQ run=$RUN"
docker stop "$APP" >/dev/null

# 1) Lease takeover/fencing and publish retry across a real NATS outage.
start_worker syncwave-s1-outbox-fence-a \
  -e SYNCWAVE_OUTBOX_WORKER_ID=fence-a \
  -e SYNCWAVE_OUTBOX_LEASE_MS=1000 \
  -e SYNCWAVE_OUTBOX_PUBLISH_TIMEOUT_MS=2000 \
  -e SYNCWAVE_OUTBOX_POLL_MS=100
start_worker syncwave-s1-outbox-fence-b \
  -e SYNCWAVE_OUTBOX_WORKER_ID=fence-b \
  -e SYNCWAVE_OUTBOX_LEASE_MS=30000 \
  -e SYNCWAVE_OUTBOX_PUBLISH_TIMEOUT_MS=5000 \
  -e SYNCWAVE_OUTBOX_POLL_MS=500
sleep 2
docker stop "$NATS" >/dev/null
sleep 1
insert_message "$TRACE_FENCE"
sleep 4
echo "takeover_window $TRACE_FENCE"
row "$TRACE_FENCE"
echo "worker_a_logs"
docker logs syncwave-s1-outbox-fence-a 2>&1
docker start "$NATS" >/dev/null
sleep 9
echo "after_nats_restart $TRACE_FENCE"
row "$TRACE_FENCE"
docker rm -f syncwave-s1-outbox-fence-a syncwave-s1-outbox-fence-b >/dev/null

# 2) Bounded publish failure reaches max attempts and preserves failed row.
start_worker syncwave-s1-outbox-max1 \
  -e SYNCWAVE_OUTBOX_WORKER_ID=fault-max1 \
  -e SYNCWAVE_OUTBOX_MAX_ATTEMPTS=1 \
  -e SYNCWAVE_OUTBOX_PUBLISH_TIMEOUT_MS=500 \
  -e SYNCWAVE_OUTBOX_POLL_MS=100
sleep 2
docker stop "$NATS" >/dev/null
sleep 1
insert_message "$TRACE_MAX"
sleep 3
echo "max_attempts $TRACE_MAX"
row "$TRACE_MAX"
docker start "$NATS" >/dev/null
sleep 3
docker rm -f syncwave-s1-outbox-max1 >/dev/null

# 3) Unknown event type is permanently failed without fake subject publish.
start_worker syncwave-s1-outbox-max1 \
  -e SYNCWAVE_OUTBOX_WORKER_ID=fault-unknown \
  -e SYNCWAVE_OUTBOX_MAX_ATTEMPTS=5 \
  -e SYNCWAVE_OUTBOX_POLL_MS=100
sleep 2
UNKNOWN_EVENT_ID="$(snowflake_fixture_id)"
q "INSERT INTO outbox_events \
   (id,event_type,schema_version,aggregate_type,aggregate_id,aggregate_version,trace_id,payload) \
   VALUES ('$UNKNOWN_EVENT_ID','unknown.event',2,'room','$ROOM',1,'$TRACE_UNKNOWN','{}'::jsonb)" >/dev/null
sleep 2
echo "unknown_event $TRACE_UNKNOWN"
row "$TRACE_UNKNOWN"
docker rm -f syncwave-s1-outbox-max1 >/dev/null

echo "outbox_faults_completed"
