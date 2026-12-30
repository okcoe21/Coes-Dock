#!/usr/bin/env bash
set -euo pipefail

REPO_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PREFIX="${PREFIX:-${HOME}/.local}"
BIN_DIR="${PREFIX}/bin"
DATA_HOME="${XDG_DATA_HOME:-${HOME}/.local/share}"
CONFIG_HOME="${XDG_CONFIG_HOME:-${HOME}/.config}"
SCRIPT_DEST="${DATA_HOME}/curved-sidebar/scripts"
CFG_DIR="${CONFIG_HOME}/curved-sidebar"
ICON_DIR="${CFG_DIR}/icons"
SYSTEMD_DIR="${CONFIG_HOME}/systemd/user"

echo "[*] Building curved-sidebar (release)..."
cargo build --release --manifest-path "${REPO_DIR}/Cargo.toml"

echo "[*] Installing binary to ${BIN_DIR}/curved-sidebar..."
mkdir -p "${BIN_DIR}"
install -m 0755 "${REPO_DIR}/target/release/curved-sidebar" "${BIN_DIR}/curved-sidebar"

echo "[*] Installing helper scripts to ${SCRIPT_DEST}..."
mkdir -p "${SCRIPT_DEST}"
install -m 0644 "${REPO_DIR}/scripts/get_windows.js" "${SCRIPT_DEST}/get_windows.js"

echo "[*] Preparing config and icon override directories..."
mkdir -p "${CFG_DIR}" "${ICON_DIR}"
if [[ ! -f "${CFG_DIR}/config.json" ]]; then
    install -m 0644 "${REPO_DIR}/config.example.json" "${CFG_DIR}/config.json"
    echo "[+] Installed default config to ${CFG_DIR}/config.json"
else
    echo "[*] Keeping existing ${CFG_DIR}/config.json"
fi

if command -v systemctl >/dev/null 2>&1; then
    mkdir -p "${SYSTEMD_DIR}"
    install -m 0644 "${REPO_DIR}/packaging/curved-sidebar.service" "${SYSTEMD_DIR}/curved-sidebar.service"
    systemctl --user daemon-reload || true
    echo "[+] Installed systemd user service to ${SYSTEMD_DIR}/curved-sidebar.service"
    echo "    Enable with: systemctl --user enable --now curved-sidebar"
fi

echo "[OK] Installation complete."
