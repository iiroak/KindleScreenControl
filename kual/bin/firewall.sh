#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-only
# Shared by KUAL and the standalone package. Only own rules added by this
# installation, never an existing ACCEPT rule. Keep the port across config edits.
RULE_FILE="${PID_FILE}.firewall"

firewall_rule() {
    iptables "$1" INPUT -p tcp --dport "$2" -j ACCEPT
}

firewall_close() {
    [ -f "$RULE_FILE" ] || return 0
    old_port=$(cat "$RULE_FILE")
    case "$old_port" in
        ''|*[!0-9]*) echo "Registro de cortafuegos inválido" >&2; return 1 ;;
    esac
    if firewall_rule -C "$old_port" 2>/dev/null; then
        firewall_rule -D "$old_port" || return 1
    elif [ "$?" -ne 1 ]; then
        echo "No se pudo verificar la regla de kscd" >&2
        return 1
    fi
    rm -f "$RULE_FILE"
}

firewall_open() {
    command -v iptables >/dev/null 2>&1 || return 0
    if firewall_rule -C "$1" 2>/dev/null; then
        return 0
    elif [ "$?" -ne 1 ]; then
        echo "No se pudo comprobar el cortafuegos" >&2
        return 1
    fi
    firewall_rule -A "$1" || return 1
    if ! echo "$1" > "$RULE_FILE"; then
        firewall_rule -D "$1"
        return 1
    fi
}
