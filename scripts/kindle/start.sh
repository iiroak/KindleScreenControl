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

CFG_PORT="${KSCD_PORT-6789}"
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

if [ -e "$CONFIG_FILE" ]; then
    [ -f "$CONFIG_FILE" ] && [ -r "$CONFIG_FILE" ] || {
        echo "No se puede leer config.toml" >&2
        exit 1
    }
    while IFS= read -r line || [ -n "$line" ]; do
        # Strip CRLF
        line=$(printf '%s' "$line" | tr -d '\r')
        # Ignore full-line comments and blank lines
        case "$(trim "$line")" in
            ""|\#*) continue ;;
            *=*) ;;
            *) echo "Línea inválida en config.toml" >&2; exit 1 ;;
        esac
        key=$(trim "${line%%=*}")
        raw_val="${line#*=}"
        raw_val=$(trim "$raw_val")
        # Strip trailing inline comment for unquoted values
        case "$raw_val" in
            \"*)
                printf '%s\n' "$raw_val" | grep -Eq '^"([^"\\]|\\["\\])*"([[:space:]]*#.*)?$' || {
                    echo "Cadena inválida en config.toml" >&2; exit 1
                }
                # Strip inline comment outside quoted string (handles escaped quotes).
                val=$(printf '%s' "$raw_val" | sed 's/^\("\([^"\\]*\\.\)*[^"\\]*"\)[[:space:]]*#.*/\1/')
                val=$(unquote "$val")
                ;;
            \'*)
                printf '%s\n' "$raw_val" | grep -Eq "^'[^']*'([[:space:]]*#.*)?$" || {
                    echo "Cadena inválida en config.toml" >&2; exit 1
                }
                val=$(printf '%s' "$raw_val" | sed "s/^\('[^']*'\)[[:space:]]*#.*/\1/")
                val=$(unquote "$val")
                ;;
            *)
                val=$(trim "${raw_val%%#*}")
                ;;
        esac
        case "$key" in
            "") echo "Clave vacía en config.toml" >&2; exit 1 ;;
            port) [ "$ENV_PORT_SET" -eq 0 ] && CFG_PORT="$val" ;;
            bind_mode) CFG_BIND_MODE="$(printf '%s' "$val" | tr '[:upper:]' '[:lower:]')" ;;
            rotate) CFG_ROTATE="$(printf '%s' "$val" | tr '[:upper:]' '[:lower:]')" ;;
            auth_enabled) CFG_AUTH_ENABLED="$(printf '%s' "$val" | tr '[:upper:]' '[:lower:]')" ;;
            token) [ "$ENV_TOKEN_SET" -eq 0 ] && CFG_TOKEN="$val" ;;
            language)
                case "$(printf '%s' "$val" | tr '[:upper:]' '[:lower:]')" in
                    es|en|es[_-]*|en[_-]*) ;;
                    *) echo "Idioma inválido en config.toml" >&2; exit 1 ;;
                esac
                ;;
        esac
    done < "$CONFIG_FILE"
fi

case "$CFG_AUTH_ENABLED" in
    true|false) ;;
    *) echo "auth_enabled debe ser true o false" >&2; exit 1 ;;
esac
if [ "$CFG_AUTH_ENABLED" = true ] || [ -n "${KSCD_TOKEN:-}" ]; then
    case "$CFG_TOKEN" in
        *[![:space:]]*) ;;
        *) echo "Se requiere un código de acceso" >&2; exit 1 ;;
    esac
    case "$CFG_TOKEN" in
        *[[:cntrl:]]*) echo "Código de acceso inválido" >&2; exit 1 ;;
    esac
    export KSCD_TOKEN="$CFG_TOKEN"
else
    unset KSCD_TOKEN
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

# Build launch args
set -- --bind "${BIND_IP}:${CFG_PORT}"
case "$CFG_ROTATE" in
    0|90|180|270) set -- "$@" --rotate "$CFG_ROTATE" ;;
    auto|'') ;;
    *) echo "Rotación inválida: $CFG_ROTATE" >&2; exit 1 ;;
esac

# Discard a stale rule after an unclean shutdown. Only open the new port
# once the daemon has actually survived startup.
. "${BASE_DIR}/bin/firewall.sh"
firewall_close
nohup "$BIN" "$@" </dev/null >"$LOG_FILE" 2>&1 &
NEW_PID=$!
echo "$NEW_PID" > "$PID_FILE"
sleep 1

if kill -0 "$NEW_PID" 2>/dev/null; then
    if [ "$OPEN_FIREWALL" -eq 1 ] && ! firewall_open "$CFG_PORT"; then
        kill "$NEW_PID" 2>/dev/null || true
        rm -f "$PID_FILE"
        exit 1
    fi
    echo "kscd iniciado en ${BIND_IP}:${CFG_PORT} (pid $NEW_PID)"
else
    rm -f "$PID_FILE"
    echo "kscd no pudo iniciar; revisa ${LOG_FILE}" >&2
    exit 1
fi
