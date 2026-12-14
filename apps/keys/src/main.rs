use daly_config::{ConfigStore, KeybindAction, KeybindEntry, KeybindsConfig, ThemeMode};
use daly_hyprland::HyprlandConfigGenerator;
use daly_ipc::{IpcEvent, IpcRequest, ShellSnapshot};
use daly_theme::{ColorRgba, ThemeTokens};
use daly_wayland::{ShellSurfaceSpec, spawn_window};
use daly_widgets::icons::{Icon, IconName};
use daly_widgets::ipc_bridge::{BridgeMsg, CoreIpcBridge};
use daly_widgets::{
    Badge, BadgeTone, Button, ButtonSize, ButtonVariant, Kbd, SearchField, SegmentedControl,
    SettingsGroup, Toggle, app_window_border_color, flat_footer_bg, flat_surface_bg, hsla,
    needs_client_window_rounding, overlay_top_inset, set_theme, theme,
};
use gpui::prelude::FluentBuilder;
use gpui::{
    App, AppContext, Context, FocusHandle, Focusable, FontWeight, InteractiveElement, IntoElement,
    KeyDownEvent, MouseButton, ParentElement, QuitMode, Render, StatefulInteractiveElement, Styled,
    Window, div, px,
};
use std::collections::{HashMap, HashSet};
use tracing_subscriber::EnvFilter;

/// Normalized chord key used for duplicate/conflict detection.
pub fn normalize_chord(modifiers: &[String], key: &str) -> String {
    let mut mods: Vec<String> = modifiers
        .iter()
        .map(|m| m.trim().to_ascii_uppercase())
        .filter(|m| !m.is_empty())
        .collect();
    mods.sort();
    mods.dedup();
    format!("{}+{}", mods.join("+"), key.trim().to_ascii_lowercase())
}

/// Returns IDs of all enabled shortcuts that collide on the same normalized key chord.
pub fn detect_conflicts(entries: &[KeybindEntry]) -> HashSet<String> {
    let mut chord_to_ids: HashMap<String, Vec<String>> = HashMap::new();
    for entry in entries {
        if !entry.enabled {
            continue;
        }
        let chord = normalize_chord(&entry.modifiers, &entry.key);
        chord_to_ids
            .entry(chord)
            .or_default()
            .push(entry.id.clone());
    }
    chord_to_ids
        .into_values()
        .filter(|ids| ids.len() > 1)
        .flatten()
        .collect()
}

fn format_key_display(raw: &str) -> String {
    match raw.to_ascii_lowercase().as_str() {
        " " | "space" => "Space".into(),
        "enter" | "return" => "Return".into(),
        "tab" => "Tab".into(),
        "left" => "Left".into(),
        "right" => "Right".into(),
        "up" => "Up".into(),
        "down" => "Down".into(),
        "," | "comma" => "comma".into(),
        "." | "period" => "period".into(),
        "/" | "slash" => "slash".into(),
        "-" | "minus" => "minus".into(),
        "=" | "equal" => "equal".into(),
        other if other.len() == 1 => other.to_ascii_uppercase(),
        other => other.to_string(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CategoryFilter {
    All,
    Shell,
    WindowWm,
    Apps,
    Conflicts,
}

impl CategoryFilter {
    fn label(self, conflict_count: usize) -> String {
        match self {
            Self::All => "All".into(),
            Self::Shell => "Shell".into(),
            Self::WindowWm => "Window WM".into(),
            Self::Apps => "Apps".into(),
            Self::Conflicts => format!("Conflicts ({conflict_count})"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActionKind {
    Overlay,
    Hyprland,
    Command,
}

impl ActionKind {
    fn label(self) -> &'static str {
        match self {
            Self::Overlay => "DalyShell",
            Self::Hyprland => "Hyprland WM",
            Self::Command => "App / Command",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActiveField {
    None,
    Search,
    EditorDescription,
    EditorCommand,
    EditorDispatcher,
    EditorArgs,
    ProfileName,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ProfileDialogMode {
    Closed,
    Create { clone_current: bool },
    Rename,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HyprGroup {
    Window,
    FocusMove,
    Workspaces,
    ResizeLayout,
    Custom,
}

impl HyprGroup {
    const ALL: &'static [Self] = &[
        Self::Window,
        Self::FocusMove,
        Self::Workspaces,
        Self::ResizeLayout,
        Self::Custom,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Window => "Window",
            Self::FocusMove => "Focus & Move",
            Self::Workspaces => "Workspaces",
            Self::ResizeLayout => "Resize & Layout",
            Self::Custom => "Custom",
        }
    }

    fn detect(dispatcher: &str) -> Self {
        match dispatcher {
            "killactive" | "togglefloating" | "fullscreen" | "pin" | "centerwindow"
            | "togglesplit" | "cyclenext" => Self::Window,
            "movefocus" | "movewindow" | "swapwindow" => Self::FocusMove,
            "workspace" | "movetoworkspace" | "movetoworkspacesilent"
            | "togglespecialworkspace" => Self::Workspaces,
            "resizeactive" | "layoutmsg" | "focusmonitor" | "movecurrentworkspacetomonitor" => {
                Self::ResizeLayout
            }
            _ => Self::Custom,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HyprDirMode {
    Focus,
    Move,
    Swap,
}

impl HyprDirMode {
    fn dispatcher(self) -> &'static str {
        match self {
            Self::Focus => "movefocus",
            Self::Move => "movewindow",
            Self::Swap => "swapwindow",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Focus => "Focus Window",
            Self::Move => "Move Window",
            Self::Swap => "Swap Window",
        }
    }

    fn verb(self) -> &'static str {
        match self {
            Self::Focus => "Focus window",
            Self::Move => "Move window",
            Self::Swap => "Swap window",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HyprWsMode {
    Switch,
    MoveWindow,
    MoveSilent,
}

impl HyprWsMode {
    fn dispatcher(self) -> &'static str {
        match self {
            Self::Switch => "workspace",
            Self::MoveWindow => "movetoworkspace",
            Self::MoveSilent => "movetoworkspacesilent",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Switch => "Switch to WS",
            Self::MoveWindow => "Move Window to WS",
            Self::MoveSilent => "Move Silently",
        }
    }

    fn describe(self, target: &str) -> String {
        match (self, target) {
            (Self::Switch, "e-1") => "Previous workspace".into(),
            (Self::Switch, "e+1") => "Next workspace".into(),
            (Self::MoveWindow, "e-1") => "Move window to previous workspace".into(),
            (Self::MoveWindow, "e+1") => "Move window to next workspace".into(),
            (Self::MoveSilent, "e-1") => "Move silently to previous workspace".into(),
            (Self::MoveSilent, "e+1") => "Move silently to next workspace".into(),
            (Self::Switch, ws) => format!("Switch to workspace {ws}"),
            (Self::MoveWindow, ws) => format!("Move window to workspace {ws}"),
            (Self::MoveSilent, ws) => format!("Move window silently to workspace {ws}"),
        }
    }
}

/// Interactive draft state for creating or editing any shortcut inside DalyKeys.
#[derive(Debug, Clone)]
struct ShortcutDraft {
    editing_index: Option<usize>,
    modifiers: Vec<String>,
    key: String,
    recording_key: bool,
    kind: ActionKind,
    hypr_group: HyprGroup,
    hypr_dir_mode: HyprDirMode,
    hypr_ws_mode: HyprWsMode,
    surface: String,
    dispatcher: String,
    args: String,
    command: String,
    description: String,
    enabled: bool,
}

impl ShortcutDraft {
    fn new_empty() -> Self {
        Self {
            editing_index: None,
            modifiers: vec!["SUPER".into()],
            key: "B".into(),
            recording_key: false,
            kind: ActionKind::Hyprland,
            hypr_group: HyprGroup::Window,
            hypr_dir_mode: HyprDirMode::Focus,
            hypr_ws_mode: HyprWsMode::Switch,
            surface: "launcher".into(),
            dispatcher: "togglefloating".into(),
            args: String::new(),
            command: "alacritty".into(),
            description: "Toggle floating window".into(),
            enabled: true,
        }
    }

    fn from_entry(idx: usize, entry: &KeybindEntry) -> Self {
        let (kind, surface, dispatcher, args, command) = match &entry.action {
            KeybindAction::DalyShellSurface { surface } => (
                ActionKind::Overlay,
                surface.clone(),
                "togglefloating".into(),
                String::new(),
                "alacritty".into(),
            ),
            KeybindAction::HyprDispatcher { dispatcher, args } => (
                ActionKind::Hyprland,
                "launcher".into(),
                dispatcher.clone(),
                args.clone(),
                "alacritty".into(),
            ),
            KeybindAction::ShellCommand { command } => (
                ActionKind::Command,
                "launcher".into(),
                "togglefloating".into(),
                String::new(),
                command.clone(),
            ),
        };
        let hypr_group = HyprGroup::detect(&dispatcher);
        let hypr_dir_mode = match dispatcher.as_str() {
            "movewindow" => HyprDirMode::Move,
            "swapwindow" => HyprDirMode::Swap,
            _ => HyprDirMode::Focus,
        };
        let hypr_ws_mode = match dispatcher.as_str() {
            "movetoworkspace" => HyprWsMode::MoveWindow,
            "movetoworkspacesilent" => HyprWsMode::MoveSilent,
            _ => HyprWsMode::Switch,
        };
        Self {
            editing_index: Some(idx),
            modifiers: entry.modifiers.clone(),
            key: entry.key.clone(),
            recording_key: false,
            kind,
            hypr_group,
            hypr_dir_mode,
            hypr_ws_mode,
            surface,
            dispatcher,
            args,
            command,
            description: entry.description.clone(),
            enabled: entry.enabled,
        }
    }

    fn toggle_modifier(&mut self, mod_name: &str) {
        if let Some(pos) = self
            .modifiers
            .iter()
            .position(|m| m.eq_ignore_ascii_case(mod_name))
        {
            self.modifiers.remove(pos);
        } else {
            self.modifiers.push(mod_name.to_string());
        }
    }

    fn has_modifier(&self, mod_name: &str) -> bool {
        self.modifiers
            .iter()
            .any(|m| m.eq_ignore_ascii_case(mod_name))
    }

    fn to_entry(&self, fallback_id: String) -> KeybindEntry {
        let action = match self.kind {
            ActionKind::Overlay => KeybindAction::DalyShellSurface {
                surface: self.surface.trim().to_string(),
            },
            ActionKind::Hyprland => KeybindAction::HyprDispatcher {
                dispatcher: self.dispatcher.trim().to_string(),
                args: self.args.trim().to_string(),
            },
            ActionKind::Command => KeybindAction::ShellCommand {
                command: self.command.trim().to_string(),
            },
        };
        let description = if self.description.trim().is_empty() {
            match &action {
                KeybindAction::DalyShellSurface { surface } => format!("Toggle {surface}"),
                KeybindAction::HyprDispatcher { dispatcher, args } => {
                    if args.is_empty() {
                        format!("Hyprland: {dispatcher}")
                    } else {
                        format!("Hyprland: {dispatcher} {args}")
                    }
                }
                KeybindAction::ShellCommand { command } => format!("Run {command}"),
            }
        } else {
            self.description.trim().to_string()
        };
        KeybindEntry {
            id: fallback_id,
            modifiers: self.modifiers.clone(),
            key: if self.key.trim().is_empty() {
                "Space".into()
            } else {
                self.key.trim().to_string()
            },
            action,
            description,
            enabled: self.enabled,
        }
    }
}

struct KeysView {
    focus_handle: FocusHandle,
    snapshot: ShellSnapshot,
    connected_to_core: bool,
    bridge: CoreIpcBridge,
    search: String,
    category: CategoryFilter,
    active_field: ActiveField,
    quick_rebind_idx: Option<usize>,
    editor: Option<ShortcutDraft>,
    profile_dialog: ProfileDialogMode,
    profile_name_input: String,
    status: Option<String>,
    last_local_edit: Option<std::time::Instant>,
    saw_wayland_focus: bool,
}

impl Focusable for KeysView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl KeysView {
    fn new(window: &mut Window, cx: &mut Context<Self>, mut cfg: daly_config::DalyConfig) -> Self {
        cx.observe_window_activation(window, |view, _, cx| {
            view.saw_wayland_focus = true;
            cx.notify();
        })
        .detach();
        cfg.keybinds.ensure_profiles();
        let snapshot = ShellSnapshot::with_config(cfg);
        let (bridge, mut rx) = CoreIpcBridge::connect();

        cx.spawn(async move |this, cx| {
            while let Some(msg) = std::future::poll_fn(|w| rx.poll_recv(w)).await {
                let _ = this.update(cx, |view, cx| {
                    let protect_local = view
                        .last_local_edit
                        .is_some_and(|t| t.elapsed() < std::time::Duration::from_millis(800));
                    match msg {
                        BridgeMsg::Connected(mut snap) => {
                            view.connected_to_core = true;
                            snap.config.keybinds.ensure_profiles();
                            let saved_kb = view.snapshot.config.keybinds.clone();
                            view.snapshot = *snap;
                            if protect_local {
                                view.snapshot.config.keybinds = saved_kb;
                            }
                        }
                        BridgeMsg::Disconnected => view.connected_to_core = false,
                        BridgeMsg::Event(IpcEvent::StateUpdated { mut snapshot }) => {
                            snapshot.config.keybinds.ensure_profiles();
                            let saved_kb = view.snapshot.config.keybinds.clone();
                            view.snapshot = *snapshot;
                            if protect_local {
                                view.snapshot.config.keybinds = saved_kb;
                            }
                        }
                        BridgeMsg::Event(IpcEvent::ConfigUpdated { mut config }) => {
                            config.keybinds.ensure_profiles();
                            if protect_local {
                                let saved_kb = view.snapshot.config.keybinds.clone();
                                view.snapshot.config = *config;
                                view.snapshot.config.keybinds = saved_kb;
                            } else {
                                view.snapshot.config = *config;
                            }
                        }
                        _ => {}
                    }
                    set_theme(
                        cx,
                        ThemeTokens::from_config(
                            &view.snapshot.config.appearance,
                            &view.snapshot.config.effects,
                        ),
                    );
                    cx.notify();
                });
            }
        })
        .detach();

        let open_editor = std::env::args().any(|a| a == "--open-editor");
        Self {
            focus_handle: cx.focus_handle(),
            snapshot,
            connected_to_core: false,
            bridge,
            search: String::new(),
            category: CategoryFilter::All,
            active_field: ActiveField::None,
            quick_rebind_idx: None,
            editor: open_editor.then(ShortcutDraft::new_empty),
            profile_dialog: ProfileDialogMode::Closed,
            profile_name_input: String::new(),
            status: None,
            last_local_edit: None,
            saw_wayland_focus: false,
        }
    }

    fn save_and_sync(&mut self, label: impl Into<String>, cx: &mut Context<Self>) {
        self.snapshot.config.keybinds.sync_active_profile();
        self.last_local_edit = Some(std::time::Instant::now());
        if self.connected_to_core {
            self.bridge.send(IpcRequest::UpdateConfig {
                config: Box::new(self.snapshot.config.clone()),
            });
        } else if let Ok(store) = ConfigStore::new() {
            let _ = store.save(&self.snapshot.config);
            let _ = HyprlandConfigGenerator::write_all(
                &store.generated_hypr_dir(),
                &self.snapshot.config,
            );
        }
        self.status = Some(label.into());
        cx.notify();
    }

    fn export_profile(&mut self, cx: &mut Context<Self>) {
        self.snapshot.config.keybinds.sync_active_profile();
        if let Ok(store) = ConfigStore::new() {
            let safe_name: String = self
                .snapshot
                .config
                .keybinds
                .active_profile
                .chars()
                .map(|c| {
                    if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                        c
                    } else {
                        '_'
                    }
                })
                .collect();
            let path = store
                .state_dir()
                .join(format!("keybinds_{}.toml", safe_name.to_ascii_lowercase()));
            let latest = store.state_dir().join("keybinds_profile.toml");
            if let Some(parent) = path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            if let Ok(encoded) = toml::to_string_pretty(&self.snapshot.config.keybinds)
                && std::fs::write(&path, &encoded).is_ok()
            {
                let _ = std::fs::write(&latest, &encoded);
                self.status = Some(format!(
                    "Exported '{}'",
                    self.snapshot.config.keybinds.active_profile
                ));
                cx.notify();
            }
        }
    }

    fn import_profile(&mut self, cx: &mut Context<Self>) {
        if let Ok(store) = ConfigStore::new() {
            let path = store.state_dir().join("keybinds_profile.toml");
            if let Ok(raw) = std::fs::read_to_string(&path)
                && let Ok(mut parsed) = toml::from_str::<KeybindsConfig>(&raw)
            {
                parsed.ensure_profiles();
                self.snapshot.config.keybinds = parsed;
                self.save_and_sync("Imported profile", cx);
                return;
            }
            self.status = Some("No exported profile found".into());
            cx.notify();
        }
    }

    fn commit_editor(&mut self, cx: &mut Context<Self>) {
        let Some(draft) = self.editor.take() else {
            return;
        };
        if let Some(idx) = draft.editing_index
            && let Some(existing) = self.snapshot.config.keybinds.entries.get(idx).cloned()
        {
            self.snapshot.config.keybinds.entries[idx] = draft.to_entry(existing.id);
            self.active_field = ActiveField::None;
            self.save_and_sync("Shortcut updated", cx);
            return;
        }
        let next_id = format!(
            "custom.{}.{}",
            draft.key.to_ascii_lowercase(),
            self.snapshot.config.keybinds.entries.len() + 1
        );
        self.snapshot
            .config
            .keybinds
            .entries
            .insert(0, draft.to_entry(next_id));
        self.active_field = ActiveField::None;
        self.save_and_sync("Shortcut created", cx);
    }

    fn commit_profile_dialog(&mut self, cx: &mut Context<Self>) {
        let name = self.profile_name_input.trim().to_string();
        match self.profile_dialog {
            ProfileDialogMode::Closed => {}
            ProfileDialogMode::Create { clone_current } => {
                let created = self
                    .snapshot
                    .config
                    .keybinds
                    .create_profile(name, clone_current);
                self.profile_dialog = ProfileDialogMode::Closed;
                self.profile_name_input.clear();
                self.active_field = ActiveField::None;
                self.save_and_sync(format!("Created '{created}'"), cx);
            }
            ProfileDialogMode::Rename => {
                if self
                    .snapshot
                    .config
                    .keybinds
                    .rename_active_profile(name.clone())
                {
                    self.profile_dialog = ProfileDialogMode::Closed;
                    self.profile_name_input.clear();
                    self.active_field = ActiveField::None;
                    self.save_and_sync(format!("Renamed to '{name}'"), cx);
                } else {
                    self.status = Some("Name empty or already used".into());
                    cx.notify();
                }
            }
        }
    }

    fn apply_text_key(&mut self, key: &str, key_char: Option<&str>, cx: &mut Context<Self>) {
        let target: Option<&mut String> = match self.active_field {
            ActiveField::Search => Some(&mut self.search),
            ActiveField::ProfileName => Some(&mut self.profile_name_input),
            ActiveField::EditorDescription => self.editor.as_mut().map(|e| &mut e.description),
            ActiveField::EditorCommand => self.editor.as_mut().map(|e| &mut e.command),
            ActiveField::EditorDispatcher => self.editor.as_mut().map(|e| &mut e.dispatcher),
            ActiveField::EditorArgs => self.editor.as_mut().map(|e| &mut e.args),
            ActiveField::None => None,
        };
        let Some(buf) = target else {
            return;
        };
        match key {
            "backspace" => {
                buf.pop();
                cx.notify();
            }
            "space" => {
                buf.push(' ');
                cx.notify();
            }
            "enter" => {
                if self.active_field == ActiveField::ProfileName {
                    self.commit_profile_dialog(cx);
                } else {
                    self.active_field = ActiveField::None;
                    cx.notify();
                }
            }
            _ => {
                if let Some(ch) = key_char
                    && !ch.is_empty()
                    && !ch.chars().any(char::is_control)
                {
                    buf.push_str(ch);
                    cx.notify();
                } else if key.len() == 1 {
                    buf.push_str(key);
                    cx.notify();
                }
            }
        }
    }

    fn on_key_down(&mut self, ev: &KeyDownEvent, _window: &mut Window, cx: &mut Context<Self>) {
        let key = ev.keystroke.key.clone();
        let is_pure_mod = matches!(
            key.as_str(),
            "shift" | "control" | "alt" | "platform" | "super"
        );

        // 1. Live Key Recorder inside Editor
        if let Some(draft) = self.editor.as_mut()
            && draft.recording_key
        {
            if key == "escape" {
                draft.recording_key = false;
                cx.notify();
                return;
            }
            if is_pure_mod {
                return;
            }
            let mut mods = Vec::new();
            if ev.keystroke.modifiers.platform {
                mods.push("SUPER".into());
            }
            if ev.keystroke.modifiers.control {
                mods.push("CTRL".into());
            }
            if ev.keystroke.modifiers.alt {
                mods.push("ALT".into());
            }
            if ev.keystroke.modifiers.shift {
                mods.push("SHIFT".into());
            }
            // If user pressed a bare key (e.g. over VNC where macOS swallows Super),
            // preserve their toggled modifier pills!
            if !mods.is_empty() {
                draft.modifiers = mods;
            }
            draft.key = format_key_display(&key);
            draft.recording_key = false;
            cx.notify();
            return;
        }

        // 2. Fast 1-click inline row rebind
        if let Some(idx) = self.quick_rebind_idx {
            if key == "escape" {
                self.quick_rebind_idx = None;
                cx.notify();
                return;
            }
            if is_pure_mod {
                return;
            }
            let mut mods = Vec::new();
            if ev.keystroke.modifiers.platform {
                mods.push("SUPER".into());
            }
            if ev.keystroke.modifiers.control {
                mods.push("CTRL".into());
            }
            if ev.keystroke.modifiers.alt {
                mods.push("ALT".into());
            }
            if ev.keystroke.modifiers.shift {
                mods.push("SHIFT".into());
            }
            if let Some(entry) = self.snapshot.config.keybinds.entries.get_mut(idx) {
                if !mods.is_empty() {
                    entry.modifiers = mods;
                } else if entry.modifiers.is_empty() {
                    entry.modifiers = vec![self.snapshot.config.keybinds.main_mod.clone()];
                }
                entry.key = format_key_display(&key);
                self.quick_rebind_idx = None;
                self.save_and_sync("Shortcut rebound", cx);
            } else {
                self.quick_rebind_idx = None;
                cx.notify();
            }
            return;
        }

        // 3. Global Esc / Search shortcuts
        if key == "escape" {
            if self.active_field != ActiveField::None {
                if self.active_field == ActiveField::Search {
                    self.search.clear();
                }
                self.active_field = ActiveField::None;
            } else if self.profile_dialog != ProfileDialogMode::Closed {
                self.profile_dialog = ProfileDialogMode::Closed;
            } else if self.editor.is_some() {
                self.editor = None;
            }
            cx.notify();
            return;
        }

        if self.active_field == ActiveField::None
            && (key == "/" || (key == "f" && ev.keystroke.modifiers.control))
        {
            self.active_field = ActiveField::Search;
            cx.notify();
            return;
        }

        if self.active_field != ActiveField::None {
            if ev.keystroke.modifiers.control || ev.keystroke.modifiers.platform {
                return;
            }
            self.apply_text_key(&key, ev.keystroke.key_char.as_deref(), cx);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn inline_text_box(
        &self,
        id: &'static str,
        label: &'static str,
        value: &str,
        placeholder: &'static str,
        field: ActiveField,
        t: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let is_dark = t.mode == ThemeMode::Dark;
        let focused = self.active_field == field;
        let box_bg = if focused {
            if is_dark {
                ColorRgba::new(1.0, 1.0, 1.0, 0.085)
            } else {
                ColorRgba::new(0.0, 0.0, 0.0, 0.07)
            }
        } else {
            flat_footer_bg(is_dark)
        };
        let display = if value.is_empty() {
            placeholder.to_string()
        } else if focused {
            format!("{value}│")
        } else {
            value.to_string()
        };

        div()
            .flex_1()
            .min_w(px(150.0))
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(
                div()
                    .text_size(px(11.0))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(hsla(t.text.muted))
                    .child(label),
            )
            .child(
                div()
                    .id(id)
                    .h(px(32.0))
                    .px(px(10.0))
                    .rounded(px(t.radii.sm))
                    .bg(hsla(box_bg))
                    .when(focused, |d| {
                        d.border_1().border_color(hsla(t.accent.default.with_alpha(0.65)))
                    })
                    .flex()
                    .items_center()
                    .cursor_text()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |v, _, _, cx| {
                            v.active_field = field;
                            if let Some(draft) = v.editor.as_mut() {
                                draft.recording_key = false;
                            }
                            cx.notify();
                        }),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(px(12.5))
                            .text_color(hsla(if value.is_empty() {
                                t.text.muted
                            } else {
                                t.text.primary
                            }))
                            .child(display),
                    ),
            )
    }

    fn render_editor_panel(
        &self,
        draft: &ShortcutDraft,
        t: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let is_dark = t.mode == ThemeMode::Dark;
        let card_bg = if is_dark {
            ColorRgba::new(1.0, 1.0, 1.0, 0.05)
        } else {
            ColorRgba::new(0.0, 0.0, 0.0, 0.04)
        };
        let pill_bg = if is_dark {
            ColorRgba::new(1.0, 1.0, 1.0, 0.065)
        } else {
            ColorRgba::new(0.0, 0.0, 0.0, 0.055)
        };
        let active_pill_bg = if is_dark {
            ColorRgba::from_rgb8(236, 238, 244)
        } else {
            ColorRgba::from_rgb8(22, 24, 30)
        };
        let active_pill_fg = if is_dark {
            ColorRgba::from_rgb8(16, 18, 24)
        } else {
            ColorRgba::from_rgb8(248, 250, 254)
        };
        let hover = t.hover_bg();

        // Live conflict detection for the current draft chord
        let draft_chord = normalize_chord(&draft.modifiers, &draft.key);
        let colliding: Option<(usize, String)> = self
            .snapshot
            .config
            .keybinds
            .entries
            .iter()
            .enumerate()
            .find(|(idx, e)| {
                e.enabled
                    && Some(*idx) != draft.editing_index
                    && normalize_chord(&e.modifiers, &e.key) == draft_chord
            })
            .map(|(idx, e)| (idx, e.description.clone()));

        let title = if draft.editing_index.is_some() {
            "Edit Shortcut"
        } else {
            "New Shortcut"
        };

        div()
            .w_full()
            .p(px(14.0))
            .rounded(px(t.radii.md))
            .bg(hsla(card_bg))
            .flex()
            .flex_col()
            .gap(px(12.0))
            // Header
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(Icon::new(IconName::Keyboard).size(14.5).color(t.accent.default))
                            .child(
                                div()
                                    .text_size(px(13.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(hsla(t.text.primary))
                                    .child(title),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                Button::new("editor-cancel", "Cancel")
                                    .variant(ButtonVariant::Ghost)
                                    .size(ButtonSize::Sm)
                                    .on_click(cx.listener(|v, _, _, cx| {
                                        v.editor = None;
                                        v.active_field = ActiveField::None;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("editor-save", "Save Shortcut")
                                    .variant(ButtonVariant::Primary)
                                    .size(ButtonSize::Sm)
                                    .on_click(cx.listener(|v, _, _, cx| v.commit_editor(cx))),
                            ),
                    ),
            )
            // Step 1: Modifiers + Live Key Recorder
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(5.0))
                            .children(["SUPER", "SHIFT", "CTRL", "ALT"].into_iter().map(|m| {
                                let on = draft.has_modifier(m);
                                div()
                                    .id(gpui::ElementId::Name(format!("ed-mod-{m}").into()))
                                    .h(px(26.0))
                                    .px(px(9.0))
                                    .rounded(px(t.radii.xs))
                                    .bg(hsla(if on { active_pill_bg } else { pill_bg }))
                                    .text_color(hsla(if on {
                                        active_pill_fg
                                    } else {
                                        t.text.secondary
                                    }))
                                    .text_size(px(11.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |v, _, _, cx| {
                                            if let Some(d) = v.editor.as_mut() {
                                                d.toggle_modifier(m);
                                            }
                                            cx.notify();
                                        }),
                                    )
                                    .child(m)
                            }))
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(hsla(t.text.muted))
                                    .px(px(2.0))
                                    .child("+"),
                            )
                            .child(
                                div()
                                    .id("ed-record-key")
                                    .h(px(28.0))
                                    .px(px(12.0))
                                    .rounded(px(t.radii.sm))
                                    .bg(hsla(if draft.recording_key {
                                        t.accent.default.with_alpha(0.22)
                                    } else {
                                        pill_bg
                                    }))
                                    .when(draft.recording_key, |d| {
                                        d.border_1().border_color(hsla(t.accent.default))
                                    })
                                    .hover(move |s| s.bg(hsla(hover)))
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|v, _, _, cx| {
                                            v.active_field = ActiveField::None;
                                            if let Some(d) = v.editor.as_mut() {
                                                d.recording_key = !d.recording_key;
                                            }
                                            cx.notify();
                                        }),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(hsla(if draft.recording_key {
                                                t.accent.default
                                            } else {
                                                t.text.primary
                                            }))
                                            .child(if draft.recording_key {
                                                "Press any key…".to_string()
                                            } else {
                                                format!("Key: {}", draft.key)
                                            }),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .children(draft.modifiers.iter().map(|m| Kbd::new(m.clone())))
                            .child(Kbd::new(draft.key.clone())),
                    ),
            )
            // Inline conflict banner + 1-click resolver
            .when_some(colliding, |d, (conflict_idx, conflict_name)| {
                d.child(
                    div()
                        .w_full()
                        .px(px(10.0))
                        .py(px(7.0))
                        .rounded(px(t.radii.sm))
                        .bg(hsla(t.status.warning.with_alpha(0.14)))
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(
                            div()
                                .text_size(px(11.5))
                                .text_color(hsla(t.status.warning))
                                .child(format!("Conflicts with \"{conflict_name}\"")),
                        )
                        .child(
                            Button::new("ed-disable-conflict", "Disable conflicting")
                                .variant(ButtonVariant::Secondary)
                                .size(ButtonSize::Sm)
                                .on_click(cx.listener(move |v, _, _, cx| {
                                    if let Some(item) =
                                        v.snapshot.config.keybinds.entries.get_mut(conflict_idx)
                                    {
                                        item.enabled = false;
                                        v.save_and_sync("Resolved conflict", cx);
                                    }
                                })),
                        ),
                )
            })
            // Step 2: Action Kind Selector
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_size(px(11.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(hsla(t.text.secondary))
                            .child("Action Type"),
                    )
                    .child({
                        let mut seg = SegmentedControl::new("ed-action-kind");
                        for kind in [ActionKind::Overlay, ActionKind::Hyprland, ActionKind::Command]
                        {
                            seg = seg.option(
                                kind.label(),
                                draft.kind == kind,
                                cx.listener(move |v, _, _, cx| {
                                    if let Some(d) = v.editor.as_mut() {
                                        d.kind = kind;
                                    }
                                    cx.notify();
                                }),
                            );
                        }
                        seg
                    }),
            )
            // Dynamic Action Editor
            .child(match draft.kind {
                ActionKind::Overlay => {
                    let overlays = [
                        ("launcher", "Launcher", "Toggle DalyLauncher"),
                        ("control", "Control", "Toggle Quick Settings"),
                        ("notify", "Notifications", "Toggle Notification Center"),
                        ("overview", "Overview", "Toggle DalyOverview"),
                        ("paper", "Wallpapers", "Toggle DalyPaper Wallpaper Dock"),
                        ("clip", "Clipboard", "Toggle Clipboard History"),
                        ("shot", "Screenshot", "Toggle Screenshot & Record HUD"),
                        ("color", "Color Picker", "Toggle Color Picker"),
                        ("media", "Media", "Toggle DalyMedia Player"),
                        ("power", "Power", "Toggle Power & Session Menu"),
                    ];
                    div()
                        .flex()
                        .flex_wrap()
                        .gap(px(6.0))
                        .children(overlays.into_iter().map(|(id_s, lbl, desc)| {
                            let active = draft.surface == id_s;
                            div()
                                .id(gpui::ElementId::Name(format!("ed-ov-{id_s}").into()))
                                .h(px(28.0))
                                .px(px(10.0))
                                .rounded(px(t.radii.sm))
                                .bg(hsla(if active { active_pill_bg } else { pill_bg }))
                                .text_color(hsla(if active {
                                    active_pill_fg
                                } else {
                                    t.text.secondary
                                }))
                                .text_size(px(12.0))
                                .font_weight(FontWeight::MEDIUM)
                                .cursor_pointer()
                                .flex()
                                .items_center()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |v, _, _, cx| {
                                        if let Some(d) = v.editor.as_mut() {
                                            d.surface = id_s.into();
                                            d.description = desc.into();
                                        }
                                        cx.notify();
                                    }),
                                )
                                .child(lbl)
                        }))
                        .into_any_element()
                }
                ActionKind::Hyprland => {
                    let sub_bg = flat_footer_bg(is_dark);
                    let rule_preview = if draft.args.trim().is_empty() {
                        format!("hypr · {}", draft.dispatcher)
                    } else {
                        format!("hypr · {} {}", draft.dispatcher, draft.args)
                    };

                    div()
                        .flex()
                        .flex_col()
                        .gap(px(10.0))
                        // Visual Hyprland Action Group Tabs (zero manual syntax needed)
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .justify_between()
                                .gap(px(6.0))
                                .child(div().flex().flex_wrap().gap(px(4.0)).children(
                                    HyprGroup::ALL.iter().copied().map(|grp| {
                                        let active = draft.hypr_group == grp;
                                        div()
                                            .id(gpui::ElementId::Name(
                                                format!("ed-hyg-{grp:?}").into(),
                                            ))
                                            .h(px(26.0))
                                            .px(px(9.0))
                                            .rounded(px(t.radii.sm))
                                            .bg(hsla(if active {
                                                active_pill_bg
                                            } else {
                                                sub_bg
                                            }))
                                            .text_color(hsla(if active {
                                                active_pill_fg
                                            } else {
                                                t.text.secondary
                                            }))
                                            .text_size(px(11.5))
                                            .font_weight(FontWeight::MEDIUM)
                                            .cursor_pointer()
                                            .flex()
                                            .items_center()
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(move |v, _, _, cx| {
                                                    if let Some(d) = v.editor.as_mut() {
                                                        d.hypr_group = grp;
                                                    }
                                                    cx.notify();
                                                }),
                                            )
                                            .child(grp.label())
                                    }),
                                ))
                                .child(
                                    div()
                                        .text_size(px(11.0))
                                        .font_family(t.font_mono.clone())
                                        .text_color(hsla(t.text.muted))
                                        .child(rule_preview),
                                ),
                        )
                        // Visual Guided Builder per Group
                        .child(match draft.hypr_group {
                            HyprGroup::Window => {
                                let actions = [
                                    ("Close Window", "killactive", "", "Close active window"),
                                    (
                                        "Toggle Floating",
                                        "togglefloating",
                                        "",
                                        "Toggle floating window",
                                    ),
                                    ("Fullscreen", "fullscreen", "0", "Toggle fullscreen"),
                                    (
                                        "Maximize (Keep Bar)",
                                        "fullscreen",
                                        "1",
                                        "Maximize window keeping bar",
                                    ),
                                    ("Pin All WS", "pin", "", "Pin floating window on all workspaces"),
                                    (
                                        "Center Floating",
                                        "centerwindow",
                                        "",
                                        "Center active floating window",
                                    ),
                                    ("Toggle Split", "togglesplit", "", "Toggle dwindle split"),
                                    ("Next Window", "cyclenext", "", "Cycle focus to next window"),
                                ];
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .gap(px(6.0))
                                    .children(actions.into_iter().map(|(lbl, disp, args, desc)| {
                                        let active =
                                            draft.dispatcher == disp && draft.args == args;
                                        div()
                                            .id(gpui::ElementId::Name(
                                                format!("ed-hyw-{lbl}").into(),
                                            ))
                                            .h(px(28.0))
                                            .px(px(10.0))
                                            .rounded(px(t.radii.sm))
                                            .bg(hsla(if active { active_pill_bg } else { pill_bg }))
                                            .text_color(hsla(if active {
                                                active_pill_fg
                                            } else {
                                                t.text.secondary
                                            }))
                                            .text_size(px(11.5))
                                            .font_weight(FontWeight::MEDIUM)
                                            .cursor_pointer()
                                            .flex()
                                            .items_center()
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(move |v, _, _, cx| {
                                                    if let Some(d) = v.editor.as_mut() {
                                                        d.dispatcher = disp.into();
                                                        d.args = args.into();
                                                        d.description = desc.into();
                                                    }
                                                    cx.notify();
                                                }),
                                            )
                                            .child(lbl)
                                    }))
                                    .into_any_element()
                            }
                            HyprGroup::FocusMove => {
                                let dirs = [
                                    ("← Left", "l", "left"),
                                    ("↓ Down", "d", "down"),
                                    ("↑ Up", "u", "up"),
                                    ("→ Right", "r", "right"),
                                ];
                                let mode = draft.hypr_dir_mode;
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(8.0))
                                    .child(div().flex().flex_wrap().gap(px(5.0)).children(
                                        [
                                            HyprDirMode::Focus,
                                            HyprDirMode::Move,
                                            HyprDirMode::Swap,
                                        ]
                                        .into_iter()
                                        .map(|m| {
                                            let on = mode == m;
                                            div()
                                                .id(gpui::ElementId::Name(
                                                    format!("ed-hydm-{m:?}").into(),
                                                ))
                                                .h(px(26.0))
                                                .px(px(10.0))
                                                .rounded(px(t.radii.sm))
                                                .bg(hsla(if on {
                                                    active_pill_bg
                                                } else {
                                                    sub_bg
                                                }))
                                                .text_color(hsla(if on {
                                                    active_pill_fg
                                                } else {
                                                    t.text.secondary
                                                }))
                                                .text_size(px(11.5))
                                                .font_weight(FontWeight::MEDIUM)
                                                .cursor_pointer()
                                                .flex()
                                                .items_center()
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(move |v, _, _, cx| {
                                                        if let Some(d) = v.editor.as_mut() {
                                                            d.hypr_dir_mode = m;
                                                            d.dispatcher = m.dispatcher().into();
                                                            if !matches!(
                                                                d.args.as_str(),
                                                                "l" | "d" | "u" | "r"
                                                            ) {
                                                                d.args = "l".into();
                                                            }
                                                            let dir_word = match d.args.as_str() {
                                                                "l" => "left",
                                                                "d" => "down",
                                                                "u" => "up",
                                                                _ => "right",
                                                            };
                                                            d.description = format!(
                                                                "{} {}",
                                                                m.verb(),
                                                                dir_word
                                                            );
                                                        }
                                                        cx.notify();
                                                    }),
                                                )
                                                .child(m.label())
                                        }),
                                    ))
                                    .child(div().flex().flex_wrap().gap(px(6.0)).children(
                                        dirs.into_iter().map(|(lbl, arg, word)| {
                                            let active = draft.dispatcher == mode.dispatcher()
                                                && draft.args == arg;
                                            div()
                                                .id(gpui::ElementId::Name(
                                                    format!("ed-hyd-{arg}").into(),
                                                ))
                                                .h(px(30.0))
                                                .px(px(12.0))
                                                .rounded(px(t.radii.sm))
                                                .bg(hsla(if active {
                                                    active_pill_bg
                                                } else {
                                                    pill_bg
                                                }))
                                                .text_color(hsla(if active {
                                                    active_pill_fg
                                                } else {
                                                    t.text.secondary
                                                }))
                                                .text_size(px(12.0))
                                                .font_weight(FontWeight::MEDIUM)
                                                .cursor_pointer()
                                                .flex()
                                                .items_center()
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(move |v, _, _, cx| {
                                                        if let Some(d) = v.editor.as_mut() {
                                                            d.dispatcher =
                                                                d.hypr_dir_mode.dispatcher().into();
                                                            d.args = arg.into();
                                                            d.description = format!(
                                                                "{} {word}",
                                                                d.hypr_dir_mode.verb()
                                                            );
                                                        }
                                                        cx.notify();
                                                    }),
                                                )
                                                .child(lbl)
                                        }),
                                    ))
                                    .into_any_element()
                            }
                            HyprGroup::Workspaces => {
                                let ws_mode = draft.hypr_ws_mode;
                                let targets = [
                                    ("1", "1"),
                                    ("2", "2"),
                                    ("3", "3"),
                                    ("4", "4"),
                                    ("5", "5"),
                                    ("6", "6"),
                                    ("7", "7"),
                                    ("8", "8"),
                                    ("9", "9"),
                                    ("10", "10"),
                                    ("← Prev", "e-1"),
                                    ("→ Next", "e+1"),
                                ];
                                let is_scratch = draft.dispatcher == "togglespecialworkspace"
                                    || draft.args == "special:magic";
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(8.0))
                                    .child(div().flex().flex_wrap().gap(px(5.0)).children(
                                        [
                                            HyprWsMode::Switch,
                                            HyprWsMode::MoveWindow,
                                            HyprWsMode::MoveSilent,
                                        ]
                                        .into_iter()
                                        .map(|m| {
                                            let on = ws_mode == m;
                                            div()
                                                .id(gpui::ElementId::Name(
                                                    format!("ed-hywm-{m:?}").into(),
                                                ))
                                                .h(px(26.0))
                                                .px(px(10.0))
                                                .rounded(px(t.radii.sm))
                                                .bg(hsla(if on {
                                                    active_pill_bg
                                                } else {
                                                    sub_bg
                                                }))
                                                .text_color(hsla(if on {
                                                    active_pill_fg
                                                } else {
                                                    t.text.secondary
                                                }))
                                                .text_size(px(11.5))
                                                .font_weight(FontWeight::MEDIUM)
                                                .cursor_pointer()
                                                .flex()
                                                .items_center()
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(move |v, _, _, cx| {
                                                        if let Some(d) = v.editor.as_mut() {
                                                            d.hypr_ws_mode = m;
                                                            let arg = if d.args.trim().is_empty()
                                                                || d.args == "magic"
                                                            {
                                                                "1".to_string()
                                                            } else {
                                                                d.args.clone()
                                                            };
                                                            d.dispatcher = m.dispatcher().into();
                                                            d.args = arg.clone();
                                                            d.description = m.describe(&arg);
                                                        }
                                                        cx.notify();
                                                    }),
                                                )
                                                .child(m.label())
                                        }),
                                    ))
                                    .child(
                                        div()
                                            .flex()
                                            .flex_wrap()
                                            .gap(px(5.0))
                                            .children(targets.into_iter().map(|(lbl, arg)| {
                                                let active = draft.dispatcher
                                                    == ws_mode.dispatcher()
                                                    && draft.args == arg;
                                                div()
                                                    .id(gpui::ElementId::Name(
                                                        format!("ed-hyws-{arg}").into(),
                                                    ))
                                                    .min_w(px(30.0))
                                                    .h(px(28.0))
                                                    .px(px(9.0))
                                                    .rounded(px(t.radii.sm))
                                                    .bg(hsla(if active {
                                                        active_pill_bg
                                                    } else {
                                                        pill_bg
                                                    }))
                                                    .text_color(hsla(if active {
                                                        active_pill_fg
                                                    } else {
                                                        t.text.secondary
                                                    }))
                                                    .text_size(px(12.0))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .cursor_pointer()
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(move |v, _, _, cx| {
                                                            if let Some(d) = v.editor.as_mut() {
                                                                d.dispatcher =
                                                                    d.hypr_ws_mode.dispatcher().into();
                                                                d.args = arg.into();
                                                                d.description =
                                                                    d.hypr_ws_mode.describe(arg);
                                                            }
                                                            cx.notify();
                                                        }),
                                                    )
                                                    .child(lbl)
                                            }))
                                            .child(
                                                div()
                                                    .id("ed-hyws-scratch")
                                                    .h(px(28.0))
                                                    .px(px(10.0))
                                                    .rounded(px(t.radii.sm))
                                                    .bg(hsla(if is_scratch {
                                                        active_pill_bg
                                                    } else {
                                                        pill_bg
                                                    }))
                                                    .text_color(hsla(if is_scratch {
                                                        active_pill_fg
                                                    } else {
                                                        t.text.secondary
                                                    }))
                                                    .text_size(px(11.5))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .cursor_pointer()
                                                    .flex()
                                                    .items_center()
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(|v, _, _, cx| {
                                                            if let Some(d) = v.editor.as_mut() {
                                                                if d.hypr_ws_mode
                                                                    == HyprWsMode::Switch
                                                                {
                                                                    d.dispatcher =
                                                                        "togglespecialworkspace"
                                                                            .into();
                                                                    d.args = "magic".into();
                                                                    d.description =
                                                                        "Toggle Scratchpad".into();
                                                                } else {
                                                                    d.dispatcher = d
                                                                        .hypr_ws_mode
                                                                        .dispatcher()
                                                                        .into();
                                                                    d.args = "special:magic".into();
                                                                    d.description =
                                                                        "Move window to Scratchpad"
                                                                            .into();
                                                                }
                                                            }
                                                            cx.notify();
                                                        }),
                                                    )
                                                    .child("Scratchpad"),
                                            ),
                                    )
                                    .into_any_element()
                            }
                            HyprGroup::ResizeLayout => {
                                let actions = [
                                    ("Wider (+60px)", "resizeactive", "60 0", "Make window wider"),
                                    (
                                        "Narrower (-60px)",
                                        "resizeactive",
                                        "-60 0",
                                        "Make window narrower",
                                    ),
                                    (
                                        "Taller (+60px)",
                                        "resizeactive",
                                        "0 60",
                                        "Make window taller",
                                    ),
                                    (
                                        "Shorter (-60px)",
                                        "resizeactive",
                                        "0 -60",
                                        "Make window shorter",
                                    ),
                                    (
                                        "Swap Master",
                                        "layoutmsg",
                                        "swapwithmaster",
                                        "Swap with master window",
                                    ),
                                    (
                                        "Monitor ←",
                                        "focusmonitor",
                                        "l",
                                        "Focus left monitor",
                                    ),
                                    (
                                        "Monitor →",
                                        "focusmonitor",
                                        "r",
                                        "Focus right monitor",
                                    ),
                                    (
                                        "WS to Monitor →",
                                        "movecurrentworkspacetomonitor",
                                        "+1",
                                        "Move workspace to next monitor",
                                    ),
                                ];
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .gap(px(6.0))
                                    .children(actions.into_iter().map(|(lbl, disp, args, desc)| {
                                        let active =
                                            draft.dispatcher == disp && draft.args == args;
                                        div()
                                            .id(gpui::ElementId::Name(
                                                format!("ed-hyrl-{lbl}").into(),
                                            ))
                                            .h(px(28.0))
                                            .px(px(10.0))
                                            .rounded(px(t.radii.sm))
                                            .bg(hsla(if active { active_pill_bg } else { pill_bg }))
                                            .text_color(hsla(if active {
                                                active_pill_fg
                                            } else {
                                                t.text.secondary
                                            }))
                                            .text_size(px(11.5))
                                            .font_weight(FontWeight::MEDIUM)
                                            .cursor_pointer()
                                            .flex()
                                            .items_center()
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(move |v, _, _, cx| {
                                                    if let Some(d) = v.editor.as_mut() {
                                                        d.dispatcher = disp.into();
                                                        d.args = args.into();
                                                        d.description = desc.into();
                                                    }
                                                    cx.notify();
                                                }),
                                            )
                                            .child(lbl)
                                    }))
                                    .into_any_element()
                            }
                            HyprGroup::Custom => div()
                                .flex()
                                .flex_wrap()
                                .gap(px(8.0))
                                .child(self.inline_text_box(
                                    "ed-field-disp",
                                    "Hyprland Dispatcher",
                                    &draft.dispatcher,
                                    "e.g. movefocus, workspace…",
                                    ActiveField::EditorDispatcher,
                                    t,
                                    cx,
                                ))
                                .child(self.inline_text_box(
                                    "ed-field-args",
                                    "Arguments (optional)",
                                    &draft.args,
                                    "e.g. l, r, 1, 0",
                                    ActiveField::EditorArgs,
                                    t,
                                    cx,
                                ))
                                .into_any_element(),
                        })
                        .into_any_element()
                }
                ActionKind::Command => {
                    let presets = [
                        ("Terminal", "alacritty", "Launch Terminal"),
                        ("Browser", "xdg-open https://", "Open Browser"),
                        ("Files", "xdg-open ~", "Open File Manager"),
                        ("Settings", "daly-settings", "Open DalySettings"),
                        ("Wallpapers", "daly-paper", "Open DalyPaper"),
                        (
                            "Screenshot Area",
                            "grim -g \"$(slurp)\" ~/Pictures/shot.png",
                            "Screenshot selected area",
                        ),
                        (
                            "Screenshot Full",
                            "grim ~/Pictures/shot.png",
                            "Screenshot full screen",
                        ),
                        (
                            "Volume +5%",
                            "wpctl set-volume @DEFAULT_AUDIO_SINK@ 5%+",
                            "Increase volume",
                        ),
                        (
                            "Volume -5%",
                            "wpctl set-volume @DEFAULT_AUDIO_SINK@ 5%-",
                            "Decrease volume",
                        ),
                        (
                            "Mute Audio",
                            "wpctl set-mute @DEFAULT_AUDIO_SINK@ toggle",
                            "Toggle audio mute",
                        ),
                        ("Play / Pause", "playerctl play-pause", "Play or pause media"),
                        ("Next Track", "playerctl next", "Skip to next track"),
                        ("Lock Screen", "hyprlock", "Lock session"),
                    ];
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(8.0))
                        .child(div().flex().flex_wrap().gap(px(5.0)).children(
                            presets.into_iter().map(|(lbl, cmd, desc)| {
                                let active = draft.command == cmd;
                                div()
                                    .id(gpui::ElementId::Name(format!("ed-cmd-{lbl}").into()))
                                    .h(px(25.0))
                                    .px(px(8.0))
                                    .rounded(px(t.radii.xs))
                                    .bg(hsla(if active { active_pill_bg } else { pill_bg }))
                                    .text_color(hsla(if active {
                                        active_pill_fg
                                    } else {
                                        t.text.secondary
                                    }))
                                    .text_size(px(11.0))
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |v, _, _, cx| {
                                            if let Some(d) = v.editor.as_mut() {
                                                d.command = cmd.into();
                                                d.description = desc.into();
                                            }
                                            cx.notify();
                                        }),
                                    )
                                    .child(lbl)
                            }),
                        ))
                        .child(self.inline_text_box(
                            "ed-field-cmd",
                            "Shell Command",
                            &draft.command,
                            "e.g. alacritty, firefox, grim…",
                            ActiveField::EditorCommand,
                            t,
                            cx,
                        ))
                        .into_any_element()
                }
            })
            // Step 3: Description
            .child(self.inline_text_box(
                "ed-field-desc",
                "Description",
                &draft.description,
                "What does this shortcut do?",
                ActiveField::EditorDescription,
                t,
                cx,
            ))
    }
}

impl Render for KeysView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.focus_handle.is_focused(window) {
            self.focus_handle.focus(window, cx);
        }

        let t = theme(cx);
        let is_dark = t.mode == ThemeMode::Dark;
        let top_inset = overlay_top_inset();
        let vw = f32::from(window.viewport_size().width);
        let compact = vw < 700.0;
        let pad_x = if compact { 14.0 } else { 24.0 };
        let canvas_bg = flat_surface_bg(is_dark).with_alpha(1.0);
        let strip_bg = flat_footer_bg(is_dark).with_alpha(1.0);
        let hover = t.hover_bg();
        let pill_bg = if is_dark {
            ColorRgba::new(1.0, 1.0, 1.0, 0.055)
        } else {
            ColorRgba::new(0.0, 0.0, 0.0, 0.048)
        };
        let active_pill_bg = if is_dark {
            ColorRgba::new(1.0, 1.0, 1.0, 0.13)
        } else {
            ColorRgba::new(0.0, 0.0, 0.0, 0.11)
        };

        let client_rounded = needs_client_window_rounding();
        let win_radius = if client_rounded {
            self.snapshot.config.window_management.rounding as f32
        } else {
            0.0
        };
        let win_border = if client_rounded {
            self.snapshot.config.window_management.border_size as f32
        } else {
            0.0
        };

        let entries = self.snapshot.config.keybinds.entries.clone();
        let profiles = self.snapshot.config.keybinds.profiles.clone();
        let active_profile = self.snapshot.config.keybinds.active_profile.clone();
        let conflicts = detect_conflicts(&entries);
        let conflict_count = conflicts.len();

        let q = self.search.trim().to_ascii_lowercase();
        let filtered: Vec<(usize, KeybindEntry)> = entries
            .iter()
            .enumerate()
            .filter(|(_, e)| {
                let cat_ok = match self.category {
                    CategoryFilter::All => true,
                    CategoryFilter::Shell => {
                        matches!(e.action, KeybindAction::DalyShellSurface { .. })
                    }
                    CategoryFilter::WindowWm => {
                        matches!(e.action, KeybindAction::HyprDispatcher { .. })
                    }
                    CategoryFilter::Apps => {
                        matches!(e.action, KeybindAction::ShellCommand { .. })
                    }
                    CategoryFilter::Conflicts => conflicts.contains(&e.id),
                };
                if !cat_ok {
                    return false;
                }
                if q.is_empty() {
                    return true;
                }
                e.description.to_ascii_lowercase().contains(&q)
                    || e.key.to_ascii_lowercase().contains(&q)
                    || e.modifiers
                        .iter()
                        .any(|m| m.to_ascii_lowercase().contains(&q))
                    || e.id.to_ascii_lowercase().contains(&q)
                    || match &e.action {
                        KeybindAction::ShellCommand { command } => {
                            command.to_ascii_lowercase().contains(&q)
                        }
                        KeybindAction::HyprDispatcher { dispatcher, args } => {
                            dispatcher.to_ascii_lowercase().contains(&q)
                                || args.to_ascii_lowercase().contains(&q)
                        }
                        KeybindAction::DalyShellSurface { surface } => {
                            surface.to_ascii_lowercase().contains(&q)
                        }
                    }
            })
            .map(|(i, e)| (i, e.clone()))
            .collect();

        let can_delete_profile = profiles.len() > 1;
        let active_profile_for_del = active_profile.clone();
        let active_profile_for_rename = active_profile.clone();

        let win_active = window.is_window_active()
            || (!self.saw_wayland_focus
                && self
                    .snapshot
                    .active_window
                    .as_ref()
                    .is_some_and(|w| w.pid as u32 == std::process::id()));

        div()
            .id("daly-keys-root")
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::on_key_down))
            .size_full()
            .bg(hsla(canvas_bg))
            .when(client_rounded, |d| {
                d.rounded(px(win_radius))
                    .overflow_hidden()
                    .when(win_border > 0.0, |d| {
                        d.border(px(win_border))
                            .border_color(hsla(app_window_border_color(win_active, &t)))
                    })
            })
            .text_color(hsla(t.text.primary))
            .font_family(t.font_ui.clone())
            .flex()
            .flex_col()
            // Top Header + Profile Strip
            .child(
                div()
                    .w_full()
                    .pt(px(top_inset + 14.0))
                    .pb(px(10.0))
                    .px(px(pad_x))
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    // Row 1: Unified Header (Title + Inline Profiles + Actions)
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .text_size(px(17.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child("DalyKeys"),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .flex_wrap()
                                            .items_center()
                                            .gap(px(4.0))
                                            .p(px(3.0))
                                            .rounded(px(t.radii.sm))
                                            .bg(hsla(strip_bg))
                                            .children(profiles.into_iter().enumerate().map(
                                                |(pi, prof)| {
                                                    let is_active = prof.name == active_profile;
                                                    let count = prof.entries.len();
                                                    let prof_name = prof.name.clone();
                                                    div()
                                                        .id(("kb-prof", pi as u64))
                                                        .h(px(24.0))
                                                        .px(px(9.0))
                                                        .rounded(px(6.0))
                                                        .bg(hsla(if is_active {
                                                            active_pill_bg
                                                        } else {
                                                            ColorRgba::new(0.0, 0.0, 0.0, 0.0)
                                                        }))
                                                        .hover(move |s| s.bg(hsla(hover)))
                                                        .cursor_pointer()
                                                        .flex()
                                                        .items_center()
                                                        .gap(px(5.0))
                                                        .on_mouse_down(
                                                            MouseButton::Left,
                                                            cx.listener(move |v, _, _, cx| {
                                                                if v.snapshot
                                                                    .config
                                                                    .keybinds
                                                                    .switch_profile(&prof_name)
                                                                {
                                                                    v.editor = None;
                                                                    v.quick_rebind_idx = None;
                                                                    v.save_and_sync(
                                                                        format!(
                                                                            "Profile: {prof_name}"
                                                                        ),
                                                                        cx,
                                                                    );
                                                                }
                                                            }),
                                                        )
                                                        .child(
                                                            div()
                                                                .text_size(px(11.5))
                                                                .font_weight(if is_active {
                                                                    FontWeight::SEMIBOLD
                                                                } else {
                                                                    FontWeight::MEDIUM
                                                                })
                                                                .text_color(hsla(if is_active {
                                                                    t.text.primary
                                                                } else {
                                                                    t.text.secondary
                                                                }))
                                                                .child(prof.name),
                                                        )
                                                        .child(
                                                            div()
                                                                .font_family(t.font_mono.clone())
                                                                .text_size(px(10.0))
                                                                .text_color(hsla(t.text.muted))
                                                                .child(format!("{count}")),
                                                        )
                                                },
                                            ))
                                            .child(
                                                div()
                                                    .id("kb-prof-new")
                                                    .h(px(24.0))
                                                    .px(px(7.0))
                                                    .rounded(px(6.0))
                                                    .hover(move |s| s.bg(hsla(hover)))
                                                    .cursor_pointer()
                                                    .flex()
                                                    .items_center()
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(|v, _, _, cx| {
                                                            v.profile_dialog =
                                                                ProfileDialogMode::Create {
                                                                    clone_current: true,
                                                                };
                                                            v.profile_name_input = "Work".into();
                                                            v.active_field =
                                                                ActiveField::ProfileName;
                                                            cx.notify();
                                                        }),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_size(px(12.0))
                                                            .font_weight(FontWeight::MEDIUM)
                                                            .text_color(hsla(t.text.secondary))
                                                            .child("+"),
                                                    ),
                                            ),
                                    )
                                    .when_some(self.status.clone(), |d, note| {
                                        d.child(Badge::new(note, BadgeTone::Neutral))
                                    }),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap(px(4.0))
                                    .flex_shrink_0()
                                    .child(
                                        Button::new("kb-prof-rename", "Rename")
                                            .variant(ButtonVariant::Ghost)
                                            .size(ButtonSize::Sm)
                                            .on_click(cx.listener(move |v, _, _, cx| {
                                                v.profile_dialog = ProfileDialogMode::Rename;
                                                v.profile_name_input =
                                                    active_profile_for_rename.clone();
                                                v.active_field = ActiveField::ProfileName;
                                                cx.notify();
                                            })),
                                    )
                                    .when(can_delete_profile, |d| {
                                        d.child(
                                            Button::new("kb-prof-del", "Delete")
                                                .variant(ButtonVariant::Ghost)
                                                .size(ButtonSize::Sm)
                                                .on_click(cx.listener(move |v, _, _, cx| {
                                                    if v.snapshot
                                                        .config
                                                        .keybinds
                                                        .delete_profile(&active_profile_for_del)
                                                    {
                                                        v.editor = None;
                                                        v.save_and_sync("Deleted profile", cx);
                                                    }
                                                })),
                                        )
                                    })
                                    .child(
                                        Button::new("kb-prof-reset", "Reset")
                                            .variant(ButtonVariant::Ghost)
                                            .size(ButtonSize::Sm)
                                            .on_click(cx.listener(|v, _, _, cx| {
                                                v.snapshot.config.keybinds.entries =
                                                    KeybindsConfig::default_entries();
                                                v.save_and_sync("Reset defaults", cx);
                                            })),
                                    )
                                    .child(
                                        Button::new("kb-export", "Export")
                                            .variant(ButtonVariant::Ghost)
                                            .size(ButtonSize::Sm)
                                            .on_click(cx.listener(|v, _, _, cx| v.export_profile(cx))),
                                    )
                                    .child(
                                        Button::new("kb-import", "Import")
                                            .variant(ButtonVariant::Ghost)
                                            .size(ButtonSize::Sm)
                                            .on_click(cx.listener(|v, _, _, cx| v.import_profile(cx))),
                                    )
                                    .child(
                                        Button::new("kb-new-shortcut", "+ Shortcut")
                                            .icon(IconName::Keyboard)
                                            .variant(ButtonVariant::Primary)
                                            .size(ButtonSize::Sm)
                                            .on_click(cx.listener(|v, _, _, cx| {
                                                v.quick_rebind_idx = None;
                                                v.profile_dialog = ProfileDialogMode::Closed;
                                                v.active_field = ActiveField::None;
                                                v.editor = Some(ShortcutDraft::new_empty());
                                                cx.notify();
                                            })),
                                    ),
                            ),
                    )
                    // Inline Profile Create / Rename Bar
                    .when(self.profile_dialog != ProfileDialogMode::Closed, |d| {
                        let is_create = matches!(
                            self.profile_dialog,
                            ProfileDialogMode::Create { .. }
                        );
                        let clone_on = matches!(
                            self.profile_dialog,
                            ProfileDialogMode::Create {
                                clone_current: true
                            }
                        );
                        d.child(
                            div()
                                .w_full()
                                .p(px(12.0))
                                .rounded(px(t.radii.md))
                                .bg(hsla(pill_bg))
                                .flex()
                                .flex_wrap()
                                .items_end()
                                .gap(px(10.0))
                                .child(self.inline_text_box(
                                    "kb-prof-input",
                                    if is_create {
                                        "New Profile Name"
                                    } else {
                                        "Rename Active Profile"
                                    },
                                    &self.profile_name_input,
                                    "e.g. Coding, Gaming, Minimal…",
                                    ActiveField::ProfileName,
                                    &t,
                                    cx,
                                ))
                                .when(is_create, |d| {
                                    d.child(
                                        Button::new(
                                            "kb-prof-clone-toggle",
                                            if clone_on {
                                                "Based on: Current"
                                            } else {
                                                "Based on: Defaults"
                                            },
                                        )
                                        .variant(ButtonVariant::Secondary)
                                        .size(ButtonSize::Sm)
                                        .on_click(cx.listener(|v, _, _, cx| {
                                            if let ProfileDialogMode::Create { clone_current } =
                                                v.profile_dialog
                                            {
                                                v.profile_dialog = ProfileDialogMode::Create {
                                                    clone_current: !clone_current,
                                                };
                                                cx.notify();
                                            }
                                        })),
                                    )
                                })
                                .child(
                                    Button::new(
                                        "kb-prof-confirm",
                                        if is_create { "Create" } else { "Save Name" },
                                    )
                                    .variant(ButtonVariant::Primary)
                                    .size(ButtonSize::Sm)
                                    .on_click(cx.listener(|v, _, _, cx| {
                                        v.commit_profile_dialog(cx);
                                    })),
                                )
                                .child(
                                    Button::new("kb-prof-cancel", "Cancel")
                                        .variant(ButtonVariant::Ghost)
                                        .size(ButtonSize::Sm)
                                        .on_click(cx.listener(|v, _, _, cx| {
                                            v.profile_dialog = ProfileDialogMode::Closed;
                                            v.active_field = ActiveField::None;
                                            cx.notify();
                                        })),
                                ),
                        )
                    }),
            )
            // Scrollable Body
            .child(
                div()
                    .id("keys-scroll-list")
                    .flex_1()
                    .overflow_y_scroll()
                    .px(px(pad_x))
                    .pb(px(28.0))
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    // Row 2: Single Unified Search + Category Filter Bar
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .justify_between()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .id("keys-search-wrap")
                                    .flex_1()
                                    .min_w(px(220.0))
                                    .cursor_text()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|v, _, _, cx| {
                                            v.active_field = ActiveField::Search;
                                            cx.notify();
                                        }),
                                    )
                                    .child(
                                        SearchField::new(
                                            "keys-search",
                                            self.search.clone(),
                                            if self.active_field == ActiveField::Search {
                                                "Type to filter shortcuts… (Esc)"
                                            } else {
                                                "Filter shortcuts… (/)"
                                            },
                                        )
                                        .focused(self.active_field == ActiveField::Search)
                                        .on_clear(cx.listener(
                                            |v, _, _, cx| {
                                                v.search.clear();
                                                v.active_field = ActiveField::None;
                                                cx.notify();
                                            },
                                        )),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap(px(4.0))
                                    .flex_shrink_0()
                                    .children(
                                        [
                                            CategoryFilter::All,
                                            CategoryFilter::Shell,
                                            CategoryFilter::WindowWm,
                                            CategoryFilter::Apps,
                                            CategoryFilter::Conflicts,
                                        ]
                                        .into_iter()
                                        .filter(|c| {
                                            *c != CategoryFilter::Conflicts
                                                || conflict_count > 0
                                                || self.category == CategoryFilter::Conflicts
                                        })
                                        .map(|cat| {
                                            let active = self.category == cat;
                                            let warn = cat == CategoryFilter::Conflicts
                                                && conflict_count > 0;
                                            div()
                                                .id(gpui::ElementId::Name(
                                                    format!("kb-cat-{cat:?}").into(),
                                                ))
                                                .h(px(28.0))
                                                .px(px(10.0))
                                                .rounded(px(t.radii.sm))
                                                .bg(hsla(if active {
                                                    if warn {
                                                        t.status.warning.with_alpha(0.22)
                                                    } else {
                                                        active_pill_bg
                                                    }
                                                } else {
                                                    pill_bg
                                                }))
                                                .hover(move |s| s.bg(hsla(hover)))
                                                .cursor_pointer()
                                                .flex()
                                                .items_center()
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(move |v, _, _, cx| {
                                                        v.category = cat;
                                                        cx.notify();
                                                    }),
                                                )
                                                .child(
                                                    div()
                                                        .text_size(px(11.5))
                                                        .font_weight(if active {
                                                            FontWeight::MEDIUM
                                                        } else {
                                                            FontWeight::NORMAL
                                                        })
                                                        .text_color(hsla(if warn {
                                                            t.status.warning
                                                        } else if active {
                                                            t.text.primary
                                                        } else {
                                                            t.text.secondary
                                                        }))
                                                        .child(cat.label(conflict_count)),
                                                )
                                        }),
                                    ),
                            ),
                    )
                    // Inline Shortcut Editor (Create or Edit)
                    .when_some(self.editor.as_ref(), |d, draft| {
                        d.child(self.render_editor_panel(draft, &t, cx))
                    })
                    // Shortcut Rows (clean borderless group — zero redundant sub-title)
                    .child(
                        SettingsGroup::new(None::<&str>)
                        .row(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .when(filtered.is_empty(), |d| {
                                    d.child(
                                        div()
                                            .px(px(14.0))
                                            .py(px(18.0))
                                            .text_size(px(12.5))
                                            .text_color(hsla(t.text.muted))
                                            .child("No shortcuts match this filter. Click + Shortcut to create one."),
                                    )
                                })
                                .children(filtered.into_iter().map(|(idx, entry)| {
                                    let conflict = conflicts.contains(&entry.id);
                                    let is_rebinding = self.quick_rebind_idx == Some(idx);
                                    let (row_icon, action_text) = match &entry.action {
                                        KeybindAction::ShellCommand { command } => {
                                            (IconName::Terminal, format!("exec · {command}"))
                                        }
                                        KeybindAction::HyprDispatcher { dispatcher, args } => (
                                            IconName::LayoutDashboard,
                                            if args.is_empty() {
                                                format!("hypr · {dispatcher}")
                                            } else {
                                                format!("hypr · {dispatcher} {args}")
                                            },
                                        ),
                                        KeybindAction::DalyShellSurface { surface } => {
                                            (IconName::Layers, format!("shell · toggle {surface}"))
                                        }
                                    };
                                    let entry_for_edit = entry.clone();

                                    div()
                                        .w_full()
                                        .px(px(12.0))
                                        .py(px(9.0))
                                        .rounded(px(t.radii.sm))
                                        .hover(move |s| s.bg(hsla(hover)))
                                        .flex()
                                        .flex_wrap()
                                        .items_center()
                                        .justify_between()
                                        .gap(px(10.0))
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(px(10.0))
                                                .flex_1()
                                                .min_w(px(170.0))
                                                .child(
                                                    div()
                                                        .w(px(28.0))
                                                        .h(px(28.0))
                                                        .rounded(px(t.radii.sm))
                                                        .bg(hsla(pill_bg))
                                                        .flex()
                                                        .items_center()
                                                        .justify_center()
                                                        .flex_shrink_0()
                                                        .child(
                                                            Icon::new(row_icon).size(13.5).color(
                                                                if conflict {
                                                                    t.status.warning
                                                                } else if entry.enabled {
                                                                    t.text.secondary
                                                                } else {
                                                                    t.text.muted
                                                                },
                                                            ),
                                                        ),
                                                )
                                                .child(
                                                    div()
                                                        .flex()
                                                        .flex_col()
                                                        .gap(px(1.5))
                                                        .min_w_0()
                                                        .flex_1()
                                                        .child(
                                                            div()
                                                                .flex()
                                                                .items_center()
                                                                .gap(px(6.0))
                                                                .child(
                                                                    div()
                                                                        .truncate()
                                                                        .text_size(px(13.0))
                                                                        .font_weight(
                                                                            FontWeight::MEDIUM,
                                                                        )
                                                                        .text_color(hsla(
                                                                            if entry.enabled {
                                                                                t.text.primary
                                                                            } else {
                                                                                t.text.muted
                                                                            },
                                                                        ))
                                                                        .child(
                                                                            entry
                                                                                .description
                                                                                .clone(),
                                                                        ),
                                                                )
                                                                .when(conflict, |d| {
                                                                    d.child(Badge::new(
                                                                        "Conflict",
                                                                        BadgeTone::Warning,
                                                                    ))
                                                                }),
                                                        )
                                                        .child(
                                                            div()
                                                                .truncate()
                                                                .text_size(px(11.0))
                                                                .text_color(hsla(t.text.muted))
                                                                .child(action_text),
                                                        ),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(px(6.0))
                                                .flex_shrink_0()
                                                // Clickable keycap for fast inline rebind
                                                .child(
                                                    div()
                                                        .id(("kb-rebind", idx as u64))
                                                        .px(px(5.0))
                                                        .py(px(3.0))
                                                        .rounded(px(t.radii.xs))
                                                        .when(is_rebinding, |d| {
                                                            d.bg(hsla(
                                                                t.accent.default.with_alpha(0.18),
                                                            ))
                                                        })
                                                        .cursor_pointer()
                                                        .hover(move |s| s.bg(hsla(hover)))
                                                        .on_mouse_down(
                                                            MouseButton::Left,
                                                            cx.listener(move |v, _, _, cx| {
                                                                v.active_field = ActiveField::None;
                                                                v.quick_rebind_idx =
                                                                    if v.quick_rebind_idx
                                                                        == Some(idx)
                                                                    {
                                                                        None
                                                                    } else {
                                                                        Some(idx)
                                                                    };
                                                                cx.notify();
                                                            }),
                                                        )
                                                        .flex()
                                                        .items_center()
                                                        .gap(px(4.0))
                                                        .when(is_rebinding, |d| {
                                                            d.child(Kbd::new("Press key…"))
                                                        })
                                                        .when(!is_rebinding, |d| {
                                                            d.children(
                                                                entry
                                                                    .modifiers
                                                                    .iter()
                                                                    .map(|m| Kbd::new(m.clone())),
                                                            )
                                                            .child(Kbd::new(entry.key.clone()))
                                                        }),
                                                )
                                                // Open full inline editor for this shortcut
                                                .child(
                                                    div()
                                                        .id(("kb-edit", idx as u64))
                                                        .h(px(24.0))
                                                        .px(px(7.0))
                                                        .rounded(px(t.radii.xs))
                                                        .flex()
                                                        .items_center()
                                                        .justify_center()
                                                        .cursor_pointer()
                                                        .hover(move |s| s.bg(hsla(hover)))
                                                        .on_mouse_down(
                                                            MouseButton::Left,
                                                            cx.listener(move |v, _, _, cx| {
                                                                v.quick_rebind_idx = None;
                                                                v.active_field = ActiveField::None;
                                                                v.editor = Some(
                                                                    ShortcutDraft::from_entry(
                                                                        idx,
                                                                        &entry_for_edit,
                                                                    ),
                                                                );
                                                                cx.notify();
                                                            }),
                                                        )
                                                        .child(
                                                            div()
                                                                .text_size(px(11.0))
                                                                .text_color(hsla(t.text.secondary))
                                                                .child("Edit"),
                                                        ),
                                                )
                                                .child(
                                                    Toggle::new(
                                                        ("kb-en", idx as u64),
                                                        entry.enabled,
                                                    )
                                                    .on_toggle(cx.listener(
                                                        move |v, next, _, cx| {
                                                            if let Some(item) = v
                                                                .snapshot
                                                                .config
                                                                .keybinds
                                                                .entries
                                                                .get_mut(idx)
                                                            {
                                                                item.enabled = *next;
                                                                v.save_and_sync("Synced", cx);
                                                            }
                                                        },
                                                    )),
                                                )
                                                .child(
                                                    div()
                                                        .id(("kb-del", idx as u64))
                                                        .w(px(24.0))
                                                        .h(px(24.0))
                                                        .rounded(px(t.radii.xs))
                                                        .flex()
                                                        .items_center()
                                                        .justify_center()
                                                        .cursor_pointer()
                                                        .hover(move |s| s.bg(hsla(hover)))
                                                        .on_mouse_down(
                                                            MouseButton::Left,
                                                            cx.listener(move |v, _, _, cx| {
                                                                if idx
                                                                    < v.snapshot
                                                                        .config
                                                                        .keybinds
                                                                        .entries
                                                                        .len()
                                                                {
                                                                    v.snapshot
                                                                        .config
                                                                        .keybinds
                                                                        .entries
                                                                        .remove(idx);
                                                                    v.editor = None;
                                                                    v.save_and_sync(
                                                                        "Shortcut deleted",
                                                                        cx,
                                                                    );
                                                                }
                                                            }),
                                                        )
                                                        .child(
                                                            Icon::new(IconName::X)
                                                                .size(12.5)
                                                                .color(t.text.muted),
                                                        ),
                                                ),
                                        )
                                        .into_any_element()
                                })),
                        ),
                    ),
            )
    }
}

fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let cfg = ConfigStore::new()
        .and_then(|s| s.load_or_create())
        .unwrap_or_default();

    gpui_platform::application()
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(move |cx: &mut App| {
            set_theme(cx, ThemeTokens::from_config(&cfg.appearance, &cfg.effects));
            let opts = ShellSurfaceSpec::desktop_window("dalyshell-keys", "DalyKeys", 920.0, 660.0);
            let cfg_clone = cfg.clone();
            spawn_window(cx, opts, move |win, cx| {
                cx.new(|cx| KeysView::new(win, cx, cfg_clone))
            });
            cx.activate(true);
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conflict_detector_flags_duplicate_chords() {
        let entries = vec![
            KeybindEntry {
                id: "a".into(),
                modifiers: vec!["SUPER".into(), "SHIFT".into()],
                key: "Space".into(),
                action: KeybindAction::DalyShellSurface {
                    surface: "launcher".into(),
                },
                description: "A".into(),
                enabled: true,
            },
            KeybindEntry {
                id: "b".into(),
                modifiers: vec!["shift".into(), "super".into()],
                key: "space".into(),
                action: KeybindAction::ShellCommand {
                    command: "alacritty".into(),
                },
                description: "B".into(),
                enabled: true,
            },
        ];
        let conflicts = detect_conflicts(&entries);
        assert!(conflicts.contains("a"));
        assert!(conflicts.contains("b"));
    }
}
