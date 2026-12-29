#!/usr/bin/env bash
# Build Linux desktop bundles (deb + AppImage) for AI Switchboard.
#
# Usage:
#   ./scripts/build-linux.sh                 # deb + AppImage + rpm into dist/linux/
#   AI_SWITCHBOARD_LINUX_BUNDLES=deb ./scripts/build-linux.sh
#   AI_SWITCHBOARD_LINUX_BUNDLES=appimage ./scripts/build-linux.sh
#
# Requires: Linux x86_64/aarch64, Node 22+, Rust (rust-toolchain.toml pin),
# and the Tauri Linux build dependencies:
#   build-essential curl file libayatana-appindicator3-dev librsvg2-dev
#   libssl-dev libwebkit2gtk-4.1-dev libxdo-dev pkg-config wget

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"
cd "${REPO_ROOT}"

if [[ "$(uname -s)" != "Linux" ]]; then
  echo "build-linux.sh must run on Linux (running on $(uname -s)). Use scripts/build-macos-dmg.sh for macOS." >&2
  exit 1
fi

BUNDLES="${AI_SWITCHBOARD_LINUX_BUNDLES:-deb,appimage,rpm}"
OUT_DIR="${AI_SWITCHBOARD_LINUX_OUT_DIR:-${REPO_ROOT}/dist/linux}"

for tool in node npm cargo rustc pkg-config; do
  if ! command -v "${tool}" >/dev/null 2>&1; then
    echo "Missing required tool: ${tool}" >&2
    exit 1
  fi
done

if ! pkg-config --exists webkit2gtk-4.1; then
  echo "webkit2gtk-4.1 development files are missing. Install libwebkit2gtk-4.1-dev (see docs/linux.md)." >&2
  exit 1
fi
if ! pkg-config --exists gtk+-3.0; then
  echo "gtk+-3.0 development files are missing. Install libgtk-3-dev (see docs/linux.md)." >&2
  exit 1
fi

if [[ ! -d node_modules ]]; then
  npm ci
fi

# The frontend build runs through Tauri's beforeBuildCommand (npm run build).
npx tauri build --bundles "${BUNDLES}" --ci

VERSION="$(node -p "require('./package.json').version")"
mkdir -p "${OUT_DIR}"
# Drop stale artifacts from earlier runs so dist/linux only holds this build.
rm -f "${OUT_DIR}"/*.deb "${OUT_DIR}"/*.AppImage "${OUT_DIR}"/*.appimage "${OUT_DIR}"/*.rpm "${OUT_DIR}"/*.asc "${OUT_DIR}"/SHA256SUMS

shopt -s nullglob
ARTIFACTS=(
  "${REPO_ROOT}"/src-tauri/target/release/bundle/deb/*.deb
  "${REPO_ROOT}"/src-tauri/target/release/bundle/appimage/*.AppImage
  "${REPO_ROOT}"/src-tauri/target/release/bundle/appimage/*.appimage
  "${REPO_ROOT}"/src-tauri/target/release/bundle/rpm/*.rpm
)
shopt -u nullglob

if [[ ${#ARTIFACTS[@]} -eq 0 ]]; then
  echo "No Linux bundle artifacts were produced for bundles=${BUNDLES}." >&2
  exit 1
fi

COPIED=()
for artifact in "${ARTIFACTS[@]}"; do
  # Tauri names bundles from productName ("AI Switchboard_…"); normalize to the
  # documented kebab-case artifact names (AI-Switchboard_<version>_<arch>.*).
  name="$(basename "${artifact}" | tr ' ' '-')"
  cp -f "${artifact}" "${OUT_DIR}/${name}"
  COPIED+=("${name}")
done

(
  cd "${OUT_DIR}"
  rm -f SHA256SUMS
  for name in "${COPIED[@]}"; do
    sha256sum "${name}" >> SHA256SUMS
  done
)

echo "Linux bundles (version ${VERSION}) written to ${OUT_DIR}:"
for name in "${COPIED[@]}"; do
  echo "  - ${name}"
done
echo "SHA-256 checksums: ${OUT_DIR}/SHA256SUMS"
