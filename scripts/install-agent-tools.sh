#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-only
# See NOTICE for the attribution requirement under GPLv3 section 7(b).
# Install `ksc` CLI and global agent skill via symlinks into the user's home directory.
set -euo pipefail

REPO_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BIN_DIR="${HOME}/.local/bin"
SKILL_DIR="${HOME}/.agents/skills"

chmod +x "${REPO_DIR}/cli/ksc.py"
mkdir -p "${BIN_DIR}" "${SKILL_DIR}"

ln -sfn "${REPO_DIR}/cli/ksc.py" "${BIN_DIR}/ksc"
ln -sfn "${REPO_DIR}/skills/kindle-screen-control" "${SKILL_DIR}/kindle-screen-control"

echo "Linked ${BIN_DIR}/ksc -> ${REPO_DIR}/cli/ksc.py"
echo "Linked ${SKILL_DIR}/kindle-screen-control -> ${REPO_DIR}/skills/kindle-screen-control"

if command -v ksc >/dev/null 2>&1; then
    ksc --help >/dev/null
    echo "Verified: $(command -v ksc) --help OK"
else
    echo "Note: ${BIN_DIR} is not on PATH in this shell; invoke ${BIN_DIR}/ksc directly."
fi
