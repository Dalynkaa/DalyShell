# DalyShell Curated Arch Linux Ecosystem

Every utility below is pre-configured and automatically themed by `install.sh` + `DalyPaper` to match DalyShell's **Flat Dark Minimalism** (`#131419` matte surfaces, `Inter` UI typeface, `JetBrains Mono`, dynamic accent sync, zero neon clutter).

| Category | Primary Utility | Alternative / Companion | Theme Sync |
|---|---|---|---|
| **Compositor** | `hyprland` | `xdg-desktop-portal-hyprland` | Live via `dalyshell.lua` + `hyprctl` |
| **Login Screen (DM)** | `sddm` | Custom `dalyshell` QML theme | `/usr/share/sddm/themes/dalyshell` |
| **Lockscreen & Idle** | `hyprlock` + `hypridle` | — | Live via **DalyLock Sync** (`generated/hypr/hyprlock.conf`) |
| **Terminal** | `kitty` | `alacritty` | Live via `generated/themes/kitty.conf` (`SIGUSR1` hot-reload) & `alacritty.toml` |
| **Shell & Prompt** | `zsh` + `starship` | `bash` (`eza`, `bat`, `zoxide`, `fzf`, `fastfetch`) | Live accent-synced `generated/themes/starship.toml` + `daly-shell.zsh` |
| **File Manager (GUI)** | `nautilus` | `adw-gtk-theme` (dark) | Live via `generated/themes/gtk-colors.css` |
| **File Manager (TUI)** | `yazi` | `fd`, `ripgrep`, `fzf` | Live via `generated/themes/yazi-theme.toml` |
| **Wallpaper Daemon** | `swww` | `hyprpaper` / `swaybg` | Driven live by `DalyPaper` (`daly-paper`) |
| **Screenshots & Video** | `grim` + `slurp` + `wf-recorder` | `wl-clipboard` | Driven by `DalyShot` (`daly-shot`) + inline `DalyBar` `REC` |
| **Color Picker** | `hyprpicker` | — | Driven by `DalyColor` (`daly-color`) |
| **Clipboard History** | `wl-clipboard` | — | Native ring buffer in `dalyshell-core` + `DalyClip` |
| **System Monitor** | `daly-mon` | `nvidia-smi` (RTX 3060 Ti) | Native GPUI app (`DalyMon`) |
| **Audio & Media** | `pipewire` + `wireplumber` + `playerctl` | `DalyWave` IPC extension | Native `DalyBar` + `DalyMedia` + `DalyControl` + `DalySettings` |
| **Night Light** | `hyprsunset` | `wlsunset` | Driven by `DalyControl` & `DalySettings -> Display` |
| **NVIDIA RTX 3060 Ti** | `nvidia-open` / `nvidia-open-dkms` | `nvidia-utils`, `egl-wayland`, `libva-nvidia-driver` | `nvidia_drm.modeset=1 fbdev=1` + Wayland env drop-in |
| **Fonts & Icons** | `inter-font`, `ttf-jetbrains-mono-nerd`, `noto-fonts-emoji` | `breeze-icons` | Global fontconfig + GPUI |

## Built-in DalyShell Binaries

- **Core Daemon & CLI**: `dalyshell-core`, `dalyshell-ctl`
- **Wayland Layer-Shell Overlays**:
  - `daly-bar` — Minimal top/bottom panel with inline live `REC` indicator & clickable `DalyMedia` pill
  - `daly-launcher` — Keyboard command palette (`:emoji`, `icon:`, unit/color converters, `uuid`, `pass`, calculator, files, windows, `DalyWave`)
  - `daly-control` — Quick settings popover (Wi-Fi, Bluetooth, DND, Night Light, Audio, Brightness, Media)
  - `daly-media` — Compact floating media & `DalyWave` popover triggered from `DalyBar`
  - `daly-notify` — Resident Freedesktop notification daemon, toasts & notification center
  - `daly-osd` — Minimalist bottom pill OSD
  - `daly-overview` — Spatial workspace & window overview
  - `daly-power` — Flat session & power menu (`Lock / Sleep / Logout / Reboot / Shutdown`)
  - `daly-clip` — Clipboard history & pinned snippets manager
  - `daly-shot` — Bottom screenshot & MP4 screen recording HUD
  - `daly-color` — Pixel color picker & HEX/RGB/HSL/OKLCH palette popover
- **Desktop Applications**:
  - `daly-settings` — 16-category system & shell settings (incl. visual Multi-Monitor Arrangement & Open Window Rule Inspector)
  - `daly-keys` — Dedicated shortcut manager with profiles & zero-typing visual Hyprland action builder
  - `daly-paper` — Wallpaper gallery with local folders, Wallhaven online search, palette extraction & full ecosystem theme sync
  - `daly-mon` — Real-time CPU / NVIDIA GPU / RAM / Network sparklines & process manager
