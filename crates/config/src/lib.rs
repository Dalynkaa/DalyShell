//! Centralized configuration schema, XDG path resolution, and atomic persistence
//! for DalyShell.

use directories::ProjectDirs;
use notify::{Event, RecommendedWatcher, RecursiveMode, Watcher};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use thiserror::Error;

/// Errors returned while loading, validating, or persisting DalyShell configuration.
#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("failed to resolve XDG configuration directory")]
    MissingProjectDirs,
    #[error("I/O error at {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("failed to parse TOML configuration: {0}")]
    TomlDeserialize(#[from] toml::de::Error),
    #[error("failed to serialize TOML configuration: {0}")]
    TomlSerialize(#[from] toml::ser::Error),
    #[error("filesystem watcher error: {0}")]
    Watcher(#[from] notify::Error),
}

/// Top-level color polarity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ThemeMode {
    #[default]
    Dark,
    Light,
}

/// Visual rendering intensity preset.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum VisualProfile {
    Minimal,
    #[default]
    Balanced,
    Expressive,
}

/// Bar geometry style.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum BarStyle {
    #[default]
    EdgeToEdge,
    Floating,
    SplitIslands,
}

impl BarStyle {
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::EdgeToEdge => "Edge-to-Edge",
            Self::Floating => "Floating",
            Self::SplitIslands => "Split Islands",
        }
    }
}

/// Screen edge where DalyBar is anchored.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum BarPosition {
    #[default]
    Top,
    Bottom,
}

/// Supported window management layouts.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum LayoutKind {
    #[default]
    Dwindle,
    Master,
    Scrolling,
    Monocle,
    Floating,
    Custom(String),
}

impl LayoutKind {
    /// Human-readable short display name.
    pub fn display_name(&self) -> &str {
        match self {
            Self::Dwindle => "Dwindle",
            Self::Master => "Master",
            Self::Scrolling => "Columns",
            Self::Monocle => "Monocle",
            Self::Floating => "Floating",
            Self::Custom(name) => name.as_str(),
        }
    }

    /// Hyprland layout identifier used in `general:layout` and workspace rules.
    pub fn hyprland_name(&self) -> Option<&str> {
        match self {
            Self::Dwindle => Some("dwindle"),
            Self::Master => Some("master"),
            Self::Scrolling => Some("scrolling"),
            Self::Monocle => Some("monocle"),
            Self::Floating => None,
            Self::Custom(name) => Some(name.as_str()),
        }
    }
}

/// Spring animation preset.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum SpringPreset {
    Snappy,
    #[default]
    Smooth,
    Gentle,
}

/// Appearance & typography settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppearanceConfig {
    pub theme_mode: ThemeMode,
    pub accent: String,
    pub dynamic_accent_from_media: bool,
    pub visual_profile: VisualProfile,
    pub font_ui: String,
    pub font_mono: String,
    pub corner_radius_scale: f32,
}

impl Default for AppearanceConfig {
    fn default() -> Self {
        Self {
            theme_mode: ThemeMode::Dark,
            accent: "#A78BFA".to_string(),
            dynamic_accent_from_media: false,
            visual_profile: VisualProfile::Balanced,
            font_ui: "Inter".to_string(),
            font_mono: "JetBrains Mono".to_string(),
            corner_radius_scale: 1.0,
        }
    }
}

/// DalyBar settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BarConfig {
    pub style: BarStyle,
    pub position: BarPosition,
    pub height: u32,
    /// Number of persistent numbered workspaces shown in DalyBar (`0` = dynamic / open only, `1..=10` = fixed slots).
    pub visible_workspaces: u32,
    pub show_layout_badge: bool,
    pub show_active_window: bool,
    pub show_media: bool,
    pub show_clock_seconds: bool,
    pub show_keyboard_layout: bool,
    pub show_mic_indicator: bool,
    pub adaptive_contrast: bool,
    pub modules_left: Vec<String>,
    pub modules_center: Vec<String>,
    pub modules_right: Vec<String>,
}

impl Default for BarConfig {
    fn default() -> Self {
        Self {
            style: BarStyle::EdgeToEdge,
            position: BarPosition::Top,
            height: 32,
            visible_workspaces: 5,
            show_layout_badge: false,
            show_active_window: true,
            show_media: true,
            show_clock_seconds: false,
            show_keyboard_layout: true,
            show_mic_indicator: true,
            adaptive_contrast: true,
            modules_left: vec![
                "launcher".into(),
                "workspaces".into(),
                "active_window".into(),
            ],
            modules_center: vec!["clock".into()],
            modules_right: vec![
                "media".into(),
                "keyboard".into(),
                "mic".into(),
                "tray".into(),
                "system".into(),
                "notifications".into(),
            ],
        }
    }
}

/// Application-specific window rule.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowRuleConfig {
    pub class_match: String,
    pub title_match: Option<String>,
    pub float: bool,
    pub size: Option<(u32, u32)>,
    pub workspace: Option<i32>,
}

/// Window management & Hyprland integration configuration.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WindowManagementConfig {
    pub default_layout: LayoutKind,
    pub gaps_in: u32,
    pub gaps_out: u32,
    pub border_size: u32,
    pub rounding: u32,
    pub workspace_layouts: BTreeMap<i32, LayoutKind>,
    pub floating_rules: Vec<WindowRuleConfig>,
    pub auto_sync_hyprland: bool,
}

impl Default for WindowManagementConfig {
    fn default() -> Self {
        let floating_rules = vec![
            WindowRuleConfig {
                class_match: "pavucontrol".into(),
                title_match: None,
                float: true,
                size: Some((720, 480)),
                workspace: None,
            },
            WindowRuleConfig {
                class_match: "dalyshell-settings".into(),
                title_match: None,
                float: true,
                size: Some((960, 640)),
                workspace: None,
            },
        ];
        Self {
            default_layout: LayoutKind::Dwindle,
            gaps_in: 4,
            gaps_out: 8,
            border_size: 1,
            rounding: 8,
            workspace_layouts: BTreeMap::new(),
            floating_rules,
            auto_sync_hyprland: true,
        }
    }
}

/// Launcher behavior configuration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LauncherConfig {
    pub width: u32,
    pub max_results: usize,
    pub show_footer: bool,
    pub show_preview: bool,
    pub standby_mode: bool,
    pub enable_calculator: bool,
    pub enable_file_search: bool,
    pub enable_shell_commands: bool,
}

impl Default for LauncherConfig {
    fn default() -> Self {
        Self {
            width: 620,
            max_results: 10,
            show_footer: true,
            show_preview: false,
            standby_mode: true,
            enable_calculator: true,
            enable_file_search: true,
            enable_shell_commands: true,
        }
    }
}

/// Animation engine settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AnimationConfig {
    pub enabled: bool,
    pub speed_multiplier: f32,
    pub preset: SpringPreset,
    pub respect_reduced_motion: bool,
}

impl Default for AnimationConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            speed_multiplier: 1.0,
            preset: SpringPreset::Smooth,
            respect_reduced_motion: true,
        }
    }
}

/// GPU & compositor visual effects settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct EffectsConfig {
    pub surface_opacity: f32,
    pub blur_enabled: bool,
    pub blur_radius: u32,
    pub blur_passes: u32,
    pub shadows_enabled: bool,
    pub grain_enabled: bool,
    pub bloom_enabled: bool,
    pub active_shader: String,
}

impl Default for EffectsConfig {
    fn default() -> Self {
        Self {
            surface_opacity: 0.86,
            blur_enabled: true,
            blur_radius: 6,
            blur_passes: 2,
            shadows_enabled: true,
            grain_enabled: false,
            bloom_enabled: false,
            active_shader: "subtle_grain".to_string(),
        }
    }
}

/// Notification center preferences.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NotificationsConfig {
    pub do_not_disturb: bool,
    pub auto_dnd_fullscreen: bool,
    pub auto_dnd_recording: bool,
    pub default_timeout_ms: u64,
    pub max_visible_toasts: usize,
    pub group_by_app: bool,
    pub muted_apps: Vec<String>,
}

impl Default for NotificationsConfig {
    fn default() -> Self {
        Self {
            do_not_disturb: false,
            auto_dnd_fullscreen: true,
            auto_dnd_recording: true,
            default_timeout_ms: 5000,
            max_visible_toasts: 4,
            group_by_app: true,
            muted_apps: Vec::new(),
        }
    }
}

/// Audio & media defaults.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AudioConfig {
    pub step_percent: u8,
    pub allow_overamplification: bool,
    pub show_osd_on_change: bool,
}

impl Default for AudioConfig {
    fn default() -> Self {
        Self {
            step_percent: 5,
            allow_overamplification: false,
            show_osd_on_change: true,
        }
    }
}

/// Network preferences.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NetworkConfig {
    pub show_ssid_in_bar: bool,
    pub poll_interval_secs: u64,
}

impl Default for NetworkConfig {
    fn default() -> Self {
        Self {
            show_ssid_in_bar: false,
            poll_interval_secs: 5,
        }
    }
}

/// Bluetooth preferences.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BluetoothConfig {
    pub show_battery_in_control: bool,
}

impl Default for BluetoothConfig {
    fn default() -> Self {
        Self {
            show_battery_in_control: true,
        }
    }
}

/// Saved per-monitor arrangement & scaling entry written to Hyprland monitor rules.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MonitorLayoutConfig {
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub refresh_hz: f32,
    pub scale: f32,
    pub x: i32,
    pub y: i32,
    /// Rotation transform (`0` = 0°, `1` = 90°, `2` = 180°, `3` = 270°).
    pub transform: u8,
}

impl Default for MonitorLayoutConfig {
    fn default() -> Self {
        Self {
            name: "DP-1".into(),
            width: 1920,
            height: 1080,
            refresh_hz: 60.0,
            scale: 1.0,
            x: 0,
            y: 0,
            transform: 0,
        }
    }
}

/// Display, monitor arrangement & night light preferences.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DisplayConfig {
    pub night_light_enabled: bool,
    pub night_light_temp_kelvin: u32,
    pub preferred_monitor: Option<String>,
    pub monitors: Vec<MonitorLayoutConfig>,
}

impl Default for DisplayConfig {
    fn default() -> Self {
        Self {
            night_light_enabled: false,
            night_light_temp_kelvin: 4200,
            preferred_monitor: None,
            monitors: Vec::new(),
        }
    }
}

/// Wallpaper scaling mode on Wayland outputs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum WallpaperFitMode {
    #[default]
    Fill,
    Fit,
    Center,
    Tile,
}

impl WallpaperFitMode {
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Fill => "Fill",
            Self::Fit => "Fit",
            Self::Center => "Center",
            Self::Tile => "Tile",
        }
    }
}

/// Animated wallpaper transition style (applied via `swww` on Hyprland).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum WallpaperTransition {
    #[default]
    Fade,
    Wipe,
    Grow,
    Instant,
}

impl WallpaperTransition {
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Fade => "Fade",
            Self::Wipe => "Wipe",
            Self::Grow => "Grow",
            Self::Instant => "Instant",
        }
    }
}

/// How aggressively `DalyPaper` adapts shell & ecosystem colors to the active wallpaper.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum PaletteSyncMode {
    #[default]
    MutedTonal,
    AccentOnly,
    AutoPolarity,
    VibrantAccent,
}

impl PaletteSyncMode {
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::MutedTonal => "Muted Tonal",
            Self::AccentOnly => "Accent Only",
            Self::AutoPolarity => "Auto Polarity",
            Self::VibrantAccent => "Vibrant",
        }
    }
}

/// Wallpaper manager & full ecosystem theme synchronization settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WallpaperConfig {
    pub current_path: Option<String>,
    pub folder_paths: Vec<String>,
    pub fit_mode: WallpaperFitMode,
    pub transition: WallpaperTransition,
    pub transition_ms: u32,
    pub dim_percent: u8,
    pub blur_strength: u8,
    pub dynamic_theme_sync: bool,
    pub palette_mode: PaletteSyncMode,
    pub sync_hyprlock: bool,
    pub sync_alacritty: bool,
    pub sync_kitty: bool,
    pub sync_yazi: bool,
    pub sync_gtk: bool,
    pub extracted_palette: Vec<String>,
    pub per_monitor: BTreeMap<String, String>,
    pub active_is_light: bool,
    pub auto_rotate_enabled: bool,
    pub auto_rotate_mins: u32,
    pub day_night_enabled: bool,
    pub day_wallpaper: Option<String>,
    pub night_wallpaper: Option<String>,
    pub day_start_hour: u8,
    pub night_start_hour: u8,
    pub pause_video_in_fullscreen: bool,
}

impl Default for WallpaperConfig {
    fn default() -> Self {
        Self {
            current_path: None,
            folder_paths: vec!["~/Pictures/Wallpapers".into()],
            fit_mode: WallpaperFitMode::Fill,
            transition: WallpaperTransition::Fade,
            transition_ms: 450,
            dim_percent: 12,
            blur_strength: 4,
            dynamic_theme_sync: true,
            palette_mode: PaletteSyncMode::MutedTonal,
            sync_hyprlock: true,
            sync_alacritty: true,
            sync_kitty: true,
            sync_yazi: true,
            sync_gtk: true,
            extracted_palette: Vec::new(),
            per_monitor: BTreeMap::new(),
            active_is_light: false,
            auto_rotate_enabled: false,
            auto_rotate_mins: 30,
            day_night_enabled: false,
            day_wallpaper: None,
            night_wallpaper: None,
            day_start_hour: 7,
            night_start_hour: 19,
            pause_video_in_fullscreen: true,
        }
    }
}

/// Startup application entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartupEntry {
    pub name: String,
    pub command: String,
    pub enabled: bool,
}

/// Startup applications list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct StartupConfig {
    pub entries: Vec<StartupEntry>,
}

/// Performance tuning parameters.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PerformanceConfig {
    pub standby_launcher: bool,
    pub standby_osd: bool,
    pub max_fps: u32,
    pub pause_fft_when_hidden: bool,
    pub game_mode: bool,
    pub power_profile: String,
    pub caffeine_enabled: bool,
    pub welcome_completed: bool,
}

impl Default for PerformanceConfig {
    fn default() -> Self {
        Self {
            standby_launcher: true,
            standby_osd: true,
            max_fps: 120,
            pause_fft_when_hidden: true,
            game_mode: false,
            power_profile: "balanced".into(),
            caffeine_enabled: false,
            welcome_completed: false,
        }
    }
}

/// Per-extension stored permissions & toggles.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct ExtensionPolicy {
    pub enabled: bool,
    pub allow_dynamic_accent: bool,
    pub allow_fft_stream: bool,
    pub allow_notifications: bool,
}

/// Extension platform configuration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ExtensionsConfig {
    pub enable_external_ipc: bool,
    pub enable_mpris_builtin: bool,
    pub enable_dev_project_search: bool,
    pub enable_notes_search: bool,
    pub project_roots: Vec<String>,
    pub policies: BTreeMap<String, ExtensionPolicy>,
}

impl Default for ExtensionsConfig {
    fn default() -> Self {
        let mut policies = BTreeMap::new();
        policies.insert(
            "dev.dalynkaa.dalywave".to_string(),
            ExtensionPolicy {
                enabled: true,
                allow_dynamic_accent: true,
                allow_fft_stream: true,
                allow_notifications: true,
            },
        );
        Self {
            enable_external_ipc: true,
            enable_mpris_builtin: true,
            enable_dev_project_search: true,
            enable_notes_search: true,
            project_roots: vec!["~/Documents/Develop".into(), "~/Projects".into()],
            policies,
        }
    }
}

/// A managed keyboard shortcut entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeybindEntry {
    pub id: String,
    pub modifiers: Vec<String>,
    pub key: String,
    pub action: KeybindAction,
    pub description: String,
    pub enabled: bool,
}

/// Action triggered by a shortcut.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum KeybindAction {
    ShellCommand { command: String },
    HyprDispatcher { dispatcher: String, args: String },
    DalyShellSurface { surface: String },
}

/// Named shortcut profile stored inside `KeybindsConfig`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeybindProfile {
    pub name: String,
    pub entries: Vec<KeybindEntry>,
}

/// Keyboard shortcuts configuration with named profile support.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct KeybindsConfig {
    pub main_mod: String,
    pub active_profile: String,
    pub profiles: Vec<KeybindProfile>,
    pub entries: Vec<KeybindEntry>,
}

impl KeybindsConfig {
    /// Ergonomic 2-monitor DalyShell + Dual Arrows & Vim HJKL tiling bindings.
    pub fn default_entries() -> Vec<KeybindEntry> {
        let kb = |id: &str, mods: &[&str], key: &str, action: KeybindAction, desc: &str| {
            KeybindEntry {
                id: id.into(),
                modifiers: mods.iter().map(|s| (*s).to_string()).collect(),
                key: key.into(),
                action,
                description: desc.into(),
                enabled: true,
            }
        };
        let surf = |s: &str| KeybindAction::DalyShellSurface { surface: s.into() };
        let cmd = |c: &str| KeybindAction::ShellCommand { command: c.into() };
        let hypr = |d: &str, a: &str| KeybindAction::HyprDispatcher {
            dispatcher: d.into(),
            args: a.into(),
        };

        vec![
            // --- Core DalyShell Overlays & Apps ---
            kb("launcher.toggle", &["SUPER"], "Space", surf("launcher"), "Toggle DalyLauncher"),
            kb("app.terminal", &["SUPER"], "Return", cmd("kitty"), "Launch Terminal (Kitty)"),
            kb("app.files", &["SUPER"], "E", cmd("nautilus"), "Open File Manager"),
            kb("overview.toggle", &["SUPER"], "Tab", surf("overview"), "Toggle DalyOverview"),
            kb("control.toggle", &["SUPER"], "C", surf("control"), "Toggle Quick Settings"),
            kb("notify.toggle", &["SUPER"], "N", surf("notify"), "Toggle Notification Center"),
            kb("app.paper", &["SUPER"], "W", surf("paper"), "Toggle DalyPaper Wallpaper Dock"),
            kb("app.monitor", &["SUPER"], "M", cmd("daly-mon"), "Open DalyMon System Monitor"),
            kb("app.pkg", &["SUPER", "SHIFT"], "P", cmd("daly-pkg"), "Open DalyPkg App Store"),
            kb("app.settings", &["SUPER"], "comma", cmd("daly-settings"), "Open DalySettings"),
            kb("power.toggle", &["SUPER"], "Escape", surf("power"), "Toggle Power & Session Menu"),
            kb("session.lock", &["CTRL", "ALT"], "L", cmd("hyprlock"), "Lock Screen (DalyLock)"),
            kb("shot.toggle", &["SUPER", "SHIFT"], "S", surf("shot"), "Screenshot & Screen Record HUD"),
            kb("clip.toggle", &["SUPER", "SHIFT"], "V", surf("clip"), "Toggle Clipboard History"),
            kb("color.toggle", &["SUPER", "SHIFT"], "C", surf("color"), "Toggle Color Picker"),
            // --- Scratchpad ---
            kb("wm.scratchpad.toggle", &["SUPER"], "grave", hypr("togglespecialworkspace", "scratchpad"), "Toggle Scratchpad Overlay"),
            kb("wm.scratchpad.move", &["SUPER", "SHIFT"], "grave", hypr("movetoworkspace", "special:scratchpad"), "Send Window to Scratchpad"),
            // --- Window Focus (Arrows + Vim HJKL — crosses monitors automatically) ---
            kb("window.focus_left", &["SUPER"], "Left", hypr("movefocus", "l"), "Focus window / monitor left"),
            kb("window.focus_down", &["SUPER"], "Down", hypr("movefocus", "d"), "Focus window / monitor down"),
            kb("window.focus_up", &["SUPER"], "Up", hypr("movefocus", "u"), "Focus window / monitor up"),
            kb("window.focus_right", &["SUPER"], "Right", hypr("movefocus", "r"), "Focus window / monitor right"),
            kb("window.focus_left_vim", &["SUPER"], "H", hypr("movefocus", "l"), "Focus window left (Vim)"),
            kb("window.focus_down_vim", &["SUPER"], "J", hypr("movefocus", "d"), "Focus window down (Vim)"),
            kb("window.focus_up_vim", &["SUPER"], "K", hypr("movefocus", "u"), "Focus window up (Vim)"),
            kb("window.focus_right_vim", &["SUPER"], "L", hypr("movefocus", "r"), "Focus window right (Vim)"),
            kb("window.cycle_next", &["ALT"], "Tab", hypr("cyclenext", ""), "Cycle to next window"),
            // --- Move Window (Tile & Cross-Monitor Move) ---
            kb("window.move_left", &["SUPER", "SHIFT"], "Left", hypr("movewindow", "l"), "Move window left / to left monitor"),
            kb("window.move_down", &["SUPER", "SHIFT"], "Down", hypr("movewindow", "d"), "Move window down"),
            kb("window.move_up", &["SUPER", "SHIFT"], "Up", hypr("movewindow", "u"), "Move window up"),
            kb("window.move_right", &["SUPER", "SHIFT"], "Right", hypr("movewindow", "r"), "Move window right / to right monitor"),
            kb("window.move_left_vim", &["SUPER", "SHIFT"], "H", hypr("movewindow", "l"), "Move window left (Vim)"),
            kb("window.move_down_vim", &["SUPER", "SHIFT"], "J", hypr("movewindow", "d"), "Move window down (Vim)"),
            kb("window.move_up_vim", &["SUPER", "SHIFT"], "K", hypr("movewindow", "u"), "Move window up (Vim)"),
            kb("window.move_right_vim", &["SUPER", "SHIFT"], "L", hypr("movewindow", "r"), "Move window right (Vim)"),
            // --- Swap Windows (Keep Layout Structure Intact) ---
            kb("window.swap_left", &["SUPER", "ALT"], "Left", hypr("swapwindow", "l"), "Swap window left"),
            kb("window.swap_down", &["SUPER", "ALT"], "Down", hypr("swapwindow", "d"), "Swap window down"),
            kb("window.swap_up", &["SUPER", "ALT"], "Up", hypr("swapwindow", "u"), "Swap window up"),
            kb("window.swap_right", &["SUPER", "ALT"], "Right", hypr("swapwindow", "r"), "Swap window right"),
            kb("window.swap_left_vim", &["SUPER", "ALT"], "H", hypr("swapwindow", "l"), "Swap window left (Vim)"),
            kb("window.swap_down_vim", &["SUPER", "ALT"], "J", hypr("swapwindow", "d"), "Swap window down (Vim)"),
            kb("window.swap_up_vim", &["SUPER", "ALT"], "K", hypr("swapwindow", "u"), "Swap window up (Vim)"),
            kb("window.swap_right_vim", &["SUPER", "ALT"], "L", hypr("swapwindow", "r"), "Swap window right (Vim)"),
            // --- Resize Active Window (Hold to Repeat) ---
            kb("window.resize_left", &["SUPER", "CTRL"], "Left", hypr("resizeactive", "-40 0"), "Shrink window width"),
            kb("window.resize_right", &["SUPER", "CTRL"], "Right", hypr("resizeactive", "40 0"), "Grow window width"),
            kb("window.resize_up", &["SUPER", "CTRL"], "Up", hypr("resizeactive", "0 -40"), "Shrink window height"),
            kb("window.resize_down", &["SUPER", "CTRL"], "Down", hypr("resizeactive", "0 40"), "Grow window height"),
            kb("window.resize_left_vim", &["SUPER", "CTRL"], "H", hypr("resizeactive", "-40 0"), "Shrink window width (Vim)"),
            kb("window.resize_right_vim", &["SUPER", "CTRL"], "L", hypr("resizeactive", "40 0"), "Grow window width (Vim)"),
            kb("window.resize_up_vim", &["SUPER", "CTRL"], "K", hypr("resizeactive", "0 -40"), "Shrink window height (Vim)"),
            kb("window.resize_down_vim", &["SUPER", "CTRL"], "J", hypr("resizeactive", "0 40"), "Grow window height (Vim)"),
            // --- Multi-Monitor & Per-Monitor Workspace Controls ---
            kb("monitor.focus_next", &["SUPER"], "period", hypr("focusmonitor", "+1"), "Focus next monitor"),
            kb("monitor.move_window_next", &["SUPER", "SHIFT"], "period", hypr("movewindow", "mon:+1"), "Move active window to next monitor"),
            kb("monitor.swap_workspaces", &["SUPER", "ALT"], "M", hypr("swapactiveworkspaces", "current +1"), "Swap active workspaces between monitors"),
            kb("monitor.move_ws_left", &["SUPER", "CTRL", "SHIFT"], "Left", hypr("movecurrentworkspacetomonitor", "l"), "Move current workspace to left monitor"),
            kb("monitor.move_ws_right", &["SUPER", "CTRL", "SHIFT"], "Right", hypr("movecurrentworkspacetomonitor", "r"), "Move current workspace to right monitor"),
            kb("workspace.prev_monitor", &["SUPER"], "bracketleft", hypr("workspace", "m-1"), "Previous workspace on active monitor"),
            kb("workspace.next_monitor", &["SUPER"], "bracketright", hypr("workspace", "m+1"), "Next workspace on active monitor"),
            // --- Window State & Layout ---
            kb("window.close", &["SUPER"], "Q", hypr("killactive", ""), "Close active window"),
            kb("window.fullscreen", &["SUPER"], "F", hypr("fullscreen", "0"), "Toggle true fullscreen"),
            kb("window.maximize", &["SUPER", "SHIFT"], "F", hypr("fullscreen", "1"), "Toggle maximize (keep DalyBar)"),
            kb("window.toggle_floating", &["SUPER"], "V", hypr("togglefloating", ""), "Toggle floating state"),
            kb("window.pin", &["SUPER"], "P", hypr("pin", ""), "Pin floating window across all workspaces"),
            kb("window.toggle_split", &["SUPER"], "S", hypr("layoutmsg", "togglesplit"), "Toggle split orientation (Dwindle)"),
            kb("window.center", &["SUPER", "ALT"], "C", hypr("centerwindow", ""), "Center floating window"),
        ]
    }

    /// Clean arrow-only profile for compact laptops (keeps H/J/K/L free for custom shortcuts).
    pub fn laptop_entries() -> Vec<KeybindEntry> {
        Self::default_entries()
            .into_iter()
            .filter(|e| !e.id.ends_with("_vim"))
            .collect()
    }

    /// Restore the active profile back to the latest built-in defaults while preserving custom profiles.
    pub fn reset_active_profile_to_defaults(&mut self) {
        self.ensure_profiles();
        let fresh = if self.active_profile.eq_ignore_ascii_case("Laptop") {
            Self::laptop_entries()
        } else {
            Self::default_entries()
        };
        self.entries = fresh;
        self.sync_active_profile();
    }

    /// Ensure at least one profile exists and mirrors `entries` for legacy configs.
    pub fn ensure_profiles(&mut self) {
        if self.active_profile.trim().is_empty() {
            self.active_profile = "Default".into();
        }
        if self.profiles.is_empty() {
            self.profiles.push(KeybindProfile {
                name: self.active_profile.clone(),
                entries: self.entries.clone(),
            });
            if self.active_profile != "Laptop" {
                self.profiles.push(KeybindProfile {
                    name: "Laptop".into(),
                    entries: Self::laptop_entries(),
                });
            }
        } else if !self.profiles.iter().any(|p| p.name == self.active_profile) {
            self.profiles.insert(
                0,
                KeybindProfile {
                    name: self.active_profile.clone(),
                    entries: self.entries.clone(),
                },
            );
        }
    }

    /// Persist current `entries` back into the active profile snapshot.
    pub fn sync_active_profile(&mut self) {
        self.ensure_profiles();
        if let Some(profile) = self
            .profiles
            .iter_mut()
            .find(|p| p.name == self.active_profile)
        {
            profile.entries = self.entries.clone();
        }
    }

    /// Switch active profile, saving current entries first and loading target entries.
    pub fn switch_profile(&mut self, name: &str) -> bool {
        self.sync_active_profile();
        if let Some(target) = self.profiles.iter().find(|p| p.name == name).cloned() {
            self.active_profile = target.name;
            self.entries = target.entries;
            true
        } else {
            false
        }
    }

    /// Create and activate a new named profile (optionally cloning current bindings).
    pub fn create_profile(&mut self, requested_name: String, clone_current: bool) -> String {
        self.sync_active_profile();
        let base = requested_name.trim();
        let base = if base.is_empty() { "Custom" } else { base };
        let mut name = base.to_string();
        let mut n = 2usize;
        while self
            .profiles
            .iter()
            .any(|p| p.name.eq_ignore_ascii_case(&name))
        {
            name = format!("{base} {n}");
            n += 1;
        }
        let entries = if clone_current {
            self.entries.clone()
        } else {
            Self::default_entries()
        };
        self.profiles.push(KeybindProfile {
            name: name.clone(),
            entries: entries.clone(),
        });
        self.active_profile = name.clone();
        self.entries = entries;
        name
    }

    /// Rename the currently active profile.
    pub fn rename_active_profile(&mut self, new_name: String) -> bool {
        self.sync_active_profile();
        let trimmed = new_name.trim();
        if trimmed.is_empty()
            || self
                .profiles
                .iter()
                .any(|p| p.name != self.active_profile && p.name.eq_ignore_ascii_case(trimmed))
        {
            return false;
        }
        if let Some(profile) = self
            .profiles
            .iter_mut()
            .find(|p| p.name == self.active_profile)
        {
            profile.name = trimmed.to_string();
            self.active_profile = trimmed.to_string();
            true
        } else {
            false
        }
    }

    /// Delete a profile when more than one exists, switching cleanly if active was removed.
    pub fn delete_profile(&mut self, name: &str) -> bool {
        self.ensure_profiles();
        if self.profiles.len() <= 1 {
            return false;
        }
        let before = self.profiles.len();
        self.profiles.retain(|p| p.name != name);
        if self.profiles.len() == before {
            return false;
        }
        if self.active_profile == name
            && let Some(first) = self.profiles.first().cloned()
        {
            self.active_profile = first.name;
            self.entries = first.entries;
        }
        true
    }
}

impl Default for KeybindsConfig {
    fn default() -> Self {
        let entries = Self::default_entries();
        Self {
            main_mod: "SUPER".to_string(),
            active_profile: "Default".to_string(),
            profiles: vec![
                KeybindProfile {
                    name: "Default".into(),
                    entries: entries.clone(),
                },
                KeybindProfile {
                    name: "Laptop".into(),
                    entries: Self::laptop_entries(),
                },
            ],
            entries,
        }
    }
}

/// Complete DalyShell configuration document.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct DalyConfig {
    pub schema_version: u32,
    pub appearance: AppearanceConfig,
    pub bar: BarConfig,
    pub window_management: WindowManagementConfig,
    pub launcher: LauncherConfig,
    pub animations: AnimationConfig,
    pub effects: EffectsConfig,
    pub notifications: NotificationsConfig,
    pub audio: AudioConfig,
    pub network: NetworkConfig,
    pub bluetooth: BluetoothConfig,
    pub display: DisplayConfig,
    pub startup: StartupConfig,
    pub performance: PerformanceConfig,
    pub extensions: ExtensionsConfig,
    pub keybinds: KeybindsConfig,
    pub wallpaper: WallpaperConfig,
}

impl Default for DalyConfig {
    fn default() -> Self {
        Self {
            schema_version: 1,
            appearance: AppearanceConfig::default(),
            bar: BarConfig::default(),
            window_management: WindowManagementConfig::default(),
            launcher: LauncherConfig::default(),
            animations: AnimationConfig::default(),
            effects: EffectsConfig::default(),
            notifications: NotificationsConfig::default(),
            audio: AudioConfig::default(),
            network: NetworkConfig::default(),
            bluetooth: BluetoothConfig::default(),
            display: DisplayConfig::default(),
            startup: StartupConfig::default(),
            performance: PerformanceConfig::default(),
            extensions: ExtensionsConfig::default(),
            keybinds: KeybindsConfig::default(),
            wallpaper: WallpaperConfig::default(),
        }
    }
}

impl DalyConfig {
    /// Apply a visual profile preset while keeping user-selected colors and layout intact.
    pub fn apply_visual_profile(&mut self, profile: VisualProfile) {
        self.appearance.visual_profile = profile;
        match profile {
            VisualProfile::Minimal => {
                self.effects.surface_opacity = 1.0;
                self.effects.blur_enabled = false;
                self.effects.shadows_enabled = false;
                self.effects.grain_enabled = false;
                self.effects.bloom_enabled = false;
                self.animations.enabled = true;
                self.animations.speed_multiplier = 0.35;
            }
            VisualProfile::Balanced => {
                self.effects.surface_opacity = 0.86;
                self.effects.blur_enabled = true;
                self.effects.blur_radius = 6;
                self.effects.blur_passes = 2;
                self.effects.shadows_enabled = true;
                self.effects.grain_enabled = false;
                self.effects.bloom_enabled = false;
                self.animations.enabled = true;
                self.animations.speed_multiplier = 1.0;
            }
            VisualProfile::Expressive => {
                self.effects.surface_opacity = 0.78;
                self.effects.blur_enabled = true;
                self.effects.blur_radius = 10;
                self.effects.blur_passes = 3;
                self.effects.shadows_enabled = true;
                self.effects.grain_enabled = true;
                self.effects.bloom_enabled = true;
                self.animations.enabled = true;
                self.animations.speed_multiplier = 1.0;
            }
        }
    }
}

/// Manages loading, atomic saving, and watching `config.toml`.
#[derive(Debug, Clone)]
pub struct ConfigStore {
    config_path: PathBuf,
    generated_dir: PathBuf,
    state_dir: PathBuf,
}

impl ConfigStore {
    /// Resolve XDG-compliant configuration, generated Hyprland config, and state paths.
    pub fn new() -> Result<Self, ConfigError> {
        let proj = ProjectDirs::from("dev", "dalynkaa", "dalyshell")
            .ok_or(ConfigError::MissingProjectDirs)?;
        let config_dir = proj.config_dir().to_path_buf();
        let state_dir = proj
            .state_dir()
            .unwrap_or_else(|| proj.data_local_dir())
            .to_path_buf();
        Ok(Self {
            config_path: config_dir.join("config.toml"),
            generated_dir: config_dir.join("generated"),
            state_dir,
        })
    }

    /// Create a store pointing at an explicit path (primarily for tests or custom `--config`).
    pub fn with_path(config_path: impl Into<PathBuf>) -> Self {
        let config_path = config_path.into();
        let parent = config_path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."));
        Self {
            config_path,
            generated_dir: parent.join("generated"),
            state_dir: parent.join("state"),
        }
    }

    pub fn config_path(&self) -> &Path {
        &self.config_path
    }

    pub fn generated_dir(&self) -> &Path {
        &self.generated_dir
    }

    pub fn generated_hypr_dir(&self) -> PathBuf {
        self.generated_dir.join("hypr")
    }

    pub fn generated_themes_dir(&self) -> PathBuf {
        self.generated_dir.join("themes")
    }

    pub fn default_wallpapers_dir(&self) -> PathBuf {
        if let Ok(home) = std::env::var("HOME") {
            PathBuf::from(home).join("Pictures").join("Wallpapers")
        } else {
            self.state_dir.join("wallpapers")
        }
    }

    pub fn state_dir(&self) -> &Path {
        &self.state_dir
    }

    /// Load configuration from disk, returning defaults (and writing initial file if missing).
    pub fn load_or_create(&self) -> Result<DalyConfig, ConfigError> {
        if !self.config_path.exists() {
            let default_cfg = DalyConfig::default();
            self.save(&default_cfg)?;
            return Ok(default_cfg);
        }
        self.load()
    }

    /// Load configuration from disk; falls back to error if file is unreadable or malformed.
    pub fn load(&self) -> Result<DalyConfig, ConfigError> {
        let raw = fs::read_to_string(&self.config_path).map_err(|source| ConfigError::Io {
            path: self.config_path.clone(),
            source,
        })?;
        let parsed: DalyConfig = toml::from_str(&raw)?;
        Ok(parsed)
    }

    /// Atomically serialize and write configuration to disk (`tmp` + `rename`).
    pub fn save(&self, config: &DalyConfig) -> Result<(), ConfigError> {
        if let Some(parent) = self.config_path.parent() {
            fs::create_dir_all(parent).map_err(|source| ConfigError::Io {
                path: parent.to_path_buf(),
                source,
            })?;
        }
        let encoded = toml::to_string_pretty(config)?;
        let tmp_path = self.config_path.with_extension("toml.tmp");
        fs::write(&tmp_path, encoded).map_err(|source| ConfigError::Io {
            path: tmp_path.clone(),
            source,
        })?;
        fs::rename(&tmp_path, &self.config_path).map_err(|source| ConfigError::Io {
            path: self.config_path.clone(),
            source,
        })?;
        Ok(())
    }

    /// Export the entire DalyShell setup (theme, bar, monitors, keybind profiles, wallpaper config)
    /// into a single portable `.dalyshell` bundle file.
    pub fn export_bundle(&self, config: &DalyConfig, dest: &Path) -> Result<PathBuf, ConfigError> {
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent).map_err(|source| ConfigError::Io {
                path: parent.to_path_buf(),
                source,
            })?;
        }
        let header = format!(
            "# DalyShell Portable Backup Bundle (.dalyshell)\n# Schema Version: {}\n\n",
            config.schema_version
        );
        let body = toml::to_string_pretty(config)?;
        fs::write(dest, format!("{header}{body}")).map_err(|source| ConfigError::Io {
            path: dest.to_path_buf(),
            source,
        })?;
        Ok(dest.to_path_buf())
    }

    /// Import a portable `.dalyshell` bundle file and validate it into `DalyConfig`.
    pub fn import_bundle(&self, src: &Path) -> Result<DalyConfig, ConfigError> {
        let raw = fs::read_to_string(src).map_err(|source| ConfigError::Io {
            path: src.to_path_buf(),
            source,
        })?;
        let mut parsed: DalyConfig = toml::from_str(&raw)?;
        parsed.keybinds.ensure_profiles();
        Ok(parsed)
    }

    /// Default backup bundle destination (`~/dalyshell-backup.dalyshell`).
    pub fn default_bundle_path(&self) -> PathBuf {
        if let Ok(home) = std::env::var("HOME") {
            PathBuf::from(home).join("dalyshell-backup.dalyshell")
        } else {
            self.state_dir.join("dalyshell-backup.dalyshell")
        }
    }

    /// Watch the config parent directory and invoke `on_change` whenever `config.toml` updates.
    pub fn watch<F>(&self, mut on_change: F) -> Result<RecommendedWatcher, ConfigError>
    where
        F: FnMut() + Send + 'static,
    {
        let target_name = self
            .config_path
            .file_name()
            .map(|s| s.to_os_string())
            .unwrap_or_default();
        let watch_dir = self
            .config_path
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .to_path_buf();
        if !watch_dir.exists() {
            fs::create_dir_all(&watch_dir).map_err(|source| ConfigError::Io {
                path: watch_dir.clone(),
                source,
            })?;
        }

        let mut watcher = notify::recommended_watcher(move |res: Result<Event, notify::Error>| {
            if let Ok(event) = res {
                let touches_target = event
                    .paths
                    .iter()
                    .any(|p| p.file_name().map(|n| n == target_name).unwrap_or(false));
                if touches_target && !event.kind.is_access() {
                    on_change();
                }
            }
        })?;

        watcher.watch(&watch_dir, RecursiveMode::NonRecursive)?;
        Ok(watcher)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_config_path(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        std::env::temp_dir().join(format!("dalyshell-config-test-{tag}-{nanos}/config.toml"))
    }

    #[test]
    fn default_config_roundtrip() {
        let path = temp_config_path("roundtrip");
        let store = ConfigStore::with_path(&path);
        let mut cfg = store.load_or_create().expect("create default");
        cfg.appearance.accent = "#60A5FA".into();
        cfg.bar.style = BarStyle::Floating;
        cfg.window_management.default_layout = LayoutKind::Scrolling;
        store.save(&cfg).expect("save");

        let reloaded = store.load().expect("reload");
        assert_eq!(reloaded, cfg);

        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn partial_toml_preserves_defaults() {
        let partial = r##"
            [appearance]
            theme_mode = "light"
            accent = "#34D399"
        "##;
        let parsed: DalyConfig = toml::from_str(partial).expect("parse partial");
        assert_eq!(parsed.appearance.theme_mode, ThemeMode::Light);
        assert_eq!(parsed.appearance.accent, "#34D399");
        assert_eq!(parsed.bar.height, 32);
        assert_eq!(parsed.bar.style, BarStyle::EdgeToEdge);
        assert_eq!(parsed.window_management.default_layout, LayoutKind::Dwindle);
    }

    #[test]
    fn visual_profile_updates_effects_cleanly() {
        let mut cfg = DalyConfig::default();
        cfg.apply_visual_profile(VisualProfile::Minimal);
        assert_eq!(cfg.effects.surface_opacity, 1.0);
        assert!(!cfg.effects.blur_enabled);
        assert!(!cfg.effects.shadows_enabled);

        cfg.apply_visual_profile(VisualProfile::Expressive);
        assert!(cfg.effects.blur_enabled);
        assert!(cfg.effects.grain_enabled);
        assert!(cfg.effects.bloom_enabled);
    }

    #[test]
    fn bundle_export_import_roundtrip() {
        let path = temp_config_path("bundle");
        let store = ConfigStore::with_path(&path);
        let mut cfg = DalyConfig::default();
        cfg.bar.style = BarStyle::SplitIslands;
        cfg.appearance.accent = "#34D399".into();
        cfg.performance.game_mode = true;
        cfg.wallpaper.day_night_enabled = true;

        let bundle = path.parent().unwrap().join("my.dalyshell");
        store.export_bundle(&cfg, &bundle).expect("export bundle");
        let restored = store.import_bundle(&bundle).expect("import bundle");
        assert_eq!(restored.bar.style, BarStyle::SplitIslands);
        assert_eq!(restored.appearance.accent, "#34D399");
        assert!(restored.performance.game_mode);
        assert!(restored.wallpaper.day_night_enabled);

        let _ = fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn default_and_laptop_keybinds_have_zero_conflicts() {
        for (profile, entries) in [
            ("Default", KeybindsConfig::default_entries()),
            ("Laptop", KeybindsConfig::laptop_entries()),
        ] {
            let mut seen = std::collections::HashMap::<String, String>::new();
            for entry in entries {
                let mut mods: Vec<String> = entry
                    .modifiers
                    .iter()
                    .map(|m| m.trim().to_ascii_uppercase())
                    .collect();
                mods.sort();
                let chord = format!("{}+{}", mods.join("+"), entry.key.trim().to_ascii_lowercase());
                if let Some(prev) = seen.insert(chord.clone(), entry.id.clone()) {
                    panic!(
                        "conflict in {profile} keybinds: chord '{chord}' used by both '{prev}' and '{}'",
                        entry.id
                    );
                }
            }
        }
    }
}
