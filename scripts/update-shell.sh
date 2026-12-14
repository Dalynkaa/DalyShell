#!/usr/bin/env bash
set -euo pipefail

# Fast live update script for DalyShell on Arch Linux (skips pacman/NVIDIA/SDDM).
# Usage:
#   bash scripts/update-shell.sh           # rebuild & restart core, daly-shell, daly-bar, daly-settings
#   bash scripts/update-shell.sh all       # rebuild all 20 DalyShell binaries

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

if [[ "${1:-}" == "all" ]]; then
  echo "==> Rebuilding full DalyShell workspace (release)..."
  cargo build --release --workspace
  BINS=(
    dalyshell-core dalyshell-ctl daly-shell daly-bar daly-launcher daly-control
    daly-notify daly-osd daly-overview daly-power daly-clip daly-shot daly-color
    daly-media daly-settings daly-keys daly-paper daly-mon daly-pkg daly-welcome
  )
else
  echo "==> Rebuilding core, daly-shell, daly-bar & daly-settings (release)..."
  cargo build --release -p daly-core -p daly-shell -p daly-bar -p daly-settings
  BINS=(dalyshell-core dalyshell-ctl daly-shell daly-bar daly-settings)
fi

echo "==> Installing updated binaries into /usr/local/bin..."
pkill -x daly-shell 2>/dev/null || true
pkill -x daly-bar 2>/dev/null || true
pkill -x dalyshell-core 2>/dev/null || true
sleep 0.4

for b in "${BINS[@]}"; do
  if [[ -f "target/release/$b" ]]; then
    sudo install -Dm755 "target/release/$b" "/usr/local/bin/$b"
  fi
done

if [[ -n "${HYPRLAND_INSTANCE_SIGNATURE:-}" || -n "${WAYLAND_DISPLAY:-}" ]]; then
  echo "==> Restarting dalyshell-core & daly-shell live..."
  nohup /usr/local/bin/dalyshell-core >/tmp/dalyshell-core.log 2>&1 &
  sleep 0.6
  nohup /usr/local/bin/daly-shell >/tmp/daly-shell.log 2>&1 &
  disown
fi

echo "==> Done! DalyShell updated live."
