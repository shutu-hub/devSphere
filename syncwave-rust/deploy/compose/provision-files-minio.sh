#!/usr/bin/env bash
# Idempotently provision the project-owned MinIO buckets and least-privilege
# service users for Files. Admin operations use the root credential only here;
# Files runtime/worker use the dedicated per-bucket service users.
# Never prints credentials or the full environment.
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
ENV_FILE="${SYNCWAVE_ENV_FILE:-$ROOT/.env}"
if [ ! -f "$ENV_FILE" ]; then
  echo "provision-files-minio: missing env file" >&2
  exit 1
fi
# shellcheck disable=SC1090
set -a; . <(tr -d '\r' < "$ENV_FILE"); set +a
: "${MINIO_ROOT_USER:?missing MINIO_ROOT_USER}"
: "${MINIO_ROOT_PASSWORD:?missing MINIO_ROOT_PASSWORD}"
: "${FILES_S3_ACCESS_KEY:?missing FILES_S3_ACCESS_KEY}"
: "${FILES_S3_SECRET_KEY:?missing FILES_S3_SECRET_KEY}"
: "${FILES_TEST_S3_ACCESS_KEY:?missing FILES_TEST_S3_ACCESS_KEY}"
: "${FILES_TEST_S3_SECRET_KEY:?missing FILES_TEST_S3_SECRET_KEY}"
IMAGE='minio/minio:RELEASE.2025-07-23T15-54-02Z@sha256:d249d1fb6966de4d8ad26c04754b545205ff15a62e4fd19ebd0f26fa5baacbc0'
NETWORK="${SYNCWAVE_DOCKER_NETWORK:-syncwave-s1-20261215_default}"
MINIO_HOST="minio:9000"

policy_json() {
  local bucket="$1"
  cat <<EOF
{
  "Version": "2012-10-17",
  "Statement": [
    {
      "Effect": "Allow",
      "Action": ["s3:GetBucketLocation", "s3:ListBucket", "s3:ListBucketMultipartUploads"],
      "Resource": ["arn:aws:s3:::${bucket}"]
    },
    {
      "Effect": "Allow",
      "Action": ["s3:GetObject", "s3:PutObject", "s3:DeleteObject", "s3:AbortMultipartUpload", "s3:ListMultipartUploadParts"],
      "Resource": ["arn:aws:s3:::${bucket}/*"]
    }
  ]
}
EOF
}

TMP_DIR="$(mktemp -d)"
trap 'rm -rf "$TMP_DIR"' EXIT
policy_json syncwave-files > "$TMP_DIR/files.json"
policy_json syncwave-files-test > "$TMP_DIR/files-test.json"

run_mc() {
  docker run --rm --network "$NETWORK" \
    -e "MC_HOST_local=http://${MINIO_ROOT_USER}:${MINIO_ROOT_PASSWORD}@${MINIO_HOST}" \
    -v "$TMP_DIR:/policy:ro" \
    --entrypoint /usr/bin/mc \
    "$IMAGE" "$@"
}

run_mc mb --ignore-existing local/syncwave-files >/dev/null
run_mc mb --ignore-existing local/syncwave-files-test >/dev/null
run_mc anonymous set none local/syncwave-files >/dev/null 2>&1 || true
run_mc anonymous set none local/syncwave-files-test >/dev/null 2>&1 || true

run_mc admin policy create local syncwave-files-rw /policy/files.json >/dev/null 2>&1 || true
run_mc admin policy create local syncwave-files-test-rw /policy/files-test.json >/dev/null 2>&1 || true

ensure_user() {
  local user="$1" secret="$2" policy="$3"
  if ! run_mc admin user info local "$user" >/dev/null 2>&1; then
    run_mc admin user add local "$user" "$secret" >/dev/null
    echo "created MinIO user $user"
  else
    echo "kept MinIO user $user"
  fi
  run_mc admin policy attach local "$policy" --user "$user" >/dev/null 2>&1 || true
}

ensure_user "$FILES_S3_ACCESS_KEY" "$FILES_S3_SECRET_KEY" syncwave-files-rw
ensure_user "$FILES_TEST_S3_ACCESS_KEY" "$FILES_TEST_S3_SECRET_KEY" syncwave-files-test-rw

echo "files MinIO provisioning complete: private buckets syncwave-files and syncwave-files-test with per-bucket service users"
