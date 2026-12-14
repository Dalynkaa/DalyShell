#!/usr/bin/env bash
set -euo pipefail

# Capture real Wayland screenshots of DalyShell surfaces using headless Sway + Vulkan lavapipe + grim.
# Usage:
#   bash scripts/screenshot-wayland.sh bar [/path/to/out_dir]
#   bash scripts/screenshot-wayland.sh all [/path/to/out_dir]

MODE="${1:-bar}"
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
OUT_DIR="${2:-$ROOT/target/screenshots}"
mkdir -p "$OUT_DIR"

docker run --rm --platform linux/amd64 \
  -e SHOT_MODE="$MODE" \
  -v "$ROOT:/workspace" \
  -v "$OUT_DIR:/shots" \
  -v dalyshell-linux-cargo:/cargo-cache \
  -v dalyshell-linux-target:/target-linux \
  dalyshell-arch-dev:latest \
  su -w SHOT_MODE - tester -c '
    set -euo pipefail
    cd /workspace
    export CARGO_HOME=/cargo-cache
    export CARGO_TARGET_DIR=/target-linux

    PKGS=(-p daly-core -p daly-ext-demo)
    case "$SHOT_MODE" in
      bar)      PKGS+=(-p daly-bar) ;;
      launcher) PKGS+=(-p daly-bar -p daly-launcher) ;;
      notify)   PKGS+=(-p daly-bar -p daly-notify) ;;
      control)  PKGS+=(-p daly-bar -p daly-control) ;;
      settings) PKGS+=(-p daly-bar -p daly-settings) ;;
      keys)     PKGS+=(-p daly-bar -p daly-keys) ;;
      paper)    PKGS+=(-p daly-bar -p daly-settings -p daly-paper) ;;
      osd)      PKGS+=(-p daly-bar -p daly-osd) ;;
      overview) PKGS+=(-p daly-bar -p daly-settings -p daly-keys -p daly-overview) ;;
      utils)    PKGS+=(-p daly-bar -p daly-power -p daly-clip -p daly-shot -p daly-color) ;;
      extra)    PKGS+=(-p daly-bar -p daly-mon -p daly-media) ;;
      tiled)    PKGS+=(-p daly-bar -p daly-settings -p daly-keys) ;;
      store)    PKGS+=(-p daly-shell -p daly-pkg -p daly-launcher) ;;
      pro)      PKGS+=(-p daly-shell -p daly-shot -p daly-pkg -p daly-welcome -p daly-paper -p daly-settings) ;;
      all)      PKGS+=(-p daly-shell -p daly-bar -p daly-launcher -p daly-notify -p daly-control -p daly-osd -p daly-overview -p daly-power -p daly-clip -p daly-shot -p daly-color -p daly-media -p daly-settings -p daly-keys -p daly-paper -p daly-mon -p daly-pkg -p daly-welcome) ;;
      *) echo "Unknown mode: $SHOT_MODE" >&2; exit 1 ;;
    esac

    cargo build -j "${CARGO_JOBS:-2}" "${PKGS[@]}"
    export PATH="/target-linux/debug:$PATH"

    dbus-run-session -- bash -euo pipefail -c "
      export XDG_RUNTIME_DIR=/tmp/xdg-shot
      export XDG_CONFIG_HOME=/tmp/cfg-shot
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
client.focused          #A78BFA #A78BFA #F0F1F4 #A78BFA #A78BFA
client.focused_inactive #232630 #232630 #8E93A0 #232630 #232630
client.unfocused        #232630 #232630 #8E93A0 #232630 #232630
gaps inner 8
gaps outer 10
SWAY

      export WLR_BACKENDS=headless
      export WLR_RENDERER=pixman
      export WLR_LIBINPUT_NO_DEVICES=1
      export LIBGL_ALWAYS_SOFTWARE=1
      export VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.json

      sway -c \"\$XDG_CONFIG_HOME/sway/config\" >/tmp/sway.log 2>&1 &
      SWAY_PID=\$!

      cleanup() {
        kill \${APP_PID:-} \${EXT_PID:-} \${BAR_PID:-} \${CORE_PID:-} \${SWAY_PID:-} 2>/dev/null || true
      }
      trap cleanup EXIT

      for i in \$(seq 1 30); do
        SWAY_SOCK=\$(ls \"\$XDG_RUNTIME_DIR\"/sway-ipc.*.sock 2>/dev/null | head -n 1 || true)
        W_DISP=\$(ls \"\$XDG_RUNTIME_DIR\"/wayland-* 2>/dev/null | grep -v \"\\.lock\$\" | head -n 1 || true)
        if [[ -n \"\$SWAY_SOCK\" && -n \"\$W_DISP\" ]]; then break; fi
        sleep 0.25
      done
      export SWAYSOCK=\"\$SWAY_SOCK\"
      export WAYLAND_DISPLAY=\"\$(basename \"\$W_DISP\")\"

      dalyshell-core --config \"\$XDG_CONFIG_HOME/dalyshell/config.toml\" >/tmp/core.log 2>&1 &
      CORE_PID=\$!
      for i in \$(seq 1 25); do
        if dalyshell-ctl ping >/dev/null 2>&1; then break; fi
        sleep 0.2
      done

      daly-ext-demo >/tmp/ext.log 2>&1 &
      EXT_PID=\$!
      sleep 0.8

      if [[ \"\$SHOT_MODE\" == \"store\" ]]; then
        daly-shell >/tmp/shell.log 2>&1 &
        BAR_PID=\$!
        sleep 3.0

        # 1. DalyPkg Explore (allow time for live Flathub API v2 icons & Popular feed)
        daly-pkg >/tmp/pkg.log 2>&1 &
        APP_PID=\$!
        sleep 8.0
        grim /shots/pkg.png
        kill \$APP_PID 2>/dev/null || true
        sleep 0.5

        # 2. DalyPkg Detail View (OBS Studio: real Flathub screenshot + Verified badge + live metadata)
        daly-pkg --detail com.obsproject.Studio >/tmp/pkg-detail.log 2>&1 &
        APP_PID=\$!
        sleep 7.0
        grim /shots/pkg-detail.png
        kill \$APP_PID 2>/dev/null || true
        sleep 0.5

        # 3. DalyPkg Live Search (--search firefox across Arch + AUR + Flathub)
        daly-pkg --search firefox >/tmp/pkg-search.log 2>&1 &
        APP_PID=\$!
        sleep 7.0
        grim /shots/pkg-search.png
        kill \$APP_PID 2>/dev/null || true
        sleep 0.5

        # 4. Upgraded DalyLauncher (multi-dir discovery, Flatpak exports, cached PNG icons)
        dalyshell-ctl toggle launcher >/dev/null 2>&1 || true
        sleep 3.2
        grim /shots/launcher.png
        grim -g \"270,115 740x570\" /shots/launcher-crop.png
        dalyshell-ctl toggle launcher >/dev/null 2>&1 || true
        sleep 0.4

        ls -lh /shots/pkg*.png /shots/launcher*.png
        exit 0
      fi

      if [[ \"\$SHOT_MODE\" == \"pro\" ]]; then
        # Verify real Hyprland 0.57 config generation (config ok)
        echo \"=== Verifying generated dalyshell.lua with Hyprland --verify-config ===\"
        Hyprland --verify-config -c \"\$XDG_CONFIG_HOME/dalyshell/generated/hypr/dalyshell.lua\" 2>&1 | tail -n 6

        # Launch unified single-process daly-shell daemon (1 process for Bar + all 11 overlays!)
        daly-shell >/tmp/shell.log 2>&1 &
        BAR_PID=\$!
        sleep 3.5
        echo \"=== Unified daly-shell process check ===\"
        ps -o pid,rss,comm -p \$BAR_PID || true

        # 1. Switch DalyBar live to Split Islands mode & capture bar-islands.png!
        sed -i s/edge_to_edge/split_islands/ \"\$XDG_CONFIG_HOME/dalyshell/config.toml\"
        sleep 2.2
        grim /shots/bar-islands.png
        grim -g \"0,0 1280x96\" /shots/bar-islands-strip.png

        # 2. Toggle DalyControl Pro from inside unified daly-shell
        dalyshell-ctl toggle control >/dev/null 2>&1 || true
        sleep 3.2
        grim /shots/control-pro.png
        grim -g \"868,36 412x570\" /shots/control-pro-crop.png
        dalyshell-ctl toggle control >/dev/null 2>&1 || true
        sleep 0.6

        # 3. Toggle DalyMedia Pro from inside unified daly-shell
        dalyshell-ctl toggle media >/dev/null 2>&1 || true
        sleep 3.2
        grim /shots/media-pro.png
        grim -g \"880,36 400x330\" /shots/media-pro-crop.png
        dalyshell-ctl toggle media >/dev/null 2>&1 || true
        sleep 0.6

        # 4. Toggle DalyShot Pro HUD (with OCR & Edit) from inside unified daly-shell
        dalyshell-ctl toggle shot >/dev/null 2>&1 || true
        sleep 3.2
        grim /shots/shot-pro.png
        grim -g \"240,640 800x150\" /shots/shot-pro-crop.png
        dalyshell-ctl toggle shot >/dev/null 2>&1 || true
        sleep 0.6

        # 5. Built-in Flat Screenshot Annotator (daly-shot --annotate)
        daly-shot --annotate /tmp/wallpaper.png >/tmp/annotate.log 2>&1 &
        APP_PID=\$!
        sleep 4.0
        grim /shots/shot-annotate.png
        kill \$APP_PID 2>/dev/null || true
        sleep 0.5

        # 6. DalyPkg — Arch + AUR + Flatpak Package Manager
        daly-pkg >/tmp/pkg.log 2>&1 &
        APP_PID=\$!
        sleep 4.2
        grim /shots/pkg.png
        kill \$APP_PID 2>/dev/null || true
        sleep 0.5

        # 7. DalyWelcome — 3-step First-Run Setup Wizard
        daly-welcome >/tmp/welcome.log 2>&1 &
        APP_PID=\$!
        sleep 5.5
        grim /shots/welcome.png
        kill \$APP_PID 2>/dev/null || true
        sleep 0.5

        # 8. DalyPaper Pro (full view with Schedule & Live Video)
        daly-paper --full >/tmp/paper-pro.log 2>&1 &
        APP_PID=\$!
        sleep 4.8
        grim /shots/paper-pro.png
        kill \$APP_PID 2>/dev/null || true
        sleep 0.5

        echo \"=== Unified daly-shell RSS after toggling all overlays ===\"
        ps -o pid,rss,comm -p \$BAR_PID || true
        ls -lh /shots/*.png
        exit 0
      fi

      daly-bar >/tmp/bar.log 2>&1 &
      BAR_PID=\$!
      sleep 3.0

      if [[ \"\$SHOT_MODE\" == \"bar\" || \"\$SHOT_MODE\" == \"all\" ]]; then
        grim /shots/bar-full.png
        grim -g \"0,0 1280x88\" /shots/bar-strip.png
      fi

      if [[ \"\$SHOT_MODE\" == \"launcher\" || \"\$SHOT_MODE\" == \"all\" ]]; then
        daly-launcher >/tmp/launcher.log 2>&1 &
        APP_PID=\$!
        sleep 3.8
        grim /shots/launcher.png
        grim -g \"270,115 740x570\" /shots/launcher-crop.png
        kill \$APP_PID 2>/dev/null || true
        sleep 0.4
      fi

      if [[ \"\$SHOT_MODE\" == \"control\" || \"\$SHOT_MODE\" == \"all\" ]]; then
        daly-control >/tmp/control.log 2>&1 &
        APP_PID=\$!
        sleep 3.8
        grim /shots/control.png
        grim -g \"868,32 412x510\" /shots/control-crop.png
        kill \$APP_PID 2>/dev/null || true
        sleep 0.4
      fi

      if [[ \"\$SHOT_MODE\" == \"notify\" || \"\$SHOT_MODE\" == \"all\" ]]; then
        daly-notify >/tmp/notify.log 2>&1 &
        APP_PID=\$!
        sleep 1.2
        notify-send -a \"Telegram\" \"Alex\" \"Скинул обновлённый билд на проверку\" || true
        sleep 0.4
        notify-send -a \"DalyWave\" \"Now Playing\" \"Midnight Echo — DalyWave Studio\" || true
        sleep 3.2
        grim /shots/notify-toasts.png
        grim -g \"860,32 420x280\" /shots/notify-toasts-crop.png
        dalyshell-ctl toggle notify >/dev/null 2>&1 || true
        sleep 3.0
        grim /shots/notify-center.png
        grim -g \"860,32 420x340\" /shots/notify-center-crop.png
        kill \$APP_PID 2>/dev/null || true
        sleep 0.4
      fi

      if [[ \"\$SHOT_MODE\" == \"settings\" || \"\$SHOT_MODE\" == \"all\" ]]; then
        daly-settings >/tmp/settings.log 2>&1 &
        APP_PID=\$!
        sleep 4.0
        grim /shots/settings.png
        kill \$APP_PID 2>/dev/null || true
        sleep 0.4
      fi

      if [[ \"\$SHOT_MODE\" == \"keys\" || \"\$SHOT_MODE\" == \"all\" ]]; then
        daly-keys >/tmp/keys.log 2>&1 &
        APP_PID=\$!
        sleep 3.2
        grim /shots/keys.png
        kill \$APP_PID 2>/dev/null || true
        sleep 0.4
        daly-keys --open-editor >/tmp/keys-ed.log 2>&1 &
        APP_PID=\$!
        sleep 4.5
        grim /shots/keys-editor.png
        kill \$APP_PID 2>/dev/null || true
        sleep 0.4
      fi

      if [[ \"\$SHOT_MODE\" == \"paper\" || \"\$SHOT_MODE\" == \"all\" ]]; then
        # Open a real app window first to verify DalyPaper auto-hides open windows via Wallpaper Stage!
        daly-settings >/tmp/paper-bg-app.log 2>&1 &
        BG_APP=\$!
        sleep 2.5

        daly-paper >/tmp/paper-dock.log 2>&1 &
        APP_PID=\$!
        sleep 7.5
        grim /shots/paper-dock.png
        grim -g \"0,470 1280x330\" /shots/paper-dock-crop.png
        kill \$APP_PID \$BG_APP 2>/dev/null || true
        sleep 0.5
        swaymsg \"workspace number 1\" >/dev/null 2>&1 || true
        sleep 0.3

        daly-paper --full >/tmp/paper-full.log 2>&1 &
        APP_PID=\$!
        sleep 5.0
        grim /shots/paper.png
        kill \$APP_PID 2>/dev/null || true
        sleep 0.4
      fi

      if [[ \"\$SHOT_MODE\" == \"osd\" || \"\$SHOT_MODE\" == \"all\" ]]; then
        daly-osd >/tmp/osd.log 2>&1 &
        APP_PID=\$!
        sleep 3.8
        grim /shots/osd.png
        grim -g \"460,670 360x130\" /shots/osd-crop.png
        kill \$APP_PID 2>/dev/null || true
        sleep 0.4
      fi

      if [[ \"\$SHOT_MODE\" == \"overview\" || \"\$SHOT_MODE\" == \"all\" ]]; then
        daly-settings >/tmp/settings.log 2>&1 &
        P1=\$!
        sleep 2.0
        daly-keys >/tmp/keys.log 2>&1 &
        P2=\$!
        sleep 2.5
        daly-overview >/tmp/overview.log 2>&1 &
        APP_PID=\$!
        sleep 4.2
        grim /shots/overview.png
        kill \$APP_PID \$P1 \$P2 2>/dev/null || true
        sleep 0.4
      fi

      if [[ \"\$SHOT_MODE\" == \"utils\" || \"\$SHOT_MODE\" == \"all\" ]]; then
        daly-power >/tmp/power.log 2>&1 &
        APP_PID=\$!
        sleep 3.8
        grim /shots/power.png
        kill \$APP_PID 2>/dev/null || true
        sleep 0.4

        # Seed realistic clipboard entries so populated DalyClip (color swatch + commands) is verified
        printf \"https://hyprland.org\" | wl-copy >/dev/null 2>&1 &
        sleep 1.4
        printf \"cargo build --release --workspace\" | wl-copy >/dev/null 2>&1 &
        sleep 1.4
        printf \"#A78BFA\" | wl-copy >/dev/null 2>&1 &
        sleep 1.4
        daly-clip >/tmp/clip.log 2>&1 &
        APP_PID=\$!
        sleep 3.8
        grim /shots/clip.png
        kill \$APP_PID 2>/dev/null || true
        sleep 0.4

        daly-shot >/tmp/shot.log 2>&1 &
        APP_PID=\$!
        sleep 3.8
        grim /shots/shot.png
        kill \$APP_PID 2>/dev/null || true
        sleep 0.4

        daly-color >/tmp/color.log 2>&1 &
        APP_PID=\$!
        sleep 3.8
        grim /shots/color.png
        kill \$APP_PID 2>/dev/null || true
        sleep 0.4
      fi

      if [[ \"\$SHOT_MODE\" == \"extra\" || \"\$SHOT_MODE\" == \"all\" ]]; then
        daly-mon >/tmp/mon.log 2>&1 &
        APP_PID=\$!
        sleep 4.2
        grim /shots/mon.png
        kill \$APP_PID 2>/dev/null || true
        sleep 0.4

        daly-media >/tmp/media.log 2>&1 &
        APP_PID=\$!
        sleep 4.2
        grim /shots/media.png
        kill \$APP_PID 2>/dev/null || true
        sleep 0.4
      fi

      if [[ \"\$SHOT_MODE\" == \"tiled\" || \"\$SHOT_MODE\" == \"all\" ]]; then
        daly-settings >/tmp/settings.log 2>&1 &
        P1=\$!
        sleep 2.2
        daly-keys >/tmp/keys.log 2>&1 &
        P2=\$!
        sleep 3.2
        grim /shots/tiled-settings-keys.png
        kill \$P1 \$P2 2>/dev/null || true
      fi

      ls -lh /shots/*.png
    "
  '
