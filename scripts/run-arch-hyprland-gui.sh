#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
VNC_USER="${VNC_USER:-daly}"
VNC_PASS="${VNC_PASS:-dalyshell}"
VNC_PORT="${VNC_PORT:-5900}"
CARGO_JOBS="${CARGO_JOBS:-2}"

echo "=== Preparing Arch Linux + Wayland + wayvnc environment ==="
docker build --platform linux/amd64 -t dalyshell-arch-dev:latest -f "$ROOT/packaging/arch/Dockerfile.test" "$ROOT"
docker rm -f dalyshell-gui >/dev/null 2>&1 || true

echo "Once ready, connect from macOS via:"
echo "  open vnc://127.0.0.1:${VNC_PORT}"
echo "  Login:    $VNC_USER"
echo "  Password: $VNC_PASS"
echo "(Press Ctrl+C here to stop the session.)"
echo ""

docker run --rm -it --name dalyshell-gui --platform linux/amd64 \
  -p "127.0.0.1:${VNC_PORT}:5900" \
  -e VNC_USER="$VNC_USER" \
  -e VNC_PASS="$VNC_PASS" \
  -e CARGO_JOBS="$CARGO_JOBS" \
  -v "$ROOT:/workspace" \
  -v dalyshell-linux-cargo:/cargo-cache \
  -v dalyshell-linux-target:/target-linux \
  dalyshell-arch-dev:latest \
  su -w VNC_USER,VNC_PASS,CARGO_JOBS - tester -c '
    set -euo pipefail
    cd /workspace
    export CARGO_HOME=/cargo-cache
    export CARGO_TARGET_DIR=/target-linux
    cargo build -j "${CARGO_JOBS:-2}" \
      -p daly-core \
      -p daly-shell \
      -p daly-shot \
      -p daly-settings \
      -p daly-keys \
      -p daly-paper \
      -p daly-mon \
      -p daly-pkg \
      -p daly-welcome \
      -p daly-ext-demo

    export PATH="/target-linux/debug:$PATH"
    dbus-run-session -- bash -euo pipefail -c "
      export XDG_RUNTIME_DIR=/tmp/xdg-gui
      export XDG_CONFIG_HOME=/tmp/cfg-gui
      rm -rf \"\$XDG_RUNTIME_DIR\" \"\$XDG_CONFIG_HOME\"
      mkdir -p \"\$XDG_RUNTIME_DIR\" \"\$XDG_CONFIG_HOME/sway\" \"\$XDG_CONFIG_HOME/dalyshell\"
      chmod 700 \"\$XDG_RUNTIME_DIR\"

      python3 - <<WALL
import struct, zlib
w, h = 1280, 800
rows = bytearray()
for y in range(h):
    rows.append(0)
    ty = y / (h - 1)
    for x in range(w):
        tx = x / (w - 1)
        dx = tx - 0.62
        dy = ty - 0.35
        dist = min(1.0, (dx*dx*1.1 + dy*dy*1.4) ** 0.5)
        r = int(42 * (1 - dist) + 16 * dist)
        g = int(52 * (1 - dist) + 19 * dist)
        b = int(74 * (1 - dist) + 27 * dist)
        rows.extend((r, g, b))
def chunk(tag, data):
    return struct.pack(\">I\", len(data)) + tag + data + struct.pack(\">I\", zlib.crc32(tag + data) & 0xffffffff)
png = b\"\\x89PNG\\r\\n\\x1a\\n\" + chunk(b\"IHDR\", struct.pack(\">IIBBBBB\", w, h, 8, 2, 0, 0, 0)) + chunk(b\"IDAT\", zlib.compress(bytes(rows), 3)) + chunk(b\"IEND\", b\"\")
open(\"/tmp/wallpaper.png\", \"wb\").write(png)
WALL

      cat > \"\$XDG_CONFIG_HOME/sway/config\" <<SWAY
output HEADLESS-1 resolution 1280x800 bg /tmp/wallpaper.png fill
default_border pixel 1
for_window [app_id=\"^dalyshell-\"] border none
floating_modifier Mod1 normal
gaps inner 8
gaps outer 12
client.focused          #A78BFA #A78BFA #F0F1F4 #A78BFA #A78BFA
client.focused_inactive #232630 #232630 #8E93A0 #232630 #232630
client.unfocused        #232630 #232630 #8E93A0 #232630 #232630

# DalyShell overlays & apps (Mod4 = Super on Linux, Mod1 = Option/Alt for macOS VNC!)
bindsym Mod4+space exec dalyshell-ctl toggle launcher
bindsym Mod1+space exec dalyshell-ctl toggle launcher
bindsym Mod4+c exec dalyshell-ctl toggle control
bindsym Mod1+c exec dalyshell-ctl toggle control
bindsym Mod4+n exec dalyshell-ctl toggle notify
bindsym Mod1+n exec dalyshell-ctl toggle notify
bindsym Mod4+Tab exec dalyshell-ctl toggle overview
bindsym Mod1+Tab exec dalyshell-ctl toggle overview
bindsym Mod4+Escape exec dalyshell-ctl toggle power
bindsym Mod1+Escape exec dalyshell-ctl toggle power
bindsym Mod4+Shift+v exec dalyshell-ctl toggle clip
bindsym Mod1+Shift+v exec dalyshell-ctl toggle clip
bindsym Mod4+Shift+s exec dalyshell-ctl toggle shot
bindsym Mod1+Shift+s exec dalyshell-ctl toggle shot
bindsym Mod4+Shift+c exec dalyshell-ctl toggle color
bindsym Mod1+Shift+c exec dalyshell-ctl toggle color
bindsym Mod4+w exec dalyshell-ctl toggle paper
bindsym Mod1+w exec dalyshell-ctl toggle paper
bindsym Mod4+m exec daly-mon
bindsym Mod1+m exec daly-mon
bindsym Mod4+Shift+p exec daly-pkg
bindsym Mod1+Shift+p exec daly-pkg
bindsym Mod4+grave scratchpad show
bindsym Mod1+grave scratchpad show
bindsym Mod4+Shift+grave move scratchpad
bindsym Mod1+Shift+grave move scratchpad
bindsym Mod4+Return exec alacritty
bindsym Mod1+Return exec alacritty
bindsym Mod4+comma exec daly-settings
bindsym Mod1+comma exec daly-settings

# Window focus & movement (Vim H/J/K/L + Arrows on BOTH Super & Option/Alt)
bindsym Mod4+h focus left
bindsym Mod4+j focus down
bindsym Mod4+k focus up
bindsym Mod4+l focus right
bindsym Mod1+h focus left
bindsym Mod1+j focus down
bindsym Mod1+k focus up
bindsym Mod1+l focus right
bindsym Mod4+Left focus left
bindsym Mod4+Down focus down
bindsym Mod4+Up focus up
bindsym Mod4+Right focus right
bindsym Mod1+Left focus left
bindsym Mod1+Down focus down
bindsym Mod1+Up focus up
bindsym Mod1+Right focus right
bindsym Mod4+Shift+h move left
bindsym Mod4+Shift+j move down
bindsym Mod4+Shift+k move up
bindsym Mod4+Shift+l move right
bindsym Mod1+Shift+h move left
bindsym Mod1+Shift+j move down
bindsym Mod1+Shift+k move up
bindsym Mod1+Shift+l move right
bindsym Mod4+Shift+Left move left
bindsym Mod4+Shift+Down move down
bindsym Mod4+Shift+Up move up
bindsym Mod4+Shift+Right move right
bindsym Mod1+Shift+Left move left
bindsym Mod1+Shift+Down move down
bindsym Mod1+Shift+Up move up
bindsym Mod1+Shift+Right move right

# Window state & workspaces (BOTH Super & Option/Alt)
bindsym Mod4+f fullscreen toggle
bindsym Mod1+f fullscreen toggle
bindsym Mod4+v floating toggle
bindsym Mod1+v floating toggle
bindsym Mod4+q kill
bindsym Mod1+q kill
bindsym Mod4+1 workspace number 1
bindsym Mod4+2 workspace number 2
bindsym Mod4+3 workspace number 3
bindsym Mod4+4 workspace number 4
bindsym Mod4+5 workspace number 5
bindsym Mod1+1 workspace number 1
bindsym Mod1+2 workspace number 2
bindsym Mod1+3 workspace number 3
bindsym Mod1+4 workspace number 4
bindsym Mod1+5 workspace number 5
bindsym Mod4+Shift+1 move container to workspace number 1
bindsym Mod4+Shift+2 move container to workspace number 2
bindsym Mod4+Shift+3 move container to workspace number 3
bindsym Mod4+Shift+4 move container to workspace number 4
bindsym Mod4+Shift+5 move container to workspace number 5
bindsym Mod1+Shift+1 move container to workspace number 1
bindsym Mod1+Shift+2 move container to workspace number 2
bindsym Mod1+Shift+3 move container to workspace number 3
bindsym Mod1+Shift+4 move container to workspace number 4
bindsym Mod1+Shift+5 move container to workspace number 5
SWAY

      export WLR_BACKENDS=headless
      export WLR_RENDERER=pixman
      export WLR_LIBINPUT_NO_DEVICES=1
      export LIBGL_ALWAYS_SOFTWARE=1
      export VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json

      sway -c \"\$XDG_CONFIG_HOME/sway/config\" >/tmp/sway.log 2>&1 &
      for i in \$(seq 1 30); do
        SWAY_SOCK=\$(ls \"\$XDG_RUNTIME_DIR\"/sway-ipc.*.sock 2>/dev/null | head -n 1 || true)
        W_DISP=\$(ls \"\$XDG_RUNTIME_DIR\"/wayland-* 2>/dev/null | grep -v \"\\.lock\$\" | head -n 1 || true)
        if [[ -n \"\$SWAY_SOCK\" && -n \"\$W_DISP\" ]]; then break; fi
        sleep 0.3
      done
      export SWAYSOCK=\"\$SWAY_SOCK\"
      export WAYLAND_DISPLAY=\"\$(basename \"\$W_DISP\")\"

      dalyshell-core --config \"\$XDG_CONFIG_HOME/dalyshell/config.toml\" >/tmp/core.log 2>&1 &
      for i in \$(seq 1 25); do
        if dalyshell-ctl ping >/dev/null 2>&1; then break; fi
        sleep 0.2
      done
      # Single unified GPU process hosting DalyBar + all 11 overlays (~5-8x less RAM!)
      daly-shell >/tmp/shell.log 2>&1 &
      daly-ext-demo >/tmp/ext.log 2>&1 &
      daly-settings >/tmp/settings.log 2>&1 &

      mkdir -p \"\$XDG_CONFIG_HOME/wayvnc\"
      openssl req -x509 -newkey rsa:2048 -nodes \
        -keyout \"\$XDG_CONFIG_HOME/wayvnc/tls_key.pem\" \
        -out \"\$XDG_CONFIG_HOME/wayvnc/tls_cert.pem\" \
        -days 1 -subj /CN=dalyshell 2>/dev/null
      openssl genrsa -traditional -out \"\$XDG_CONFIG_HOME/wayvnc/rsa_key.pem\" 2048 2>/dev/null
      cat > \"\$XDG_CONFIG_HOME/wayvnc/config\" <<VNC_CFG
address=0.0.0.0
port=5900
enable_auth=true
relax_encryption=true
allow_broken_crypto=true
username=\${VNC_USER:-daly}
password=\${VNC_PASS:-dalyshell}
private_key_file=\$XDG_CONFIG_HOME/wayvnc/tls_key.pem
certificate_file=\$XDG_CONFIG_HOME/wayvnc/tls_cert.pem
rsa_private_key_file=\$XDG_CONFIG_HOME/wayvnc/rsa_key.pem
VNC_CFG

      echo \"===========================================================\"
      echo \"Arch Wayland + DalyShell LIVE! Connect on macOS:\"
      echo \"  open vnc://127.0.0.1:5900\"
      echo \"  Login:    \${VNC_USER:-daly}\"
      echo \"  Password: \${VNC_PASS:-dalyshell}\"
      echo \"(For full Hyprland with GPU/DRM, use scripts/run-arch-qemu.sh)\"
      echo \"===========================================================\"
      wayvnc -v -C \"\$XDG_CONFIG_HOME/wayvnc/config\"
    "
  '
