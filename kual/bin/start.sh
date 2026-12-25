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

if command -v iptables >/dev/null 2>&1; then
    if ! iptables -C INPUT -p tcp --dport "${PORT}" -j ACCEPT 2>/dev/null; then
        iptables -A INPUT -p tcp --dport "${PORT}" -j ACCEPT 2>/dev/null || true
    fi
fi

nohup "$BIN" --port "$PORT" </dev/null >"$LOG_FILE" 2>&1 &
echo $! >"${PID_FILE}"
sleep 1
if kill -0 "$(cat "${PID_FILE}")" 2>/dev/null; then
    echo "kscd started on port ${PORT} (pid $(cat "${PID_FILE}"))"
else
    rm -f "$PID_FILE"
    echo "kscd failed to start; check ${LOG_FILE}"
    exit 1
fi
