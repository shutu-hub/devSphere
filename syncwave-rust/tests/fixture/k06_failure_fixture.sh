#!/usr/bin/env bash
# Real K06 negative checks: wrong credentials, black-hole timeouts, bounded probe.
set -euo pipefail
OUT="${1:-/tmp/syncwave-k06}"
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
RUST="$ROOT/syncwave-rust"
IMAGE="rust:1.93.0-slim-bookworm@sha256:776861219cd851131c1cec3bbd7cbeb16b99a794048097eb69ad9682a8ed0d57"
NET="syncwave-s1-20261215_default"
PROBE="$RUST/tests/fixture/health_probe.py"
BLACKHOLE="syncwave-s1-k06-blackhole"
# Temporary fixture processes use explicit worker instance IDs so they never
# share a Snowflake generator worker with long-running services that load the
# same local env files.
IDENTITY_INSTANCE_ID=8111
COLLABORATION_INSTANCE_ID=8112
GATEWAY_INSTANCE_ID=8113
mkdir -p "$OUT"
# Read only in this fixture process; never print secret values.
# shellcheck disable=SC1091
set -a; . "$RUST/.env"; set +a

cleanup() {
  docker rm -f "$BLACKHOLE" syncwave-s1-k06-id-badredis syncwave-s1-k06-id-timeout syncwave-s1-k06-col-badnats syncwave-s1-k06-col-timeout >/dev/null 2>&1 || true
}
trap cleanup EXIT

docker rm -f "$BLACKHOLE" >/dev/null 2>&1 || true
docker run -d --rm --name "$BLACKHOLE" --network "$NET" node:22-bookworm-slim \
  node -e "const n=require('node:net'); for (const p of [16390,14299,15433]) n.createServer(()=>{}).listen(p,'0.0.0.0');" >/dev/null

probe() { # service port endpoint expected_status expected_health file
  python3 "$PROBE" --service "$1" --port "$2" --endpoint "$3" --expected-status "$4" --expected-health "$5" --attempts 10 > "$OUT/$6"
}
start_bin() { # name host_port internal_port env_file bin extra_env...
  local name=$1 host_port=$2 internal_port=$3 env_file=$4 bin=$5; shift 5
  local instance_id
  case "$bin" in
    identity-server) instance_id="$IDENTITY_INSTANCE_ID" ;;
    collaboration-server) instance_id="$COLLABORATION_INSTANCE_ID" ;;
    realtime-gateway) instance_id="$GATEWAY_INSTANCE_ID" ;;
    *) echo "unexpected fixture binary: $bin" >&2; exit 1 ;;
  esac
  docker rm -f "$name" >/dev/null 2>&1 || true
  docker run -d --rm --name "$name" --network "$NET" --env-file "$RUST/$env_file" \
    -e "SYNCWAVE_SNOWFLAKE_INSTANCE_ID=$instance_id" "$@" \
    --mount type=volume,source=syncwave-s1-target,target=/target \
    -p "127.0.0.1:$host_port:$internal_port" "$IMAGE" "/target/debug/$bin" >/dev/null
}

# 1) Optional dependency rejects a wrong credential; process stays up, ready is 200/degraded.
start_bin syncwave-s1-k06-id-badredis 17101 17001 identity.local.env identity-server \
  -e "SYNCWAVE_REDIS_URL=redis://health:wrong@redis:6379/0"
start_bin syncwave-s1-k06-col-badnats 17102 17002 collaboration.local.env collaboration-server \
  -e "SYNCWAVE_NATS_PASSWORD=wrong"
sleep 2
probe identity 17101 ready 200 degraded k06-badredis-ready.json
probe collaboration 17102 ready 200 degraded k06-badnats-ready.json
curl -sS http://127.0.0.1:17101/health/ready > "$OUT/k06-badredis-body.json"
curl -sS http://127.0.0.1:17102/health/ready > "$OUT/k06-badnats-body.json"
docker rm -f syncwave-s1-k06-id-badredis syncwave-s1-k06-col-badnats >/dev/null

# 2) Optional dependency times out (TCP black-hole); probe itself is bounded to 1s.
start_bin syncwave-s1-k06-id-timeout 17101 17001 identity.local.env identity-server \
  -e "SYNCWAVE_REDIS_URL=redis://health:x@${BLACKHOLE}:16390/0"
start_bin syncwave-s1-k06-col-timeout 17102 17002 collaboration.local.env collaboration-server \
  -e "SYNCWAVE_NATS_URL=nats://${BLACKHOLE}:14299" -e "SYNCWAVE_NATS_PASSWORD=x"
sleep 2
probe identity 17101 ready 200 degraded k06-redis-timeout-ready.json
probe collaboration 17102 ready 200 degraded k06-nats-timeout-ready.json
curl -sS http://127.0.0.1:17101/health/ready > "$OUT/k06-redis-timeout-body.json"
curl -sS http://127.0.0.1:17102/health/ready > "$OUT/k06-nats-timeout-body.json"
docker rm -f syncwave-s1-k06-id-timeout syncwave-s1-k06-col-timeout >/dev/null

# 3) Required dependencies wrong credential/timeout must fail startup nonzero (ten formal attempts each).
fail_count=0
for _ in $(seq 1 10); do
  docker run --rm --network "$NET" --env-file "$RUST/identity.local.env" \
    -e "SYNCWAVE_SNOWFLAKE_INSTANCE_ID=$IDENTITY_INSTANCE_ID" \
    -e "SYNCWAVE_POSTGRES_URL=postgres://syncwave_identity_runtime:wrong@postgres:5432/syncwave_identity" \
    --mount type=volume,source=syncwave-s1-target,target=/target "$IMAGE" /target/debug/identity-server >/dev/null 2>&1 || fail_count=$((fail_count+1))
done
echo "pg_wrong_credential_startup_nonzero=$fail_count/10"

redis_fail=0
for _ in $(seq 1 10); do
  docker run --rm --network "$NET" --env-file "$RUST/realtime.local.env" \
    -e "SYNCWAVE_SNOWFLAKE_INSTANCE_ID=$GATEWAY_INSTANCE_ID" \
    -e "SYNCWAVE_REDIS_URL=redis://health:wrong@redis:6379/0" \
    --mount type=volume,source=syncwave-s1-target,target=/target "$IMAGE" /target/debug/realtime-gateway >/dev/null 2>&1 || redis_fail=$((redis_fail+1))
done
echo "redis_wrong_credential_startup_nonzero=$redis_fail/10"

pg_timeout_fail=0
for _ in $(seq 1 10); do
  docker run --rm --network "$NET" --env-file "$RUST/identity.local.env" \
    -e "SYNCWAVE_SNOWFLAKE_INSTANCE_ID=$IDENTITY_INSTANCE_ID" \
    -e "SYNCWAVE_POSTGRES_URL=postgres://syncwave_identity_runtime:x@${BLACKHOLE}:15433/syncwave_identity" \
    --mount type=volume,source=syncwave-s1-target,target=/target "$IMAGE" /target/debug/identity-server >/dev/null 2>&1 || pg_timeout_fail=$((pg_timeout_fail+1))
done
echo "pg_timeout_startup_nonzero=$pg_timeout_fail/10"

# Third fixture per dependency: refused/unreachable endpoint, plus required NATS negatives.
pg_refused_fail=0
for _ in $(seq 1 10); do
  docker run --rm --network "$NET" --env-file "$RUST/identity.local.env" \
    -e "SYNCWAVE_SNOWFLAKE_INSTANCE_ID=$IDENTITY_INSTANCE_ID" \
    -e "SYNCWAVE_POSTGRES_URL=postgres://syncwave_identity_runtime:x@postgres:65000/syncwave_identity" \
    --mount type=volume,source=syncwave-s1-target,target=/target "$IMAGE" /target/debug/identity-server >/dev/null 2>&1 || pg_refused_fail=$((pg_refused_fail+1))
done
echo "pg_refused_startup_nonzero=$pg_refused_fail/10"

redis_refused_fail=0
for _ in $(seq 1 10); do
  docker run --rm --network "$NET" --env-file "$RUST/realtime.local.env" \
    -e "SYNCWAVE_SNOWFLAKE_INSTANCE_ID=$GATEWAY_INSTANCE_ID" \
    -e "SYNCWAVE_REDIS_URL=redis://health:x@redis:65000/0" \
    --mount type=volume,source=syncwave-s1-target,target=/target "$IMAGE" /target/debug/realtime-gateway >/dev/null 2>&1 || redis_refused_fail=$((redis_refused_fail+1))
done
echo "redis_refused_startup_nonzero=$redis_refused_fail/10"

nats_wrong_fail=0
for _ in $(seq 1 10); do
  docker run --rm --network "$NET" --env-file "$RUST/realtime.local.env" \
    -e "SYNCWAVE_SNOWFLAKE_INSTANCE_ID=$GATEWAY_INSTANCE_ID" \
    -e "SYNCWAVE_NATS_PASSWORD=wrong" \
    --mount type=volume,source=syncwave-s1-target,target=/target "$IMAGE" /target/debug/realtime-gateway >/dev/null 2>&1 || nats_wrong_fail=$((nats_wrong_fail+1))
done
echo "nats_wrong_credential_startup_nonzero=$nats_wrong_fail/10"

nats_timeout_fail=0
for _ in $(seq 1 10); do
  docker run --rm --network "$NET" --env-file "$RUST/realtime.local.env" \
    -e "SYNCWAVE_SNOWFLAKE_INSTANCE_ID=$GATEWAY_INSTANCE_ID" \
    -e "SYNCWAVE_NATS_URL=nats://${BLACKHOLE}:14299" -e "SYNCWAVE_NATS_PASSWORD=x" \
    --mount type=volume,source=syncwave-s1-target,target=/target "$IMAGE" /target/debug/realtime-gateway >/dev/null 2>&1 || nats_timeout_fail=$((nats_timeout_fail+1))
done
echo "nats_timeout_startup_nonzero=$nats_timeout_fail/10"

nats_refused_fail=0
for _ in $(seq 1 10); do
  docker run --rm --network "$NET" --env-file "$RUST/realtime.local.env" \
    -e "SYNCWAVE_SNOWFLAKE_INSTANCE_ID=$GATEWAY_INSTANCE_ID" \
    -e "SYNCWAVE_NATS_URL=nats://nats:65000" \
    --mount type=volume,source=syncwave-s1-target,target=/target "$IMAGE" /target/debug/realtime-gateway >/dev/null 2>&1 || nats_refused_fail=$((nats_refused_fail+1))
done
echo "nats_refused_startup_nonzero=$nats_refused_fail/10"

test "$fail_count" -eq 10 && test "$redis_fail" -eq 10 && test "$pg_timeout_fail" -eq 10 \
  && test "$pg_refused_fail" -eq 10 && test "$redis_refused_fail" -eq 10 \
  && test "$nats_wrong_fail" -eq 10 && test "$nats_timeout_fail" -eq 10 \
  && test "$nats_refused_fail" -eq 10
