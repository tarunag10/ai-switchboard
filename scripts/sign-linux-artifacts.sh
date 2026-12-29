#!/usr/bin/env bash
# Sign Linux release artifacts (deb, AppImage, rpm, SHA256SUMS) with GPG.
#
# Usage:
#   LINUX_GPG_PRIVATE_KEY=/path/to/key.asc LINUX_ARTIFACT_GPG_KEY=<key-id> \
#     ./scripts/sign-linux-artifacts.sh [dist-dir]
#
# In CI, export the armored private key into LINUX_GPG_PRIVATE_KEY (never commit
# it) and set LINUX_ARTIFACT_GPG_KEY to the key fingerprint or UID. When no key
# is configured the script prints a notice and exits 0 with "skipped" so local
# builds stay unsigned unless signing was explicitly requested.
#
# Outputs detached ASCII-armored signatures next to each artifact:
#   <artifact>.asc, SHA256SUMS.asc

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"
OUT_DIR="${1:-${REPO_ROOT}/dist/linux}"

if [[ ! -d "${OUT_DIR}" ]]; then
  echo "Artifact directory not found: ${OUT_DIR}" >&2
  exit 1
fi

if [[ -z "${LINUX_GPG_PRIVATE_KEY:-}" ]]; then
  echo "No LINUX_GPG_PRIVATE_KEY configured; skipping artifact signing."
  exit 0
fi

if ! command -v gpg >/dev/null 2>&1; then
  echo "gpg is required to sign Linux artifacts." >&2
  exit 1
fi

KEY_ID="${LINUX_ARTIFACT_GPG_KEY:-}"
if [[ -z "${KEY_ID}" ]]; then
  echo "LINUX_ARTIFACT_GPG_KEY (key fingerprint/UID) must be set when signing." >&2
  exit 1
fi

WORK_DIR="$(mktemp -d)"
trap 'rm -rf "${WORK_DIR}"' EXIT
export GNUPGHOME="${WORK_DIR}/gnupg"
mkdir -p "${GNUPGHOME}"
chmod 700 "${GNUPGHOME}"

KEY_FILE=""
if [[ -f "${LINUX_GPG_PRIVATE_KEY}" ]]; then
  KEY_FILE="${LINUX_GPG_PRIVATE_KEY}"
else
  KEY_FILE="${WORK_DIR}/key.asc"
  printf '%s' "${LINUX_GPG_PRIVATE_KEY}" > "${KEY_FILE}"
fi

gpg --batch --quiet --import "${KEY_FILE}"
rm -f "${KEY_FILE}"

shopt -s nullglob
FILES=("${OUT_DIR}"/*.deb "${OUT_DIR}"/*.AppImage "${OUT_DIR}"/*.rpm "${OUT_DIR}"/SHA256SUMS)
shopt -u nullglob
if [[ ${#FILES[@]} -eq 0 ]]; then
  echo "No artifacts to sign in ${OUT_DIR}." >&2
  exit 1
fi

SIGNED=0
for file in "${FILES[@]}"; do
  [[ -f "${file}" ]] || continue
  rm -f "${file}.asc"
  gpg --batch --yes --armor --detach-sign --local-user "${KEY_ID}" --output "${file}.asc" "${file}"
  SIGNED=$((SIGNED + 1))
  echo "Signed: $(basename "${file}") -> $(basename "${file}").asc"
done

echo "Signed ${SIGNED} artifact(s) in ${OUT_DIR}"
echo "Verify with: gpg --verify SHA256SUMS.asc SHA256SUMS && sha256sum -c SHA256SUMS"
