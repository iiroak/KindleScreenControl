#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-only
# See NOTICE for the attribution requirement under GPLv3 section 7(b).
set -eu

if grep -q "androidboot.veritymode" /proc/cmdline 2>/dev/null; then
    echo "No se puede instalar en dispositivos sin root." >&2
    exit 1
fi

BASE_DIR="/mnt/us/kindle-screen-control"
DOC_SCRIPT="/mnt/us/documents/KindleScreenControl.sh"

# Stop any running managed kscd before replacing binaries.
if [ -x "${BASE_DIR}/bin/stop.sh" ]; then
    "${BASE_DIR}/bin/stop.sh" || true
elif [ -x /mnt/us/extensions/kindle-screen-control/bin/stop.sh ]; then
    /mnt/us/extensions/kindle-screen-control/bin/stop.sh || true
fi

# The package contains no config.toml. Leave user settings in place.
mkdir -p "${BASE_DIR}" /mnt/us/documents
cp -rf ./kindle-screen-control/. "${BASE_DIR}/"
cp -f ./documents/KindleScreenControl.sh "${DOC_SCRIPT}"
chmod +x "${BASE_DIR}/bin/"* "${DOC_SCRIPT}"

echo "Kindle Screen Control instalado correctamente."
