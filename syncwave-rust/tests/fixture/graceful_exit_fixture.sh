#!/usr/bin/env bash
# Real SIGTERM lifecycle fixture. Uses only its own containers and target volume.
set -euo pipefail
OUT="${1:-/tmp/syncwave-k09}"
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)"
RUST="$ROOT/syncwave-rust"
IMAGE="rust:1.93.0-slim-bookworm@sha256:776861219cd851131c1cec3bbd7cbeb16b99a794048097eb69ad9682a8ed0d57"
PROJECT="syncwave-s1-20261215"
mkdir -p "$OUT"

# Temporary fixture processes use explicit worker instance IDs so they never
# share a Snowflake generator worker with long-running services that load the
# same local env files.
for round in 1 2 3; do
  for spec in "identity:identity-server:17001:17201:8101" "collaboration:collaboration-server:17002:17202:8102" "realtime:realtime-gateway:17003:17203:8103"; do
    IFS=: read -r svc bin port host_port instance_id <<< "$spec"
    name="syncwave-s1-exit-$svc-$round"
    docker rm -f "$name" >/dev/null 2>&1 || true
    docker run -d --init --name "$name" --network "${PROJECT}_default" \
      --env-file "$RUST/$svc.local.env" \
      -e "SYNCWAVE_SNOWFLAKE_INSTANCE_ID=$instance_id" \
      --mount type=volume,source=syncwave-s1-target,target=/target \
      -p "127.0.0.1:$host_port:$port" "$IMAGE" "/target/debug/$bin" >/dev/null
    for _ in $(seq 1 40); do
      if curl -fsS "http://127.0.0.1:$host_port/health/live" >/dev/null 2>&1; then break; fi
      sleep 0.1
    done
    ( for _ in $(seq 1 20); do
        curl -sS -o /dev/null -w '%{http_code}\n' "http://127.0.0.1:$host_port/health/ready" &
      done; wait ) > "$OUT/${name}-inflight.txt" &
    curl_job=$!
    sleep 0.02
    start_ms=$(date +%s%N)
    set +e
    docker stop --time 6 "$name" >/dev/null
    stop_rc=$?
    set -e
    end_ms=$(date +%s%N)
    elapsed_ms=$(( (end_ms - start_ms) / 1000000 ))
    state=$(docker inspect -f '{{.State.Status}}|{{.State.ExitCode}}|{{.State.OOMKilled}}' "$name")
    wait "$curl_job" || true
    responses=$(wc -l < "$OUT/${name}-inflight.txt")
    printf 'round=%s service=%s stop_rc=%s state=%s elapsed_ms=%s responses=%s\n' \
      "$round" "$svc" "$stop_rc" "$state" "$elapsed_ms" "$responses"
    docker rm "$name" >/dev/null
  done
done
