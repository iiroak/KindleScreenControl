#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-only
# See NOTICE for the attribution requirement under GPLv3 section 7(b).
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
DIST_DIR="${ROOT_DIR}/dist"
IMAGE="messense/rust-musl-cross:armv7-musleabihf"
CONTAINER_NAME="ksc-build-$(id -u)-$$"

mkdir -p "${DIST_DIR}"

HOST_UID="$(id -u)"
HOST_GID="$(id -g)"

echo "Building static armv7-unknown-linux-musleabihf binaries (kscd + ksc-ui) via Docker..."
docker run --rm \
  --name "${CONTAINER_NAME}" \
  --memory 4g \
  -v "${ROOT_DIR}:/home/rust/src" \
  -w /home/rust/src \
  "${IMAGE}" \
  sh -c "RUST_FONTCONFIG_DLOPEN=1 cargo build --locked --release --workspace --target armv7-unknown-linux-musleabihf && \
         cp target/armv7-unknown-linux-musleabihf/release/kscd dist/kscd && \
         cp target/armv7-unknown-linux-musleabihf/release/ksc-ui dist/ksc-ui && \
         chmod +x dist/kscd dist/ksc-ui && \
         chown -R ${HOST_UID}:${HOST_GID} target/armv7-unknown-linux-musleabihf dist/kscd dist/ksc-ui"

cp "${ROOT_DIR}/LICENSE" "${ROOT_DIR}/NOTICE" "${DIST_DIR}/"
cp "${ROOT_DIR}/ksc-ui/assets/fonts/OFL-Liberation.txt" "${DIST_DIR}/OFL-Liberation.txt"

echo "Built artifacts:"
file "${DIST_DIR}/kscd" "${DIST_DIR}/ksc-ui"
ls -lh "${DIST_DIR}/kscd" "${DIST_DIR}/ksc-ui"
