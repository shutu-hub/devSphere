#!/usr/bin/env bash
# Test-only fixture for the local real PostgreSQL identity sessions.
# Usage: identity_session_fixture.sh <expire-access|state|revoke> <username>
set -euo pipefail
MODE="${1:?mode required}"
USERNAME="${2:?username required}"
if [[ ! "$USERNAME" =~ ^[a-z0-9_]{3,32}$ ]]; then
  echo "invalid username" >&2
  exit 1
fi
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
ENV_FILE="${SYNCWAVE_ENV_FILE:-$ROOT/.env}"
if [ ! -f "$ENV_FILE" ]; then
  echo "missing env file" >&2
  exit 1
fi
set -a
. <(tr -d '\r' < "$ENV_FILE")
set +a
CONTAINER="${PG_CONTAINER:-syncwave-s1-20261215-postgres-1}"
ADMIN_USER="${PG_ADMIN_USER:-syncwave_fixture_admin}"
DATABASE="${PG_IDENTITY_DB:-syncwave_identity}"
psql_run() {
  docker exec -i -e "PGPASSWORD=$PG_ADMIN_PASSWORD" "$CONTAINER" \
    psql -X -v ON_ERROR_STOP=1 -U "$ADMIN_USER" -d "$DATABASE" "$@"
}
if [ "$MODE" = "expire-access" ]; then
  count="$(psql_run -At -c \
    "WITH updated AS ( \
       UPDATE sessions s SET access_expires_at = s.created_at + interval '1 microsecond' \
       FROM users u WHERE s.user_id = u.id AND u.username = '$USERNAME' AND s.revoked_at IS NULL \
       RETURNING s.id) SELECT count(*) FROM updated")"
  echo "expired=$count"
elif [ "$MODE" = "state" ]; then
  psql_run -At -F '|' -c \
    "SELECT \
       (SELECT count(*) FROM users WHERE username = '$USERNAME') AS users, \
       (SELECT count(*) FROM sessions s JOIN users u ON u.id = s.user_id \
         WHERE u.username = '$USERNAME' AND s.revoked_at IS NULL) AS active, \
       (SELECT coalesce(max(s.refresh_generation), 0) FROM sessions s JOIN users u ON u.id = s.user_id \
         WHERE u.username = '$USERNAME') AS max_generation, \
       (SELECT count(*) FROM sessions s JOIN users u ON u.id = s.user_id \
         WHERE u.username = '$USERNAME' AND s.previous_refresh_token_hash IS NOT NULL) AS previous_set, \
       (SELECT count(*) FROM sessions s JOIN users u ON u.id = s.user_id \
         WHERE u.username = '$USERNAME' AND s.revoked_at IS NOT NULL) AS revoked"
elif [ "$MODE" = "revoke" ]; then
  count="$(psql_run -At -c \
    "WITH updated AS ( \
       UPDATE sessions s SET revoked_at = now(), revoked_reason = 'fixture_revoke' \
       FROM users u WHERE s.user_id = u.id AND u.username = '$USERNAME' AND s.revoked_at IS NULL \
       RETURNING s.id) SELECT count(*) FROM updated")"
  echo "revoked=$count"
else
  echo "unknown mode" >&2
  exit 1
fi
