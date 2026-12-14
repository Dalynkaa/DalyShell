#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
HYPR_DIR="$HOME/.config/hypr"
GEN_HYPR="$HOME/.config/dalyshell/generated/hypr"

echo "==> Updating DalyShell SDDM Qt6 theme..."
sudo mkdir -p /usr/share/sddm/themes/dalyshell /etc/sddm.conf.d
sudo cp -a "$ROOT/packaging/arch/sddm/dalyshell/"* /usr/share/sddm/themes/dalyshell/
printf '[Theme]\nCurrent=dalyshell\n' | sudo tee /etc/sddm.conf.d/dalyshell.conf >/dev/null

echo "==> Ensuring generated Hyprland drop-ins exist..."
mkdir -p "$HYPR_DIR" "$GEN_HYPR"
cp -f "$ROOT/packaging/arch/configs/nvidia-rtx3060ti.lua" "$GEN_HYPR/nvidia-rtx3060ti.lua"
if [[ ! -f "$GEN_HYPR/dalyshell.lua" ]] && command -v dalyshell-core >/dev/null 2>&1; then
  timeout 2 dalyshell-core >/dev/null 2>&1 || true
fi

if [[ -f "$HYPR_DIR/hyprland.lua" ]]; then
  cp -f "$HYPR_DIR/hyprland.lua" "$HYPR_DIR/hyprland.lua.bak"
fi

echo "==> Writing verified Hyprland 0.57+ Lua entrypoint..."
cat > "$HYPR_DIR/hyprland.lua" <<'EOF'
-- DalyShell Hyprland 0.57+ Lua Session Entrypoint
hl.monitor({ output = "", mode = "preferred", position = "auto", scale = "auto" })

dofile(os.getenv("HOME") .. "/.config/dalyshell/generated/hypr/nvidia-rtx3060ti.lua")
dofile(os.getenv("HOME") .. "/.config/dalyshell/generated/hypr/dalyshell.lua")

hl.on("hyprland.start", function()
  hl.exec_cmd("swww-daemon")
  hl.exec_cmd("hypridle")
  hl.exec_cmd("/usr/lib/polkit-kde-authentication-agent-1")
  hl.exec_cmd("dalyshell-core")
  hl.exec_cmd("daly-shell")
  hl.exec_cmd("bash -c 'grep -q \"welcome_completed = true\" ~/.config/dalyshell/config.toml 2>/dev/null || daly-welcome'")
end)
EOF

echo "==> Verifying Hyprland config..."
Hyprland --verify-config -c "$HYPR_DIR/hyprland.lua" | tail -n 6

echo ""
echo "Done! Reboot to load the fixed SDDM theme and DalyShell session:"
echo "  sudo reboot"
