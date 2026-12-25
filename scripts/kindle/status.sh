#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-only
# See NOTICE for the attribution requirement under GPLv3 section 7(b).
set -eu

BASE_DIR="${KSC_BASE_DIR:-/mnt/us/kindle-screen-control}"
CONFIG_FILE="${BASE_DIR}/config.toml"
NEW_BIN="${BASE_DIR}/bin/kscd"
LEGACY_BIN="/mnt/us/extensions/kindle-screen-control/bin/kscd"
PID_FILE="${KSC_PID_FILE:-/var/run/kscd.pid}"

PORT="6789"
BIND_MODE="lan"
if [ -f "$CONFIG_FILE" ]; then
    p=$(grep -E '^[[:space:]]*port[[:space:]]*=' "$CONFIG_FILE" 2>/dev/null | tail -n 1 | sed 's/.*=[[:space:]]*//;s/[[:space:]]*#.*//' | tr -d '\r ')
    b=$(grep -E '^[[:space:]]*bind_mode[[:space:]]*=' "$CONFIG_FILE" 2>/dev/null | tail -n 1 | sed 's/.*=[[:space:]]*//;s/[[:space:]]*#.*//' | tr -d '\r "'"'")
    [ -n "$p" ] && PORT="$p"
    [ -n "$b" ] && BIND_MODE="$b"
fi

BIND_MODE="$(printf '%s' "$BIND_MODE" | tr '[:upper:]' '[:lower:]')"
IP="127.0.0.1"
if [ "$BIND_MODE" != "local" ] && [ "$BIND_MODE" != "127.0.0.1" ] && [ "$BIND_MODE" != "localhost" ]; then
    if command -v ip >/dev/null 2>&1; then
        detected=$(ip -4 addr show wlan0 2>/dev/null | awk '/inet / {print $2}' | cut -d/ -f1 | head -n 1)
        [ -n "$detected" ] && IP="$detected" || IP="<sin-ip>"
    else
        detected=$(ifconfig wlan0 2>/dev/null | sed -n 's/.*inet addr:\([0-9.]*\).*/\1/p' | head -n 1)
        [ -n "$detected" ] && IP="$detected" || IP="<sin-ip>"
    fi
fi

if [ -f "$PID_FILE" ]; then
    PID="$(cat "$PID_FILE")"
    case "$PID" in
        ''|*[!0-9]*|0|1) PID="" ;;
    esac
    if [ -n "$PID" ] && [ -d "/proc/$PID" ]; then
        EXE="$(readlink "/proc/$PID/exe" 2>/dev/null || true)"
        EXE="${EXE% (deleted)}"
        if [ "$EXE" = "$NEW_BIN" ] || [ "$EXE" = "$LEGACY_BIN" ]; then
            echo "activo pid=$PID url=http://${IP}:${PORT}"
            exit 0
        fi
    fi
fi

echo "detenido url=http://${IP}:${PORT}"
exit 1
