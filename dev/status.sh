#!/usr/bin/env bash
# One table of the local stack: component, pid, port, healthy?
# "managed" = started by dev/up.sh (pid file); docker rows show the container state.
set -eu
. "$(dirname "$0")/lib/common.sh"
load_env
ports

row() { printf '%-12s %-9s %-7s %-8s %s\n' "$@"; }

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

agent_connected() {
  # The last stream event for agent-1 in the metastore log is a connect.
  local last
  last=$(grep -e 'agent connected' -e 'agent stream ended' "$(log_file metastore)" 2>/dev/null | grep agent-1 | tail -n 1)
  case "$last" in *'agent connected'*) return 0 ;; *) return 1 ;; esac
}

MODE=$(cat "$RUN_DIR/mode" 2>/dev/null || echo -)
row COMPONENT PID PORT HEALTHY NOTE
docker_row postgres "$PG_PORT" 'port_open "$PG_PORT"'
docker_row openfga "$FGA_PORT" '[ "$(http_code "http://127.0.0.1:$FGA_PORT/healthz")" = 200 ]'
docker_row rustfs "$RUSTFS_PORT_" '[ "$(http_code "http://127.0.0.1:$RUSTFS_PORT_/")" != 000 ]'
docker_row clickhouse "$CH_PORT" '[ "$(http_code "http://127.0.0.1:$CH_PORT/ping")" = 200 ]'
docker_row oltp "$OLTP_PORT" 'port_open "$OLTP_PORT"'
proc_row metastore "$META_PORT" '[ "$(http_code "$META_URL/api/2.1/unity-catalog/metastore_summary" -H "Authorization: Bearer dev:$(admin_name)")" = 200 ] && port_open "$AGENT_PORT"'
proc_row agent-1 "$([ "$MODE" = hybrid ] && echo "$PROXY_PORT" || echo -)" 'agent_connected'
proc_row gateway "$GATEWAY_PORT" 'port_open "$GATEWAY_PORT"'
proc_row web "$WEB_PORT" '[ "$(http_code "http://127.0.0.1:$WEB_PORT/sign-in")" = 200 ]'
printf '\nmode: %s   logs: .local/logs/   pids: .local/run/\n' "$MODE"
