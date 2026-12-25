#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-only
# See NOTICE for the attribution requirement under GPLv3 section 7(b).
# Generate a sanitized compatibility diagnostic report for KindleScreenControl.
set -eu
if [ -x /mnt/us/kindle-screen-control/bin/diag.sh ]; then
    exec /mnt/us/kindle-screen-control/bin/diag.sh
fi
EXT_DIR="/mnt/us/extensions/kindle-screen-control"
BIN="${EXT_DIR}/bin/kscd"
OUT="${KSC_DIAG_OUT:-/mnt/us/ksc-diag.txt}"

{
    echo "=== KindleScreenControl Diagnostic Report ==="
    echo "date_utc: $(date -u '+%Y-%m-%dT%H:%M:%SZ' 2>/dev/null || echo unknown)"
    echo "uname: $(uname -a 2>/dev/null || echo unknown)"
    echo ""
    echo "=== Firmware ==="
    cat /etc/prettyversion.txt 2>/dev/null || echo "missing /etc/prettyversion.txt"
    echo ""
    cat /etc/version.txt 2>/dev/null || echo "missing /etc/version.txt"
    echo ""
    echo "=== kscd --diag ==="
    if [ -x "$BIN" ]; then
        "$BIN" --diag 2>&1 || echo "kscd --diag exited with status $?"
    else
        echo "missing executable: $BIN"
    fi
    echo ""
    echo "=== Devices ==="
    ls -l /dev/fb* /dev/input/event* 2>&1 || true
    echo ""
    echo "=== /proc/bus/input/devices (sanitized) ==="
    if [ -r /proc/bus/input/devices ]; then
        grep -v '^U: Uniq=' /proc/bus/input/devices || true
    else
        echo "unreadable /proc/bus/input/devices"
    fi
    echo ""
    echo "=== Platform Probes ==="
    for tool in /bin/dmesg /usr/bin/lipc-set-prop /usr/sbin/iptables /app/bin/KPPMainApp /usr/bin/Xorg /usr/bin/awesome /usr/bin/mesquite; do
        if [ -e "$tool" ]; then
            echo "present: $tool"
        else
            echo "missing: $tool"
        fi
    done
    if [ -r /sys/class/power_supply ]; then
        echo "power_supply: $(ls /sys/class/power_supply 2>/dev/null | tr '\n' ' ')"
    fi
    echo "xorg_log_present: $(test -r /var/log/Xorg.0.log && echo yes || echo no)"
    echo "xorg_old_present: $(test -r /var/log/Xorg.0.log.old && echo yes || echo no)"
} | awk '
    # Match the full dotted number so five-part firmware versions survive.
    {
        line = $0
        while (match(line, /[0-9]+([.][0-9]+)+/)) {
            prefix = substr(line, 1, RSTART - 1)
            number = substr(line, RSTART, RLENGTH)
            line = substr(line, RSTART + RLENGTH)
            if (split(number, parts, /[.]/) == 4 && prefix !~ /Kindle[[:space:]]+$/)
                number = "[REDACTED_IP]"
            printf "%s%s", prefix, number
        }
        print line
    }
' > "$OUT"

echo "Diagnostic report written to $OUT"
