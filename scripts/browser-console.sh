#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-only
# See NOTICE for the attribution requirement under GPLv3 section 7(b).
# Capture the Kindle browser's JavaScript console into a log file.
# Nothing is installed; run it over SSH from the computer:
#   ssh root@<kindle> 'sh -s on'     < scripts/browser-console.sh
#   ssh root@<kindle> 'sh -s status' < scripts/browser-console.sh
#   ssh root@<kindle> 'sh -s off'    < scripts/browser-console.sh
# It bind mounts a patched copy of the launcher, so "off" or a reboot reverts it.
# "on" and "off" close the browser; neither one opens it.
# The log holds console messages and full page URLs. It lives in RAM.
set -eu

LAUNCHER=/usr/bin/browser
PATCHED=/var/tmp/ksc-browser-launcher
PIDFILE=/var/tmp/ksc-browser-console.pid
LOG=/tmp/ksc-browser.log # path as the browser sees it
MAX_BYTES=2097152

fail() { echo "$*" >&2; exit 1; }

# Print a launcher with the logging flags added after the browser binary.
patch_launcher() {
    [ "$(grep -c '^exec .*kindle_browser' "$1")" = 1 ] || fail "Unsupported browser launcher: $1"
    sed "/^exec .*kindle_browser/s#kindle_browser#kindle_browser --enable-logging --v=0 --log-file=$LOG#" "$1"
}

# Firmware 5.18 and 5.19 run the browser inside /chroot, which has its own /tmp.
host_log() {
    if grep -q '^exec chroot /chroot ' "$1"; then echo "/tmp/chroot$LOG"; else echo "$LOG"; fi
}

is_on() { grep -q -- "--log-file=$LOG" "$LAUNCHER"; }

stop_browser() {
    pidof kindle_browser >/dev/null || return 0
    lipc-set-prop com.lab126.appmgrd stop app://com.lab126.browser || true
    # The process outlives the stop request and would keep its old flags.
    kill $(pidof kindle_browser) 2>/dev/null || true
    for attempt in 1 2 3 4 5; do
        pidof kindle_browser >/dev/null || return 0
        sleep 1
    done
    fail "The browser did not exit."
}

turn_on() {
    [ -f "$LAUNCHER" ] && command -v lipc-set-prop >/dev/null || fail "No Kindle browser on this device."
    if is_on; then echo "Already on."; return 0; fi
    ! grep -q " $LAUNCHER " /proc/mounts || fail "Something else is mounted on $LAUNCHER."
    command=$(sqlite3 /var/local/appreg.db "select value from properties where handlerId='com.lab126.browser' and name='command'") || command=
    case "$command" in
        "" | "$LAUNCHER" | "$LAUNCHER "*) ;;
        *) fail "The browser starts with '$command', not $LAUNCHER (patched browser?). Nothing changed." ;;
    esac
    log=$(host_log "$LAUNCHER")
    [ -d "${log%/*}" ] || fail "Missing log directory: ${log%/*}"
    patch_launcher "$LAUNCHER" >"$PATCHED"
    chmod 755 "$PATCHED"
    : >"$log"
    chmod 666 "$log" # the browser may run as an unprivileged user
    stop_browser
    mount --bind "$PATCHED" "$LAUNCHER"
    # /var is a small RAM disk: empty the log when it grows past the limit.
    (
        while sleep 30; do
            size=$(wc -c 2>/dev/null <"$log") || size=0
            [ "$size" -le "$MAX_BYTES" ] || : >"$log"
        done
    ) >/dev/null 2>&1 </dev/null &
    echo $! >"$PIDFILE"
}

turn_off() {
    if ! is_on; then echo "Already off."; return 0; fi
    stop_browser
    umount "$LAUNCHER"
    [ ! -f "$PIDFILE" ] || kill "$(cat "$PIDFILE")" 2>/dev/null || true
    rm -f "$PIDFILE" "$PATCHED"
}

status() {
    log=$(host_log "$LAUNCHER")
    if is_on; then
        echo "Console capture: on"
        echo "Open the browser on the Kindle, then: ksc logs $log --grep CONSOLE"
    else
        echo "Console capture: off"
    fi
    [ ! -f "$log" ] || echo "Log: $log ($(wc -c <"$log") bytes)"
}

case "${1:-}" in
    on) turn_on; status ;;
    off) turn_off; status ;;
    status) status ;;
    state) # for kscd: on or off, then the log path
        [ -f "$LAUNCHER" ] || fail "No Kindle browser on this device."
        if is_on; then echo on; else echo off; fi
        host_log "$LAUNCHER" ;;
    patch) patch_launcher "$2" ;;
    log-path) host_log "$2" ;;
    *) fail "Usage: browser-console.sh on|off|status" ;;
esac
