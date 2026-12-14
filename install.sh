#!/usr/bin/env bash
set -euo pipefail

# ==============================================================================
# DalyShell Complete Arch Linux Installer (Tuned for NVIDIA RTX 3060 Ti + Hyprland)
#
# Installs:
#   1. NVIDIA Open Kernel Driver + Wayland EGL/VA-API + DRM modeset/fbdev (RTX 3060 Ti)
#   2. Hyprland + Unified Flat Dark Minimalist Companion Suite
#      (kitty, alacritty, yazi, nautilus, sddm + DalyShell theme, hyprlock, hypridle,
#       swww, grim, slurp, wf-recorder, hyprpicker, hyprsunset, wl-clipboard, starship,
#       PipeWire, NetworkManager, BlueZ, Inter + JetBrains Mono Nerd fonts)
#   3. All 20 DalyShell Rust + GPUI release binaries (incl. unified `daly-shell`, `daly-pkg`, `daly-welcome`) -> /usr/local/bin
#   4. Safe, non-destructive theme & Hyprland drop-in wiring (always backs up existing files)
#
# Usage:
#   bash install.sh                 # Interactive full install
#   bash install.sh --yes           # Unattended full install
#   bash install.sh --dry-run       # Preview every command safely without changing system
#   bash install.sh --skip-nvidia   # Skip NVIDIA driver setup (AMD/Intel/VM)
#   bash install.sh --no-sddm       # Keep your existing login manager
# ==============================================================================

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
DRY_RUN=0
AUTO_YES=0
SKIP_NVIDIA=0
SKIP_SDDM=0
STAMP="$(date +%Y%m%d-%H%M%S)"

for arg in "$@"; do
  case "$arg" in
    --dry-run)     DRY_RUN=1 ;;
    -y|--yes)      AUTO_YES=1 ;;
    --skip-nvidia) SKIP_NVIDIA=1 ;;
    --no-sddm)     SKIP_SDDM=1 ;;
    -h|--help)
      sed -n '3,22p' "$0"
      exit 0
      ;;
    *)
      echo "Unknown option: $arg (use --help)" >&2
      exit 1
      ;;
  esac
done

log()  { printf "\n\033[1;35m==>\033[0m \033[1m%s\033[0m\n" "$*"; }
info() { printf "    %s\n" "$*"; }
warn() { printf "\033[1;33m[warn]\033[0m %s\n" "$*"; }

run() {
  if [[ "$DRY_RUN" -eq 1 ]]; then
    printf "\033[0;36m[dry-run]\033[0m %s\n" "$*"
  else
    eval "$@"
  fi
}

backup_if_exists() {
  local target="$1"
  if [[ -e "$target" && ! -L "$target" ]]; then
    run "cp -a \"$target\" \"${target}.bak-${STAMP}\""
    info "Backed up $target -> ${target}.bak-${STAMP}"
  fi
}

confirm() {
  local prompt="$1"
  if [[ "$AUTO_YES" -eq 1 || "$DRY_RUN" -eq 1 ]]; then
    return 0
  fi
  read -r -p "$prompt [Y/n] " ans
  [[ -z "$ans" || "$ans" =~ ^[Yy]$ ]]
}

if [[ "$DRY_RUN" -eq 0 && ! -f /etc/arch-release ]]; then
  echo "Error: install.sh targets Arch Linux (/etc/arch-release not found)." >&2
  echo "Tip: pass --dry-run to preview commands on non-Arch hosts." >&2
  exit 1
fi

if [[ "$EUID" -eq 0 && "$DRY_RUN" -eq 0 ]]; then
  echo "Please run install.sh as your normal user (it invokes sudo only when needed)." >&2
  exit 1
fi

log "DalyShell Arch Linux Installer (RTX 3060 Ti + Hyprland + Unified Flat Dark Suite)"
info "Source directory: $ROOT"
[[ "$DRY_RUN" -eq 1 ]] && warn "DRY-RUN mode enabled — no changes will be written."

# ------------------------------------------------------------------------------
# 1. Detect Kernel & Install NVIDIA RTX 3060 Ti (Ampere) Open Wayland Driver Stack
# ------------------------------------------------------------------------------
HAS_NVIDIA=0
if [[ "$SKIP_NVIDIA" -eq 0 ]]; then
  if command -v lspci >/dev/null 2>&1 && lspci | grep -qi "NVIDIA"; then
    HAS_NVIDIA=1
  elif [[ "$DRY_RUN" -eq 1 ]]; then
    HAS_NVIDIA=1
  fi
fi

if [[ "$HAS_NVIDIA" -eq 1 ]]; then
  log "Step 1/6 — NVIDIA RTX 3060 Ti (Ampere) Wayland Driver Setup"
  KERNEL_PKG="linux"
  HEADERS_PKG="linux-headers"
  if pacman -Qq linux-zen >/dev/null 2>&1; then
    KERNEL_PKG="linux-zen"
    HEADERS_PKG="linux-zen-headers"
  elif pacman -Qq linux-lts >/dev/null 2>&1; then
    KERNEL_PKG="linux-lts"
    HEADERS_PKG="linux-lts-headers"
  elif pacman -Qq linux-hardened >/dev/null 2>&1; then
    KERNEL_PKG="linux-hardened"
    HEADERS_PKG="linux-hardened-headers"
  fi
  info "Detected kernel: $KERNEL_PKG (using nvidia-open-dkms + $HEADERS_PKG for Ampere/RTX 3060 Ti)"

  NVIDIA_PKGS=(
    "$HEADERS_PKG"
    nvidia-open-dkms
    nvidia-utils
    egl-wayland
    libva-nvidia-driver
    nvidia-settings
    vulkan-icd-loader
  )
  # Include 32-bit OpenGL/Vulkan libs if multilib repo is enabled in /etc/pacman.conf
  if grep -Eq '^\[multilib\]' /etc/pacman.conf 2>/dev/null; then
    NVIDIA_PKGS+=(lib32-nvidia-utils lib32-vulkan-icd-loader)
  fi

  if confirm "Install NVIDIA RTX 3060 Ti Open Wayland driver stack?"; then
    run "sudo pacman -Syu --needed --noconfirm ${NVIDIA_PKGS[*]}"

    info "Enabling DRM KMS + framebuffer console (/etc/modprobe.d/nvidia-dalyshell.conf)"
    run "printf 'options nvidia_drm modeset=1 fbdev=1\n' | sudo tee /etc/modprobe.d/nvidia-dalyshell.conf >/dev/null"

    if [[ -f /etc/mkinitcpio.conf ]] && ! grep -q "nvidia_drm" /etc/mkinitcpio.conf; then
      info "Adding early-KMS NVIDIA modules to /etc/mkinitcpio.conf (with backup)"
      run "sudo cp -a /etc/mkinitcpio.conf /etc/mkinitcpio.conf.bak-${STAMP}"
      run "sudo sed -i 's/^MODULES=(/MODULES=(nvidia nvidia_modeset nvidia_uvm nvidia_drm /' /etc/mkinitcpio.conf"
      run "sudo mkinitcpio -P"
    else
      info "Early-KMS NVIDIA modules already configured in /etc/mkinitcpio.conf"
    fi
  fi
else
  log "Step 1/6 — Skipping NVIDIA driver setup (--skip-nvidia or no NVIDIA GPU detected)"
fi

# ------------------------------------------------------------------------------
# 2. Install Hyprland + Curated Unified Flat Dark Companion Utilities
# ------------------------------------------------------------------------------
log "Step 2/6 — Installing Hyprland & Curated DalyShell Companion Utilities"

COMPANION_PKGS=(
  # Wayland compositor & portals
  hyprland
  xdg-desktop-portal-hyprland
  xdg-desktop-portal-gtk
  polkit
  polkit-kde-agent
  qt5-wayland
  qt6-wayland
  # Lockscreen & idle daemon
  hyprlock
  hypridle
  # Terminals, shell & modern CLI toolchain
  kitty
  alacritty
  zsh
  zsh-autosuggestions
  zsh-syntax-highlighting
  zsh-completions
  starship
  eza
  bat
  zoxide
  fastfetch
  # File managers (GUI + TUI)
  nautilus
  yazi
  fd
  ripgrep
  fzf
  # Wallpaper, screenshots, recording, color picker, clipboard, night light
  swww
  grim
  slurp
  wf-recorder
  hyprpicker
  hyprsunset
  wl-clipboard
  playerctl
  brightnessctl
  libnotify
  # OCR (DalyShot Copy Text), Package updates & Flatpak (DalyPkg)
  tesseract
  tesseract-data-eng
  tesseract-data-rus
  flatpak
  pacman-contrib
  power-profiles-daemon
  # Audio, network, bluetooth, power
  pipewire
  pipewire-pulse
  pipewire-alsa
  wireplumber
  networkmanager
  bluez
  bluez-utils
  upower
  # Unified Flat Dark typography & GTK/Qt theming
  inter-font
  ttf-jetbrains-mono-nerd
  noto-fonts
  noto-fonts-emoji
  adw-gtk-theme
  breeze-icons
  qt6ct
  # Build toolchain for DalyShell Rust + GPUI workspace
  rust
  base-devel
  pkgconf
  clang
  wayland
  wayland-protocols
  libxkbcommon
  curl
)

if [[ "$SKIP_SDDM" -eq 0 ]]; then
  COMPANION_PKGS+=(sddm qt6-declarative qt6-svg)
fi

if confirm "Install Hyprland and unified desktop utilities via pacman?"; then
  run "sudo pacman -Syu --needed --noconfirm ${COMPANION_PKGS[*]}"
fi

# ------------------------------------------------------------------------------
# 3. Build & Install All DalyShell Rust + GPUI Release Binaries
# ------------------------------------------------------------------------------
log "Step 3/6 — Building DalyShell Release Binaries (Rust + GPUI)"
# Cap concurrent link jobs to avoid OOM when linking 17 GPUI binaries in parallel.
BUILD_JOBS="${CARGO_JOBS:-4}"
run "cd \"$ROOT\" && cargo build --release --workspace -j \"$BUILD_JOBS\""

DALY_BINS=(
  dalyshell-core
  dalyshell-ctl
  daly-shell
  daly-bar
  daly-launcher
  daly-control
  daly-notify
  daly-osd
  daly-overview
  daly-power
  daly-clip
  daly-shot
  daly-color
  daly-media
  daly-settings
  daly-keys
  daly-paper
  daly-mon
  daly-pkg
  daly-welcome
)

info "Installing ${#DALY_BINS[@]} DalyShell binaries to /usr/local/bin"
for bin in "${DALY_BINS[@]}"; do
  run "sudo install -Dm755 \"$ROOT/target/release/$bin\" \"/usr/local/bin/$bin\""
done

info "Installing desktop entries to /usr/share/applications"
for desk in "$ROOT"/packaging/arch/desktop/*.desktop; do
  run "sudo install -Dm644 \"$desk\" \"/usr/share/applications/$(basename "$desk")\""
done

# ------------------------------------------------------------------------------
# 4. Initialize DalyShell Config + Generate Unified Ecosystem Drop-in Themes
# ------------------------------------------------------------------------------
log "Step 4/6 — Generating DalyShell Config, Wallpapers & Ecosystem Themes"
CFG_HOME="${XDG_CONFIG_HOME:-$HOME/.config}"
GEN_HYPR="$CFG_HOME/dalyshell/generated/hypr"
GEN_THEMES="$CFG_HOME/dalyshell/generated/themes"

run "mkdir -p \"$CFG_HOME/dalyshell\" \"$CFG_HOME/hypr\" \"$CFG_HOME/kitty\" \"$CFG_HOME/alacritty\" \"$CFG_HOME/yazi\" \"$CFG_HOME/gtk-3.0\" \"$CFG_HOME/gtk-4.0\" \"$HOME/Pictures/Wallpapers\" \"$HOME/Pictures/Screenshots\" \"$HOME/Videos/Recordings\""

# Briefly boot dalyshell-core once to materialize initial config.toml + generated/hypr/* + generated/themes/*
if [[ "$DRY_RUN" -eq 0 ]]; then
  timeout 2 /usr/local/bin/dalyshell-core >/dev/null 2>&1 || true
else
  info "[dry-run] Would run dalyshell-core briefly to generate initial drop-ins"
fi

# Install RTX 3060 Ti Hyprland Lua drop-in module
run "install -Dm644 \"$ROOT/packaging/arch/configs/nvidia-rtx3060ti.lua\" \"$GEN_HYPR/nvidia-rtx3060ti.lua\""

# Wire Kitty theme (non-destructive include)
KITTY_CFG="$CFG_HOME/kitty/kitty.conf"
if [[ "$DRY_RUN" -eq 1 ]]; then
  info "[dry-run] Ensure include ~/.config/dalyshell/generated/themes/kitty.conf in $KITTY_CFG"
else
  touch "$KITTY_CFG"
  if ! grep -q "dalyshell/generated/themes/kitty.conf" "$KITTY_CFG"; then
    backup_if_exists "$KITTY_CFG"
    printf '\n# DalyShell unified Flat Dark theme\ninclude ~/.config/dalyshell/generated/themes/kitty.conf\n' >> "$KITTY_CFG"
  fi
fi

# Wire Alacritty theme (non-destructive)
ALAC_CFG="$CFG_HOME/alacritty/alacritty.toml"
if [[ "$DRY_RUN" -eq 1 ]]; then
  info "[dry-run] Ensure general.import for DalyShell theme in $ALAC_CFG"
else
  if [[ ! -f "$ALAC_CFG" ]]; then
    cat > "$ALAC_CFG" <<'EOF'
[general]
import = ["~/.config/dalyshell/generated/themes/alacritty.toml"]

[window]
padding = { x = 14, y = 14 }
opacity = 0.94
EOF
  elif ! grep -q "dalyshell/generated/themes/alacritty.toml" "$ALAC_CFG"; then
    info "Existing $ALAC_CFG preserved — add to [general]: import = [\"~/.config/dalyshell/generated/themes/alacritty.toml\"]"
  fi
fi

# Wire Yazi theme symlink (with backup if regular file)
backup_if_exists "$CFG_HOME/yazi/theme.toml"
run "ln -sfn \"$GEN_THEMES/yazi-theme.toml\" \"$CFG_HOME/yazi/theme.toml\""

# Wire GTK3 & GTK4 flat dark colors + adw-gtk3-dark preference
for gtk_ver in gtk-3.0 gtk-4.0; do
  GTK_CSS="$CFG_HOME/$gtk_ver/gtk.css"
  if [[ "$DRY_RUN" -eq 1 ]]; then
    info "[dry-run] Ensure DalyShell @import in $GTK_CSS"
  else
    touch "$GTK_CSS"
    if ! grep -q "dalyshell/generated/themes/gtk-colors.css" "$GTK_CSS"; then
      backup_if_exists "$GTK_CSS"
      printf '\n@import url("file://%s/gtk-colors.css");\n' "$GEN_THEMES" >> "$GTK_CSS"
    fi
  fi
done
if command -v gsettings >/dev/null 2>&1; then
  run "gsettings set org.gnome.desktop.interface color-scheme 'prefer-dark' || true"
  run "gsettings set org.gnome.desktop.interface gtk-theme 'adw-gtk3-dark' || true"
  run "gsettings set org.gnome.desktop.interface font-name 'Inter 10' || true"
fi

# Wire curated Zsh, Bash, Starship (live accent-synced) & Fastfetch configs
if [[ "$DRY_RUN" -eq 1 ]]; then
  info "[dry-run] Would run scripts/setup-terminal.sh --no-pacman"
else
  bash "$ROOT/scripts/setup-terminal.sh" --no-pacman
fi

# Install hypridle & link hyprlock to DalyLock Sync (with backup)
backup_if_exists "$CFG_HOME/hypr/hypridle.conf"
run "install -Dm644 \"$ROOT/packaging/arch/configs/hypridle.conf\" \"$CFG_HOME/hypr/hypridle.conf\""
backup_if_exists "$CFG_HOME/hypr/hyprlock.conf"
run "ln -sfn \"$GEN_HYPR/hyprlock.conf\" \"$CFG_HOME/hypr/hyprlock.conf\""

# Wire Hyprland 0.57+ Lua entry non-destructively
HYPR_LUA="$CFG_HOME/hypr/hyprland.lua"
if [[ ! -f "$HYPR_LUA" ]]; then
  info "Creating clean Hyprland 0.57+ Lua entrypoint at $HYPR_LUA"
  if [[ "$DRY_RUN" -eq 0 ]]; then
    cat > "$HYPR_LUA" <<EOF
-- DalyShell Hyprland 0.57+ Lua Session Entrypoint
hl.monitor({ output = "", mode = "preferred", position = "auto", scale = "auto" })

-- NVIDIA RTX 3060 Ti Wayland tuning (safe to keep or remove)
$( [[ "$HAS_NVIDIA" -eq 1 ]] && echo 'dofile(os.getenv("HOME") .. "/.config/dalyshell/generated/hypr/nvidia-rtx3060ti.lua")' || echo '-- dofile(os.getenv("HOME") .. "/.config/dalyshell/generated/hypr/nvidia-rtx3060ti.lua")' )

-- DalyShell live appearance, springs, layouts, blur & keybinds
dofile(os.getenv("HOME") .. "/.config/dalyshell/generated/hypr/dalyshell.lua")

-- Autostart DalyShell ecosystem (ONE unified GPU process for Bar + all 11 overlays!)
hl.on("hyprland.start", function()
  hl.exec_cmd("swww-daemon")
  hl.exec_cmd("hypridle")
  hl.exec_cmd("/usr/lib/polkit-kde-authentication-agent-1")
  hl.exec_cmd("dalyshell-core")
  hl.exec_cmd("daly-shell")
  -- Launch first-run welcome wizard automatically if not yet completed
  hl.exec_cmd("bash -c 'grep -q \"welcome_completed = true\" ~/.config/dalyshell/config.toml 2>/dev/null || daly-welcome'")
end)
EOF
  fi
else
  backup_if_exists "$HYPR_LUA"
  if [[ "$DRY_RUN" -eq 0 ]] && ! grep -q "dalyshell/generated/hypr/dalyshell.lua" "$HYPR_LUA"; then
    cat >> "$HYPR_LUA" <<'EOF'

-- Added by DalyShell installer:
dofile(os.getenv("HOME") .. "/.config/dalyshell/generated/hypr/dalyshell.lua")
EOF
    info "Appended DalyShell drop-in loader to existing $HYPR_LUA"
  fi
fi

# ------------------------------------------------------------------------------
# 5. Install Minimal Flat Dark SDDM Login Theme
# ------------------------------------------------------------------------------
if [[ "$SKIP_SDDM" -eq 0 ]]; then
  log "Step 5/6 — Installing Minimalist DalyShell SDDM Login Screen"
  run "sudo mkdir -p /usr/share/sddm/themes/dalyshell /etc/sddm.conf.d"
  run "sudo cp -a \"$ROOT/packaging/arch/sddm/dalyshell/\"* /usr/share/sddm/themes/dalyshell/"
  run "printf '[Theme]\nCurrent=dalyshell\n' | sudo tee /etc/sddm.conf.d/dalyshell.conf >/dev/null"
  run "sudo systemctl enable sddm.service"
else
  log "Step 5/6 — Skipping SDDM (--no-sddm)"
fi

# ------------------------------------------------------------------------------
# 6. Enable Core System Services
# ------------------------------------------------------------------------------
log "Step 6/6 — Enabling Network, Bluetooth, Power Profiles, Flathub & PipeWire Services"
run "sudo systemctl enable --now NetworkManager.service || true"
run "sudo systemctl enable --now bluetooth.service || true"
run "sudo systemctl enable --now power-profiles-daemon.service || true"
run "systemctl --user enable --now pipewire.service pipewire-pulse.service wireplumber.service || true"
if command -v flatpak >/dev/null 2>&1 || [[ "$DRY_RUN" -eq 1 ]]; then
  run "flatpak remote-add --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo || true"
fi

log "Installation Complete!"
cat <<'SUMMARY'
Next steps on your Arch Linux + RTX 3060 Ti PC:
  1. Reboot so `nvidia-open-dkms` + `nvidia_drm.modeset=1 fbdev=1` + SDDM take effect.
  2. At the DalyShell SDDM screen, select "Hyprland" and log in (`daly-welcome` opens on first boot!).
  3. Key shortcuts ready out of the box:
       Super + Space        -> DalyLauncher (:emoji, icon:, unit/color converter, uuid, pass)
       Super + C            -> DalyControl Pro (PipeWire Mixer, Wi-Fi/BT drawers, Game Mode, VPN, Caffeine)
       Super + N            -> DalyNotify (Notification Center + Smart Auto-DND)
       Super + Tab          -> DalyOverview (Workspaces & Windows)
       Super + Escape       -> DalyPower (Lock / Sleep / Reboot / Shutdown)
       Super + Shift + V    -> DalyClip (Clipboard History)
       Super + Shift + S    -> DalyShot (Area/Window/Screen, OCR Copy Text, Annotator & Record)
       Super + Shift + C    -> DalyColor (Pixel Color Picker)
       Super + Shift + P    -> DalyPkg (Visual Arch + AUR + Flatpak Package Manager)
       Super + W            -> DalyPaper (Bottom Wallpaper Strip, Live Video & Day/Night Schedule)
       Super + M            -> DalyMon (CPU / RTX 3060 Ti GPU / RAM / Processes)
       Super + `            -> Smart Scratchpad (Toggle floating quick workspace)
       Super + ,            -> DalySettings (Split Islands, Bar Order, Display, .dalyshell Backup)
       Super + LMB / RMB    -> Move / Resize Floating Windows
  4. Optional AUR live video wallpapers: `paru -S mpvpaper` (or install from DalyPkg -> Discover).
SUMMARY
