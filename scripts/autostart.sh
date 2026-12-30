#!/usr/bin/env bash
# ==============================================================================
# Curved Sidebar Autostart & Lifecycle Supervisor
# Starts the native Rust curved-sidebar on Wayland with single-instance locking
# ==============================================================================

set -euo pipefail

# 1. Single-instance guard (checks if curved-sidebar is already running)
if pgrep -u "$(id -u)" -x curved-sidebar >/dev/null 2>&1; then
    echo "[curved-sidebar-autostart] Another instance is already running. Exiting."
    exit 0
fi

RUNTIME_DIR="${XDG_RUNTIME_DIR:-/run/user/$(id -u)}"

# 2. Wait for Wayland compositor socket to be ready (up to 30 seconds)
MAX_WAIT=60
WAITED=0
while true; do
    if [[ -n "${WAYLAND_DISPLAY:-}" ]] && [[ -e "${RUNTIME_DIR}/${WAYLAND_DISPLAY}" ]]; then
        break
    fi
    # Check default socket names
    if [[ -e "${RUNTIME_DIR}/wayland-0" ]]; then
        export WAYLAND_DISPLAY="wayland-0"
        break
    fi
    if [[ -e "${RUNTIME_DIR}/wayland-1" ]]; then
        export WAYLAND_DISPLAY="wayland-1"
        break
    fi
    sleep 0.5
    WAITED=$((WAITED + 1))
    if [[ $WAITED -ge $MAX_WAIT ]]; then
        echo "[curved-sidebar-autostart] Timeout waiting for Wayland socket in ${RUNTIME_DIR}." >&2
        break
    fi
done

# Short delay to allow KWin layer-shell and desktop environment to settle
sleep 1.0

# 3. Resolve binary location (prefer PATH, fallback to repo release build)
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
SIDEBAR_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"

if command -v curved-sidebar >/dev/null 2>&1; then
    SIDEBAR_BIN="$(command -v curved-sidebar)"
else
    SIDEBAR_BIN="${SIDEBAR_DIR}/target/release/curved-sidebar"
    if [[ ! -x "$SIDEBAR_BIN" ]]; then
        if [[ -f "${SIDEBAR_DIR}/Cargo.toml" ]]; then
            echo "[curved-sidebar-autostart] Binary not found at ${SIDEBAR_BIN}, compiling release build..."
            cargo build --release --manifest-path "${SIDEBAR_DIR}/Cargo.toml"
        else
            echo "[curved-sidebar-autostart] Error: curved-sidebar binary not found." >&2
            exit 1
        fi
    fi
fi

# 4. Prepare log directory (respects XDG_DATA_HOME)
DATA_HOME="${XDG_DATA_HOME:-${HOME}/.local/share}"
LOG_DIR="${DATA_HOME}/curved-sidebar"
mkdir -p "$LOG_DIR"
LOG_FILE="${LOG_DIR}/curved-sidebar.log"

echo "[$(date '+%Y-%m-%d %H:%M:%S')] Starting Curved Sidebar on WAYLAND_DISPLAY=${WAYLAND_DISPLAY:-unknown}..." >> "$LOG_FILE"

# 5. Execute binary
exec "$SIDEBAR_BIN" >> "$LOG_FILE" 2>&1
