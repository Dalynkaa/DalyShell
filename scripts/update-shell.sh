#!/usr/bin/env bash
set -euo pipefail

# Fast live update script for DalyShell on Arch Linux (skips pacman/NVIDIA).
# Usage:
#   bash scripts/update-shell.sh                # rebuild core, shell, bar, settings, keys + sync SDDM
#   bash scripts/update-shell.sh --reset-keys   # also refresh [keybinds] in config.toml to new 2-monitor defaults
#   bash scripts/update-shell.sh --terminal     # also run full Kitty + Zsh + Starship + CLI setup
#   bash scripts/update-shell.sh all            # rebuild all 20 DalyShell binaries

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$ROOT"

BUILD_ALL=0
RESET_KEYS=0
SETUP_TERM=0
for arg in "$@"; do
  case "$arg" in
    all|--all) BUILD_ALL=1 ;;
    --reset-keys) RESET_KEYS=1 ;;
    --terminal) SETUP_TERM=1 ;;
    *) echo "Unknown flag: $arg" >&2; exit 1 ;;
  esac
done

if [[ "$BUILD_ALL" -eq 1 ]]; then
  echo "==> Rebuilding full DalyShell workspace (release)..."
  cargo build --release --workspace
  BINS=(
    dalyshell-core dalyshell-ctl daly-shell daly-bar daly-launcher daly-control
    daly-notify daly-osd daly-overview daly-power daly-clip daly-shot daly-color
    daly-media daly-settings daly-keys daly-paper daly-mon daly-pkg daly-welcome
  )
else
  echo "==> Rebuilding core, daly-shell, daly-bar, daly-settings & daly-keys (release)..."
  cargo build --release -p daly-core -p daly-shell -p daly-bar -p daly-settings -p daly-keys
  BINS=(dalyshell-core dalyshell-ctl daly-shell daly-bar daly-settings daly-keys)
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

# Keep SDDM theme in sync (primary-monitor-only login UI)
if [[ -d "/usr/share/sddm/themes/dalyshell" && -f "$ROOT/packaging/arch/sddm/dalyshell/Main.qml" ]]; then
  echo "==> Updating SDDM DalyShell theme (primary-monitor login)..."
  sudo install -Dm644 "$ROOT/packaging/arch/sddm/dalyshell/Main.qml" "/usr/share/sddm/themes/dalyshell/Main.qml"
fi

# Refresh only [keybinds] in ~/.config/dalyshell/config.toml (preserves theme, wallpaper & display arrangement!)
CFG_FILE="${XDG_CONFIG_HOME:-$HOME/.config}/dalyshell/config.toml"
if [[ "$RESET_KEYS" -eq 1 && -f "$CFG_FILE" ]]; then
  echo "==> Resetting [keybinds] to latest 2-monitor defaults (preserving theme, wallpapers & display layout)..."
  cp "$CFG_FILE" "${CFG_FILE}.bak-$(date +%Y%m%d-%H%M%S)"
  python3 - "$CFG_FILE" <<'PY'
import sys, pathlib
p = pathlib.Path(sys.argv[1])
lines = p.read_text(encoding="utf-8").splitlines(keepends=True)
out = []
skip = False
for line in lines:
    stripped = line.strip()
    if stripped.startswith("["):
        header = stripped.strip("[]").strip()
        skip = (header == "keybinds" or header.startswith("keybinds."))
    if not skip:
        out.append(line)
p.write_text("".join(out), encoding="utf-8")
PY
fi

if [[ -n "${HYPRLAND_INSTANCE_SIGNATURE:-}" || -n "${WAYLAND_DISPLAY:-}" ]]; then
  echo "==> Restarting dalyshell-core & daly-shell live..."
  nohup /usr/local/bin/dalyshell-core >/tmp/dalyshell-core.log 2>&1 &
  sleep 0.9
  nohup /usr/local/bin/daly-shell >/tmp/daly-shell.log 2>&1 &
  disown
  if command -v hyprctl >/dev/null 2>&1; then
    echo "==> Reloading Hyprland bindings & primary-only DalyLock config..."
    hyprctl reload >/dev/null 2>&1 || true
  fi
fi

if [[ "$SETUP_TERM" -eq 1 ]]; then
  bash "$ROOT/scripts/setup-terminal.sh"
fi

echo "==> Done! DalyShell updated live."
