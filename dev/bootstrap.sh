#!/usr/bin/env sh
# Prepare the local RustFS for the metastore (bucket, IAM users, STS check)
# and print the LAKE_* lines for ./.env. Idempotent.
#   docker compose -f dev/compose.yaml --env-file .env up -d
#   dev/bootstrap.sh            # print
#   dev/bootstrap.sh --write    # print and merge into ./.env
# Implementation: crates/e2e/src/bin/bootstrap.rs
set -eu
cd "$(dirname "$0")/.."
CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-target/b}" exec cargo run -q -p lake-e2e --bin lake-dev-bootstrap -- "$@"
