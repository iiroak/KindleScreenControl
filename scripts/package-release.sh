#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-only
# See NOTICE for the attribution requirement under GPLv3 section 7(b).
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
DIST_DIR="${ROOT_DIR}/dist"
VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' "${ROOT_DIR}/Cargo.toml" | head -n 1)"
UI_VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' "${ROOT_DIR}/ksc-ui/Cargo.toml" | head -n 1)"
KUAL_VERSION="$(sed -n 's/.*<version>\(.*\)<\/version>.*/\1/p' "${ROOT_DIR}/kual/config.xml" | head -n 1)"
KPM_VERSION="$(python3 -c 'import json,sys; d=json.load(open(sys.argv[1])); print(".".join(str(x) for x in d["version"]))' "${ROOT_DIR}/packaging/kpm/manifest.json")"
if [ "$VERSION" != "$UI_VERSION" ] || [ "$VERSION" != "$KUAL_VERSION" ] || [ "$VERSION" != "$KPM_VERSION" ]; then
    echo "Versión inconsistente: Cargo.toml=$VERSION ksc-ui=$UI_VERSION kual=$KUAL_VERSION kpm=$KPM_VERSION" >&2
    exit 1
fi

if [ ! -f "${DIST_DIR}/kscd" ] || [ ! -f "${DIST_DIR}/ksc-ui" ]; then
    echo "Faltan dist/kscd o dist/ksc-ui — ejecuta ./scripts/build-arm.sh primero." >&2
    exit 1
fi

STAGE="$(mktemp -d)"
trap 'rm -rf "${STAGE}"' EXIT

stage_payload() {
    local dest="$1"
    mkdir -p "${dest}/kindle-screen-control/bin" "${dest}/documents"
    cp "${ROOT_DIR}/LICENSE" "${ROOT_DIR}/NOTICE" "${ROOT_DIR}/TESTING.md" "${dest}/kindle-screen-control/"
    cp "${ROOT_DIR}/ksc-ui/assets/fonts/OFL-Liberation.txt" "${dest}/kindle-screen-control/"
    cp "${DIST_DIR}/kscd" "${DIST_DIR}/ksc-ui" "${dest}/kindle-screen-control/bin/"
    cp "${ROOT_DIR}/scripts/kindle/start.sh" \
       "${ROOT_DIR}/kual/bin/firewall.sh" \
       "${ROOT_DIR}/scripts/kindle/stop.sh" \
       "${ROOT_DIR}/scripts/kindle/status.sh" \
       "${ROOT_DIR}/scripts/kindle/diag.sh" \
       "${dest}/kindle-screen-control/bin/"
    cp "${ROOT_DIR}/documents/KindleScreenControl.sh" "${dest}/documents/KindleScreenControl.sh"
    chmod +x "${dest}/kindle-screen-control/bin/"* "${dest}/documents/KindleScreenControl.sh"
}

# 1. USB drag-and-drop zip archive (extract directly into Kindle root /mnt/us/)
USB_STAGE="${STAGE}/usb"
USB_ZIP="${DIST_DIR}/KindleScreenControl-v${VERSION}-kindle.zip"
stage_payload "${USB_STAGE}"
rm -f "${USB_ZIP}"
if command -v zip >/dev/null 2>&1; then
    (cd "${USB_STAGE}" && zip -rq "${USB_ZIP}" documents kindle-screen-control)
else
    python3 - "${USB_STAGE}" "${USB_ZIP}" <<'PY'
import os, sys, zipfile
root, out_path = sys.argv[1], sys.argv[2]
with zipfile.ZipFile(out_path, "w", compression=zipfile.ZIP_DEFLATED) as zf:
    for top in ("documents", "kindle-screen-control"):
        base = os.path.join(root, top)
        for dirpath, _, filenames in os.walk(base):
            for name in sorted(filenames):
                full = os.path.join(dirpath, name)
                arc = os.path.relpath(full, root)
                zf.write(full, arc)
PY
fi

# 2. KPM v2 package
KPM_NAME="kindle-screen-control_${VERSION}_kindlehf"
KPM_STAGE="${STAGE}/${KPM_NAME}"
KPM_FILE="${DIST_DIR}/${KPM_NAME}.kpkg"
stage_payload "${KPM_STAGE}"
cp "${ROOT_DIR}/packaging/kpm/manifest.json" \
   "${ROOT_DIR}/packaging/kpm/install.sh" \
   "${ROOT_DIR}/packaging/kpm/launch.sh" \
   "${ROOT_DIR}/packaging/kpm/uninstall.sh" \
   "${KPM_STAGE}/"
chmod +x "${KPM_STAGE}/install.sh" "${KPM_STAGE}/launch.sh" "${KPM_STAGE}/uninstall.sh"
# Keep a persistent launcher for the detached UI. Only the Library stub calls KPM.
launcher="${KPM_STAGE}/documents/KindleScreenControl.sh"
cp "$launcher" "${KPM_STAGE}/kindle-screen-control/bin/library.sh"
sed -n '1,/^# Icon:/p' "${ROOT_DIR}/documents/KindleScreenControl.sh" > "$launcher"
echo 'exec /var/local/kmc/bin/kpm launch kindle-screen-control' >> "$launcher"

if [[ -n "${KPM_HELPER:-}" ]]; then
    python3 "$KPM_HELPER" package pack "$KPM_STAGE" "$STAGE"
else
    # Offline equivalent of kpm-helper.py package pack for this v2 manifest.
    python3 - "$KPM_STAGE" "$STAGE/$KPM_NAME.kpkg" <<'PYTHON'
from pathlib import Path
import sys, tarfile
with tarfile.open(sys.argv[2], "w:gz", compresslevel=5) as archive:
    for item in sorted(Path(sys.argv[1]).iterdir()):
        archive.add(item, arcname=item.name)
PYTHON
fi
mv "$STAGE/$KPM_NAME.kpkg" "$KPM_FILE"
(cd "$DIST_DIR" && sha256sum "${USB_ZIP##*/}" "${KPM_FILE##*/}" > SHA256SUMS)
echo "Paquetes generados:"
ls -lh "${USB_ZIP}" "${KPM_FILE}"
