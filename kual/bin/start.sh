#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-only
# See NOTICE for the attribution requirement under GPLv3 section 7(b).
# Compatibility wrapper for KUAL users; delegates to standalone install if present.
set -eu
if [ -x /mnt/us/kindle-screen-control/bin/start.sh ]; then
    exec /mnt/us/kindle-screen-control/bin/start.sh
fi
umask 077
EXT_DIR="/mnt/us/extensions/kindle-screen-control"
BIN="${EXT_DIR}/bin/kscd"
PID_FILE="/var/run/kscd.pid"
LOG_FILE="/var/tmp/kscd.log"
PORT="${KSCD_PORT:-6789}"

case "$PORT" in ''|*[!0-9]*) echo "Invalid port" >&2; exit 1;; esac
[ "$PORT" -gt 0 ] && [ "$PORT" -le 65535 ] || exit 1
if [ -f "$PID_FILE" ]; then
    PID="$(cat "$PID_FILE")"
    case "$PID" in ''|*[!0-9]*) echo "Invalid PID file" >&2; exit 1;; esac
    if [ "$(readlink "/proc/$PID/exe" 2>/dev/null || true)" = "$BIN" ]; then
        echo "kscd already running (pid $PID)"
        exit 0
    fi
fi

. "${EXT_DIR}/bin/firewall.sh"
firewall_close

nohup "$BIN" --port "$PORT" </dev/null >"$LOG_FILE" 2>&1 &
NEW_PID=$!
echo "$NEW_PID" >"${PID_FILE}"
sleep 1
if kill -0 "$NEW_PID" 2>/dev/null; then
    if ! firewall_open "$PORT"; then
        kill "$NEW_PID" 2>/dev/null || true
        rm -f "$PID_FILE"
        exit 1
    fi
    echo "kscd started on port ${PORT} (pid $NEW_PID)"
else
    rm -f "$PID_FILE"
    echo "kscd failed to start; check ${LOG_FILE}"
    exit 1
fi
