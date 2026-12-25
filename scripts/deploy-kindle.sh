#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-only
# See NOTICE for the attribution requirement under GPLv3 section 7(b).
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
if [ $# -lt 1 ] || [ -z "${1:-}" ]; then
    echo "Usage: $0 <kindle-ip-or-host>" >&2
    exit 2
fi
HOST="$1"
USER="${KINDLE_USER:-root}"
APP_DIR="/mnt/us/kindle-screen-control"

if [ ! -f "${ROOT_DIR}/dist/kscd" ] || [ ! -f "${ROOT_DIR}/dist/ksc-ui" ]; then
    echo "dist/kscd or dist/ksc-ui not found — run ./scripts/build-arm.sh first" >&2
    exit 1
fi

STAGE="$(mktemp -d)"
trap 'rm -rf "${STAGE}"' EXIT

mkdir -p "${STAGE}/kindle-screen-control/bin" "${STAGE}/documents"
cp "${ROOT_DIR}/LICENSE" "${ROOT_DIR}/NOTICE" "${ROOT_DIR}/TESTING.md" "${STAGE}/kindle-screen-control/"
cp "${ROOT_DIR}/ksc-ui/assets/fonts/OFL-Liberation.txt" "${STAGE}/kindle-screen-control/"
cp "${ROOT_DIR}/dist/kscd" "${ROOT_DIR}/dist/ksc-ui" "${STAGE}/kindle-screen-control/bin/"
cp "${ROOT_DIR}/scripts/kindle/start.sh" \
   "${ROOT_DIR}/kual/bin/firewall.sh" \
   "${ROOT_DIR}/scripts/kindle/stop.sh" \
   "${ROOT_DIR}/scripts/kindle/status.sh" \
   "${ROOT_DIR}/scripts/kindle/diag.sh" \
   "${STAGE}/kindle-screen-control/bin/"
cp "${ROOT_DIR}/documents/KindleScreenControl.sh" "${STAGE}/documents/KindleScreenControl.sh"
chmod +x "${STAGE}/kindle-screen-control/bin/"* "${STAGE}/documents/KindleScreenControl.sh"

SSH_OPTS=(-o StrictHostKeyChecking=accept-new)
if [ -n "${KINDLE_PASS:-}" ]; then
    # Keep credentials out of the helper file and process arguments.
    cat >"${STAGE}/askpass" <<'ASKPASS'
#!/bin/sh
printf '%s\n' "$KINDLE_PASS"
ASKPASS
    chmod 700 "${STAGE}/askpass"
    export SSH_ASKPASS="${STAGE}/askpass" SSH_ASKPASS_REQUIRE=force
    SSH_OPTS+=(-o PreferredAuthentications=password -o PubkeyAuthentication=no)
fi

echo "Deploying standalone KindleScreenControl (ksc-ui + kscd + Library book) to ${USER}@${HOST} ..."
# Use a private staging directory on the same filesystem. Refuse to replace
# a running daemon, preserve config.toml, and restore on rename failure.
tar -C "${STAGE}" -cf - kindle-screen-control documents | \
    ssh "${SSH_OPTS[@]}" "${USER}@${HOST}" '
        set -eu
        base=/mnt/us
        dir=$base/kindle-screen-control
        if [ -f /var/run/kscd.pid ]; then
            pid=$(cat /var/run/kscd.pid 2>/dev/null || true)
            case "$pid" in
                ""|*[!0-9]*|0|1) pid="" ;;
            esac
            if [ -n "$pid" ] && [ -d "/proc/$pid" ]; then
                exe=$(readlink "/proc/$pid/exe" 2>/dev/null || true)
                exe=${exe% (deleted)}
                if [ "$exe" = "$dir/bin/kscd" ] || [ "$exe" = "/mnt/us/extensions/kindle-screen-control/bin/kscd" ]; then
                    echo "Stop the managed daemon before deploying (pid $pid)." >&2
                    exit 1
                fi
            fi
        fi
        mkdir -p "$base/documents"
        tmp=$(mktemp -d "$base/.ksc.XXXXXX")
        cleanup() {
            if [ -d "$tmp/original" ] && [ ! -e "$dir" ]; then
                mv "$tmp/original" "$dir" || return 1
            fi
            rm -rf "$tmp"
        }
        trap cleanup EXIT
        tar -xf - -C "$tmp"
        chmod +x "$tmp/kindle-screen-control/bin/"* "$tmp/documents/KindleScreenControl.sh"
        "$tmp/kindle-screen-control/bin/kscd" --info >/dev/null
        if [ -d "$dir" ]; then
            cp -R "$dir" "$tmp/updated"
            cp -R "$tmp/kindle-screen-control/." "$tmp/updated/"
            mv "$dir" "$tmp/original"
            mv "$tmp/updated" "$dir"
        else
            mv "$tmp/kindle-screen-control" "$dir"
        fi
        mv -f "$tmp/documents/KindleScreenControl.sh" "$base/documents/KindleScreenControl.sh"
        ls -lh "$dir/bin/" "$base/documents/KindleScreenControl.sh"
    '

echo "Done! Open 'Kindle Screen Control' directly in your Kindle Library, or start via SSH:"
echo "  ssh ${USER}@${HOST} '${APP_DIR}/bin/start.sh'"
