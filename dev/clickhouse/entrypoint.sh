#!/bin/bash
# Dev ClickHouse entrypoint (ADR-041 default, F7). The image's own user setup
# (CLICKHOUSE_USER/PASSWORD) writes the admin into users.d as a plaintext
# password open to ::/0; compose skips it (CLICKHOUSE_SKIP_USER_SETUP=1) and
# users.d/lake.xml defines lake_admin instead, with a sha256 hash read from
# CLICKHOUSE_ADMIN_PASSWORD_SHA256. This script derives that hash from
# LAKE_CH_ADMIN_PASSWORD, drops the plaintext from the server's environment
# and hands over to the image's entrypoint.
set -euo pipefail

if [ -z "${LAKE_CH_ADMIN_PASSWORD:-}" ]; then
  echo "LAKE_CH_ADMIN_PASSWORD is not set" >&2
  exit 1
fi
CLICKHOUSE_ADMIN_PASSWORD_SHA256=$(printf '%s' "$LAKE_CH_ADMIN_PASSWORD" | sha256sum | cut -d' ' -f1)
export CLICKHOUSE_ADMIN_PASSWORD_SHA256
unset LAKE_CH_ADMIN_PASSWORD

exec /entrypoint.sh "$@"
