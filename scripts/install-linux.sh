#!/usr/bin/env bash
# Install the Linux AppImage for the current user (no root) or remove it.
#
# Usage:
#   ./scripts/install-linux.sh path/to/AI-Switchboard_<version>_amd64.AppImage
#   ./scripts/install-linux.sh --uninstall
#
# The .deb package is installed with the system package manager instead:
#   sudo apt-get install ./dist/linux/AI-Switchboard_<version>_amd64.deb
#
# User install locations:
#   ~/.local/bin/ai-switchboard.AppImage
#   ~/.local/share/applications/ai-switchboard.desktop
#   ~/.local/share/icons/hicolor/256x256/apps/ai-switchboard.png (when extractable)

set -euo pipefail

BIN_DIR="${HOME}/.local/bin"
INSTALL_PATH="${BIN_DIR}/ai-switchboard.AppImage"
APPS_DIR="${HOME}/.local/share/applications"
DESKTOP_PATH="${APPS_DIR}/ai-switchboard.desktop"
ICON_DIR="${HOME}/.local/share/icons/hicolor/256x256/apps"
ICON_PATH="${ICON_DIR}/ai-switchboard.png"

uninstall_user_install() {
  rm -f "${INSTALL_PATH}" "${DESKTOP_PATH}" "${ICON_PATH}"
  echo "Removed user install: ${INSTALL_PATH}, ${DESKTOP_PATH}"
  if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database "${APPS_DIR}" >/dev/null 2>&1 || true
  fi
  echo "App data (runtime, logs) is kept. Remove it from Rollback Center or delete ~/.local/share/Mac\\ AI\\ Switchboard."
}

if [[ "${1:-}" == "--uninstall" ]]; then
  uninstall_user_install
  exit 0
fi

if [[ $# -lt 1 ]]; then
  echo "Usage: $0 path/to/AI-Switchboard_<version>_amd64.AppImage | --uninstall" >&2
  exit 1
fi

SOURCE="$1"
if [[ ! -f "${SOURCE}" ]]; then
  echo "AppImage not found: ${SOURCE}" >&2
  exit 1
fi
case "${SOURCE}" in
  *.AppImage|*.appimage) ;;
  *)
    echo "Expected an .AppImage file, got: ${SOURCE}" >&2
    exit 1
    ;;
esac

mkdir -p "${BIN_DIR}" "${APPS_DIR}" "${ICON_DIR}"
install -m 0755 "${SOURCE}" "${INSTALL_PATH}"

# Best-effort icon extraction from the AppImage payload using the AppImage's
# own extractor (no FUSE and no squashfs offset math required).
ICON_LINE=""
TMP_DIR="$(mktemp -d)"
if (cd "${TMP_DIR}" && "${INSTALL_PATH}" --appimage-extract "*.png" >/dev/null 2>&1); then
  ICON_SRC="$(find "${TMP_DIR}/squashfs-root" -type f -name '*.png' 2>/dev/null | sort | tail -1 || true)"
  if [[ -n "${ICON_SRC}" && -f "${ICON_SRC}" ]]; then
    install -m 0644 "${ICON_SRC}" "${ICON_PATH}"
    ICON_LINE="Icon=${ICON_PATH}"
  fi
fi
rm -rf "${TMP_DIR}"
if [[ -z "${ICON_LINE}" ]]; then
  ICON_LINE="Icon=mac-ai-switchboard"
fi

cat > "${DESKTOP_PATH}" <<EOF
[Desktop Entry]
Type=Application
Name=AI Switchboard
GenericName=AI Agent Switchboard
Comment=Local-first switchboard for AI coding-agent routing and token savings
Exec="${INSTALL_PATH}" %U
${ICON_LINE}
Terminal=false
Categories=Development;Utility;
Keywords=AI;Claude;Codex;Headroom;RTK;proxy;tokens;
StartupWMClass=mac-ai-switchboard
StartupNotify=true
MimeType=x-scheme-handler/headroom;
EOF

if command -v update-desktop-database >/dev/null 2>&1; then
  update-desktop-database "${APPS_DIR}" >/dev/null 2>&1 || true
fi

echo "Installed ${INSTALL_PATH}"
echo "Desktop entry: ${DESKTOP_PATH}"
echo "Launch from your app menu, or run: ${INSTALL_PATH}"
echo "Uninstall with: $0 --uninstall"
