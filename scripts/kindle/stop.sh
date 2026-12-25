#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-only
# See NOTICE for the attribution requirement under GPLv3 section 7(b).
set -eu

BASE_DIR="${KSC_BASE_DIR:-/mnt/us/kindle-screen-control}"
NEW_BIN="${BASE_DIR}/bin/kscd"
LEGACY_BIN="/mnt/us/extensions/kindle-screen-control/bin/kscd"
PID_FILE="${KSC_PID_FILE:-/var/run/kscd.pid}"
# A stop script piped over SSH must also handle pre-updater installs.
if [ -r "${BASE_DIR}/bin/firewall.sh" ]; then
    . "${BASE_DIR}/bin/firewall.sh"
else
    firewall_close() { [ ! -f "${PID_FILE}.firewall" ]; }
fi

if [ ! -f "$PID_FILE" ]; then
    firewall_close
    echo "kscd no está en ejecución"
    exit 0
fi

PID="$(cat "$PID_FILE")"
case "$PID" in
    ''|*[!0-9]*|0|1) echo "Archivo PID inválido" >&2; exit 1 ;;
esac

if [ -d "/proc/$PID" ]; then
    EXE="$(readlink "/proc/$PID/exe" 2>/dev/null || true)"
    EXE="${EXE% (deleted)}"
    if [ "$EXE" != "$NEW_BIN" ] && [ "$EXE" != "$LEGACY_BIN" ]; then
        echo "Archivo PID obsoleto; no se detiene un proceso ajeno." >&2
        rm -f "$PID_FILE"
        firewall_close
        exit 0
    fi
    kill "$PID" 2>/dev/null || true
    i=0
    while [ "$i" -lt 10 ]; do
        [ -d "/proc/$PID" ] || break
        sleep 0.2 2>/dev/null || sleep 1
        i=$((i + 1))
    done
    if [ -d "/proc/$PID" ]; then
        EXE_AFTER="$(readlink "/proc/$PID/exe" 2>/dev/null || true)"
        EXE_AFTER="${EXE_AFTER% (deleted)}"
        if [ "$EXE_AFTER" = "$NEW_BIN" ] || [ "$EXE_AFTER" = "$LEGACY_BIN" ]; then
            echo "kscd sigue en ejecución (pid $PID)" >&2
            exit 1
        fi
    fi
fi

rm -f "$PID_FILE"
firewall_close
echo "kscd detenido"
