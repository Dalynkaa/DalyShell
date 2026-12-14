use daly_animation::{FrameClock, SpringParams, SpringState};
use daly_config::{ConfigStore, KeybindAction, ThemeMode};
use daly_ipc::{IpcEvent, IpcRequest, ShellSnapshot, ShellSurface};
use daly_system::{
    DesktopAppEntry, evaluate_math, format_math_result, fuzzy_score, launch_command,
    launch_desktop_app, resolve_desktop_icon, scan_applications, score_desktop_app, search_files,
};
use daly_theme::{ColorRgba, ThemeTokens};
use daly_wayland::{ShellSurfaceSpec, spawn_window};
use daly_widgets::icons::{Icon, IconName};
use daly_widgets::ipc_bridge::{BridgeMsg, CoreIpcBridge};
use daly_widgets::{
    flat_ambient_shadow_themed, flat_footer_bg, flat_header_bg, flat_overlay_hairline_themed,
    flat_surface_bg_themed, hsla, overlay_top_inset, set_theme, theme,
};
use gpui::prelude::FluentBuilder;
use gpui::{
    App, AppContext, Context, FocusHandle, Focusable, FontWeight, InteractiveElement, IntoElement,
    KeyDownEvent, ParentElement, QuitMode, Render, StatefulInteractiveElement, Styled, Window,
    WindowHandle, div, img, px,
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use tracing_subscriber::EnvFilter;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LauncherScope {
    All,
    Apps,
    Commands,
    Windows,
    Files,
}

impl LauncherScope {
    const ALL: [Self; 5] = [
        Self::All,
        Self::Apps,
        Self::Commands,
        Self::Windows,
        Self::Files,
    ];

    fn icon(self) -> IconName {
        match self {
            Self::All => IconName::Sparkles,
            Self::Apps => IconName::Grid,
            Self::Commands => IconName::Terminal,
            Self::Windows => IconName::Layers,
            Self::Files => IconName::Folder,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Apps => "Apps",
            Self::Commands => "Commands",
            Self::Windows => "Windows",
            Self::Files => "Files",
        }
    }

    fn index(self) -> usize {
        match self {
            Self::All => 0,
            Self::Apps => 1,
            Self::Commands => 2,
            Self::Windows => 3,
            Self::Files => 4,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum BuiltinAction {
    LaunchBin(&'static str),
    ToggleSurface(ShellSurface),
    ToggleNightLight,
    ToggleDoNotDisturb,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ResultKind {
    App {
        app_id: String,
        exec: String,
        terminal: bool,
        icon_path: Option<PathBuf>,
        fallback: IconName,
    },
    Builtin {
        action: BuiltinAction,
        icon: IconName,
    },
    Calculator {
        formatted: String,
    },
    ShellCommand {
        command: String,
    },
    File {
        path: PathBuf,
    },
    Window {
        address: String,
        workspace: String,
    },
    Extension {
        extension_id: String,
        item_id: String,
    },
}

#[derive(Debug, Clone)]
enum RightMeta {
    None,
    Text(String),
    Shortcut(Vec<String>),
    StatusPill { label: String, active: bool },
}

#[derive(Debug, Clone)]
struct LauncherEntry {
    section: &'static str,
    title: String,
    subtitle: String,
    right_meta: RightMeta,
    primary_action_verb: &'static str,
    footer_context: String,
    score: i32,
    preview_body: Option<String>,
    kind: ResultKind,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct LauncherHistory {
    usage: HashMap<String, u32>,
    recent_queries: Vec<String>,
}

impl LauncherHistory {
    fn path() -> Option<PathBuf> {
        ConfigStore::new()
            .ok()
            .map(|s| s.state_dir().join("launcher_history.json"))
    }

    fn load() -> Self {
        Self::path()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default()
    }

    fn record_use(&mut self, key: &str, query: &str) {
        *self.usage.entry(key.to_string()).or_insert(0) += 1;
        if !query.trim().is_empty() {
            self.recent_queries.retain(|q| q != query);
            self.recent_queries.insert(0, query.to_string());
            self.recent_queries.truncate(20);
        }
        if let Some(path) = Self::path() {
            if let Some(parent) = path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            if let Ok(json) = serde_json::to_string_pretty(self) {
                let _ = std::fs::write(path, json);
            }
        }
    }
}

struct LauncherView {
    focus_handle: FocusHandle,
    query: String,
    scope: LauncherScope,
    selected: usize,
    apps: Vec<DesktopAppEntry>,
    icon_cache: HashMap<String, PathBuf>,
    snapshot: ShellSnapshot,
    history: LauncherHistory,
    extension_items: Vec<daly_extensions::LauncherItem>,
    results: Vec<LauncherEntry>,
    show_preview: bool,
    bridge: CoreIpcBridge,
    standby_mode: bool,
    query_seq: u64,
    // macOS-grade fluid spring states (zero-idle settling)
    sheet_spring: SpringState,
    closing: bool,
    scope_spring: SpringState,
    selection_y_spring: SpringState,
    preview_spring: SpringState,
    clock: FrameClock,
}

impl Focusable for LauncherView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl LauncherView {
    fn new(
        cx: &mut Context<Self>,
        apps: Vec<DesktopAppEntry>,
        snapshot: ShellSnapshot,
        bridge: CoreIpcBridge,
        standby_mode: bool,
    ) -> Self {
        let mut icon_cache = HashMap::new();
        for app in &apps {
            if let Some(icon_name) = &app.icon
                && let Some(path) = resolve_desktop_icon(icon_name)
            {
                icon_cache.insert(app.id.clone(), path);
            }
        }
        let show_preview = snapshot.config.launcher.show_preview;
        let mut sheet_spring = SpringState::new(0.0, SpringParams::macos_sheet());
        sheet_spring.set_target(1.0);
        let preview_init = if show_preview { 1.0 } else { 0.0 };
        let mut view = Self {
            focus_handle: cx.focus_handle(),
            query: String::new(),
            scope: LauncherScope::All,
            selected: 0,
            apps,
            icon_cache,
            show_preview,
            snapshot,
            history: LauncherHistory::load(),
            extension_items: Vec::new(),
            results: Vec::new(),
            bridge,
            standby_mode,
            query_seq: 0,
            sheet_spring,
            closing: false,
            scope_spring: SpringState::new(0.0, SpringParams::snappy()),
            selection_y_spring: SpringState::new(0.0, SpringParams::snappy()),
            preview_spring: SpringState::new(preview_init, SpringParams::macos_sheet()),
            clock: FrameClock::new(),
        };
        view.recompute_results();
        let initial_y = view.row_y_offset(view.selected);
        view.selection_y_spring.set_target(initial_y);
        view.selection_y_spring.snap_to_target();
        view
    }

    fn row_y_offset(&self, target_idx: usize) -> f32 {
        const FIRST_HEADER_H: f32 = 24.0;
        const NEXT_HEADER_H: f32 = 32.0;
        const ROW_H: f32 = 46.0;
        const GAP: f32 = 2.0;
        let mut y = 0.0_f32;
        let mut last_section: Option<&'static str> = None;
        let mut has_prev = false;
        for (idx, entry) in self.results.iter().enumerate() {
            if last_section != Some(entry.section) {
                if has_prev {
                    y += GAP;
                }
                let h = if last_section.is_none() {
                    FIRST_HEADER_H
                } else {
                    NEXT_HEADER_H
                };
                y += h;
                last_section = Some(entry.section);
                has_prev = true;
            }
            if has_prev {
                y += GAP;
            }
            if idx == target_idx {
                return y;
            }
            y += ROW_H;
            has_prev = true;
        }
        0.0
    }

    fn sync_selection_spring(&mut self, snap: bool) {
        let y = self.row_y_offset(self.selected);
        self.selection_y_spring.set_target(y);
        if snap {
            self.selection_y_spring.snap_to_target();
        } else {
            self.clock.reset();
        }
    }

    fn set_scope(&mut self, scope: LauncherScope, cx: &mut Context<Self>) {
        self.scope = scope;
        self.selected = 0;
        self.recompute_results();
        self.scope_spring.set_target(scope.index() as f32);
        self.sync_selection_spring(true);
        self.clock.reset();
        cx.notify();
    }

    fn update_query(&mut self, next: String, cx: &mut Context<Self>) {
        self.query = next;
        self.selected = 0;
        self.recompute_results();
        self.scope_spring
            .set_target(self.effective_scope().index() as f32);
        self.sync_selection_spring(true);
        self.clock.reset();

        self.query_seq += 1;
        let seq = self.query_seq;
        let q = self.query.trim().to_string();
        if q.len() >= 2 && !self.snapshot.extensions.is_empty() {
            cx.spawn(async move |this, cx| {
                let items = cx
                    .background_executor()
                    .spawn(async move { CoreIpcBridge::query_launcher_extensions(q) })
                    .await;
                let _ = this.update(cx, |view, cx| {
                    if view.query_seq == seq {
                        view.extension_items = items;
                        view.recompute_results();
                        view.sync_selection_spring(true);
                        cx.notify();
                    }
                });
            })
            .detach();
        } else {
            self.extension_items.clear();
        }
        cx.notify();
    }

    fn surface_shortcut(&self, surface_name: &str) -> Option<Vec<String>> {
        self.snapshot
            .config
            .keybinds
            .entries
            .iter()
            .find(|e| {
                e.enabled
                    && matches!(
                        &e.action,
                        KeybindAction::DalyShellSurface { surface } if surface == surface_name
                    )
            })
            .map(|e| {
                let mut parts: Vec<String> = e
                    .modifiers
                    .iter()
                    .map(|m| match m.as_str() {
                        "SUPER" | "$mainMod" | "$dalyMod" => "⌘".to_string(),
                        "SHIFT" => "⇧".to_string(),
                        "CTRL" | "CONTROL" => "⌃".to_string(),
                        "ALT" => "⌥".to_string(),
                        other => other.to_string(),
                    })
                    .collect();
                parts.push(e.key.clone());
                parts
            })
    }

    fn builtin_entries(&self) -> Vec<LauncherEntry> {
        let nl_on = self.snapshot.config.display.night_light_enabled;
        let dnd_on = self.snapshot.config.notifications.do_not_disturb;
        let ctrl_keys = self.surface_shortcut("control");
        let ovr_keys = self.surface_shortcut("overview");

        vec![
            LauncherEntry {
                section: "Commands",
                title: "DalySettings".into(),
                subtitle: "Appearance, bar, displays & keybinds".into(),
                right_meta: RightMeta::None,
                primary_action_verb: "Open",
                footer_context: "DalySettings · Shell preferences".into(),
                score: 100,
                preview_body: Some("Open the full DalyShell settings application.".into()),
                kind: ResultKind::Builtin {
                    action: BuiltinAction::LaunchBin("daly-settings"),
                    icon: IconName::Settings,
                },
            },
            LauncherEntry {
                section: "Commands",
                title: "Quick Settings".into(),
                subtitle: "Wi-Fi, Bluetooth, audio & brightness".into(),
                right_meta: ctrl_keys
                    .map(RightMeta::Shortcut)
                    .unwrap_or(RightMeta::None),
                primary_action_verb: "Open",
                footer_context: "DalyControl · Quick toggles & media".into(),
                score: 99,
                preview_body: Some("Toggle the DalyControl quick settings overlay.".into()),
                kind: ResultKind::Builtin {
                    action: BuiltinAction::ToggleSurface(ShellSurface::Control),
                    icon: IconName::Sliders,
                },
            },
            LauncherEntry {
                section: "Commands",
                title: "Window Overview".into(),
                subtitle: "Workspaces & open windows".into(),
                right_meta: ovr_keys.map(RightMeta::Shortcut).unwrap_or(RightMeta::None),
                primary_action_verb: "Open",
                footer_context: "DalyOverview · Hyprland workspace map".into(),
                score: 98,
                preview_body: Some("Show all active Hyprland workspaces and open windows.".into()),
                kind: ResultKind::Builtin {
                    action: BuiltinAction::ToggleSurface(ShellSurface::Overview),
                    icon: IconName::Layers,
                },
            },
            LauncherEntry {
                section: "Commands",
                title: "DalyPaper".into(),
                subtitle: "Wallpapers, online Wallhaven search & theme sync".into(),
                right_meta: RightMeta::None,
                primary_action_verb: "Open",
                footer_context: "DalyPaper · Wallpaper & Theme Manager".into(),
                score: 97,
                preview_body: Some(
                    "Browse local folders or Wallhaven online and auto-sync Hyprland, hyprlock & terminals.".into(),
                ),
                kind: ResultKind::Builtin {
                    action: BuiltinAction::ToggleSurface(ShellSurface::Paper),
                    icon: IconName::Palette,
                },
            },
            LauncherEntry {
                section: "Commands",
                title: "DalyKeys".into(),
                subtitle: "Inspect & edit Hyprland shortcuts".into(),
                right_meta: RightMeta::None,
                primary_action_verb: "Open",
                footer_context: "DalyKeys · Shortcut manager".into(),
                score: 96,
                preview_body: Some("Edit and synchronize Hyprland Lua/conf keybindings.".into()),
                kind: ResultKind::Builtin {
                    action: BuiltinAction::LaunchBin("daly-keys"),
                    icon: IconName::Keyboard,
                },
            },
            LauncherEntry {
                section: "Commands",
                title: "DalyPkg".into(),
                subtitle: "Arch, AUR & Flatpak visual package manager".into(),
                right_meta: RightMeta::None,
                primary_action_verb: "Open",
                footer_context: "DalyPkg · Arch, AUR & Flatpak".into(),
                score: 96,
                preview_body: Some(
                    "Browse, search, install, remove and update Arch, AUR & Flatpak packages.".into(),
                ),
                kind: ResultKind::Builtin {
                    action: BuiltinAction::LaunchBin("daly-pkg"),
                    icon: IconName::Package,
                },
            },
            LauncherEntry {
                section: "Commands",
                title: "DalyMon".into(),
                subtitle: "CPU, NVIDIA GPU, RAM & process monitor".into(),
                right_meta: RightMeta::None,
                primary_action_verb: "Open",
                footer_context: "DalyMon · System Monitor".into(),
                score: 96,
                preview_body: Some("Inspect live CPU/GPU/RAM sparklines and manage processes.".into()),
                kind: ResultKind::Builtin {
                    action: BuiltinAction::LaunchBin("daly-mon"),
                    icon: IconName::Gauge,
                },
            },
            LauncherEntry {
                section: "Commands",
                title: "Clipboard History".into(),
                subtitle: "Search, pin & paste clipboard entries".into(),
                right_meta: RightMeta::None,
                primary_action_verb: "Open",
                footer_context: "DalyClip · Clipboard History".into(),
                score: 95,
                preview_body: Some("Browse recent text, links, and #HEX colors.".into()),
                kind: ResultKind::Builtin {
                    action: BuiltinAction::ToggleSurface(ShellSurface::Clip),
                    icon: IconName::Layers,
                },
            },
            LauncherEntry {
                section: "Commands",
                title: "Screenshot & Record".into(),
                subtitle: "Capture area, window, screen or MP4 video".into(),
                right_meta: RightMeta::None,
                primary_action_verb: "Open",
                footer_context: "DalyShot · Capture HUD".into(),
                score: 95,
                preview_body: Some("Open bottom screenshot & wf-recorder HUD.".into()),
                kind: ResultKind::Builtin {
                    action: BuiltinAction::ToggleSurface(ShellSurface::Shot),
                    icon: IconName::Monitor,
                },
            },
            LauncherEntry {
                section: "Commands",
                title: "Color Picker".into(),
                subtitle: "Sample screen pixels & copy HEX / RGB / OKLCH".into(),
                right_meta: RightMeta::None,
                primary_action_verb: "Open",
                footer_context: "DalyColor · Pixel Eyedropper".into(),
                score: 94,
                preview_body: Some("Pick any screen color with hyprpicker and apply as accent.".into()),
                kind: ResultKind::Builtin {
                    action: BuiltinAction::ToggleSurface(ShellSurface::Color),
                    icon: IconName::Palette,
                },
            },
            LauncherEntry {
                section: "Commands",
                title: "Power & Session".into(),
                subtitle: "Lock, sleep, logout, reboot or shutdown".into(),
                right_meta: RightMeta::None,
                primary_action_verb: "Open",
                footer_context: "DalyPower · Session Menu".into(),
                score: 94,
                preview_body: Some("Open minimalist session & power overlay.".into()),
                kind: ResultKind::Builtin {
                    action: BuiltinAction::ToggleSurface(ShellSurface::Power),
                    icon: IconName::Power,
                },
            },
            LauncherEntry {
                section: "Commands",
                title: "Night Light".into(),
                subtitle: "Warm color temperature filter".into(),
                right_meta: RightMeta::StatusPill {
                    label: if nl_on {
                        format!("{}K", self.snapshot.config.display.night_light_temp_kelvin)
                    } else {
                        "Off".into()
                    },
                    active: nl_on,
                },
                primary_action_verb: "Toggle",
                footer_context: "Display · Night Light".into(),
                score: 95,
                preview_body: Some("Toggle warm color temperature for late-night sessions.".into()),
                kind: ResultKind::Builtin {
                    action: BuiltinAction::ToggleNightLight,
                    icon: IconName::Moon,
                },
            },
            LauncherEntry {
                section: "Commands",
                title: "Do Not Disturb".into(),
                subtitle: "Silence desktop notification toasts".into(),
                right_meta: RightMeta::StatusPill {
                    label: if dnd_on { "On".into() } else { "Off".into() },
                    active: dnd_on,
                },
                primary_action_verb: "Toggle",
                footer_context: "Notifications · Do Not Disturb".into(),
                score: 94,
                preview_body: Some(
                    "Pause incoming notification popups while keeping history.".into(),
                ),
                kind: ResultKind::Builtin {
                    action: BuiltinAction::ToggleDoNotDisturb,
                    icon: IconName::Bell,
                },
            },
        ]
    }

    fn effective_scope(&self) -> LauncherScope {
        let q = self.query.trim();
        if q.starts_with('/') {
            LauncherScope::Files
        } else if q.starts_with('@') {
            LauncherScope::Windows
        } else {
            self.scope
        }
    }

    fn recompute_results(&mut self) {
        let q = self.query.trim();
        let eff_scope = self.effective_scope();
        let max = self.snapshot.config.launcher.max_results.max(12);
        let mut out = Vec::new();

        // 1. Explicit shell command mode (`>cmd`)
        if let Some(cmd) = q.strip_prefix('>') {
            let cmd = cmd.trim();
            if !cmd.is_empty() {
                out.push(LauncherEntry {
                    section: "Shell",
                    title: cmd.to_string(),
                    subtitle: "Run via sh -c".into(),
                    right_meta: RightMeta::Text("Shell".into()),
                    primary_action_verb: "Run",
                    footer_context: format!("$ {cmd}"),
                    score: 1000,
                    preview_body: Some(format!("$ {cmd}")),
                    kind: ResultKind::ShellCommand {
                        command: cmd.to_string(),
                    },
                });
            }
            self.results = out;
            self.selected = 0;
            return;
        }

        // 2. Superpowers: :emoji, icon:, #HEX color converter, unit converter, uuid/pass/unix
        if let Some(emoji_q) = q.strip_prefix(':') {
            const EMOJIS: &[(&str, &str)] = &[
                ("🔥", "fire hot lit"),
                ("✨", "sparkles magic star"),
                ("🚀", "rocket launch ship"),
                ("✅", "check done ok"),
                ("❌", "cross cancel x"),
                ("⚡", "bolt lightning fast"),
                ("💜", "purple heart love"),
                ("🖤", "black heart dark"),
                ("🌙", "moon night sleep"),
                ("☀️", "sun light day"),
                ("🎵", "music audio wave"),
                ("🔒", "lock security key"),
                ("💻", "laptop code dev"),
                ("📁", "folder files dir"),
                ("⚙️", "gear settings config"),
                ("⚠️", "warning alert caution"),
                ("🎯", "target goal focus"),
                ("👀", "eyes look review"),
                ("👍", "thumbsup ok yes"),
                ("🎉", "party celebrate tada"),
                ("📌", "pin bookmark"),
                ("🧠", "brain think smart"),
                ("🛠️", "tools build wrench"),
                ("🐧", "linux penguin arch"),
            ];
            let eq = emoji_q.trim().to_ascii_lowercase();
            for (sym, tags) in EMOJIS {
                if eq.is_empty() || tags.contains(&eq) {
                    out.push(LauncherEntry {
                        section: "Emoji",
                        title: format!("{sym}  {}", tags.split_whitespace().next().unwrap_or("")),
                        subtitle: (*tags).to_string(),
                        right_meta: RightMeta::Text("Copy".into()),
                        primary_action_verb: "Copy Emoji",
                        footer_context: format!("Emoji · {sym}"),
                        score: 980,
                        preview_body: Some(format!("Copy {sym} to clipboard ({tags})")),
                        kind: ResultKind::Calculator {
                            formatted: (*sym).to_string(),
                        },
                    });
                }
            }
            out.truncate(max);
            self.results = out;
            self.selected = 0;
            return;
        }

        if let Some(icon_q) = q.strip_prefix("icon:") {
            const GLYPHS: &[(&str, &str)] = &[
                ("󰣇", "arch linux distro"),
                ("", "rust cargo lang"),
                ("", "git branch repo"),
                ("", "terminal shell bash"),
                ("󰉋", "folder directory files"),
                ("󰖩", "wifi network signal"),
                ("󰂯", "bluetooth wireless"),
                ("󰕾", "volume audio sound"),
                ("󰌌", "keyboard shortcut keys"),
                ("󰸉", "wallpaper image picture"),
                ("󰍛", "cpu processor monitor"),
                ("→", "arrow right next"),
                ("←", "arrow left prev"),
                ("⌘", "command super meta"),
                ("⌥", "option alt mod"),
                ("✓", "check tick ok"),
            ];
            let iq = icon_q.trim().to_ascii_lowercase();
            for (glyph, tags) in GLYPHS {
                if iq.is_empty() || tags.contains(&iq) {
                    out.push(LauncherEntry {
                        section: "Icons",
                        title: format!("{glyph}  {}", tags.split_whitespace().next().unwrap_or("")),
                        subtitle: (*tags).to_string(),
                        right_meta: RightMeta::Text("Copy".into()),
                        primary_action_verb: "Copy Glyph",
                        footer_context: format!("Glyph · {glyph}"),
                        score: 980,
                        preview_body: Some(format!("Copy glyph {glyph} ({tags})")),
                        kind: ResultKind::Calculator {
                            formatted: (*glyph).to_string(),
                        },
                    });
                }
            }
            out.truncate(max);
            self.results = out;
            self.selected = 0;
            return;
        }

        // Instant generators (`uuid`, `pass` / `password`, `unix` / `now`)
        let q_low = q.to_ascii_lowercase();
        if q_low == "uuid" {
            let val = generate_uuid_v4();
            out.push(LauncherEntry {
                section: "Generator",
                title: val.clone(),
                subtitle: "Random UUID v4".into(),
                right_meta: RightMeta::Text("Copy".into()),
                primary_action_verb: "Copy UUID",
                footer_context: "Generator · UUID v4".into(),
                score: 990,
                preview_body: Some(format!("UUID v4: {val}")),
                kind: ResultKind::Calculator { formatted: val },
            });
        } else if q_low == "pass" || q_low == "password" {
            let val = generate_strong_password(20);
            out.push(LauncherEntry {
                section: "Generator",
                title: val.clone(),
                subtitle: "20-character strong password".into(),
                right_meta: RightMeta::Text("Copy".into()),
                primary_action_verb: "Copy Password",
                footer_context: "Generator · Secure Password".into(),
                score: 990,
                preview_body: Some(format!("Password: {val}")),
                kind: ResultKind::Calculator { formatted: val },
            });
        } else if q_low == "unix" || q_low == "timestamp" {
            let ts = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0)
                .to_string();
            out.push(LauncherEntry {
                section: "Generator",
                title: ts.clone(),
                subtitle: "Current Unix epoch timestamp (seconds)".into(),
                right_meta: RightMeta::Text("Copy".into()),
                primary_action_verb: "Copy Timestamp",
                footer_context: "Generator · Unix Epoch".into(),
                score: 990,
                preview_body: Some(format!("Unix timestamp: {ts}")),
                kind: ResultKind::Calculator { formatted: ts },
            });
        }

        // Color converter (`#RRGGBB` -> rgb(...) / hsl(...))
        if q.starts_with('#')
            && q.len() == 7
            && let Some(c) = ColorRgba::from_hex(q)
        {
            let rgb = format!(
                "rgb({}, {}, {})",
                (c.r * 255.0).round() as u8,
                (c.g * 255.0).round() as u8,
                (c.b * 255.0).round() as u8
            );
            out.push(LauncherEntry {
                section: "Color",
                title: rgb.clone(),
                subtitle: format!("Converted from {}", q.to_uppercase()),
                right_meta: RightMeta::Text("Copy".into()),
                primary_action_verb: "Copy RGB",
                footer_context: format!("Color · {}", q.to_uppercase()),
                score: 970,
                preview_body: Some(format!("HEX: {}\nRGB: {rgb}", q.to_uppercase())),
                kind: ResultKind::Calculator { formatted: rgb },
            });
        }

        // Unit converter (`24px to rem`, `100 km to mi`, `72 f to c`, `10 kg to lb`, `1024 mb to gb`)
        if let Some((converted, desc)) = evaluate_unit_conversion(&q_low) {
            out.push(LauncherEntry {
                section: "Convert",
                title: converted.clone(),
                subtitle: desc,
                right_meta: RightMeta::Text("Copy".into()),
                primary_action_verb: "Copy Result",
                footer_context: format!("Unit Converter · {converted}"),
                score: 965,
                preview_body: Some(format!("Converted: {converted}")),
                kind: ResultKind::Calculator {
                    formatted: converted,
                },
            });
        }

        // 2b. Calculator (`=expr` or arithmetic expression)
        if self.snapshot.config.launcher.enable_calculator
            && (q.starts_with('=')
                || q.chars()
                    .any(|c| matches!(c, '+' | '-' | '*' | '/' | '^' | '%')))
            && let Some(val) = evaluate_math(q)
        {
            let formatted = format_math_result(val);
            let expr = q.trim_start_matches('=').trim().to_string();
            out.push(LauncherEntry {
                section: "Calculator",
                title: formatted.clone(),
                subtitle: expr.clone(),
                right_meta: RightMeta::Text("Copy".into()),
                primary_action_verb: "Copy Result",
                footer_context: format!("{expr} = {formatted}"),
                score: 950,
                preview_body: Some(format!("Result: {formatted}\nExpression: {expr}")),
                kind: ResultKind::Calculator { formatted },
            });
        }

        // 3. Windows scope (`@query` or `Windows` tab)
        if eff_scope == LauncherScope::Windows {
            let win_q = q.strip_prefix('@').unwrap_or(q);
            for w in &self.snapshot.windows {
                let hay = format!("{} {}", w.class, w.title);
                if let Some(sc) = fuzzy_score(win_q, &hay) {
                    let title = if w.title.is_empty() {
                        w.class.clone()
                    } else {
                        w.title.clone()
                    };
                    out.push(LauncherEntry {
                        section: "Windows",
                        title,
                        subtitle: w.class.clone(),
                        right_meta: RightMeta::Text(format!("WS {}", w.workspace_name)),
                        primary_action_verb: "Focus",
                        footer_context: format!("{} · Workspace {}", w.class, w.workspace_name),
                        score: 700 + sc,
                        preview_body: Some(format!(
                            "Class: {}\nWorkspace: {}\nSize: {}×{}",
                            w.class, w.workspace_name, w.size.0, w.size.1
                        )),
                        kind: ResultKind::Window {
                            address: w.address.clone(),
                            workspace: w.workspace_name.clone(),
                        },
                    });
                }
            }
            out.truncate(max);
            self.results = out;
            self.selected = 0;
            return;
        }

        // 4. Files scope (`/query` or `Files` tab)
        if self.snapshot.config.launcher.enable_file_search && eff_scope == LauncherScope::Files {
            let file_q = q.strip_prefix('/').unwrap_or(q);
            let mut roots: Vec<PathBuf> = self
                .snapshot
                .config
                .extensions
                .project_roots
                .iter()
                .map(|r| expand_tilde(r))
                .collect();
            if let Ok(home) = std::env::var("HOME") {
                roots.push(PathBuf::from(home).join("Documents"));
            }
            for (path, sc) in search_files(file_q, &roots, max) {
                let title = path
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("File")
                    .to_string();
                let sub = path.to_string_lossy().to_string();
                out.push(LauncherEntry {
                    section: "Files",
                    title,
                    subtitle: sub.clone(),
                    right_meta: RightMeta::Text(
                        if path.is_dir() { "Folder" } else { "File" }.into(),
                    ),
                    primary_action_verb: "Open",
                    footer_context: sub.clone(),
                    score: 500 + sc,
                    preview_body: Some(format!("Path: {sub}")),
                    kind: ResultKind::File { path },
                });
            }
            out.truncate(max);
            self.results = out;
            self.selected = 0;
            return;
        }

        // 5. External extension results (DalyWave, etc.)
        if eff_scope == LauncherScope::All {
            for item in &self.extension_items {
                out.push(LauncherEntry {
                    section: "Extensions",
                    title: item.title.clone(),
                    subtitle: item.subtitle.clone(),
                    right_meta: RightMeta::Text(
                        item.badge.clone().unwrap_or_else(|| "Extension".into()),
                    ),
                    primary_action_verb: "Run",
                    footer_context: format!(
                        "{} · {}",
                        item.badge.as_deref().unwrap_or("Extension"),
                        item.title
                    ),
                    score: 400 + item.score,
                    preview_body: item.preview.as_ref().map(|p| {
                        let meta = p
                            .metadata
                            .iter()
                            .map(|(k, v)| format!("{k}: {v}"))
                            .collect::<Vec<_>>()
                            .join("\n");
                        format!("{}\n\n{}\n{}", p.heading, p.body, meta)
                    }),
                    kind: ResultKind::Extension {
                        extension_id: item.extension_id.clone(),
                        item_id: item.item_id.clone(),
                    },
                });
            }
        }

        // 6. Applications (multi-field weighted matching + Flatpak + RU↔EN layout tolerance)
        let mut app_entries = Vec::new();
        let mut has_strong_app_match = false;
        if matches!(eff_scope, LauncherScope::All | LauncherScope::Apps) {
            for app in &self.apps {
                if let Some(sc) = score_desktop_app(q, app) {
                    if sc >= 240 {
                        has_strong_app_match = true;
                    }
                    let boost = self.history.usage.get(&app.id).copied().unwrap_or(0) as i32 * 30;
                    let right_meta = if app.is_flatpak {
                        RightMeta::Text("Flatpak".into())
                    } else if app.terminal {
                        RightMeta::Text("Terminal".into())
                    } else {
                        RightMeta::None
                    };
                    let subtitle = if !app.comment.is_empty() {
                        app.comment.clone()
                    } else if !app.generic_name.is_empty() {
                        app.generic_name.clone()
                    } else {
                        app.exec.clone()
                    };
                    app_entries.push(LauncherEntry {
                        section: "Applications",
                        title: app.name.clone(),
                        subtitle,
                        right_meta,
                        primary_action_verb: "Launch",
                        footer_context: format!("{} · {}", app.name, app.exec_bin),
                        score: 200 + sc + boost,
                        preview_body: Some(format!(
                            "Exec: {}\nBinary: {}\nDesktop ID: {}{}",
                            app.exec,
                            app.exec_bin,
                            app.id,
                            if app.keywords.is_empty() {
                                String::new()
                            } else {
                                format!("\nKeywords: {}", app.keywords.join(", "))
                            }
                        )),
                        kind: ResultKind::App {
                            app_id: app.id.clone(),
                            exec: app.exec.clone(),
                            terminal: app.terminal,
                            icon_path: self.icon_cache.get(&app.id).cloned(),
                            fallback: app_fallback_icon(app),
                        },
                    });
                }
            }
            app_entries.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.title.cmp(&b.title)));
            if q.is_empty() && eff_scope == LauncherScope::All {
                app_entries.truncate(6);
            }
        }

        // 7. Built-in Shell Commands
        let mut cmd_entries = Vec::new();
        if matches!(eff_scope, LauncherScope::All | LauncherScope::Commands) {
            for mut entry in self.builtin_entries() {
                let hay = format!("{} {}", entry.title, entry.subtitle);
                if let Some(sc) = fuzzy_score(q, &hay) {
                    if !q.is_empty() {
                        let boost =
                            self.history.usage.get(&entry.title).copied().unwrap_or(0) as i32 * 20;
                        entry.score = 180 + sc + boost;
                    }
                    cmd_entries.push(entry);
                }
            }
            if !q.is_empty() {
                cmd_entries
                    .sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.title.cmp(&b.title)));
            }
        }

        if q.is_empty() {
            out.extend(app_entries);
            out.extend(cmd_entries);
        } else {
            let mut combined = app_entries;
            combined.extend(cmd_entries);
            combined.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.title.cmp(&b.title)));
            out.extend(combined);

            // Smart DalyPkg Store fallback when searching for an app that isn't installed yet
            if q.len() >= 2 && !has_strong_app_match && matches!(eff_scope, LauncherScope::All | LauncherScope::Apps) {
                let safe_q: String = q
                    .chars()
                    .filter(|c| c.is_alphanumeric() || matches!(*c, '-' | '_' | '.' | ' '))
                    .collect();
                if !safe_q.trim().is_empty() {
                    out.push(LauncherEntry {
                        section: "DalyPkg Store",
                        title: format!("Search \"{}\" in DalyPkg", safe_q.trim()),
                        subtitle: "Install from Arch, AUR & Flathub".into(),
                        right_meta: RightMeta::Text("Store".into()),
                        primary_action_verb: "Search",
                        footer_context: "DalyPkg · Visual App Store".into(),
                        score: 10,
                        preview_body: Some(format!(
                            "Open DalyPkg and search Arch, AUR & Flathub for \"{}\".",
                            safe_q.trim()
                        )),
                        kind: ResultKind::ShellCommand {
                            command: format!("daly-pkg --search \"{}\"", safe_q.trim()),
                        },
                    });
                }
            }
        }

        out.truncate(max);
        self.results = out;
        if self.selected >= self.results.len() {
            self.selected = 0;
        }
    }

    fn execute_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(item) = self.results.get(self.selected).cloned() else {
            return;
        };
        let q = self.query.clone();
        match &item.kind {
            ResultKind::App {
                app_id,
                exec,
                terminal,
                ..
            } => {
                self.history.record_use(app_id, &q);
                let stub = DesktopAppEntry {
                    id: app_id.clone(),
                    name: item.title.clone(),
                    comment: String::new(),
                    exec: exec.clone(),
                    icon: None,
                    categories: Vec::new(),
                    terminal: *terminal,
                    generic_name: String::new(),
                    localized_name: None,
                    keywords: Vec::new(),
                    wm_class: None,
                    exec_bin: String::new(),
                    is_flatpak: false,
                };
                let _ = launch_desktop_app(&stub);
            }
            ResultKind::Builtin { action, .. } => {
                self.history.record_use(&item.title, &q);
                match action {
                    BuiltinAction::LaunchBin(bin) => {
                        let _ = launch_command(bin);
                    }
                    BuiltinAction::ToggleSurface(surface) => {
                        self.bridge
                            .send(IpcRequest::ToggleSurface { surface: *surface });
                    }
                    BuiltinAction::ToggleNightLight => {
                        let mut next = self.snapshot.config.clone();
                        next.display.night_light_enabled = !next.display.night_light_enabled;
                        self.snapshot.config = next.clone();
                        self.bridge.send(IpcRequest::UpdateConfig {
                            config: Box::new(next),
                        });
                    }
                    BuiltinAction::ToggleDoNotDisturb => {
                        let mut next = self.snapshot.config.clone();
                        next.notifications.do_not_disturb = !next.notifications.do_not_disturb;
                        self.snapshot.config = next.clone();
                        self.bridge.send(IpcRequest::UpdateConfig {
                            config: Box::new(next),
                        });
                    }
                }
            }
            ResultKind::ShellCommand { command } => {
                self.history.record_use(command, &q);
                let _ = launch_command(command);
            }
            ResultKind::Calculator { formatted } => {
                self.history.record_use("calc", &q);
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(formatted.clone()));
                let _ = daly_system::copy_to_clipboard(formatted);
                self.bridge.send(IpcRequest::AddClipboardEntry {
                    text: formatted.clone(),
                });
            }
            ResultKind::File { path } => {
                self.history.record_use(&path.to_string_lossy(), &q);
                let opener = if cfg!(target_os = "macos") {
                    format!("open {:?}", path)
                } else {
                    format!("xdg-open {:?}", path)
                };
                let _ = launch_command(&opener);
            }
            ResultKind::Window { address, .. } => {
                self.bridge.send(IpcRequest::FocusWindow {
                    address: address.clone(),
                });
            }
            ResultKind::Extension {
                extension_id,
                item_id,
            } => {
                self.bridge.send(IpcRequest::InvokeExtensionAction {
                    extension_id: extension_id.clone(),
                    action_id: "launcher_activate".into(),
                    payload: Some(item_id.clone()),
                });
            }
        }
        self.close_or_hide(window, cx);
    }

    fn close_or_hide(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.snapshot.config.animations.enabled {
            if self.standby_mode {
                window.remove_window();
            } else {
                cx.quit();
            }
            return;
        }
        if !self.closing {
            self.closing = true;
            self.sheet_spring.params = SpringParams::dismiss();
            self.sheet_spring.set_target(0.0);
            self.clock.reset();
            cx.notify();
        }
    }

    fn on_key_down(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.closing {
            return;
        }
        let key = ev.keystroke.key.as_str();
        if ev.keystroke.modifiers.alt {
            match key {
                "1" => return self.set_scope(LauncherScope::All, cx),
                "2" => return self.set_scope(LauncherScope::Apps, cx),
                "3" => return self.set_scope(LauncherScope::Commands, cx),
                "4" => return self.set_scope(LauncherScope::Windows, cx),
                "5" => return self.set_scope(LauncherScope::Files, cx),
                _ => {}
            }
        }
        match key {
            "escape" => {
                if !self.query.is_empty() {
                    self.update_query(String::new(), cx);
                } else if self.scope != LauncherScope::All {
                    self.set_scope(LauncherScope::All, cx);
                } else {
                    self.close_or_hide(window, cx);
                }
            }
            "down" => {
                if !self.results.is_empty() {
                    self.selected = (self.selected + 1) % self.results.len();
                    self.sync_selection_spring(false);
                    cx.notify();
                }
            }
            "up" => {
                if !self.results.is_empty() {
                    self.selected = self
                        .selected
                        .checked_sub(1)
                        .unwrap_or(self.results.len() - 1);
                    self.sync_selection_spring(false);
                    cx.notify();
                }
            }
            "enter" => {
                self.execute_selected(window, cx);
            }
            "tab" => {
                self.show_preview = !self.show_preview;
                self.preview_spring
                    .set_target(if self.show_preview { 1.0 } else { 0.0 });
                self.clock.reset();
                cx.notify();
            }
            "backspace" => {
                let mut next = self.query.clone();
                next.pop();
                self.update_query(next, cx);
            }
            _ => {
                if let Some(ch) = &ev.keystroke.key_char
                    && !ev.keystroke.modifiers.control
                    && !ev.keystroke.modifiers.platform
                    && !ev.keystroke.modifiers.alt
                {
                    let mut next = self.query.clone();
                    next.push_str(ch);
                    self.update_query(next, cx);
                }
            }
        }
    }
}

fn expand_tilde(raw: &str) -> PathBuf {
    if let Some(rest) = raw.strip_prefix("~/")
        && let Ok(home) = std::env::var("HOME")
    {
        return PathBuf::from(home).join(rest);
    }
    PathBuf::from(raw)
}

fn app_fallback_icon(app: &DesktopAppEntry) -> IconName {
    let lower_name = app.name.to_ascii_lowercase();
    let cats: Vec<String> = app
        .categories
        .iter()
        .map(|c| c.to_ascii_lowercase())
        .collect();
    if app.terminal
        || cats.iter().any(|c| c.contains("terminal"))
        || lower_name.contains("alacritty")
        || lower_name.contains("kitty")
        || lower_name.contains("foot")
        || lower_name.contains("wezterm")
        || lower_name.contains("terminal")
    {
        IconName::Terminal
    } else if cats
        .iter()
        .any(|c| c.contains("audio") || c.contains("music"))
    {
        IconName::Music
    } else if cats.iter().any(|c| c.contains("file")) {
        IconName::Folder
    } else if cats.iter().any(|c| c.contains("settings")) {
        IconName::Settings
    } else {
        IconName::Grid
    }
}

fn fallback_icon(kind: &ResultKind) -> IconName {
    match kind {
        ResultKind::App { fallback, .. } => *fallback,
        ResultKind::Builtin { icon, .. } => *icon,
        ResultKind::Calculator { .. } => IconName::Sliders,
        ResultKind::ShellCommand { .. } => IconName::Terminal,
        ResultKind::File { .. } => IconName::Folder,
        ResultKind::Window { .. } => IconName::Layers,
        ResultKind::Extension { extension_id, .. } => {
            if extension_id.contains("wave") {
                IconName::Music
            } else {
                IconName::Puzzle
            }
        }
    }
}

/// Flat monochrome icon tile (per docs/DESIGN_SYSTEM.md — zero 3D bevels or borders)
/// or full-color raster `.png` icon at identical optical size & corner radius.
fn render_entry_icon(
    kind: &ResultKind,
    size_px: f32,
    selected: bool,
    is_dark: bool,
    t: &ThemeTokens,
) -> impl IntoElement {
    let radius = 6.0;
    if let ResultKind::App {
        icon_path: Some(path),
        ..
    } = kind
    {
        return img(path.clone())
            .w(px(size_px))
            .h(px(size_px))
            .rounded(px(radius))
            .into_any_element();
    }

    let bg = if is_dark {
        if selected {
            ColorRgba::new(1.0, 1.0, 1.0, 0.11)
        } else {
            ColorRgba::new(1.0, 1.0, 1.0, 0.055)
        }
    } else if selected {
        ColorRgba::new(0.0, 0.0, 0.0, 0.085)
    } else {
        ColorRgba::new(0.0, 0.0, 0.0, 0.045)
    };
    let fg = if selected {
        t.text.primary
    } else {
        t.text.secondary
    };
    let glyph = (size_px * 0.50).round();

    div()
        .w(px(size_px))
        .h(px(size_px))
        .rounded(px(radius))
        .bg(hsla(bg))
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .child(Icon::new(fallback_icon(kind)).size(glyph).color(fg))
        .into_any_element()
}

fn flat_key_cap(label: String, is_dark: bool, fg: ColorRgba) -> impl IntoElement {
    let bg = if is_dark {
        ColorRgba::new(1.0, 1.0, 1.0, 0.07)
    } else {
        ColorRgba::new(0.0, 0.0, 0.0, 0.06)
    };
    div()
        .h(px(20.0))
        .min_w(px(20.0))
        .px(px(6.0))
        .rounded(px(4.0))
        .bg(hsla(bg))
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(10.5))
        .font_weight(FontWeight::MEDIUM)
        .text_color(hsla(fg))
        .child(label)
}

impl Render for LauncherView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.focus_handle.is_focused(window) && !self.closing {
            self.focus_handle.focus(window, cx);
        }

        // Advance macOS-grade fluid springs (zero-idle settling -> 0% CPU once resting)
        let dt = self.clock.tick();
        let anim_cfg = &self.snapshot.config.animations;
        let mut animating = false;
        if !self.sheet_spring.is_settled() {
            animating |= self.sheet_spring.step(dt, anim_cfg);
        }
        if !self.scope_spring.is_settled() {
            animating |= self.scope_spring.step(dt, anim_cfg);
        }
        if !self.selection_y_spring.is_settled() {
            animating |= self.selection_y_spring.step(dt, anim_cfg);
        }
        if !self.preview_spring.is_settled() {
            animating |= self.preview_spring.step(dt, anim_cfg);
        }
        if self.closing && self.sheet_spring.value <= 0.03 {
            if self.standby_mode {
                window.remove_window();
            } else {
                cx.quit();
            }
        } else if animating {
            window.request_animation_frame();
        }

        let sheet_p = self.sheet_spring.value.clamp(0.0, 1.0);
        let sheet_top_pad = 18.0 - (1.0 - sheet_p) * 10.0;
        let preview_p = self.preview_spring.value.clamp(0.0, 1.0);

        let t = theme(cx);
        let is_dark = t.mode == ThemeMode::Dark;
        let top_inset = overlay_top_inset();
        let eff_scope = self.effective_scope();

        // Flat Minimalism tonal steps respecting Surface Opacity & Shadows
        let alpha = t.surface_opacity.clamp(0.55, 1.0);
        let header_bg = flat_header_bg(is_dark).with_alpha(alpha);
        let panel_bg = flat_surface_bg_themed(&t);
        let footer_bg = flat_footer_bg(is_dark).with_alpha(alpha);
        let sel_bg = if is_dark {
            ColorRgba::new(1.0, 1.0, 1.0, 0.085)
        } else {
            ColorRgba::new(0.0, 0.0, 0.0, 0.06)
        };
        let hover_bg = if is_dark {
            ColorRgba::new(1.0, 1.0, 1.0, 0.04)
        } else {
            ColorRgba::new(0.0, 0.0, 0.0, 0.03)
        };
        let scope_track_bg = if is_dark {
            ColorRgba::new(1.0, 1.0, 1.0, 0.04)
        } else {
            ColorRgba::new(0.0, 0.0, 0.0, 0.04)
        };
        let scope_active_bg = if is_dark {
            ColorRgba::new(1.0, 1.0, 1.0, 0.12)
        } else {
            ColorRgba::new(0.0, 0.0, 0.0, 0.085)
        };

        let selected_item = self.results.get(self.selected).cloned();
        let has_preview_body = selected_item
            .as_ref()
            .and_then(|r| r.preview_body.as_ref())
            .is_some();
        let show_right_preview = preview_p > 0.02 && has_preview_body;

        // Build strictly left-aligned 2-line rows grouped by fixed-height sections
        // (deterministic heights align 1:1 with the smoothly gliding selection highlight pill)
        let mut list_items = Vec::new();
        let mut last_section: Option<&'static str> = None;
        for (idx, entry) in self.results.iter().enumerate() {
            if last_section != Some(entry.section) {
                let first_header = last_section.is_none();
                last_section = Some(entry.section);
                list_items.push(
                    div()
                        .h(px(if first_header { 24.0 } else { 32.0 }))
                        .px(px(12.0))
                        .pb(px(4.0))
                        .flex()
                        .items_end()
                        .text_size(px(11.0))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(hsla(t.text.muted))
                        .child(entry.section)
                        .into_any_element(),
                );
            }

            let is_sel = idx == self.selected;
            let right_el = match &entry.right_meta {
                RightMeta::None => div().into_any_element(),
                RightMeta::Text(txt) => div()
                    .flex_shrink_0()
                    .text_size(px(11.5))
                    .text_color(hsla(if is_sel {
                        t.text.secondary
                    } else {
                        t.text.muted
                    }))
                    .child(txt.clone())
                    .into_any_element(),
                RightMeta::Shortcut(keys) => div()
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .flex_shrink_0()
                    .children(keys.iter().map(|k| {
                        flat_key_cap(
                            k.clone(),
                            is_dark,
                            if is_sel { t.text.primary } else { t.text.muted },
                        )
                    }))
                    .into_any_element(),
                RightMeta::StatusPill { label, active } => {
                    let pill_bg = if *active {
                        if is_dark {
                            ColorRgba::new(1.0, 1.0, 1.0, 0.14)
                        } else {
                            ColorRgba::new(0.0, 0.0, 0.0, 0.10)
                        }
                    } else if is_dark {
                        ColorRgba::new(1.0, 1.0, 1.0, 0.055)
                    } else {
                        ColorRgba::new(0.0, 0.0, 0.0, 0.045)
                    };
                    div()
                        .px(px(8.0))
                        .py(px(2.5))
                        .rounded_full()
                        .bg(hsla(pill_bg))
                        .text_size(px(10.5))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(hsla(if *active {
                            t.text.primary
                        } else {
                            t.text.muted
                        }))
                        .child(label.clone())
                        .into_any_element()
                }
            };

            let row = div()
                .id(("launcher-row", idx as u64))
                .relative()
                .w_full()
                .h(px(46.0))
                .px(px(12.0))
                .rounded(px(8.0))
                .when(!is_sel, move |d| d.hover(move |s| s.bg(hsla(hover_bg))))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .cursor_pointer()
                .on_click(cx.listener(move |view, _, win, cx| {
                    view.selected = idx;
                    view.execute_selected(win, cx);
                }))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(12.0))
                        .flex_1()
                        .min_w_0()
                        .child(render_entry_icon(&entry.kind, 28.0, is_sel, is_dark, &t))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .justify_center()
                                .gap(px(1.5))
                                .flex_1()
                                .min_w_0()
                                .child(
                                    div()
                                        .truncate()
                                        .text_size(px(13.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(hsla(if is_sel {
                                            t.text.primary
                                        } else {
                                            t.text.primary.with_alpha(0.90)
                                        }))
                                        .child(entry.title.clone()),
                                )
                                .when(!entry.subtitle.is_empty(), |d| {
                                    d.child(
                                        div()
                                            .truncate()
                                            .text_size(px(11.5))
                                            .text_color(hsla(t.text.muted))
                                            .child(entry.subtitle.clone()),
                                    )
                                }),
                        ),
                )
                .child(right_el)
                .into_any_element();
            list_items.push(row);
        }

        let primary_verb = selected_item
            .as_ref()
            .map(|e| e.primary_action_verb)
            .unwrap_or("Open");
        let footer_left_text = selected_item
            .as_ref()
            .map(|e| e.footer_context.clone())
            .unwrap_or_else(|| format!("{} · > shell · = math", eff_scope.label()));

        div()
            .id("daly-launcher-outer")
            .size_full()
            .px(px(18.0))
            .pt(px(sheet_top_pad + top_inset))
            .pb(px(18.0 + (18.0 - sheet_top_pad)))
            .opacity(sheet_p.max(0.01))
            .child(
                div()
                    .id("daly-launcher-root")
                    .track_focus(&self.focus_handle)
                    .on_key_down(cx.listener(Self::on_key_down))
                    .size_full()
                    .rounded(px(t.radii.lg.min(14.0)))
                    .bg(hsla(panel_bg))
                    .border_1()
                    .border_color(hsla(flat_overlay_hairline_themed(&t)))
                    .shadow(flat_ambient_shadow_themed(&t))
                    .font_family(t.font_ui.clone())
                    .text_color(hsla(t.text.primary))
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    // 1. Unified 56px Flat Tonal Search Header (rounded top corners, zero <hr> line)
                    .child(
                        div()
                            .w_full()
                            .h(px(56.0))
                            .px(px(18.0))
                            .rounded_t(px(t.radii.lg.min(14.0)))
                            .bg(hsla(header_bg))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(12.0))
                            .flex_1()
                            .min_w_0()
                            .child(Icon::new(IconName::Search).size(17.0).color(
                                if self.query.is_empty() {
                                    t.text.muted
                                } else {
                                    t.text.primary
                                },
                            ))
                            .child(if self.query.is_empty() {
                                div()
                                    .flex()
                                    .items_center()
                                    .flex_1()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .truncate()
                                            .text_size(px(16.0))
                                            .text_color(hsla(t.text.muted))
                                            .child("Search apps, commands, or files…"),
                                    )
                            } else {
                                div()
                                    .flex()
                                    .items_center()
                                    .flex_1()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .truncate()
                                            .text_size(px(16.0))
                                            .font_weight(FontWeight::NORMAL)
                                            .text_color(hsla(t.text.primary))
                                            .child(self.query.clone()),
                                    )
                                    .child(
                                        div()
                                            .w(px(1.5))
                                            .h(px(18.0))
                                            .ml(px(2.0))
                                            .rounded_full()
                                            .bg(hsla(t.text.primary.with_alpha(0.85))),
                                    )
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .flex_shrink_0()
                            .when(!self.query.is_empty(), |d| {
                                d.child(
                                    div()
                                        .id("launcher-clear-btn")
                                        .w(px(24.0))
                                        .h(px(24.0))
                                        .rounded(px(6.0))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .hover(move |s| s.bg(hsla(hover_bg)))
                                        .on_click(cx.listener(|v, _, _, cx| {
                                            v.update_query(String::new(), cx);
                                        }))
                                        .child(
                                            Icon::new(IconName::X)
                                                .size(13.5)
                                                .color(t.text.muted),
                                        ),
                                )
                            })
                            .child(
                                // Compact icon-only scope switcher with smoothly gliding active tile
                                div()
                                    .relative()
                                    .h(px(28.0))
                                    .px(px(3.0))
                                    .rounded(px(8.0))
                                    .bg(hsla(scope_track_bg))
                                    .flex()
                                    .items_center()
                                    .gap(px(2.0))
                                    .child(
                                        div()
                                            .absolute()
                                            .top(px(3.0))
                                            .left(px(3.0 + self.scope_spring.value * 26.0))
                                            .w(px(24.0))
                                            .h(px(22.0))
                                            .rounded(px(6.0))
                                            .bg(hsla(scope_active_bg)),
                                    )
                                    .children(LauncherScope::ALL.into_iter().enumerate().map(
                                        |(i, sc)| {
                                            let active = eff_scope == sc;
                                            div()
                                                .id(("launcher-scope", i as u64))
                                                .relative()
                                                .w(px(24.0))
                                                .h(px(22.0))
                                                .rounded(px(6.0))
                                                .when(!active, move |d| {
                                                    d.hover(move |s| s.bg(hsla(hover_bg)))
                                                })
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .cursor_pointer()
                                                .on_click(cx.listener(move |v, _, _, cx| {
                                                    v.set_scope(sc, cx);
                                                }))
                                                .child(Icon::new(sc.icon()).size(12.5).color(
                                                    if active {
                                                        t.text.primary
                                                    } else {
                                                        t.text.muted
                                                    },
                                                ))
                                        },
                                    )),
                            ),
                    ),
            )
            // 2. Clean 2-Line Swiss Grid Results + Optional `Tab` Details Inspector
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .flex()
                    .overflow_hidden()
                    .child(
                        div()
                            .id("launcher-results-scroll")
                            .flex_1()
                            .h_full()
                            .overflow_y_scroll()
                            .px(px(10.0))
                            .py(px(6.0))
                            .child(
                                div()
                                    .relative()
                                    .w_full()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    .when(!self.results.is_empty(), |d| {
                                        d.child(
                                            div()
                                                .absolute()
                                                .left(px(0.0))
                                                .right(px(0.0))
                                                .top(px(self.selection_y_spring.value))
                                                .h(px(46.0))
                                                .rounded(px(8.0))
                                                .bg(hsla(sel_bg)),
                                        )
                                    })
                                    .when(self.results.is_empty(), |d| {
                                        d.child(
                                            div()
                                                .flex_1()
                                                .py(px(64.0))
                                                .flex()
                                                .flex_col()
                                                .items_center()
                                                .justify_center()
                                                .gap(px(6.0))
                                                .child(
                                                    div()
                                                        .text_size(px(14.0))
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .text_color(hsla(t.text.secondary))
                                                        .child("No results"),
                                                )
                                                .child(
                                                    div()
                                                        .text_size(px(12.0))
                                                        .text_color(hsla(t.text.muted))
                                                        .child("Try > for shell, = for math, or switch scope above"),
                                                ),
                                        )
                                    })
                                    .children(list_items),
                            ),
                    )
                    .when(show_right_preview, |d| {
                        let item = selected_item.as_ref().unwrap().clone();
                        d.child(
                            div()
                                .w(px(228.0 * preview_p))
                                .h_full()
                                .overflow_hidden()
                                .opacity(preview_p)
                                .p(px(16.0))
                                .bg(hsla(footer_bg))
                                .flex()
                                .flex_col()
                                .gap(px(12.0))
                                .child(
                                    div()
                                        .text_size(px(11.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(hsla(t.text.muted))
                                        .child(item.section),
                                )
                                .child(render_entry_icon(&item.kind, 36.0, true, is_dark, &t))
                                .child(
                                    div()
                                        .text_size(px(14.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(hsla(t.text.primary))
                                        .child(item.title),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .text_color(hsla(t.text.secondary))
                                        .child(item.preview_body.unwrap_or_default()),
                                ),
                        )
                    }),
            )
            // 3. Quiet 40px Flat Tonal Footer (zero <hr> line)
                    .when(self.snapshot.config.launcher.show_footer, |d| {
                        d.child(
                            div()
                                .w_full()
                                .h(px(40.0))
                                .px(px(16.0))
                                .rounded_b(px(t.radii.lg.min(14.0)))
                                .bg(hsla(footer_bg))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(14.0))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(11.5))
                                .text_color(hsla(t.text.muted))
                                .child(footer_left_text),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(14.0))
                                .flex_shrink_0()
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(6.0))
                                        .child(
                                            div()
                                                .text_size(px(12.0))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(hsla(t.text.primary))
                                                .child(primary_verb),
                                        )
                                        .child(flat_key_cap("↵".into(), is_dark, t.text.primary)),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(6.0))
                                        .child(
                                            div()
                                                .text_size(px(11.5))
                                                .text_color(hsla(t.text.muted))
                                                .child("Details"),
                                        )
                                        .child(flat_key_cap("Tab".into(), is_dark, t.text.muted)),
                                ),
                        ),
                )
            }),
            )
    }
}

fn open_launcher_window(
    cx: &mut App,
    apps: Vec<DesktopAppEntry>,
    snapshot: ShellSnapshot,
    bridge: CoreIpcBridge,
    standby_mode: bool,
) -> gpui::Task<anyhow::Result<WindowHandle<LauncherView>>> {
    let width = snapshot.config.launcher.width.max(640) + 36;
    let spec = ShellSurfaceSpec::launcher(width, 528.0);
    let opts = spec.into_window_options(cx);
    cx.open_window(opts, move |_, cx| {
        cx.new(|cx| LauncherView::new(cx, apps, snapshot, bridge, standby_mode))
    })
}

/// Unified daemon host for `DalyLauncher` inside `daly-shell`.
pub struct LauncherHost {
    shared_apps: Vec<DesktopAppEntry>,
    active_handle: Option<WindowHandle<LauncherView>>,
}

impl Default for LauncherHost {
    fn default() -> Self {
        Self::new()
    }
}

impl LauncherHost {
    pub fn new() -> Self {
        Self {
            shared_apps: scan_applications(),
            active_handle: None,
        }
    }

    pub fn sync_snapshot(&self, snapshot: &ShellSnapshot, cx: &mut gpui::AsyncApp) {
        if let Some(h) = &self.active_handle {
            let s = snapshot.clone();
            cx.update(|cx| {
                let _ = h.update(cx, |v, _, cx| {
                    v.snapshot = s;
                    v.recompute_results();
                    cx.notify();
                });
            });
        }
    }

    pub async fn toggle(
        &mut self,
        visible: Option<bool>,
        snapshot: &ShellSnapshot,
        bridge: &CoreIpcBridge,
        cx: &mut gpui::AsyncApp,
    ) {
        let is_open = self
            .active_handle
            .as_ref()
            .map(|h| cx.update(|cx| h.update(cx, |_, _, _| {}).is_ok()))
            .unwrap_or(false);
        let should_open = visible.unwrap_or(!is_open);

        if should_open && !is_open {
            // Rescan desktop applications fresh on open so newly installed Arch/AUR/Flatpak apps appear immediately.
            let fresh_apps = cx
                .background_executor()
                .spawn(async move { scan_applications() })
                .await;
            self.shared_apps = fresh_apps;
            let b = bridge.clone();
            let a = self.shared_apps.clone();
            let s = snapshot.clone();
            let task = cx.update(|cx| open_launcher_window(cx, a, s, b, true));
            if let Ok(handle) = task.await {
                self.active_handle = Some(handle);
                cx.update(|cx| cx.activate(true));
            }
        } else if !should_open
            && is_open
            && let Some(h) = self.active_handle.take()
        {
            cx.update(|cx| {
                let _ = h.update(cx, |v, win, cx| v.close_or_hide(win, cx));
            });
        }
    }
}

pub fn run_standalone() {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let standby_mode = std::env::args().any(|a| a == "--standby");
    let cfg = ConfigStore::new()
        .and_then(|s| s.load_or_create())
        .unwrap_or_default();
    let apps = scan_applications();

    gpui_platform::application()
        .with_quit_mode(if standby_mode {
            QuitMode::Explicit
        } else {
            QuitMode::LastWindowClosed
        })
        .run(move |cx: &mut App| {
            set_theme(cx, ThemeTokens::from_config(&cfg.appearance, &cfg.effects));

            let (bridge, mut rx) = CoreIpcBridge::connect();
            let mut snapshot = ShellSnapshot::with_config(cfg.clone());

            if !standby_mode {
                let b = bridge.clone();
                let a = apps.clone();
                let s = snapshot.clone();
                let width = s.config.launcher.width.max(640) + 36;
                let spec = ShellSurfaceSpec::launcher(width, 528.0);
                let opts = spec.into_window_options(cx);
                spawn_window(cx, opts, move |_, cx| {
                    cx.new(|cx| LauncherView::new(cx, a, s, b, false))
                });
                cx.activate(true);
            }

            let shared_apps = apps.clone();
            let mut active_handle: Option<WindowHandle<LauncherView>> = None;
            cx.spawn(async move |cx| {
                while let Some(msg) = std::future::poll_fn(|w| rx.poll_recv(w)).await {
                    match msg {
                        BridgeMsg::Connected(snap) => {
                            snapshot = *snap;
                            cx.update(|cx| {
                                set_theme(
                                    cx,
                                    ThemeTokens::from_config(
                                        &snapshot.config.appearance,
                                        &snapshot.config.effects,
                                    ),
                                );
                            });
                        }
                        BridgeMsg::Event(IpcEvent::StateUpdated { snapshot: snap }) => {
                            snapshot = *snap;
                            cx.update(|cx| {
                                set_theme(
                                    cx,
                                    ThemeTokens::from_config(
                                        &snapshot.config.appearance,
                                        &snapshot.config.effects,
                                    ),
                                );
                            });
                        }
                        BridgeMsg::Event(IpcEvent::ConfigUpdated { config }) => {
                            snapshot.config = *config;
                            cx.update(|cx| {
                                set_theme(
                                    cx,
                                    ThemeTokens::from_config(
                                        &snapshot.config.appearance,
                                        &snapshot.config.effects,
                                    ),
                                );
                            });
                        }
                        BridgeMsg::Event(IpcEvent::SurfaceToggled {
                            surface: ShellSurface::Launcher,
                            visible,
                        }) if standby_mode => {
                            let is_open = active_handle
                                .as_ref()
                                .map(|h| cx.update(|cx| h.update(cx, |_, _, _| {}).is_ok()))
                                .unwrap_or(false);
                            let should_open = visible.unwrap_or(!is_open);

                            if should_open && !is_open {
                                let b = bridge.clone();
                                let a = shared_apps.clone();
                                let s = snapshot.clone();
                                let task = cx.update(|cx| open_launcher_window(cx, a, s, b, true));
                                if let Ok(handle) = task.await {
                                    active_handle = Some(handle);
                                    cx.update(|cx| cx.activate(true));
                                }
                            } else if !should_open
                                && is_open
                                && let Some(h) = active_handle.take()
                            {
                                cx.update(|cx| {
                                    let _ = h.update(cx, |v, win, cx| v.close_or_hide(win, cx));
                                });
                            }
                        }
                        _ => {}
                    }
                }
            })
            .detach();
        });
}

fn random_bytes(len: usize) -> Vec<u8> {
    let mut buf = vec![0u8; len];
    if let Ok(mut f) = std::fs::File::open("/dev/urandom") {
        use std::io::Read;
        if f.read_exact(&mut buf).is_ok() {
            return buf;
        }
    }
    let mut seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0x9E37_79B9_7F4A_7C15);
    for b in &mut buf {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        *b = (seed & 0xFF) as u8;
    }
    buf
}

fn generate_uuid_v4() -> String {
    let mut b = random_bytes(16);
    b[6] = (b[6] & 0x0F) | 0x40;
    b[8] = (b[8] & 0x3F) | 0x80;
    format!(
        "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        b[0],
        b[1],
        b[2],
        b[3],
        b[4],
        b[5],
        b[6],
        b[7],
        b[8],
        b[9],
        b[10],
        b[11],
        b[12],
        b[13],
        b[14],
        b[15]
    )
}

fn generate_strong_password(len: usize) -> String {
    const ALPHABET: &[u8] =
        b"ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz23456789!@#$%&*-_";
    random_bytes(len)
        .into_iter()
        .map(|b| ALPHABET[(b as usize) % ALPHABET.len()] as char)
        .collect()
}

fn evaluate_unit_conversion(q: &str) -> Option<(String, String)> {
    let (lhs, rhs) = q.split_once(" to ").or_else(|| q.split_once(" in "))?;
    let lhs = lhs.trim();
    let target = rhs.trim();
    let num_end = lhs
        .find(|c: char| !c.is_ascii_digit() && c != '.' && c != '-')
        .unwrap_or(lhs.len());
    let val: f64 = lhs[..num_end].trim().parse().ok()?;
    let src = lhs[num_end..].trim();
    let (res, unit) = match (src, target) {
        ("px", "rem") => (val / 16.0, "rem"),
        ("rem", "px") => (val * 16.0, "px"),
        ("km", "mi") => (val * 0.621_371, "mi"),
        ("mi", "km") => (val / 0.621_371, "km"),
        ("m", "ft") => (val * 3.280_84, "ft"),
        ("ft", "m") => (val / 3.280_84, "m"),
        ("c", "f") => (val * 9.0 / 5.0 + 32.0, "°F"),
        ("f", "c") => ((val - 32.0) * 5.0 / 9.0, "°C"),
        ("kg", "lb") => (val * 2.204_62, "lb"),
        ("lb", "kg") => (val / 2.204_62, "kg"),
        ("mb", "gb") => (val / 1024.0, "GB"),
        ("gb", "mb") => (val * 1024.0, "MB"),
        ("gb", "tb") => (val / 1024.0, "TB"),
        ("tb", "gb") => (val * 1024.0, "GB"),
        _ => return None,
    };
    let formatted = if (res.fract()).abs() < 1e-4 {
        format!("{:.0} {unit}", res)
    } else {
        format!("{:.2} {unit}", res)
    };
    Some((formatted, format!("{val} {src} → {target}")))
}
