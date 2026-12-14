#!/usr/bin/env bash
set -euo pipefail

CONFIG_HOME="${XDG_CONFIG_HOME:-$HOME/.config}"
DALY_DIR="$CONFIG_HOME/dalyshell"
HYPR_GEN_DIR="$DALY_DIR/generated/hypr"
HYPR_LUA="$CONFIG_HOME/hypr/hyprland.lua"
HYPR_CONF="$CONFIG_HOME/hypr/hyprland.conf"
LUA_LINE='dofile(os.getenv("HOME") .. "/.config/dalyshell/generated/hypr/dalyshell.lua")'
SOURCE_LINE="source = ~/.config/dalyshell/generated/hypr/dalyshell.conf"

mkdir -p "$DALY_DIR" "$HYPR_GEN_DIR"

if [[ ! -f "$DALY_DIR/config.toml" ]]; then
  echo "[dalyshell-init] Initializing default config at $DALY_DIR/config.toml"
  if command -v dalyshell-core >/dev/null 2>&1; then
    timeout 2s dalyshell-core >/dev/null 2>&1 || true
  fi
fi

echo "[dalyshell-init] Isolated Hyprland drop-ins live in: $HYPR_GEN_DIR"

if [[ "${1:-}" == "--enable-hyprland-source" ]]; then
  if [[ -f "$HYPR_LUA" ]]; then
    if ! grep -Fq "dalyshell.lua" "$HYPR_LUA"; then
      printf '\n-- Added by dalyshell-init\n%s\n' "$LUA_LINE" >> "$HYPR_LUA"
      echo "[dalyshell-init] Appended dofile line to $HYPR_LUA"
    else
      echo "[dalyshell-init] DalyShell entry already present in $HYPR_LUA"
    fi
  elif [[ -f "$HYPR_CONF" ]]; then
    if ! grep -Fq "$SOURCE_LINE" "$HYPR_CONF"; then
      printf '\n# Added by dalyshell-init\n%s\n' "$SOURCE_LINE" >> "$HYPR_CONF"
      echo "[dalyshell-init] Appended source line to $HYPR_CONF"
    else
      echo "[dalyshell-init] Source line already present in $HYPR_CONF"
    fi
  else
    echo "[dalyshell-init] Neither $HYPR_LUA nor $HYPR_CONF found; skipping."
  fi
else
  echo "[dalyshell-init] Your existing Hyprland config was NOT modified."
  echo "For Hyprland >= 0.57 (Lua), add to $HYPR_LUA:"
  echo "  $LUA_LINE"
  echo "For Hyprland < 0.57 (.conf), add to $HYPR_CONF:"
  echo "  $SOURCE_LINE"
  echo "(Or re-run with --enable-hyprland-source)"
fi
