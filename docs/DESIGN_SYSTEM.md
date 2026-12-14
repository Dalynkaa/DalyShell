# DalyShell Design System — Flat Minimalism

> **Design Identity:** Flat Dark Minimalism (inspired by Linear, Raycast, Vercel, Noctalia, minimal Waybar).
> **Core Invariant:** Every surface is flat, matte, calm, and legible through tonal luminance steps, typography weight, and whitespace — NEVER through 3D volume, glossy bevels, heavy borders, or neon accents.

---

## 1. Strict Visual Rules (Living Design Log — Apply Across ALL Modules)

1. **Strictly Flat Surfaces — NO 3D Volume or Gloss**
   - **Never** use top-to-bottom 3D light gradients (`linear_gradient`) on panels, cards, pills, or app icon tiles.
   - **Never** add white specular top bevels (`inset` bright top highlight, `border_t_1` catch-lights) or embossed 3D keycap drop shadows.
   - **Never** use glossy multi-colored gradient app badges.
   - Depth comes strictly from **flat matte tonal steps** (`canvas -> surface -> elevated`) and **one soft matte ambient shadow** on floating overlays.

2. **No Border Spam & No Divider Line Spam**
   - **No** `border_1()` outlines around bar items, notification cards, pills, icon tiles, keycaps, or nested cards.
   - **No** horizontal `<hr>` divider lines (`Divider::horizontal()`) or vertical `|` pipe separators inside bars or floating panels.
   - Separate sections via **negative space (`gap`)** and **subtle flat tonal surface shifts** (e.g. `#15161C` header above `#121318` body above `#0E0F14` footer).

3. **Monochrome Neutral Chrome**
   - Shell chrome (`DalyBar`, `DalyLauncher`, `DalyNotify`, `DalyControl`, `DalyOSD`) stays calm monochrome neutral (`#F0F1F4` / `#8E93A0` / `#5C616E`).
   - **No** cliché purple glows, rainbow pastel icon walls, or glowing debug status dots.
   - Configurable accent color is used sparingly in settings/controls (toggles, sliders, active emphasis) and never forced onto the entire chrome.

4. **Unified Typography & Tight Architectural Radii**
   - Use **one unified UI font (`Inter`)** for text, dates, clocks, and labels (never mix wide monospace clocks directly next to sans-serif dates).
   - Reserve `JetBrains Mono` strictly for numeric technical readouts, code, or hex values.
   - **Architectural Radii (never puffy iOS pillows):**
     - `0px`: edge-to-edge bar
     - `4px`: flat keycaps, micro-badges
     - `6px`: icon tiles, workspace pills, compact controls, scope buttons
     - `8px`: list rows, buttons, input fields
     - `10px`: floating notification cards, quick settings tiles
     - `12px`: floating modal overlays (`DalyLauncher`, `DalyControl`, `DalyOSD`)

5. **Zero Artificial / Developer Chrome**
   - Never leave empty floating panels hanging on desktop (`daly-notify` starts hidden with 0 windows; toasts appear for 5s and remove their Wayland surface completely).
   - Never add developer-documentation footers (`"Auto-dismiss after 5s"`), fake macOS titlebars on Wayland (`overlay_top_inset() == 0.0` on Linux), or repetitive right-column text spam (`"Command"` × 7).
   - Notification cards keep clean glanceable hierarchy (no permanent `×` icon cluttering every card).

6. **Cross-Module Propagation Rule**
   - Whenever a visual principle is refined here, **immediately propagate it** into shared helpers in `crates/widgets` and back into all previously built modules (`DalyBar`, `DalyLauncher`, `DalyNotify`, etc.) so the entire shell remains 100% visually unified.

7. **Tiling-First Responsive Layout**
   - Hyprland / Sway users regularly tile apps side-by-side (`500–640px` wide) or quarter-screen (`420px`).
   - Every desktop application (`DalySettings`, `DalyKeys`, `DalyPaper`, `DalyOverview`) MUST adapt cleanly to `window.viewport_size().width`:
     - Wide (`>= 860px`): full sidebar (`224px`), spacious horizontal padding (`32px`).
     - Medium (`640–860px`): compact sidebar (`184px`), medium padding (`20px`).
     - Narrow tiled (`< 640px`): compact icon-rail sidebar (`52px`), tight padding (`14–16px`).
   - Every row (`SettingRow`) and header toolbar MUST use `.min_w_0()`, `.flex_wrap()`, and `.flex_shrink_0()` on controls so buttons, badges, sliders, and toggles **never** clip off the right edge.

8. **Single Source of Truth (Zero Duplicated Controls)**
   - Never duplicate editing controls across multiple apps.
   - `DalySettings` is the sole home for Appearance, Theme/Effects, Animations, Window Management, Display, Sound, Network, Bluetooth, Panels, Notifications, Startup, Performance, and Extensions (no separate `DalyStudio`).
   - `DalyKeys` is the sole home for creating, toggling, rebinding, profiling, and resolving conflicts on keyboard shortcuts (`DalySettings -> Keyboard Shortcuts` shows only a read-only summary + `Open DalyKeys` hand-off).

---

## 2. Color Token Ladder

### Flat Dark (Default)
- **Flat Matte Surfaces (with `0.92–0.95` alpha for subtle Hyprland compositor blur):**
  - `surface.base` (cards, notifications, modal body): `#131419`
  - `surface.header` (search bar, subtle lifted zone): `#171920`
  - `surface.footer` (quiet recessed footer): `#0F1015`
  - `surface.bar` (32px top bar): `#0D0E12` (alpha `0.90`)
  - `surface.hover`: `rgba(255, 255, 255, 0.045)`
  - `surface.selected`: `rgba(255, 255, 255, 0.085)`
  - `surface.pill`: `rgba(255, 255, 255, 0.065)`
  - `surface.pill_active`: `rgba(255, 255, 255, 0.13)`
- **Text Hierarchy:**
  - `text.primary`: `#F0F1F4`
  - `text.secondary`: `#8E93A0`
  - `text.muted`: `#5C616E`

### Flat Light
- `surface.base`: `#F8F9FB` (alpha `0.95`)
- `surface.header`: `#FFFFFF` (alpha `0.96`)
- `surface.footer`: `#EFF1F5` (alpha `0.96`)
- `surface.bar`: `#F4F5F8` (alpha `0.92`)
- `surface.hover`: `rgba(0, 0, 0, 0.035)`
- `surface.selected`: `rgba(0, 0, 0, 0.065)`
- `text.primary`: `#121419`
- `text.secondary`: `#555B6A`
- `text.muted`: `#8A90A0`

---

## 3. Spacing, Alignment & Shadow Scale
- **Spacing (`4px` grid):** `4, 6, 8, 10, 12, 14, 16, 20, 24px`
- **Bar Geometry:** `32px` height, `22px` inner controls (`5px` top/bottom margin), 3-column `flex_1 | auto | flex_1` so center clock is mathematically centered.
- **Anchored Overlay Margins (`wlr-layer-shell`):** Because `DalyBar` reserves `exclusive_zone`, anchored top-right overlays (`DalyControl`, `DalyNotify` toasts & center) use `layer_margin = (0, 0, 0, 0)` and exact symmetric **`12px` top × `12px` right** visual inset from the bar and screen edge (never double-count `bar_height`).
- **Floating Overlay Shadow (Flat Ambient Only — zero inset bevels):**
  - Primary elevation: `0 12px 30px -8px rgba(0, 0, 0, 0.45)` + `0 2px 8px 0 rgba(0, 0, 0, 0.25)`
- **Icons:** Lucide monochrome SVG (`1.5px` stroke, `12 / 13.5 / 15 / 16px`), plus full-color raster `.png` icons from Freedesktop `.desktop` / SNI tray items.
- **Shaders & Compositor Effects:** Subtle optional Hyprland Kawase blur (`dalyshell.lua`) and WGSL shaders (`assets/shaders/*.wgsl`) live strictly in the compositor / `Expressive` profile — never baked as 3D glossy bevels into flat UI widgets.

---

## 4. Motion & Spring Choreography (macOS-Grade Fluidity)

Flat visual simplicity pairs with **tactile, physically grounded macOS-grade spring motion**. Every shell surface and interactive indicator moves with damped harmonic spring physics (`crates/animation::SpringState`, 240Hz sub-stepping, zero-idle settling → 0% CPU when resting), synchronized with Hyprland 0.57 native compositor springs (`hl.curve(..., { type = "spring" })`).

### Spring Curve Vocabulary (`daly_animation::SpringParams`)
- **`snappy()`** (`stiffness: 520, damping: 36` · ~110ms): sliding active workspace capsule, sliding scope switcher pill, keyboard row selection glide, toggles, unread dot pop-in.
- **`macos_sheet()`** (`stiffness: 360, damping: 34` · ~165ms, critically damped): Spotlight/Launcher entrance, Notification Center / Control Center drawer reveal, Details inspector expand/collapse.
- **`dismiss()`** (`stiffness: 620, damping: 42` · ~90ms): crisp, non-sluggish fade & glide-out when pressing `Esc`, clicking a toast, or auto-dismissing notifications before closing the Wayland layer surface.
- **`gentle()`** (`stiffness: 220, damping: 26` · ~230ms): Overview and large layout transitions.
- **Respects User Profile:** `Minimal` / `animations.enabled = false` snaps instantaneously with zero latency; `Balanced` uses critically damped curves; `speed_multiplier` scales every GPUI spring and Hyprland animation speed proportionally.

### Per-Module Motion Contract (Apply Across ALL Modules)
1. **`DalyBar`:** Active workspace flat capsule smoothly glides horizontally across workspace pills (`snappy()`); media track / active window text softly rises & crossfades (`4px -> 0`); notification unread indicator dot smoothly pops in/out.
2. **`DalyLauncher`:** Opens with subtle downward sheet glide (`-10px -> 0`) + fade (`macos_sheet()`); closes cleanly with upward lift + fade (`dismiss()`); `↑ / ↓` glides a single flat selection pill across list rows (`snappy()`); scope switcher glides its active tile horizontally (`snappy()`); `Tab` inspector drawer smoothly expands/collapses (`0px <-> 228px`).
3. **`DalyNotify`:** Each toast enters individually with staggered right-to-left slide (`24px -> 0`) + fade (`snappy()`) and exits cleanly back to the right (`dismiss()`) on click or after 5s before removing the Wayland surface; Notification Center slides in from the right edge with subtle per-card stagger (`macos_sheet()`) and glides back out on `Esc` / toggle.
4. **`DalyControl` / `DalySettings` / `DalyOSD` / `DalyOverview`:** Every upcoming surface implements the exact same entrance/exit sheet spring, sliding segmented indicators, and smooth toggle/slider springs.
5. **Hyprland Compositor (`dalyshell.lua` / `appearance.conf`):** Matches GPUI springs with Hyprland native `spring` curves for windows (`popin 90%`), smooth horizontal `slide` for workspaces, and crisp `fade` for layer surfaces.
6. **DalyPaper Quick Dock & Expandable Gallery:** Opens by default as a wide bottom-anchored `wlr-layer-shell` horizontal carousel (`ShellSurfaceSpec::paper_dock`, `1188×296`, `Anchor::BOTTOM`, `SpringParams::macos_sheet`) displaying 3 full-bleed 16:9 wallpaper cards with live debounced `←` / `→` keyboard switching, directional `SpringParams::snappy` feedback, clickable 5-swatch palette dots, clean Title-Case names, and a 1-click **`Expand` (`E`)** transition into the full `DalyPaper` gallery (`--full`). Opening the dock automatically enters a non-destructive **Wallpaper Preview Stage** (`IpcRequest::SetWallpaperStage`, hidden from `DalyBar`) so open windows never obstruct the live desktop wallpaper while browsing, and restores the exact previous workspace on close.
7. **Exclusive Transient Overlays & Razor-Thin Structural Hairlines:** All transient floating overlays (`DalyLauncher`, `DalyControl`, `DalyNotify`, `DalyOverview`, `DalyPower`, `DalyClip`, `DalyShot`, `DalyColor`, `DalyMedia`, `DalyPaper` dock) are mutually exclusive via `dalyshell-core` (opening one dismisses any other open overlay so popovers never overlap), framed by a single subtle outer hairline (`flat_overlay_hairline_themed`, `rgba(255,255,255,0.08)` dark / `rgba(0,0,0,0.085)` light). Inside `DalySettings` & `DalyKeys`, `SettingsGroup` cards, `SegmentedControl` tracks, secondary buttons, and split sidebars use ultra-subtle `1px` architectural hairlines (`rgba(255,255,255,0.055–0.085)` dark) for macOS Sequoia / Linear legibility without loud borders or 3D bevels.
8. **Human-First Copy & Tactile Controls:** Zero developer jargon (`Live /proc/stat delta`, pixel dimensions, layout names repeated 5×) in user-facing surfaces; tactile full-capsule draggable sliders in `DalyControl`; 2-step confirmation for destructive `Reboot` / `Shutdown` actions in `DalyPower`; curated `.desktop` filtering in `DalyLauncher`.
9. **Multi-Monitor Primary Lock & Login Discipline (`DalyLock` & SDDM):** On multi-monitor systems, secondary screens display **only** the calm blurred/dimmed wallpaper backdrop; the clock, date, user label, password capsule, layout badge, and power controls appear **exclusively on the Primary display** (`config.display.preferred_monitor` for `hyprlock.conf`, `primaryScreen` context property for SDDM `Main.qml`). Users can reassign Primary display in 1 click inside `DalySettings → Display`.
