#!/usr/bin/env bash
# One table of the local stack: component, pid, port, healthy?
# "managed" = started by dev/up.sh (pid file); docker rows show the container state.
# The byoc rows appear when dev/up.sh --byoc started the deployment.
set -eu
. "$(dirname "$0")/lib/common.sh"
load_env
ports

row() { printf '%-15s %-9s %-7s %-8s %s\n' "$@"; }

docker_row() {
  local service=$1 port=$2 check=$3 id state health
  id=$("${COMPOSE[@]}" ps -q "$service" 2>/dev/null || true)
  if [ -z "$id" ]; then
    row "$service" - "$port" no "not running"
    return
  fi
  state=$(docker inspect -f '{{.State.Status}}' "$id" 2>/dev/null || echo unknown)
  if [ "$state" = running ] && eval "$check"; then health=yes; else health=no; fi
  row "$service" docker "$port" "$health" "container $state"
}

# $1 component, $2 port (or -), $3 health check command
proc_row() {
  local name=$1 port=$2 check=$3 pid listener note
  pid=$(managed_pid "$name")
  if [ -n "$pid" ]; then
    if eval "$check"; then row "$name" "$pid" "$port" yes managed; else row "$name" "$pid" "$port" no "managed, not answering"; fi
    return
  fi
  listener=""
  [ "$port" = - ] || listener=$(port_pid "$port")
  if [ -n "$listener" ]; then
    note="port held by $(ps -o comm= -p "$listener" 2>/dev/null | xargs basename 2>/dev/null), not managed"
    row "$name" "$listener" "$port" ? "$note"
  else
    row "$name" - "$port" no "stopped"
  fi
}

byoc_running() {
  [ -f "$BYOC_MARKER" ] || [ -n "$(managed_pid metastore-byoc)" ] ||
    [ -n "$(managed_pid agent-byoc)" ] || [ -n "$(managed_pid gateway-byoc)" ]
}

MODE=$(cat "$RUN_DIR/mode" 2>/dev/null || echo -)
row COMPONENT PID PORT HEALTHY NOTE
docker_row postgres "$PG_PORT" 'port_open "$PG_PORT"'
docker_row openfga "$FGA_PORT" '[ "$(http_code "http://127.0.0.1:$FGA_PORT/healthz")" = 200 ]'
docker_row rustfs "$RUSTFS_PORT_" '[ "$(http_code "http://127.0.0.1:$RUSTFS_PORT_/")" != 000 ]'
docker_row clickhouse "$CH_PORT" '[ "$(http_code "http://127.0.0.1:$CH_PORT/ping")" = 200 ]'
docker_row oltp "$OLTP_PORT" 'port_open "$OLTP_PORT"'
docker_row redpanda "$(setting LAKE_REDPANDA_ADMIN_PORT 19644)" '[ "$(http_code "http://127.0.0.1:$(setting LAKE_REDPANDA_ADMIN_PORT 19644)/v1/cluster/health_overview")" = 200 ]'
# Keycloak (ADR-016): healthy when both realms answer discovery.
docker_row keycloak "$KC_PORT" '[ "$(http_code "$KEYCLOAK_URL/realms/accounts/.well-known/openid-configuration")" = 200 ] && [ "$(http_code "$KEYCLOAK_URL/realms/staff/.well-known/openid-configuration")" = 200 ]'
docker_row mailpit "$MAILPIT_UI_PORT" '[ "$(http_code "http://127.0.0.1:$MAILPIT_UI_PORT/")" = 200 ]'
proc_row metastore "$META_PORT" '[ "$(http_code "$META_URL/api/2.1/unity-catalog/metastore_summary" -H "Authorization: Bearer dev:$(admin_name)")" = 200 ] && port_open "$AGENT_PORT"'
proc_row agent-1 "$([ "$MODE" = hybrid ] && echo "$PROXY_PORT" || echo -)" 'agent_connected_in metastore agent-1'
proc_row gateway "$GATEWAY_PORT" 'port_open "$GATEWAY_PORT"'
proc_row ai-gateway "$AI_GATEWAY_PORT" 'port_open "$AI_GATEWAY_PORT"'
proc_row web "$WEB_PORT" '[ "$(http_code "http://127.0.0.1:$WEB_PORT/sign-in")" = 200 ]'
BYOC=-
if byoc_running; then
  BYOC="$(cat "$BYOC_MARKER" 2>/dev/null || byoc_account_name) (account ${BYOC_ACCOUNT_FILE#"$ROOT"/})"
  proc_row metastore-byoc "$BYOC_META_PORT" '[ "$(http_code "$BYOC_META_URL/api/2.1/unity-catalog/metastore_summary" -H "Authorization: Bearer $(byoc_admin_token)")" = 200 ] && port_open "$BYOC_AGENT_PORT"'
  proc_row agent-byoc - 'agent_connected_in metastore-byoc "$BYOC_AGENT_ID"'
  proc_row gateway-byoc "$BYOC_GATEWAY_PORT" 'port_open "$BYOC_GATEWAY_PORT"'
fi
printf '\nmode: %s   byoc: %s   logs: .local/logs/   pids: .local/run/\n' "$MODE" "$BYOC"
printf 'sign-in: %s/realms/{accounts,staff}   mail: http://localhost:%s\n' "$KEYCLOAK_URL" "$MAILPIT_UI_PORT"
