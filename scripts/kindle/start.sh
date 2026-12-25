#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-only
# See NOTICE for the attribution requirement under GPLv3 section 7(b).
set -eu
umask 077

BASE_DIR="${KSC_BASE_DIR:-/mnt/us/kindle-screen-control}"
CONFIG_FILE="${BASE_DIR}/config.toml"
BIN="${BASE_DIR}/bin/kscd"
LEGACY_BIN="/mnt/us/extensions/kindle-screen-control/bin/kscd"
PID_FILE="${KSC_PID_FILE:-/var/run/kscd.pid}"
LOG_FILE="${KSC_LOG_FILE:-/var/tmp/kscd.log}"

# Explicit environment variables take precedence over config.toml.
ENV_PORT_SET=0
ENV_TOKEN_SET=0
[ -n "${KSCD_PORT+x}" ] && ENV_PORT_SET=1
[ -n "${KSCD_TOKEN+x}" ] && ENV_TOKEN_SET=1

CFG_PORT="${KSCD_PORT:-6789}"
CFG_BIND_MODE="lan"
CFG_ROTATE="auto"
CFG_AUTH_ENABLED="false"
CFG_TOKEN="${KSCD_TOKEN:-}"

trim() {
    printf '%s' "$1" | sed 's/^[[:space:]]*//;s/[[:space:]]*$//'
}

unquote() {
    val="$1"
    case "$val" in
        \"*\")
            val="${val#\"}"
            val="${val%\"}"
            printf '%s' "$val" | sed 's/\\"/"/g;s/\\\\/\\/g'
            ;;
        \'*\')
            val="${val#\'}"
            val="${val%\'}"
            printf '%s' "$val"
            ;;
        *)
            printf '%s' "$val"
            ;;
    esac
}

if [ -f "$CONFIG_FILE" ]; then
    while IFS= read -r line || [ -n "$line" ]; do
        # Strip CRLF
        line=$(printf '%s' "$line" | tr -d '\r')
        # Ignore full-line comments and blank lines
        case "$(trim "$line")" in
            ""|\#*) continue ;;
        esac
        key=$(trim "${line%%=*}")
        raw_val="${line#*=}"
        raw_val=$(trim "$raw_val")
        # Strip trailing inline comment for unquoted values
        case "$raw_val" in
            \"*\"*)
                # Strip inline comment outside quoted string (handles escaped quotes).
                val=$(printf '%s' "$raw_val" | sed 's/^\("\([^"\\]*\\.\)*[^"\\]*"\)[[:space:]]*#.*/\1/')
                val=$(unquote "$val")
                ;;
            \'*\'*)
                val=$(printf '%s' "$raw_val" | sed "s/^\('[^']*'\)[[:space:]]*#.*/\1/")
                val=$(unquote "$val")
                ;;
            *)
                val=$(trim "${raw_val%%#*}")
                ;;
        esac
        case "$key" in
            port) [ "$ENV_PORT_SET" -eq 0 ] && CFG_PORT="$val" ;;
            bind_mode) CFG_BIND_MODE="$(printf '%s' "$val" | tr '[:upper:]' '[:lower:]')" ;;
            rotate) CFG_ROTATE="$(printf '%s' "$val" | tr '[:upper:]' '[:lower:]')" ;;
            auth_enabled) CFG_AUTH_ENABLED="$(printf '%s' "$val" | tr '[:upper:]' '[:lower:]')" ;;
            token) [ "$ENV_TOKEN_SET" -eq 0 ] && CFG_TOKEN="$val" ;;
        esac
    done < "$CONFIG_FILE"
fi

# Validate port
case "$CFG_PORT" in
    ''|*[!0-9]*) echo "Puerto inválido: $CFG_PORT" >&2; exit 1 ;;
esac
[ "$CFG_PORT" -gt 0 ] && [ "$CFG_PORT" -le 65535 ] || {
    echo "Puerto fuera de rango: $CFG_PORT" >&2
    exit 1
}

# Validate bind mode
case "$CFG_BIND_MODE" in
    lan|0.0.0.0|wifi)
        BIND_IP="0.0.0.0"
        OPEN_FIREWALL=1
        ;;
    local|127.0.0.1|localhost)
        BIND_IP="127.0.0.1"
        OPEN_FIREWALL=0
        ;;
    *)
        echo "Modo de red inválido: $CFG_BIND_MODE" >&2
        exit 1
        ;;
esac

if [ ! -x "$BIN" ]; then
    echo "No se encontró el binario ejecutable: $BIN" >&2
    exit 1
fi

# Check if already running
if [ -f "$PID_FILE" ]; then
    PID="$(cat "$PID_FILE")"
    case "$PID" in
        ''|*[!0-9]*|0|1) echo "Archivo PID inválido" >&2; exit 1 ;;
    esac
    if [ -d "/proc/$PID" ]; then
        EXE="$(readlink "/proc/$PID/exe" 2>/dev/null || true)"
        EXE="${EXE% (deleted)}"
        if [ "$EXE" = "$BIN" ] || [ "$EXE" = "$LEGACY_BIN" ]; then
            echo "kscd ya está en ejecución (pid $PID)"
            exit 0
        fi
    fi
    rm -f "$PID_FILE"
fi

# Ensure TCP port is allowed on Kindle firewall only when binding on LAN.
if [ "$OPEN_FIREWALL" -eq 1 ] && command -v iptables >/dev/null 2>&1; then
    if ! iptables -C INPUT -p tcp --dport "$CFG_PORT" -j ACCEPT 2>/dev/null; then
        iptables -A INPUT -p tcp --dport "$CFG_PORT" -j ACCEPT 2>/dev/null || true
    fi
fi

# Build launch args
set -- --bind "${BIND_IP}:${CFG_PORT}"
case "$CFG_ROTATE" in
    0|90|180|270) set -- "$@" --rotate "$CFG_ROTATE" ;;
    auto|'') ;;
    *) echo "Rotación inválida: $CFG_ROTATE" >&2; exit 1 ;;
esac

# Pass token via environment (never on argv)
if [ "$ENV_TOKEN_SET" -eq 1 ]; then
    if [ -n "${KSCD_TOKEN:-}" ]; then
        export KSCD_TOKEN
    else
        unset KSCD_TOKEN 2>/dev/null || true
    fi
elif [ "$CFG_AUTH_ENABLED" = "true" ] && [ -n "$CFG_TOKEN" ]; then
    export KSCD_TOKEN="$CFG_TOKEN"
else
    unset KSCD_TOKEN 2>/dev/null || true
fi

nohup "$BIN" "$@" </dev/null >"$LOG_FILE" 2>&1 &
NEW_PID=$!
echo "$NEW_PID" > "$PID_FILE"
sleep 1

if kill -0 "$NEW_PID" 2>/dev/null; then
    echo "kscd iniciado en ${BIND_IP}:${CFG_PORT} (pid $NEW_PID)"
else
    rm -f "$PID_FILE"
    echo "kscd no pudo iniciar; revisa ${LOG_FILE}" >&2
    exit 1
fi
