# DalyShell

A modern, GPU-accelerated desktop shell ecosystem for Arch Linux + Wayland + Hyprland, built in Rust with **GPUI**.

DalyShell follows a **Swiss Precision · Minimal Dark / Soft Glass** design system: clean `1px` hairline borders, disciplined typography (`Inter` / `JetBrains Mono`), keyboard-first interaction, modular independent processes coordinated by `dalyshell-core`, and an open IPC Extension Protocol for first-party apps (such as **DalyWave**) and third-party tools.

## Components

### Core Libraries (`crates/`)
- `daly-config` (`crates/config`) — Centralized TOML configuration, XDG paths, atomic persistence, live reload.
- `daly-theme` (`crates/theme`) — Minimal Dark / Minimal Light tokens, dynamic accent derivation, WCAG AA checks.
- `daly-animation` (`crates/animation`) — Frame-rate-independent spring physics and easing with idle settling.
- `daly-extensions` (`crates/extensions`) — Open Extension Protocol v1 types, permissions, demand-gated streams, registry.
- `daly-ipc` (`crates/ipc`) — Async length-prefixed Unix domain socket IPC + broadcast event stream.
- `daly-renderer` (`crates/renderer`) — Visual profiles, WGSL shader registry & `naga` validation, custom render pass seam.
- `daly-wayland` (`crates/wayland`) — `ShellSurfaceSpec` mapping to `gpui` Wayland `wlr-layer-shell` on Linux and preview windows on macOS.
- `daly-hyprland` (`crates/hyprland`) — Hyprland IPC (`socket1`/`socket2`), layout engine models, safe drop-in config generator.
- `daly-system` (`crates/system`) — Linux system integrations (D-Bus, PipeWire, MPRIS2, Notifications, `.desktop` scanner, math evaluator).
- `daly-core` (`crates/core`) — Central `dalyshell-core` daemon coordinating state, config, Hyprland, and extensions.
- `daly-widgets` (`crates/widgets`) — Shared Swiss Precision GPUI widget library.

### Shell Surfaces (`shell/`) & Desktop Apps (`apps/`)
- `daly-shell` — Unified single-process GPUI daemon hosting `DalyBar` + all 11 Wayland layer-shell overlays in one shared GPU context.
- `daly-bar` — Minimal top/bottom panel (`Edge-to-Edge`, `Floating`, and `Split Islands` modes, adaptive contrast, live `EN/RU`, zero logo/dock clutter).
- `daly-launcher` — Fast `640px` command palette (apps + Flatpak + AppImage + RU/EN layout fuzzy matching, shell, math, files, emoji/glyphs, `DalyPkg` store fallback).
- `daly-control` — Quick Settings popover (PipeWire per-app mixer, Wi-Fi/Bluetooth drawers, Game/Awake/VPN/Power profiles, brightness, night light, DND).
- `daly-media` — Compact MPRIS2 / `DalyWave` media popover with interactive scrub bar, output switcher, and Up Next.
- `daly-notify` — Freedesktop notification center, toast stack, grouping, DND.
- `daly-osd` — Compact bottom pill OSD.
- `daly-overview` — Workspace & window spatial overview with keyboard navigation.
- `daly-power`, `daly-clip`, `daly-shot` (with OCR & built-in flat annotator), `daly-color` — Integrated Wayland power menu, clipboard history, screenshot/recording HUD, and color picker.
- `daly-pkg` — Visual App Store & native in-app package manager for Arch (`pacman`), AUR (`paru`/`yay`), and Flathub (`flatpak`) with live Flathub API v2 icons & screenshots.
- `daly-paper` — Wallpaper dock & full manager with local folders, Wallhaven search, live video (`mpvpaper`), Day/Night schedule, and automatic theme palette extraction.
- `daly-settings` — Full 16-category live settings application (appearance, tiling, effects, visual display layout, sound, network, bluetooth, panels, `.dalyshell` backup/restore).
- `daly-keys` — Dedicated keyboard shortcut & profile manager with visual Hyprland action builder, conflict detection, and live sync.
- `daly-mon` — Live CPU / RAM / NVIDIA GPU / Network system monitor & process manager.
- `daly-welcome` — 3-step first-run setup wizard.
- `dalyshell-showcase` — Design system workbench & live `DalyBar` preview.
- `daly-ext-demo` — Reference external extension client (demonstrating `DalyWave`-style integration).

## Arch Linux Installation

```bash
git clone https://github.com/Dalynkaa/DalyShell.git
cd DalyShell
bash install.sh
```

See [docs/BUILD_ARCH.md](docs/BUILD_ARCH.md) for manual build steps and dependencies, [docs/ECOSYSTEM_APPS.md](docs/ECOSYSTEM_APPS.md) for the companion app suite, and [docs/EXTENSIONS_PROTOCOL.md](docs/EXTENSIONS_PROTOCOL.md) for integrating external apps.

```bash
# Run workspace tests
cargo test --workspace

# Start central daemon + Design System Workbench (macOS or Linux)
cargo run -p dalyshell-core &
cargo run -p dalyshell-showcase
```
