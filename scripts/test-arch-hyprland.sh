#!/usr/bin/env bash
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

if [[ ! -f /.dockerenv ]]; then
  echo "=== Building cached Arch Linux + Wayland + Hyprland test image ==="
  docker build --platform linux/amd64 -t dalyshell-arch-dev:latest -f "$ROOT/packaging/arch/Dockerfile.test" "$ROOT"
  exec docker run --rm --platform linux/amd64 \
    -v "$ROOT:/workspace" \
    -v dalyshell-linux-cargo:/cargo-cache \
    -v dalyshell-linux-target:/target-linux \
    dalyshell-arch-dev:latest \
    bash /workspace/scripts/test-arch-hyprland.sh
fi

echo "=== [1/6] Environment Versions ==="
echo "rustc: $(rustc --version)"
echo "Hyprland: $(Hyprland --version | head -n 1)"
echo "Sway: $(sway --version)"

export CARGO_HOME=/cargo-cache
export CARGO_TARGET_DIR=/target-linux
mkdir -p /cargo-cache /target-linux
chown -R tester:tester /cargo-cache /target-linux

echo "=== [2/6] Running Linux clippy, tests & PKGBUILD check ==="
su - tester -c "
  set -euo pipefail
  cd /workspace
  export CARGO_HOME=/cargo-cache
  export CARGO_TARGET_DIR=/target-linux
  cargo clippy --workspace --all-targets -- -D warnings
  cargo test --workspace
  cd /workspace/packaging/arch
  makepkg --printsrcinfo > /tmp/DALYSHELL_SRCINFO
  head -n 20 /tmp/DALYSHELL_SRCINFO
"

echo "=== [3/6] Building Linux shell binaries ==="
su - tester -c "
  set -euo pipefail
  cd /workspace
  export CARGO_HOME=/cargo-cache
  export CARGO_TARGET_DIR=/target-linux
  cargo build \
    -p daly-core \
    -p daly-bar \
    -p daly-launcher \
    -p daly-notify \
    -p daly-osd \
    -p daly-ext-demo
"

echo "=== [4/6] Verifying generated Hyprland config against Hyprland 0.57.2 & running live Wayland LayerShell ==="
su - tester -c '
  set -euo pipefail
  export PATH="/target-linux/debug:$PATH"
  dbus-run-session -- bash -euo pipefail -c "
    export XDG_RUNTIME_DIR=/tmp/xdg-tester
    export XDG_CONFIG_HOME=/tmp/cfg-tester
    rm -rf \"\$XDG_RUNTIME_DIR\" \"\$XDG_CONFIG_HOME\"
    mkdir -p \"\$XDG_RUNTIME_DIR\" \"\$XDG_CONFIG_HOME/dalyshell\" \"\$XDG_CONFIG_HOME/sway\"
    chmod 700 \"\$XDG_RUNTIME_DIR\"

    dalyshell-core --config \"\$XDG_CONFIG_HOME/dalyshell/config.toml\" >/tmp/core.log 2>&1 &
    CORE_PID=\$!

    cleanup() {
      kill \${EXT_PID:-} \${OSD_PID:-} \${LNCH_PID:-} \${NOTIF_PID:-} \${BAR_PID:-} \${CORE_PID:-} \${SWAY_PID:-} 2>/dev/null || true
    }
    trap cleanup EXIT

    for i in \$(seq 1 25); do
      if dalyshell-ctl ping >/dev/null 2>&1; then
        break
      fi
      sleep 0.2
    done
    echo \"dalyshell-ctl ping: \$(dalyshell-ctl ping)\"

    echo \"--- Hyprland --verify-config on generated drop-in ---\"
    Hyprland --verify-config -c \"\$XDG_CONFIG_HOME/dalyshell/generated/hypr/dalyshell.lua\"

    # Headless Wayland compositor (Sway headless with wlr-layer-shell + Vulkan lavapipe)
    cat > \"\$XDG_CONFIG_HOME/sway/config\" <<EOF
output HEADLESS-1 resolution 1280x720
EOF

    export WLR_BACKENDS=headless
    export WLR_RENDERER=pixman
    export WLR_LIBINPUT_NO_DEVICES=1
    export LIBGL_ALWAYS_SOFTWARE=1
    export VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json

    sway -c \"\$XDG_CONFIG_HOME/sway/config\" >/tmp/sway.log 2>&1 &
    SWAY_PID=\$!

    for i in \$(seq 1 30); do
      SWAY_SOCK=\$(ls \"\$XDG_RUNTIME_DIR\"/sway-ipc.*.sock 2>/dev/null | head -n 1 || true)
      W_DISP=\$(ls \"\$XDG_RUNTIME_DIR\"/wayland-* 2>/dev/null | grep -v \"\\.lock\$\" | head -n 1 || true)
      if [[ -n \"\$SWAY_SOCK\" && -n \"\$W_DISP\" ]]; then
        break
      fi
      sleep 0.3
    done

    export SWAYSOCK=\"\$SWAY_SOCK\"
    export WAYLAND_DISPLAY=\"\$(basename \"\$W_DISP\")\"
    echo \"WAYLAND_DISPLAY=\$WAYLAND_DISPLAY\"

    echo \"=== [5/6] Launching daly-bar (LayerShell), daly-notify, standby overlays & daly-ext-demo ===\"
    WAYLAND_DEBUG=client daly-bar >/tmp/bar.log 2>&1 &
    BAR_PID=\$!
    daly-notify >/tmp/notify.log 2>&1 &
    NOTIF_PID=\$!
    daly-launcher --standby >/tmp/launcher.log 2>&1 &
    LNCH_PID=\$!
    daly-osd --standby >/tmp/osd.log 2>&1 &
    OSD_PID=\$!
    daly-ext-demo >/tmp/ext-demo.log 2>&1 &
    EXT_PID=\$!

    sleep 3

    echo \"=== [6/6] Captured Live Verification Outputs ===\"
    echo \"--- swaymsg -t get_outputs ---\"
    swaymsg -t get_outputs | head -n 25
    echo \"\"
    echo \"--- wlr-layer-shell protocol trace (daly-bar) ---\"
    grep -E \"zwlr_layer_shell_v1|get_layer_surface|dalyshell-bar|set_exclusive_zone|ack_configure\" /tmp/bar.log | head -n 15
    echo \"\"
    echo \"--- verify processes still alive ---\"
    ps -p \"\$CORE_PID,\$BAR_PID,\$NOTIF_PID,\$LNCH_PID,\$OSD_PID,\$EXT_PID\" -o pid,comm,stat
    echo \"\"
    echo \"--- dalyshell-ctl query wave ---\"
    dalyshell-ctl query wave
    echo \"\"
    echo \"--- dalyshell-ctl osd Volume 80 ---\"
    dalyshell-ctl osd Volume 80
    echo \"\"
    echo \"--- dalyshell-ctl state (extension & media section) ---\"
    dalyshell-ctl state | tail -n 50
  "
'
