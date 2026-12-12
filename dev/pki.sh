#!/usr/bin/env sh
# Dev certificate authority for the agent stream (P-AGENT-01), into the
# gitignored dev/pki/: ca, server (SAN localhost, 127.0.0.1), agent-1, agent-2
# (CN = agent id), plus the hybrid storage-grant Ed25519 key pair
# (grant-signing-key.pem for the metastore, grant-public-key.pem for agents).
# Idempotent; prints the LAKE_AGENT_SERVER_TLS_*, LAKE_AGENT_TLS_* and
# LAKE_GRANT_SIGNING_KEY / LAKE_GRANT_PUBLIC_KEY lines.
#   dev/pki.sh [--agents N] [--force]
#   dev/pki.sh agent <id>    one more agent certificate agent-<id> (CN = the
#                            agent identity a data plane registers, R-11),
#                            re-issued with every new set; e.g. agent byoc
# Implementation: crates/e2e/src/bin/pki.rs
set -eu
cd "$(dirname "$0")/.."
CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-target/b}" exec cargo run -q -p lake-e2e --bin lake-dev-pki -- "$@"
