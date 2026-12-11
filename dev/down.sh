#!/usr/bin/env bash
# Stops what dev/up.sh started (by pid file; anything else is left alone).
#
#   dev/down.sh          stop web, gateway, agent-1 and the metastore
#   dev/down.sh --all    also stop the Docker services (volumes are kept)
set -eu
. "$(dirname "$0")/lib/common.sh"
. "$(dirname "$0")/lib/procs.sh"

ALL=0
for arg in "$@"; do
  case "$arg" in
    --all) ALL=1 ;;
    -h | --help) sed -n '2,5p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) die "unknown argument $arg (see dev/down.sh --help)" ;;
  esac
done

# Reverse start order: clients before the metastore they call.
for name in web gateway agent-1 metastore; do
  if stop_proc "$name"; then say "$name: stopped"; else say "$name: not running"; fi
done
rm -f "$RUN_DIR/mode"

if [ "$ALL" = 1 ]; then
  "${COMPOSE[@]}" stop
  say "docker services stopped (data volumes kept)"
fi
