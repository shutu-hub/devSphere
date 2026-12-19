#!/usr/bin/env bash
# Count real dependency-side activity for ten explicit ready calls (K06 evidence).
set -euo pipefail
OUT="${1:-/tmp/syncwave-k06-probe-count}"
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
RUST="$ROOT/syncwave-rust"
IMAGE="rust:1.93.0-slim-bookworm@sha256:776861219cd851131c1cec3bbd7cbeb16b99a794048097eb69ad9682a8ed0d57"
NET="syncwave-s1-20261215_default"
PG="syncwave-s1-20261215-postgres-1"
BLACKHOLE="syncwave-s1-k06-nats-count-blackhole"
IDENTITY="syncwave-s1-k06-count-identity"
COLLAB="syncwave-s1-k06-count-collab"
mkdir -p "$OUT"
# shellcheck disable=SC1091
set -a; . "$RUST/.env"; set +a

reset_pg_logging() {
  docker exec -e "PGPASSWORD=$PG_ADMIN_PASSWORD" "$PG" psql -U syncwave_fixture_admin \
    -d syncwave_fixture_admin -v ON_ERROR_STOP=1 -q \
    -c 'ALTER SYSTEM RESET log_statement;' -c 'SELECT pg_reload_conf();' >/dev/null 2>&1 || true
}
cleanup() {
  docker rm -f "$BLACKHOLE" "$IDENTITY" "$COLLAB" >/dev/null 2>&1 || true
  reset_pg_logging
}
trap cleanup EXIT

docker rm -f "$BLACKHOLE" "$IDENTITY" "$COLLAB" >/dev/null 2>&1 || true
docker run -d --rm --name "$BLACKHOLE" --network "$NET" node:22-bookworm-slim \
  node -e "const n=require('node:net'); for (const p of [14391]) n.createServer(()=>{console.log('accept')}).listen(p,'0.0.0.0');" >/dev/null
# Explicit fixture worker IDs avoid sharing a Snowflake generator worker with
# long-running services that use the same local env files.
docker run -d --rm --name "$COLLAB" --network "$NET" --env-file "$RUST/collaboration.local.env" \
  -e "SYNCWAVE_SNOWFLAKE_INSTANCE_ID=8122" \
  -e "SYNCWAVE_NATS_URL=nats://${BLACKHOLE}:14391" -e "SYNCWAVE_NATS_PASSWORD=x" \
  --mount type=volume,source=syncwave-s1-target,target=/target \
  -p 127.0.0.1:17102:17002 "$IMAGE" /target/debug/collaboration-server >/dev/null
sleep 2

nats_before="$(docker logs "$BLACKHOLE" 2>&1 | wc -l)"
for _ in $(seq 1 10); do
  curl -sS -o /dev/null --max-time 3 http://127.0.0.1:17102/health/ready
done
nats_after="$(docker logs "$BLACKHOLE" 2>&1 | wc -l)"
echo "nats_blackhole_accepts_during_10_ready=$((nats_after - nats_before))"

docker exec -e "PGPASSWORD=$PG_ADMIN_PASSWORD" "$PG" psql -U syncwave_fixture_admin \
  -d syncwave_fixture_admin -v ON_ERROR_STOP=1 -q \
  -c "ALTER SYSTEM SET log_statement = 'all';" -c 'SELECT pg_reload_conf();' >/dev/null
docker run -d --rm --name "$IDENTITY" --network "$NET" --env-file "$RUST/identity.local.env" \
  -e "SYNCWAVE_SNOWFLAKE_INSTANCE_ID=8121" \
  --mount type=volume,source=syncwave-s1-target,target=/target \
  -p 127.0.0.1:17101:17001 "$IMAGE" /target/debug/identity-server >/dev/null
sleep 2
since="$(date -u +%Y-%m-%dT%H:%M:%SZ)"
for _ in $(seq 1 10); do
  curl -sS -o /dev/null --max-time 3 http://127.0.0.1:17101/health/ready
done
sleep 1
pg_count="$(docker logs --since "$since" "$PG" 2>&1 | grep -c 'SELECT 1' || true)"
echo "postgres_select1_statements_during_10_ready=$pg_count"
echo "nats_ready_last_status=$(curl -sS --max-time 3 http://127.0.0.1:17102/health/ready)"
echo "identity_ready_last_status=$(curl -sS --max-time 3 http://127.0.0.1:17101/health/ready)"
