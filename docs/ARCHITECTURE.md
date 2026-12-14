# DalyShell Architecture

## 1. Process Topology
DalyShell splits responsibilities into a central coordinator (`dalyshell-core`) and independent GPUI processes:

- **`dalyshell-core`**: Owns `DalyConfig` (`$XDG_CONFIG_HOME/dalyshell/config.toml`) with live file watching, Hyprland IPC (`socket1`/`socket2`), `ExtensionRegistry`, system service polling/subscriptions, drop-in Hyprland config generation, and the Unix domain socket IPC server (`$XDG_RUNTIME_DIR/dalyshell/core.sock`).
- **Shell LayerSurfaces (Wayland `wlr-layer-shell`)**:
  - `daly-bar` (`Layer::Top`, `exclusive_zone: 30`, namespace `dalyshell-bar`)
  - `daly-launcher` (`Layer::Overlay`, `KeyboardInteractivity::Exclusive`, `--standby` resident option)
  - `daly-control` (`Layer::Overlay`, `TOP | RIGHT`)
  - `daly-notify` (`Layer::Overlay`, `TOP | RIGHT`)
  - `daly-osd` (`Layer::Overlay`, `BOTTOM`, `--standby`)
  - `daly-overview` (`Layer::Overlay`, fullscreen)
- **Desktop Applications (Normal Windows)**:
  - `daly-settings` (16 categories, appearance/effects/tiling/system settings, immediate live config sync)
  - `daly-keys` (standalone keyboard shortcut & profile manager, visual Hyprland builder, conflict detection)

## 2. Hyprland Integration Safety
DalyShell **never** overwrites `~/.config/hypr/hyprland.lua` or `~/.config/hypr/hyprland.conf`. Instead, `HyprlandConfigGenerator` writes both Hyprland 0.57+ Lua and legacy `.conf` drop-in files under `~/.config/dalyshell/generated/hypr/`:
- `dalyshell.lua` (complete Hyprland >= 0.57 Lua drop-in: `hl.config`, `hl.workspace_rule`, `hl.layer_rule`, `hl.bind`)
- `dalyshell.conf` + `appearance.conf` / `layouts.conf` / `layers.conf` / `keybinds.conf` (for Hyprland < 0.57)

Users opt in with a single `dofile(os.getenv("HOME") .. "/.config/dalyshell/generated/hypr/dalyshell.lua")` line in `hyprland.lua` (or `source = ~/.config/dalyshell/generated/hypr/dalyshell.conf` on legacy Hyprland).

## 3. Custom Rendering & WGSL Seam
Upstream `gpui 0.3.0` + `gpui_renderer_wgpu 0.3.0` powers all standard quads, shadows, paths, and glyph atlases. `crates/renderer` manages visual profiles, validates bundled WGSL shaders (`assets/shaders/*.wgsl`) via `naga`, and exposes `CustomRenderPipeline` — engineered to attach cleanly to `gpui_renderer_wgpu`'s `PrimitiveBatch::Surfaces` slot (see [GPUI_WGPU_PATCH.md](GPUI_WGPU_PATCH.md)).
