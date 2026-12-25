#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-only
# See NOTICE for the attribution requirement under GPLv3 section 7(b).
set -eu

BASE_DIR="/mnt/us/kindle-screen-control"

if [ -x "${BASE_DIR}/bin/stop.sh" ]; then
    "${BASE_DIR}/bin/stop.sh"
fi

rm -f /mnt/us/documents/KindleScreenControl.sh

# KPM owns the package tree. Remove only the external files we installed.
for file in kscd ksc-ui start.sh stop.sh status.sh diag.sh library.sh firewall.sh; do
    rm -f "${BASE_DIR}/bin/$file"
done
for file in LICENSE NOTICE TESTING.md OFL-Liberation.txt; do
    rm -f "${BASE_DIR}/$file"
done
if [ "${1:-}" != "upgrade" ]; then
    rm -f "${BASE_DIR}/config.toml"
fi
rmdir "${BASE_DIR}/bin" "${BASE_DIR}" 2>/dev/null || true
