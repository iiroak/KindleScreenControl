#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-only
# See NOTICE for the attribution requirement under GPLv3 section 7(b).
# Compatibility wrapper for KUAL users; delegates to standalone install if present.
set -eu
if [ -x /mnt/us/kindle-screen-control/bin/stop.sh ]; then
    exec /mnt/us/kindle-screen-control/bin/stop.sh
fi
PID_FILE="/var/run/kscd.pid"
BIN="/mnt/us/extensions/kindle-screen-control/bin/kscd"
. "/mnt/us/extensions/kindle-screen-control/bin/firewall.sh"
[ -f "$PID_FILE" ] || { firewall_close; echo "No managed kscd"; exit 0; }
PID="$(cat "$PID_FILE")"
case "$PID" in ''|*[!0-9]*|0|1) echo "Invalid PID file" >&2; exit 1;; esac
if [ -d "/proc/$PID" ]; then
    EXE="$(readlink "/proc/$PID/exe" 2>/dev/null || true)"
    EXE="${EXE% (deleted)}"
    if [ "$EXE" != "$BIN" ]; then
        echo "Stale PID file. Refusing to stop another process." >&2
        rm -f "$PID_FILE"
        firewall_close
        exit 0
    fi
    kill "$PID" 2>/dev/null || true
    sleep 1
    EXE_AFTER="$(readlink "/proc/$PID/exe" 2>/dev/null || true)"
    EXE_AFTER="${EXE_AFTER% (deleted)}"
    if [ -d "/proc/$PID" ] && [ "$EXE_AFTER" = "$BIN" ]; then
        echo "kscd still running" >&2
        exit 1
    fi
fi
rm -f "$PID_FILE"
firewall_close
echo "kscd stopped"
