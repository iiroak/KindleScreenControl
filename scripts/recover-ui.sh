#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-only
# See NOTICE for the attribution requirement under GPLv3 section 7(b).
# Run on the PW12 with "ssh root@<kindle> sh < scripts/recover-ui.sh".
# Only for a stopped Amazon UI after an Xorg crash. Never stop running jobs.
set -eu
fail() { echo "$*" >&2; exit 1; }
grep -q 'Kindle 5\.20\.2\.0\.1 ' /etc/prettyversion.txt || fail "Unverified firmware."
pidof Xorg >/dev/null || fail "Xorg is not running."
if pidof luajit >/dev/null || pidof koreader >/dev/null || pidof KPPMainApp >/dev/null ||
   [ -e /var/local/sakurareader.state ] || [ -e /var/tmp/sakurareader.lock ]; then
    fail "Reader or Amazon UI still active. Wait for it to exit."
fi
grep -q "Segmentation fault" /var/log/Xorg.0.log.old || fail "No previous Xorg crash recorded."
status lab126_gui | grep -q 'stop/waiting' || fail "Amazon UI is not stopped."
start lab126_gui
for job in kppmainapp kppstore; do
    if status "$job" | grep -q 'stop/waiting'; then start "$job"; fi
done
for job in lab126_gui framework kppmainapp kppstore pillow x; do
    attempts=0
    until status "$job" | grep 'start/running'; do
        attempts=$((attempts+1))
        [ "$attempts" -lt 20 ] || fail "Check job $job."
        sleep 1
    done
done
# The app manager may accept a request before KPPMainApp is ready to draw.
lipc-set-prop com.lab126.pillow disableEnablePillow enable
for attempt in 1 2 3 4 5 6; do
    lipc-set-prop com.lab126.appmgrd start app://com.lab126.booklet.home
    sleep 5
    if [ "$(lipc-get-prop com.lab126.appmgrd activeApp)" = com.lab126.KPPMainApp ]; then
        echo "Home active. Verify the screen with ./cli/ksc.py shot."
        exit 0
    fi
done
fail "Home did not become active. Check the Xorg and system logs."
