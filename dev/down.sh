#!/usr/bin/env bash
# Stops what dev/up.sh started (by pid file; anything else is left alone).
#
#   dev/down.sh          stop web, the AI and query gateways, agent-1, the
#                        metastore, and the byoc deployment (gateway-byoc,
#                        agent-byoc, metastore-byoc) when it runs
#   dev/down.sh --all    also stop the Docker services (volumes are kept)
#
# The byoc account id, deployment token and keys in .local/run/ are kept, so
# dev/up.sh --byoc reuses the same platform account.
set -eu
. "$(dirname "$0")/lib/common.sh"
. "$(dirname "$0")/lib/procs.sh"

ALL=0
for arg in "$@"; do
  case "$arg" in
    --all) ALL=1 ;;
    -h | --help) sed -n '2,10p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) die "unknown argument $arg (see dev/down.sh --help)" ;;
  esac
done

# Reverse start order: clients before the metastore they call; the byoc
# deployment before the platform plane it pulls from.
for name in web gateway-byoc agent-byoc metastore-byoc ai-gateway gateway agent-1 metastore; do
  if stop_proc "$name"; then
    say "$name: stopped"
  else
    case "$name" in *-byoc) ;; *) say "$name: not running" ;; esac
  fi
done
rm -f "$RUN_DIR/mode" "$BYOC_MARKER"

if [ "$ALL" = 1 ]; then
  "${COMPOSE[@]}" stop
  say "docker services stopped (data volumes kept)"
fi
