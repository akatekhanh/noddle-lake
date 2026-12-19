#!/usr/bin/env bash
# Prepare the local RustFS for the metastore (bucket, IAM users, STS check)
# and print the LAKE_* lines for ./.env. Idempotent.
#   docker compose -f dev/compose.yaml --env-file .env up -d
#   dev/bootstrap.sh            # print
#   dev/bootstrap.sh --write    # print and merge into ./.env
# Implementation: crates/e2e/src/bin/bootstrap.rs. Then the sign-in settings
# (ADR-016; dev/lib/auth-env.sh): Keycloak and Mailpit, platform token keys,
# OIDC client secrets, the web session key and the dev persona password -
# with --write the missing ones are generated into ./.env (names printed,
# never values); without it they are only named.
set -eu
cd "$(dirname "$0")/.."
CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-target/b}" cargo run -q -p lake-e2e --bin lake-dev-bootstrap -- "$@"
WRITE=""
for arg in "$@"; do
  [ "$arg" != --write ] || WRITE=--write
done
# Progress goes to stderr: dev/up.sh discards this script's stdout.
dev/lib/auth-env.sh $WRITE >&2
