//! Hyprland IPC integration (`socket1` & `socket2`), layout models, and
//! non-destructive drop-in configuration generation.

use daly_config::{DalyConfig, KeybindAction, LayoutKind};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use thiserror::Error;

/// Hyprland integration errors.
#[derive(Debug, Error)]
pub enum HyprlandError {
    #[error("Hyprland is not running or HYPRLAND_INSTANCE_SIGNATURE is not set")]
    NotRunning,
    #[error("Hyprland IPC is unavailable on this platform")]
    UnsupportedPlatform,
    #[error("IPC socket error at {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("invalid JSON from Hyprland IPC: {0}")]
    Json(#[from] serde_json::Error),
    #[error("Hyprland dispatch rejected: {0}")]
    DispatchRejected(String),
}

/// Connection status of the compositor backend.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum CompositorStatus {
    Connected { version: String },
    Disconnected { reason: String },
    UnsupportedPlatform,
}

/// Workspace snapshot from the compositor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceInfo {
    pub id: i32,
    pub name: String,
    pub monitor: String,
    pub windows: u32,
    pub active: bool,
    pub layout: LayoutKind,
}

/// Window/client snapshot from the compositor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowInfo {
    pub address: String,
    pub class: String,
    pub title: String,
    pub workspace_id: i32,
    pub workspace_name: String,
    pub floating: bool,
    pub fullscreen: bool,
    pub focused: bool,
    pub pid: i32,
    pub at: (i32, i32),
    pub size: (i32, i32),
}

/// Connected display/output snapshot.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MonitorInfo {
    pub id: i32,
    pub name: String,
    pub description: String,
    pub width: u32,
    pub height: u32,
    pub refresh_rate: f32,
    #[serde(default)]
    pub x: i32,
    #[serde(default)]
    pub y: i32,
    pub scale: f32,
    #[serde(default)]
    pub transform: u8,
    pub focused: bool,
    pub active_workspace_id: i32,
    #[serde(default)]
    pub available_modes: Vec<String>,
}

/// Parsed Hyprland `socket2` event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum HyprEvent {
    WorkspaceChanged(String),
    FocusedMon { monitor: String, workspace: String },
    ActiveWindow { class: String, title: String },
    WindowOpened { address: String },
    WindowClosed { address: String },
    ActiveLayout { keyboard: String, layout: String },
    ConfigReloaded,
    Other { name: String, data: String },
}

impl HyprEvent {
    /// Parse a single `EVENT>>DATA` line from Hyprland's `socket2`.
    pub fn parse_line(line: &str) -> Option<Self> {
        let trimmed = line.trim_end_matches(&['\r', '\n'][..]);
        let (name, data) = trimmed.split_once(">>")?;
        let event = match name {
            "workspace" | "workspacev2" => {
                let ws = data.split(',').nth(1).unwrap_or(data).to_string();
                Self::WorkspaceChanged(ws)
            }
            "focusedmon" => {
                let mut parts = data.splitn(2, ',');
                Self::FocusedMon {
                    monitor: parts.next().unwrap_or_default().to_string(),
                    workspace: parts.next().unwrap_or_default().to_string(),
                }
            }
            "activewindow" => {
                let mut parts = data.splitn(2, ',');
                Self::ActiveWindow {
                    class: parts.next().unwrap_or_default().to_string(),
                    title: parts.next().unwrap_or_default().to_string(),
                }
            }
            "openwindow" => {
                let addr = data.split(',').next().unwrap_or_default().to_string();
                Self::WindowOpened { address: addr }
            }
            "closewindow" => Self::WindowClosed {
                address: data.to_string(),
            },
            "activelayout" => {
                let mut parts = data.splitn(2, ',');
                Self::ActiveLayout {
                    keyboard: parts.next().unwrap_or_default().to_string(),
                    layout: parts.next().unwrap_or_default().to_string(),
                }
            }
            "configreloaded" => Self::ConfigReloaded,
            other => Self::Other {
                name: other.to_string(),
                data: data.to_string(),
            },
        };
        Some(event)
    }
}

/// Compositor abstraction allowing Hyprland initially and future Wayland compositors later.
pub trait CompositorBackend: Send + Sync {
    fn status(&self) -> CompositorStatus;
    fn list_workspaces(&self) -> Result<Vec<WorkspaceInfo>, HyprlandError>;
    fn list_windows(&self) -> Result<Vec<WindowInfo>, HyprlandError>;
    fn list_monitors(&self) -> Result<Vec<MonitorInfo>, HyprlandError>;
    fn active_window(&self) -> Result<Option<WindowInfo>, HyprlandError>;
    fn switch_workspace(&self, id: i32) -> Result<(), HyprlandError>;
    fn focus_window(&self, address: &str) -> Result<(), HyprlandError>;
    fn move_window_to_workspace(
        &self,
        address: &str,
        workspace_id: i32,
    ) -> Result<(), HyprlandError>;
    fn toggle_floating(&self, address: Option<&str>) -> Result<(), HyprlandError>;
    fn set_layout(&self, layout: &LayoutKind) -> Result<(), HyprlandError>;
    fn dispatch_raw(&self, dispatcher: &str, args: &str) -> Result<(), HyprlandError>;
}

/// Pure-Rust Hyprland IPC backend communicating directly with `socket1.sock`.
#[derive(Debug, Clone)]
pub struct HyprlandIpcBackend {
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    instance_dir: Option<PathBuf>,
}

impl Default for HyprlandIpcBackend {
    fn default() -> Self {
        Self::from_env()
    }
}

impl HyprlandIpcBackend {
    pub fn from_env() -> Self {
        #[cfg(target_os = "linux")]
        {
            let instance = std::env::var("HYPRLAND_INSTANCE_SIGNATURE").ok();
            let runtime_dir = std::env::var("XDG_RUNTIME_DIR")
                .ok()
                .unwrap_or_else(|| format!("/run/user/{}", unsafe_uid()));
            let instance_dir =
                instance.map(|sig| PathBuf::from(runtime_dir).join("hypr").join(sig));
            Self { instance_dir }
        }
        #[cfg(not(target_os = "linux"))]
        {
            Self { instance_dir: None }
        }
    }

    pub fn with_instance_dir(dir: PathBuf) -> Self {
        Self {
            instance_dir: Some(dir),
        }
    }

    pub fn socket1_path(&self) -> Result<PathBuf, HyprlandError> {
        #[cfg(not(target_os = "linux"))]
        {
            Err(HyprlandError::UnsupportedPlatform)
        }
        #[cfg(target_os = "linux")]
        {
            let dir = self
                .instance_dir
                .as_ref()
                .ok_or(HyprlandError::NotRunning)?;
            let sock = dir.join(".socket.sock");
            if sock.exists() {
                Ok(sock)
            } else {
                Err(HyprlandError::NotRunning)
            }
        }
    }

    pub fn socket2_path(&self) -> Result<PathBuf, HyprlandError> {
        #[cfg(not(target_os = "linux"))]
        {
            Err(HyprlandError::UnsupportedPlatform)
        }
        #[cfg(target_os = "linux")]
        {
            let dir = self
                .instance_dir
                .as_ref()
                .ok_or(HyprlandError::NotRunning)?;
            let sock = dir.join(".socket2.sock");
            if sock.exists() {
                Ok(sock)
            } else {
                Err(HyprlandError::NotRunning)
            }
        }
    }

    #[cfg(target_os = "linux")]
    fn send_socket1(&self, command: &str) -> Result<String, HyprlandError> {
        use std::io::{Read, Write};
        use std::os::unix::net::UnixStream;
        let path = self.socket1_path()?;
        let mut stream = UnixStream::connect(&path).map_err(|source| HyprlandError::Io {
            path: path.clone(),
            source,
        })?;
        stream
            .write_all(command.as_bytes())
            .map_err(|source| HyprlandError::Io {
                path: path.clone(),
                source,
            })?;
        let mut buf = String::new();
        stream
            .read_to_string(&mut buf)
            .map_err(|source| HyprlandError::Io { path, source })?;
        Ok(buf)
    }

    #[cfg(not(target_os = "linux"))]
    fn send_socket1(&self, _command: &str) -> Result<String, HyprlandError> {
        Err(HyprlandError::UnsupportedPlatform)
    }
}

#[cfg(target_os = "linux")]
fn unsafe_uid() -> u32 {
    std::fs::metadata("/proc/self")
        .map(|m| std::os::unix::fs::MetadataExt::uid(&m))
        .unwrap_or(1000)
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
#[derive(Debug, Deserialize)]
struct RawHyprVersion {
    #[serde(default)]
    tag: String,
    #[serde(default)]
    version: String,
}

#[derive(Debug, Deserialize)]
struct RawHyprWorkspace {
    id: i32,
    name: String,
    #[serde(default)]
    monitor: String,
    #[serde(default)]
    windows: u32,
    #[serde(default, rename = "tiledLayout")]
    tiled_layout: String,
}

#[derive(Debug, Deserialize)]
struct RawHyprActiveWorkspace {
    id: i32,
    #[serde(default)]
    name: String,
}

#[derive(Debug, Deserialize)]
struct RawHyprClient {
    address: String,
    #[serde(default)]
    class: String,
    #[serde(default)]
    title: String,
    workspace: RawHyprActiveWorkspace,
    #[serde(default)]
    floating: bool,
    #[serde(default)]
    fullscreen: i32,
    #[serde(default)]
    pid: i32,
    #[serde(default)]
    at: (i32, i32),
    #[serde(default)]
    size: (i32, i32),
    #[serde(default, rename = "focusHistoryID")]
    focus_history_id: i32,
}

#[derive(Debug, Deserialize)]
struct RawHyprMonitor {
    id: i32,
    name: String,
    #[serde(default)]
    description: String,
    width: u32,
    height: u32,
    #[serde(default, rename = "refreshRate")]
    refresh_rate: f32,
    #[serde(default)]
    x: i32,
    #[serde(default)]
    y: i32,
    #[serde(default)]
    scale: f32,
    #[serde(default)]
    transform: u8,
    #[serde(default)]
    focused: bool,
    #[serde(rename = "activeWorkspace")]
    active_workspace: RawHyprActiveWorkspace,
    #[serde(default, rename = "availableModes")]
    available_modes: Vec<String>,
}

fn map_layout_name(raw: &str) -> LayoutKind {
    match raw.to_ascii_lowercase().as_str() {
        "dwindle" | "" => LayoutKind::Dwindle,
        "master" => LayoutKind::Master,
        "scrolling" => LayoutKind::Scrolling,
        "monocle" => LayoutKind::Monocle,
        "floating" => LayoutKind::Floating,
        other => LayoutKind::Custom(other.to_string()),
    }
}

impl CompositorBackend for HyprlandIpcBackend {
    fn status(&self) -> CompositorStatus {
        #[cfg(not(target_os = "linux"))]
        {
            CompositorStatus::UnsupportedPlatform
        }
        #[cfg(target_os = "linux")]
        {
            match self.send_socket1("j/version") {
                Ok(raw) => match serde_json::from_str::<RawHyprVersion>(&raw) {
                    Ok(v) => {
                        let ver = if !v.version.is_empty() {
                            v.version
                        } else if !v.tag.is_empty() {
                            v.tag
                        } else {
                            "Hyprland".to_string()
                        };
                        CompositorStatus::Connected { version: ver }
                    }
                    Err(_) => CompositorStatus::Connected {
                        version: raw.trim().to_string(),
                    },
                },
                Err(err) => CompositorStatus::Disconnected {
                    reason: err.to_string(),
                },
            }
        }
    }

    fn list_workspaces(&self) -> Result<Vec<WorkspaceInfo>, HyprlandError> {
        let raw_ws = self.send_socket1("j/workspaces")?;
        let parsed: Vec<RawHyprWorkspace> = serde_json::from_str(&raw_ws)?;
        let active_id = self
            .send_socket1("j/activeworkspace")
            .ok()
            .and_then(|s| serde_json::from_str::<RawHyprActiveWorkspace>(&s).ok())
            .map(|a| a.id);

        let mut list: Vec<_> = parsed
            .into_iter()
            .filter(|w| w.id > 0)
            .map(|w| WorkspaceInfo {
                active: Some(w.id) == active_id,
                id: w.id,
                name: w.name,
                monitor: w.monitor,
                windows: w.windows,
                layout: map_layout_name(&w.tiled_layout),
            })
            .collect();
        list.sort_by_key(|w| w.id);
        Ok(list)
    }

    fn list_windows(&self) -> Result<Vec<WindowInfo>, HyprlandError> {
        let raw = self.send_socket1("j/clients")?;
        let parsed: Vec<RawHyprClient> = serde_json::from_str(&raw)?;
        Ok(parsed
            .into_iter()
            .map(|c| WindowInfo {
                address: c.address,
                class: c.class,
                title: c.title,
                workspace_id: c.workspace.id,
                workspace_name: c.workspace.name,
                floating: c.floating,
                fullscreen: c.fullscreen > 0,
                focused: c.focus_history_id == 0,
                pid: c.pid,
                at: c.at,
                size: c.size,
            })
            .collect())
    }

    fn list_monitors(&self) -> Result<Vec<MonitorInfo>, HyprlandError> {
        let raw = self.send_socket1("j/monitors")?;
        let parsed: Vec<RawHyprMonitor> = serde_json::from_str(&raw)?;
        Ok(parsed
            .into_iter()
            .map(|m| MonitorInfo {
                id: m.id,
                name: m.name,
                description: m.description,
                width: m.width,
                height: m.height,
                refresh_rate: m.refresh_rate,
                x: m.x,
                y: m.y,
                scale: m.scale,
                transform: m.transform,
                focused: m.focused,
                active_workspace_id: m.active_workspace.id,
                available_modes: m.available_modes,
            })
            .collect())
    }

    fn active_window(&self) -> Result<Option<WindowInfo>, HyprlandError> {
        let raw = self.send_socket1("j/activewindow")?;
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed == "{}" {
            return Ok(None);
        }
        let c: RawHyprClient = serde_json::from_str(trimmed)?;
        Ok(Some(WindowInfo {
            address: c.address,
            class: c.class,
            title: c.title,
            workspace_id: c.workspace.id,
            workspace_name: c.workspace.name,
            floating: c.floating,
            fullscreen: c.fullscreen > 0,
            focused: true,
            pid: c.pid,
            at: c.at,
            size: c.size,
        }))
    }

    fn switch_workspace(&self, id: i32) -> Result<(), HyprlandError> {
        self.dispatch_raw("workspace", &id.to_string())
    }

    fn focus_window(&self, address: &str) -> Result<(), HyprlandError> {
        self.dispatch_raw("focuswindow", &format!("address:{address}"))
    }

    fn move_window_to_workspace(
        &self,
        address: &str,
        workspace_id: i32,
    ) -> Result<(), HyprlandError> {
        self.dispatch_raw(
            "movetoworkspacesilent",
            &format!("{workspace_id},address:{address}"),
        )
    }

    fn toggle_floating(&self, address: Option<&str>) -> Result<(), HyprlandError> {
        let arg = address.map(|a| format!("address:{a}")).unwrap_or_default();
        self.dispatch_raw("togglefloating", &arg)
    }

    fn set_layout(&self, layout: &LayoutKind) -> Result<(), HyprlandError> {
        if let Some(name) = layout.hyprland_name() {
            self.dispatch_raw("exec", &format!("hyprctl keyword general:layout {name}"))
        } else {
            self.toggle_floating(None)
        }
    }

    fn dispatch_raw(&self, dispatcher: &str, args: &str) -> Result<(), HyprlandError> {
        let cmd = if args.is_empty() {
            format!("/dispatch {dispatcher}")
        } else {
            format!("/dispatch {dispatcher} {args}")
        };
        let resp = self.send_socket1(&cmd)?;
        if resp.trim() == "ok" || resp.trim().is_empty() {
            Ok(())
        } else {
            Err(HyprlandError::DispatchRejected(resp))
        }
    }
}

/// Hyprland configuration syntax format supported by the installed Hyprland version.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HyprlandConfigFormat {
    /// Hyprland 0.57+ Lua configuration (`dalyshell.lua`, `hl.config`, `hl.bind`, etc.).
    Lua,
    /// Legacy Hyprland `.conf` syntax (`dalyshell.conf`, `source = ...`, `bind = ...`).
    LegacyConf,
}

/// Non-destructive drop-in Hyprland config generator.
/// Never touches `~/.config/hypr/hyprland.conf` or `hyprland.lua`; writes modular
/// files under `~/.config/dalyshell/generated/hypr/`.
pub struct HyprlandConfigGenerator;

fn escape_lua_string(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

impl HyprlandConfigGenerator {
    /// Detect the configuration syntax preferred by the installed Hyprland binary.
    pub fn detect_format() -> HyprlandConfigFormat {
        if Path::new("/usr/share/hypr/hyprland.lua").exists() {
            return HyprlandConfigFormat::Lua;
        }
        if let Ok(output) = std::process::Command::new("Hyprland")
            .arg("--version")
            .output()
            && output.status.success()
        {
            let text = String::from_utf8_lossy(&output.stdout);
            if let Some(minor) = text
                .split(|c: char| !c.is_ascii_digit())
                .filter(|s| !s.is_empty())
                .nth(1)
                .and_then(|s| s.parse::<u32>().ok())
                && minor >= 57
            {
                return HyprlandConfigFormat::Lua;
            }
        }
        HyprlandConfigFormat::LegacyConf
    }

    /// Write both Hyprland 0.57+ Lua (`dalyshell.lua`) and legacy `.conf` drop-in
    /// configs into `out_dir` so any installed Hyprland version works out of the box.
    pub fn write_all(out_dir: &Path, config: &DalyConfig) -> Result<(), HyprlandError> {
        fs::create_dir_all(out_dir).map_err(|source| HyprlandError::Io {
            path: out_dir.to_path_buf(),
            source,
        })?;

        let mut files = vec![
            ("dalyshell.lua", Self::render_lua(config)),
            ("dalyshell.conf", Self::render_entry()),
            ("appearance.conf", Self::render_appearance(config)),
            ("layouts.conf", Self::render_layouts(config)),
            ("layers.conf", Self::render_layers(config)),
            ("keybinds.conf", Self::render_keybinds(config)),
        ];
        if config.wallpaper.sync_hyprlock {
            files.push(("hyprlock.conf", Self::render_hyprlock(config)));
        }

        for (name, content) in files {
            let path = out_dir.join(name);
            fs::write(&path, content).map_err(|source| HyprlandError::Io { path, source })?;
        }

        let themes_dir = out_dir
            .parent()
            .map(|p| p.join("themes"))
            .unwrap_or_else(|| out_dir.join("themes"));
        let _ = EcosystemThemeGenerator::write_all(&themes_dir, config);
        Ok(())
    }

    /// Render a complete self-contained Hyprland 0.57+ Lua drop-in module.
    pub fn render_lua(config: &DalyConfig) -> String {
        let wm = &config.window_management;
        let accent = config.appearance.accent.trim_start_matches('#');
        let accent = if accent.len() == 6 { accent } else { "A78BFA" };
        let default_layout = wm.default_layout.hyprland_name().unwrap_or("dwindle");

        let mut out = String::from(
            "-- Generated by DalyShell — DO NOT EDIT MANUALLY\n\
             -- Load this file from ~/.config/hypr/hyprland.lua:\n\
             --   dofile(os.getenv(\"HOME\") .. \"/.config/dalyshell/generated/hypr/dalyshell.lua\")\n\n",
        );

        // Saved per-monitor arrangement rules (from DalySettings -> Display)
        if !config.display.monitors.is_empty() {
            out.push_str("-- Saved display arrangement\n");
            for mon in &config.display.monitors {
                let mode = if mon.width > 0 && mon.height > 0 && mon.refresh_hz > 1.0 {
                    format!("{}x{}@{:.2}", mon.width, mon.height, mon.refresh_hz)
                } else {
                    "preferred".to_string()
                };
                let pos = format!("{}x{}", mon.x, mon.y);
                out.push_str(&format!(
                    "hl.monitor({{\n\
                     \x20   output    = \"{}\",\n\
                     \x20   mode      = \"{mode}\",\n\
                     \x20   position  = \"{pos}\",\n\
                     \x20   scale     = {:.2},\n\
                     \x20   transform = {},\n\
                     }})\n",
                    escape_lua_string(&mon.name),
                    mon.scale.clamp(0.5, 3.0),
                    mon.transform % 8,
                ));
            }
            out.push('\n');
        }

        out.push_str(&format!(
            "hl.config({{\n\
             \x20   general = {{\n\
             \x20       gaps_in = {},\n\
             \x20       gaps_out = {},\n\
             \x20       border_size = {},\n\
             \x20       layout = \"{}\",\n\
             \x20       col = {{\n\
             \x20           active_border = \"rgba({}cc)\",\n\
             \x20           inactive_border = \"rgba(262933cc)\",\n\
             \x20       }},\n\
             \x20   }},\n\
             \x20   binds = {{\n\
             \x20       window_direction_monitor_fallback = true,\n\
             \x20   }},\n\
             \x20   decoration = {{\n\
             \x20       rounding = {},\n\
             \x20       blur = {{\n\
             \x20           enabled = {},\n\
             \x20           size = {},\n\
             \x20           passes = {},\n\
             \x20       }},\n\
             \x20       shadow = {{\n\
             \x20           enabled = {},\n\
             \x20       }},\n\
             \x20   }},\n\
             \x20   animations = {{\n\
             \x20       enabled = {},\n\
             \x20   }},\n\
             }})\n\n",
            wm.gaps_in,
            wm.gaps_out,
            wm.border_size,
            escape_lua_string(default_layout),
            accent,
            wm.rounding,
            config.effects.blur_enabled,
            config.effects.blur_radius.max(1),
            config.effects.blur_passes.max(1),
            config.effects.shadows_enabled,
            config.animations.enabled,
        ));

        if config.animations.enabled {
            let (stiffness, damping) = match config.animations.preset {
                daly_config::SpringPreset::Snappy => (460.0_f32, 34.0_f32),
                daly_config::SpringPreset::Smooth => (340.0_f32, 31.0_f32),
                daly_config::SpringPreset::Gentle => (230.0_f32, 26.0_f32),
            };
            let mult = config.animations.speed_multiplier.clamp(0.25, 4.0);
            let s = |base: f32| (base / mult).clamp(0.6, 12.0);
            out.push_str(&format!(
                "-- macOS-grade fluid spring & bezier curves (synchronized with DalyShell)\n\
                 hl.curve(\"dalySpring\",  {{ type = \"spring\", mass = 1, stiffness = {stiffness:.1}, damping = {damping:.1} }})\n\
                 hl.curve(\"dalyOutExpo\", {{ type = \"bezier\", points = {{ {{0.16, 1}}, {{0.3, 1}} }} }})\n\
                 hl.curve(\"dalyFade\",    {{ type = \"bezier\", points = {{ {{0.25, 0.1}}, {{0.25, 1}} }} }})\n\
                 hl.animation({{ leaf = \"windows\",       enabled = true, speed = {:.2}, spring = \"dalySpring\" }})\n\
                 hl.animation({{ leaf = \"windowsIn\",     enabled = true, speed = {:.2}, spring = \"dalySpring\",  style = \"popin 90%\" }})\n\
                 hl.animation({{ leaf = \"windowsOut\",    enabled = true, speed = {:.2}, bezier = \"dalyOutExpo\", style = \"popin 92%\" }})\n\
                 hl.animation({{ leaf = \"fadeIn\",        enabled = true, speed = {:.2}, bezier = \"dalyFade\" }})\n\
                 hl.animation({{ leaf = \"fadeOut\",       enabled = true, speed = {:.2}, bezier = \"dalyFade\" }})\n\
                 hl.animation({{ leaf = \"layersIn\",      enabled = true, speed = {:.2}, bezier = \"dalyOutExpo\", style = \"fade\" }})\n\
                 hl.animation({{ leaf = \"layersOut\",     enabled = true, speed = {:.2}, bezier = \"dalyFade\",    style = \"fade\" }})\n\
                 hl.animation({{ leaf = \"fadeLayersIn\",  enabled = true, speed = {:.2}, bezier = \"dalyFade\" }})\n\
                 hl.animation({{ leaf = \"fadeLayersOut\", enabled = true, speed = {:.2}, bezier = \"dalyFade\" }})\n\
                 hl.animation({{ leaf = \"workspaces\",    enabled = true, speed = {:.2}, bezier = \"dalyOutExpo\", style = \"slide\" }})\n\
                 hl.animation({{ leaf = \"workspacesIn\",  enabled = true, speed = {:.2}, bezier = \"dalyOutExpo\", style = \"slide\" }})\n\
                 hl.animation({{ leaf = \"workspacesOut\", enabled = true, speed = {:.2}, bezier = \"dalyOutExpo\", style = \"slide\" }})\n\n",
                s(4.2),
                s(3.8),
                s(2.0),
                s(1.9),
                s(1.5),
                s(2.6),
                s(1.6),
                s(1.8),
                s(1.4),
                s(3.2),
                s(3.2),
                s(3.2),
            ));
        }

        for (ws_id, layout) in &wm.workspace_layouts {
            if let Some(name) = layout.hyprland_name() {
                out.push_str(&format!(
                    "hl.workspace_rule({{ workspace = \"{}\", layout = \"{}\" }})\n",
                    ws_id,
                    escape_lua_string(name)
                ));
            }
        }
        if !wm.workspace_layouts.is_empty() {
            out.push('\n');
        }

        // Smart Scratchpad & Magnetic Picture-in-Picture (PiP) rules
        out.push_str(
            "-- Smart Scratchpad & Magnetic Picture-in-Picture\n\
             hl.workspace_rule({\n\
             \x20   workspace = \"special:scratchpad\",\n\
             \x20   gaps_out = 48,\n\
             })\n\
             hl.window_rule({\n\
             \x20   name = \"dalyshell-pip\",\n\
             \x20   match = { title = \"^(Picture-in-Picture|Picture in picture)$\" },\n\
             \x20   float = true,\n\
             \x20   pin = true,\n\
             \x20   keep_aspect_ratio = true,\n\
             \x20   size = \"26% 26%\",\n\
             \x20   move = \"72% 70%\",\n\
             })\n\n",
        );

        if config.effects.blur_enabled {
            let namespaces = [
                "dalyshell-bar",
                "dalyshell-launcher",
                "dalyshell-control",
                "dalyshell-notify",
                "dalyshell-osd",
                "dalyshell-overview",
                "dalyshell-power",
                "dalyshell-clip",
                "dalyshell-shot",
                "dalyshell-color",
                "dalyshell-media",
                "dalyshell-paper-dock",
            ];
            for ns in namespaces {
                out.push_str(&format!(
                    "hl.layer_rule({{\n\
                     \x20   name = \"{ns}-blur\",\n\
                     \x20   match = {{ namespace = \"^{ns}$\" }},\n\
                     \x20   blur = true,\n\
                     \x20   ignore_alpha = 0.25,\n\
                     }})\n"
                ));
            }
            out.push('\n');
        }

        for entry in &config.keybinds.entries {
            if !entry.enabled {
                continue;
            }
            let mut chord_parts: Vec<String> = entry
                .modifiers
                .iter()
                .filter(|m| !m.trim().is_empty())
                .map(|m| match m.as_str() {
                    "$mainMod" | "$dalyMod" => config.keybinds.main_mod.clone(),
                    other => other.to_string(),
                })
                .collect();
            chord_parts.push(entry.key.clone());
            let chord = chord_parts.join(" + ");

            let (rhs, bind_opts): (String, Option<&'static str>) = match &entry.action {
                KeybindAction::DalyShellSurface { surface } => (
                    format!(
                        "hl.dsp.exec_cmd(\"{}\")",
                        escape_lua_string(&format!("dalyshell-ctl toggle {surface}"))
                    ),
                    None,
                ),
                KeybindAction::ShellCommand { command } => (
                    format!("hl.dsp.exec_cmd(\"{}\")", escape_lua_string(command)),
                    None,
                ),
                KeybindAction::HyprDispatcher { dispatcher, args } => {
                    let arg = args.trim();
                    match dispatcher.as_str() {
                        "movefocus" => {
                            if let Some(dir) = lua_direction(arg) {
                                (format!("hl.dsp.focus({{ direction = \"{dir}\" }})"), None)
                            } else {
                                (
                                    format!(
                                        "hl.dsp.exec_cmd(\"hyprctl dispatch movefocus {}\")",
                                        escape_lua_string(arg)
                                    ),
                                    None,
                                )
                            }
                        }
                        "movewindow" => {
                            if let Some(dir) = lua_direction(arg) {
                                (
                                    format!("hl.dsp.window.move({{ direction = \"{dir}\" }})"),
                                    None,
                                )
                            } else {
                                (
                                    format!(
                                        "hl.dsp.exec_cmd(\"hyprctl dispatch movewindow {}\")",
                                        escape_lua_string(arg)
                                    ),
                                    None,
                                )
                            }
                        }
                        "swapwindow" => {
                            if let Some(dir) = lua_direction(arg) {
                                (
                                    format!("hl.dsp.window.swap({{ direction = \"{dir}\" }})"),
                                    None,
                                )
                            } else {
                                (
                                    format!(
                                        "hl.dsp.exec_cmd(\"hyprctl dispatch swapwindow {}\")",
                                        escape_lua_string(arg)
                                    ),
                                    None,
                                )
                            }
                        }
                        "resizeactive" => {
                            let mut parts = arg.split_whitespace();
                            let dx = parts.next().and_then(|s| s.parse::<i32>().ok());
                            let dy = parts.next().and_then(|s| s.parse::<i32>().ok());
                            if let (Some(x), Some(y)) = (dx, dy) {
                                (
                                    format!(
                                        "hl.dsp.window.resize({{ x = {x}, y = {y}, relative = true }})"
                                    ),
                                    Some("{ repeating = true }"),
                                )
                            } else {
                                (
                                    format!(
                                        "hl.dsp.exec_cmd(\"hyprctl dispatch resizeactive {}\")",
                                        escape_lua_string(arg)
                                    ),
                                    Some("{ repeating = true }"),
                                )
                            }
                        }
                        "focusmonitor" => (
                            format!(
                                "hl.dsp.focus({{ monitor = \"{}\" }})",
                                escape_lua_string(arg)
                            ),
                            None,
                        ),
                        "movecurrentworkspacetomonitor" => (
                            format!(
                                "hl.dsp.workspace.move({{ monitor = \"{}\" }})",
                                escape_lua_string(arg)
                            ),
                            None,
                        ),
                        "swapactiveworkspaces" => {
                            let mut parts = arg.split_whitespace();
                            let m1 = parts.next().unwrap_or("current");
                            let m2 = parts.next().unwrap_or("+1");
                            (
                                format!(
                                    "hl.dsp.workspace.swap_monitors({{ monitor1 = \"{}\", monitor2 = \"{}\" }})",
                                    escape_lua_string(m1),
                                    escape_lua_string(m2),
                                ),
                                None,
                            )
                        }
                        "togglefloating" => {
                            ("hl.dsp.window.float({ action = \"toggle\" })".into(), None)
                        }
                        "killactive" => ("hl.dsp.window.close()".into(), None),
                        "pin" => ("hl.dsp.window.pin()".into(), None),
                        "centerwindow" => ("hl.dsp.window.center()".into(), None),
                        "cyclenext" => ("hl.dsp.window.cycle_next()".into(), None),
                        "fullscreen" => {
                            if arg == "1" || arg.eq_ignore_ascii_case("maximized") {
                                (
                                    "hl.dsp.window.fullscreen({ mode = \"maximized\" })".into(),
                                    None,
                                )
                            } else {
                                (
                                    "hl.dsp.window.fullscreen({ mode = \"fullscreen\" })".into(),
                                    None,
                                )
                            }
                        }
                        "togglesplit" => ("hl.dsp.layout(\"togglesplit\")".into(), None),
                        "layoutmsg" => (
                            format!("hl.dsp.layout(\"{}\")", escape_lua_string(arg)),
                            None,
                        ),
                        "workspace" => {
                            if let Ok(num) = arg.parse::<i32>() {
                                (format!("hl.dsp.focus({{ workspace = {num} }})"), None)
                            } else {
                                (
                                    format!(
                                        "hl.dsp.focus({{ workspace = \"{}\" }})",
                                        escape_lua_string(arg)
                                    ),
                                    None,
                                )
                            }
                        }
                        "movetoworkspace" | "movetoworkspacesilent" => {
                            if let Ok(num) = arg.parse::<i32>() {
                                (format!("hl.dsp.window.move({{ workspace = {num} }})"), None)
                            } else {
                                (
                                    format!(
                                        "hl.dsp.window.move({{ workspace = \"{}\" }})",
                                        escape_lua_string(arg)
                                    ),
                                    None,
                                )
                            }
                        }
                        "togglespecialworkspace" => (
                            format!(
                                "hl.dsp.workspace.toggle_special(\"{}\")",
                                escape_lua_string(arg)
                            ),
                            None,
                        ),
                        other => {
                            let cmd = if arg.is_empty() {
                                format!("hyprctl dispatch {other}")
                            } else {
                                format!("hyprctl dispatch {other} {arg}")
                            };
                            (
                                format!("hl.dsp.exec_cmd(\"{}\")", escape_lua_string(&cmd)),
                                None,
                            )
                        }
                    }
                }
            };

            if let Some(opts) = bind_opts {
                out.push_str(&format!(
                    "-- {}\nhl.bind(\"{}\", {rhs}, {opts})\n",
                    entry.description.replace('\n', " "),
                    escape_lua_string(&chord),
                ));
            } else {
                out.push_str(&format!(
                    "-- {}\nhl.bind(\"{}\", {rhs})\n",
                    entry.description.replace('\n', " "),
                    escape_lua_string(&chord),
                ));
            }
        }

        // Standard numeric workspaces (1-9), wheel scroll, floating mouse drag/resize, & media keys
        let mod_key = escape_lua_string(&config.keybinds.main_mod);
        out.push_str(&format!(
            "\n-- Workspaces 1..9 & mouse wheel navigation\n\
             for i = 1, 9 do\n\
             \x20   hl.bind(\"{mod_key} + \" .. i, hl.dsp.focus({{ workspace = i }}))\n\
             \x20   hl.bind(\"{mod_key} + SHIFT + \" .. i, hl.dsp.window.move({{ workspace = i }}))\n\
             end\n\
             hl.bind(\"{mod_key} + mouse_down\", hl.dsp.focus({{ workspace = \"e+1\" }}))\n\
             hl.bind(\"{mod_key} + mouse_up\", hl.dsp.focus({{ workspace = \"e-1\" }}))\n\
             \n-- Floating window mouse drag & resize\n\
             hl.bind(\"{mod_key} + mouse:272\", hl.dsp.window.drag(), {{ mouse = true }})\n\
             hl.bind(\"{mod_key} + mouse:273\", hl.dsp.window.resize(), {{ mouse = true }})\n\
             \n-- Hardware volume, brightness & media keys\n\
             hl.bind(\"XF86AudioRaiseVolume\", hl.dsp.exec_cmd(\"wpctl set-volume -l 1 @DEFAULT_AUDIO_SINK@ 5%+\"), {{ locked = true, repeating = true }})\n\
             hl.bind(\"XF86AudioLowerVolume\", hl.dsp.exec_cmd(\"wpctl set-volume @DEFAULT_AUDIO_SINK@ 5%-\"), {{ locked = true, repeating = true }})\n\
             hl.bind(\"XF86AudioMute\", hl.dsp.exec_cmd(\"wpctl set-mute @DEFAULT_AUDIO_SINK@ toggle\"), {{ locked = true }})\n\
             hl.bind(\"XF86AudioMicMute\", hl.dsp.exec_cmd(\"wpctl set-mute @DEFAULT_AUDIO_SOURCE@ toggle\"), {{ locked = true }})\n\
             hl.bind(\"XF86MonBrightnessUp\", hl.dsp.exec_cmd(\"brightnessctl -e4 -n2 set 5%+\"), {{ locked = true, repeating = true }})\n\
             hl.bind(\"XF86MonBrightnessDown\", hl.dsp.exec_cmd(\"brightnessctl -e4 -n2 set 5%-\"), {{ locked = true, repeating = true }})\n\
             hl.bind(\"XF86AudioPlay\", hl.dsp.exec_cmd(\"playerctl play-pause\"), {{ locked = true }})\n\
             hl.bind(\"XF86AudioPause\", hl.dsp.exec_cmd(\"playerctl play-pause\"), {{ locked = true }})\n\
             hl.bind(\"XF86AudioNext\", hl.dsp.exec_cmd(\"playerctl next\"), {{ locked = true }})\n\
             hl.bind(\"XF86AudioPrev\", hl.dsp.exec_cmd(\"playerctl previous\"), {{ locked = true }})\n"
        ));

        out
    }

    pub fn render_entry() -> String {
        [
            "# Generated by DalyShell — DO NOT EDIT MANUALLY",
            "# Source this file from ~/.config/hypr/hyprland.conf:",
            "#   source = ~/.config/dalyshell/generated/hypr/dalyshell.conf",
            "",
            "source = ./appearance.conf",
            "source = ./layouts.conf",
            "source = ./layers.conf",
            "source = ./keybinds.conf",
            "",
        ]
        .join("\n")
    }

    pub fn render_appearance(config: &DalyConfig) -> String {
        let wm = &config.window_management;
        let accent = config.appearance.accent.trim_start_matches('#');
        let blur = if config.effects.blur_enabled {
            "true"
        } else {
            "false"
        };
        let shadows = if config.effects.shadows_enabled {
            "true"
        } else {
            "false"
        };
        let anims = if config.animations.enabled {
            "yes"
        } else {
            "no"
        };
        let mult = config.animations.speed_multiplier.clamp(0.25, 4.0);
        let s = |base: f32| (base / mult).clamp(0.6, 12.0);
        format!(
            "# DalyShell Appearance & Effects\ngeneral {{\n    gaps_in = {}\n    gaps_out = {}\n    border_size = {}\n    col.active_border = rgb({})\n    col.inactive_border = rgb(30333D)\n}}\n\ndecoration {{\n    rounding = {}\n    blur {{\n        enabled = {}\n        size = {}\n        passes = {}\n    }}\n    shadow {{\n        enabled = {}\n    }}\n}}\n\nanimations {{\n    enabled = {}\n    bezier = dalyOutExpo, 0.16, 1, 0.3, 1\n    bezier = dalyFade, 0.25, 0.1, 0.25, 1\n    animation = windows, 1, {:.2}, dalyOutExpo, popin 90%\n    animation = windowsOut, 1, {:.2}, dalyFade, popin 92%\n    animation = fade, 1, {:.2}, dalyFade\n    animation = layers, 1, {:.2}, dalyOutExpo, fade\n    animation = workspaces, 1, {:.2}, dalyOutExpo, slide\n}}\n",
            wm.gaps_in,
            wm.gaps_out,
            wm.border_size,
            accent,
            wm.rounding,
            blur,
            config.effects.blur_radius,
            config.effects.blur_passes,
            shadows,
            anims,
            s(3.8),
            s(2.0),
            s(1.9),
            s(2.6),
            s(3.2),
        )
    }

    pub fn render_layouts(config: &DalyConfig) -> String {
        let mut out = String::from("# DalyShell Window Layouts\ngeneral {\n");
        let default_layout = config
            .window_management
            .default_layout
            .hyprland_name()
            .unwrap_or("dwindle");
        out.push_str(&format!("    layout = {default_layout}\n}}\n\n"));

        for (ws_id, layout) in &config.window_management.workspace_layouts {
            if let Some(name) = layout.hyprland_name() {
                out.push_str(&format!("workspace = {ws_id}, layout:{name}\n"));
            }
        }
        out.push_str(
            "\n# Smart Scratchpad & Magnetic Picture-in-Picture\n\
             workspace = special:scratchpad, gapsout:48\n\
             windowrulev2 = float, title:^(Picture-in-Picture|Picture in picture)$\n\
             windowrulev2 = pin, title:^(Picture-in-Picture|Picture in picture)$\n\
             windowrulev2 = keepaspectratio, title:^(Picture-in-Picture|Picture in picture)$\n\
             windowrulev2 = size 26% 26%, title:^(Picture-in-Picture|Picture in picture)$\n\
             windowrulev2 = move 72% 70%, title:^(Picture-in-Picture|Picture in picture)$\n",
        );
        out
    }

    pub fn render_layers(config: &DalyConfig) -> String {
        let mut out = String::from("# DalyShell Wayland Layer-Shell Rules\n");
        let namespaces = [
            "dalyshell-bar",
            "dalyshell-launcher",
            "dalyshell-control",
            "dalyshell-notify",
            "dalyshell-osd",
            "dalyshell-overview",
            "dalyshell-power",
            "dalyshell-clip",
            "dalyshell-shot",
            "dalyshell-color",
            "dalyshell-media",
            "dalyshell-paper-dock",
        ];
        for ns in namespaces {
            if config.effects.blur_enabled {
                out.push_str(&format!("layerrule = blur on, match:namespace {ns}\n"));
                out.push_str(&format!(
                    "layerrule = ignore_alpha 0.25, match:namespace {ns}\n"
                ));
            }
        }
        out
    }

    pub fn render_keybinds(config: &DalyConfig) -> String {
        let mut out = format!(
            "# DalyShell Managed Keybindings\n$dalyMod = {}\n\n",
            config.keybinds.main_mod
        );
        for entry in &config.keybinds.entries {
            if !entry.enabled {
                continue;
            }
            let mods = entry.modifiers.join(" ");
            let action = match &entry.action {
                KeybindAction::ShellCommand { command } => format!("exec, {command}"),
                KeybindAction::HyprDispatcher { dispatcher, args } => {
                    if args.is_empty() {
                        dispatcher.clone()
                    } else {
                        format!("{dispatcher}, {args}")
                    }
                }
                KeybindAction::DalyShellSurface { surface } => {
                    format!("exec, dalyshell-ctl toggle {surface}")
                }
            };
            out.push_str(&format!(
                "# {}\nbind = {mods}, {}, {action}\n",
                entry.description, entry.key
            ));
        }
        out.push_str(
            "\n# Workspaces 1..9\n\
             bind = $dalyMod, 1, workspace, 1\n\
             bind = $dalyMod, 2, workspace, 2\n\
             bind = $dalyMod, 3, workspace, 3\n\
             bind = $dalyMod, 4, workspace, 4\n\
             bind = $dalyMod, 5, workspace, 5\n\
             bind = $dalyMod, 6, workspace, 6\n\
             bind = $dalyMod, 7, workspace, 7\n\
             bind = $dalyMod, 8, workspace, 8\n\
             bind = $dalyMod, 9, workspace, 9\n\
             bind = $dalyMod SHIFT, 1, movetoworkspace, 1\n\
             bind = $dalyMod SHIFT, 2, movetoworkspace, 2\n\
             bind = $dalyMod SHIFT, 3, movetoworkspace, 3\n\
             bind = $dalyMod SHIFT, 4, movetoworkspace, 4\n\
             bind = $dalyMod SHIFT, 5, movetoworkspace, 5\n\
             bind = $dalyMod SHIFT, 6, movetoworkspace, 6\n\
             bind = $dalyMod SHIFT, 7, movetoworkspace, 7\n\
             bind = $dalyMod SHIFT, 8, movetoworkspace, 8\n\
             bind = $dalyMod SHIFT, 9, movetoworkspace, 9\n\
             bind = $dalyMod, mouse_down, workspace, e+1\n\
             bind = $dalyMod, mouse_up, workspace, e-1\n\
             \n# Floating window mouse drag & resize\n\
             bindm = $dalyMod, mouse:272, movewindow\n\
             bindm = $dalyMod, mouse:273, resizewindow\n",
        );
        out
    }

    /// DalyLock Sync: generate a crisp macOS-inspired Flat Dark/Light `hyprlock.conf`.
    /// Blurred wallpaper renders across ALL monitors (`background { monitor = }`), while
    /// clock, user greeting, password capsule, layout & media appear ONLY on the Primary monitor.
    pub fn render_hyprlock(config: &DalyConfig) -> String {
        let is_dark = config.appearance.theme_mode == daly_config::ThemeMode::Dark;
        let raw_accent = config.appearance.accent.trim_start_matches('#');
        let accent = if raw_accent.len() == 6 {
            raw_accent
        } else {
            "A78BFA"
        };
        let font = &config.appearance.font_ui;
        let wp_path = config
            .wallpaper
            .current_path
            .as_deref()
            .filter(|p| {
                let low = p.to_ascii_lowercase();
                !(low.ends_with(".mp4")
                    || low.ends_with(".webm")
                    || low.ends_with(".mkv")
                    || low.ends_with(".gif"))
            })
            .unwrap_or("screenshot");

        // Resolve primary display so the unlock UI never duplicates across secondary monitors.
        let primary_monitor = config
            .display
            .preferred_monitor
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .or_else(|| {
                config
                    .display
                    .monitors
                    .iter()
                    .find(|m| m.x == 0 && m.y == 0)
                    .or_else(|| {
                        config
                            .display
                            .monitors
                            .iter()
                            .max_by_key(|m| (m.width as u64) * (m.height as u64))
                    })
                    .or_else(|| config.display.monitors.first())
                    .map(|m| m.name.as_str())
            })
            .unwrap_or("");

        let blur_passes = (config.wallpaper.blur_strength as u32 / 2).clamp(2, 4);
        let blur_size = (config.wallpaper.blur_strength as u32 + 3).clamp(4, 12);
        let brightness = (1.0 - (config.wallpaper.dim_percent as f32 / 100.0) * 0.65).clamp(0.32, 0.88);
        let (fg_rgb, date_rgba, muted_rgb, pill_bg, pill_border) = if is_dark {
            (
                "rgb(245, 246, 250)",
                "rgba(240, 241, 244, 0.80)",
                "rgba(205, 210, 224, 0.72)",
                "rgba(14, 15, 20, 0.72)",
                "rgba(255, 255, 255, 0.16)",
            )
        } else {
            (
                "rgb(20, 22, 28)",
                "rgba(24, 27, 36, 0.76)",
                "rgba(66, 71, 86, 0.78)",
                "rgba(248, 249, 251, 0.84)",
                "rgba(0, 0, 0, 0.14)",
            )
        };

        format!(
            "# Generated by DalyShell (DalyLock Sync) — DO NOT EDIT MANUALLY\n\
             # Link or source from ~/.config/hypr/hyprlock.conf\n\
             # Secondary monitors show only the clean blurred wallpaper; login UI appears only on Primary ({primary_monitor_note}).\n\n\
             general {{\n\
             \x20   hide_cursor = true\n\
             \x20   grace = 2\n\
             \x20   no_fade_in = false\n\
             \x20   disable_loading_bar = true\n\
             }}\n\n\
             # Calm blurred wallpaper across ALL connected monitors\n\
             background {{\n\
             \x20   monitor =\n\
             \x20   path = {wp_path}\n\
             \x20   blur_passes = {blur_passes}\n\
             \x20   blur_size = {blur_size}\n\
             \x20   brightness = {brightness:.2}\n\
             \x20   contrast = 0.96\n\
             \x20   vibrancy = 0.12\n\
             }}\n\n\
             # Upper-third Date (Primary display only)\n\
             label {{\n\
             \x20   monitor = {primary_monitor}\n\
             \x20   text = cmd[update:60000] date +\"%A, %d %B\"\n\
             \x20   color = {date_rgba}\n\
             \x20   font_size = 16\n\
             \x20   font_family = {font} Medium\n\
             \x20   shadow_passes = 1\n\
             \x20   shadow_size = 4\n\
             \x20   shadow_color = rgba(0, 0, 0, 0.35)\n\
             \x20   position = 0, -124\n\
             \x20   halign = center\n\
             \x20   valign = top\n\
             }}\n\n\
             # Upper-third Sleek Clock (Primary display only)\n\
             label {{\n\
             \x20   monitor = {primary_monitor}\n\
             \x20   text = $TIME\n\
             \x20   color = {fg_rgb}\n\
             \x20   font_size = 88\n\
             \x20   font_family = {font} SemiBold\n\
             \x20   shadow_passes = 2\n\
             \x20   shadow_size = 6\n\
             \x20   shadow_color = rgba(0, 0, 0, 0.36)\n\
             \x20   position = 0, -152\n\
             \x20   halign = center\n\
             \x20   valign = top\n\
             }}\n\n\
             # Lower-third User Label (Primary display only)\n\
             label {{\n\
             \x20   monitor = {primary_monitor}\n\
             \x20   text = $USER\n\
             \x20   color = {date_rgba}\n\
             \x20   font_size = 13\n\
             \x20   font_family = {font} Medium\n\
             \x20   shadow_passes = 1\n\
             \x20   shadow_size = 3\n\
             \x20   shadow_color = rgba(0, 0, 0, 0.35)\n\
             \x20   position = 0, 178\n\
             \x20   halign = center\n\
             \x20   valign = bottom\n\
             }}\n\n\
             # Lower-third Frosted Capsule Password Field (Primary display only)\n\
             input-field {{\n\
             \x20   monitor = {primary_monitor}\n\
             \x20   size = 248, 42\n\
             \x20   outline_thickness = 1\n\
             \x20   dots_size = 0.22\n\
             \x20   dots_spacing = 0.28\n\
             \x20   dots_center = true\n\
             \x20   outer_color = {pill_border}\n\
             \x20   inner_color = {pill_bg}\n\
             \x20   font_color = {fg_rgb}\n\
             \x20   fade_on_empty = false\n\
             \x20   rounding = -1\n\
             \x20   placeholder_text = <span foreground=\"##8E93A0\">Enter password</span>\n\
             \x20   check_color = rgba({accent}ee)\n\
             \x20   fail_color = rgba(F87171ee)\n\
             \x20   fail_text = <span foreground=\"##F87171\">Incorrect password</span>\n\
             \x20   position = 0, 122\n\
             \x20   halign = center\n\
             \x20   valign = bottom\n\
             }}\n\n\
             # Quiet Keyboard Layout Indicator (Primary display only)\n\
             label {{\n\
             \x20   monitor = {primary_monitor}\n\
             \x20   text = $LAYOUT\n\
             \x20   color = {muted_rgb}\n\
             \x20   font_size = 11\n\
             \x20   font_family = {font} Medium\n\
             \x20   position = 0, 86\n\
             \x20   halign = center\n\
             \x20   valign = bottom\n\
             }}\n\n\
             # Subtle Now Playing Track (Primary display only)\n\
             label {{\n\
             \x20   monitor = {primary_monitor}\n\
             \x20   text = cmd[update:4000] playerctl metadata --format '{{{{title}}}}  ·  {{{{artist}}}}' 2>/dev/null || true\n\
             \x20   color = {muted_rgb}\n\
             \x20   font_size = 12\n\
             \x20   font_family = {font}\n\
             \x20   position = 0, 32\n\
             \x20   halign = center\n\
             \x20   valign = bottom\n\
             }}\n",
            primary_monitor_note = if primary_monitor.is_empty() {
                "auto"
            } else {
                primary_monitor
            }
        )
    }
}

/// Synchronizes DalyShell's active palette, accent, and typography into drop-in themes
/// for Alacritty, Kitty, Yazi, and GTK3/GTK4 without overwriting user main configs.
pub struct EcosystemThemeGenerator;

impl EcosystemThemeGenerator {
    pub fn write_all(themes_dir: &Path, config: &DalyConfig) -> Result<(), HyprlandError> {
        fs::create_dir_all(themes_dir).map_err(|source| HyprlandError::Io {
            path: themes_dir.to_path_buf(),
            source,
        })?;
        let wp = &config.wallpaper;
        if wp.sync_alacritty {
            let p = themes_dir.join("alacritty.toml");
            fs::write(&p, Self::render_alacritty(config))
                .map_err(|source| HyprlandError::Io { path: p, source })?;
        }
        if wp.sync_kitty {
            let p = themes_dir.join("kitty.conf");
            fs::write(&p, Self::render_kitty(config))
                .map_err(|source| HyprlandError::Io { path: p, source })?;
            #[cfg(target_os = "linux")]
            {
                // Live hot-reload every running Kitty window when theme/accent/opacity changes.
                let _ = std::process::Command::new("pkill")
                    .args(["-USR1", "-x", "kitty"])
                    .status();
            }
        }
        {
            let p = themes_dir.join("starship.toml");
            fs::write(&p, Self::render_starship(config))
                .map_err(|source| HyprlandError::Io { path: p, source })?;
        }
        if wp.sync_yazi {
            let p = themes_dir.join("yazi-theme.toml");
            fs::write(&p, Self::render_yazi(config))
                .map_err(|source| HyprlandError::Io { path: p, source })?;
        }
        if wp.sync_gtk {
            let p = themes_dir.join("gtk-colors.css");
            fs::write(&p, Self::render_gtk_css(config))
                .map_err(|source| HyprlandError::Io { path: p, source })?;
        }
        Ok(())
    }

    fn palette_hex(config: &DalyConfig) -> (&'static str, &'static str, &'static str, &'static str, String) {
        let is_dark = config.appearance.theme_mode == daly_config::ThemeMode::Dark;
        let raw = config.appearance.accent.trim_start_matches('#');
        let accent = if raw.len() == 6 {
            format!("#{raw}")
        } else {
            "#A78BFA".into()
        };
        if is_dark {
            ("#101116", "#1A1D26", "#ECEEF4", "#7C8292", accent)
        } else {
            ("#F8F9FB", "#E9ECF2", "#14161C", "#5C616E", accent)
        }
    }

    fn terminal_mono_font(config: &DalyConfig) -> String {
        let raw = config.appearance.font_mono.trim();
        if raw.is_empty() || raw.eq_ignore_ascii_case("JetBrains Mono") {
            "JetBrainsMono Nerd Font".into()
        } else {
            raw.to_string()
        }
    }

    pub fn render_alacritty(config: &DalyConfig) -> String {
        let (bg, surf, fg, muted, accent) = Self::palette_hex(config);
        let is_dark = config.appearance.theme_mode == daly_config::ThemeMode::Dark;
        let mono = Self::terminal_mono_font(config);
        let opacity = config.effects.surface_opacity.clamp(0.75, 1.0);
        let (c_red, c_green, c_yellow, c_blue, c_cyan, b_white) = if is_dark {
            ("#F87171", "#34D399", "#FBBF24", "#60A5FA", "#38BDF8", "#FFFFFF")
        } else {
            ("#DC2626", "#059669", "#D97706", "#2563EB", "#0284C7", "#0F1117")
        };
        format!(
            "# Generated by DalyShell — import in ~/.config/alacritty/alacritty.toml:\n\
             #   general.import = [\"~/.config/dalyshell/generated/themes/alacritty.toml\"]\n\n\
             [general]\n\
             live_config_reload = true\n\n\
             [window]\n\
             decorations = \"None\"\n\
             opacity = {opacity:.2}\n\
             dynamic_padding = true\n\
             padding = {{ x = 16, y = 16 }}\n\n\
             [scrolling]\n\
             history = 10000\n\
             multiplier = 3\n\n\
             [font]\n\
             size = 11.5\n\
             offset = {{ x = 0, y = 2 }}\n\
             [font.normal]\n\
             family = \"{mono}\"\n\n\
             [cursor]\n\
             style = {{ shape = \"Beam\", blinking = \"Off\" }}\n\
             thickness = 0.16\n\n\
             [colors.primary]\n\
             background = \"{bg}\"\n\
             foreground = \"{fg}\"\n\n\
             [colors.cursor]\n\
             text = \"{bg}\"\n\
             cursor = \"{accent}\"\n\n\
             [colors.selection]\n\
             text = \"{fg}\"\n\
             background = \"{surf}\"\n\n\
             [colors.normal]\n\
             black   = \"{surf}\"\n\
             red     = \"{c_red}\"\n\
             green   = \"{c_green}\"\n\
             yellow  = \"{c_yellow}\"\n\
             blue    = \"{c_blue}\"\n\
             magenta = \"{accent}\"\n\
             cyan    = \"{c_cyan}\"\n\
             white   = \"{fg}\"\n\n\
             [colors.bright]\n\
             black   = \"{muted}\"\n\
             red     = \"#FCA5A5\"\n\
             green   = \"#6EE7B7\"\n\
             yellow  = \"#FCD34D\"\n\
             blue    = \"#93C5FD\"\n\
             magenta = \"{accent}\"\n\
             cyan    = \"#7DD3FC\"\n\
             white   = \"{b_white}\"\n"
        )
    }

    pub fn render_kitty(config: &DalyConfig) -> String {
        let (bg, surf, fg, muted, accent) = Self::palette_hex(config);
        let is_dark = config.appearance.theme_mode == daly_config::ThemeMode::Dark;
        let mono = Self::terminal_mono_font(config);
        let opacity = config.effects.surface_opacity.clamp(0.75, 1.0);
        let trail = if config.animations.enabled
            && config.appearance.visual_profile != daly_config::VisualProfile::Minimal
        {
            3
        } else {
            0
        };
        let (sel_bg, tab_bar_bg, c_red, c_green, c_yellow, c_blue, c_cyan, b_red, b_green, b_yellow, b_blue, b_cyan, b_white) =
            if is_dark {
                (
                    "#262A38", "#0C0D12", "#F87171", "#34D399", "#FBBF24", "#60A5FA", "#38BDF8",
                    "#FCA5A5", "#6EE7B7", "#FCD34D", "#93C5FD", "#7DD3FC", "#FFFFFF",
                )
            } else {
                (
                    "#DCE2EE", "#EFF1F5", "#DC2626", "#059669", "#D97706", "#2563EB", "#0284C7",
                    "#EF4444", "#10B981", "#F59E0B", "#3B82F6", "#0EA5E9", "#0F1117",
                )
            };

        format!(
            "# Generated by DalyShell — include in ~/.config/kitty/kitty.conf:\n\
             #   include ~/.config/dalyshell/generated/themes/kitty.conf\n\
             # Live hot-reload supported automatically via SIGUSR1.\n\n\
             # Typography (Nerd Font glyphs + crisp architectural spacing)\n\
             font_family                 {mono}\n\
             bold_font                   auto\n\
             italic_font                 auto\n\
             bold_italic_font            auto\n\
             font_size                   11.5\n\
             modify_font                 cell_height 114%\n\
             disable_ligatures           never\n\n\
             # Borderless Wayland Surface (Hyprland handles rounded corners & focus ring)\n\
             hide_window_decorations     yes\n\
             window_padding_width        16 18\n\
             placement_strategy          center\n\
             background_opacity          {opacity:.2}\n\
             dynamic_background_opacity  yes\n\
             confirm_os_window_close     0\n\
             enable_audio_bell           no\n\
             visual_bell_duration        0.0\n\
             allow_remote_control        yes\n\n\
             # Tactile Smooth Cursor\n\
             cursor_shape                beam\n\
             cursor_beam_thickness       1.8\n\
             cursor_blink_interval       0\n\
             cursor_trail                {trail}\n\
             cursor_trail_decay          0.1 0.35\n\
             cursor_trail_start_threshold 2\n\n\
             # Scrollback, Mouse & URLs\n\
             scrollback_lines            10000\n\
             wheel_scroll_multiplier     4.0\n\
             touch_scroll_multiplier     2.0\n\
             copy_on_select              clipboard\n\
             mouse_hide_wait             2.5\n\
             detect_urls                 yes\n\
             url_style                   curly\n\
             url_color                   {accent}\n\n\
             # Minimal Flat Tab Bar (hidden when only 1 tab is open)\n\
             tab_bar_edge                top\n\
             tab_bar_style               separator\n\
             tab_bar_min_tabs            2\n\
             tab_bar_margin_width        14.0\n\
             tab_bar_margin_height       8.0 0.0\n\
             tab_separator               \"   \"\n\
             tab_title_template          \"{{index}} · {{title}}\"\n\
             active_tab_font_style       bold\n\
             inactive_tab_font_style     normal\n\
             tab_bar_background          {tab_bar_bg}\n\
             active_tab_background       {surf}\n\
             active_tab_foreground       {fg}\n\
             inactive_tab_background     {tab_bar_bg}\n\
             inactive_tab_foreground     {muted}\n\n\
             # Ergonomic Splits, Tabs & Font Zoom\n\
             enabled_layouts             splits:split_axis=horizontal,stack\n\
             map ctrl+shift+t            new_tab_with_cwd\n\
             map ctrl+shift+w            close_tab\n\
             map ctrl+tab                next_tab\n\
             map ctrl+shift+tab          previous_tab\n\
             map ctrl+shift+enter        launch --cwd=current --location=vsplit\n\
             map ctrl+shift+backslash    launch --cwd=current --location=hsplit\n\
             map ctrl+equal              change_font_size all +1.0\n\
             map ctrl+minus              change_font_size all -1.0\n\
             map ctrl+0                  change_font_size all 0\n\n\
             # DalyShell Cohesive 16-Color Flat Palette\n\
             background                  {bg}\n\
             foreground                  {fg}\n\
             cursor                      {accent}\n\
             cursor_text_color           {bg}\n\
             selection_background        {sel_bg}\n\
             selection_foreground        {fg}\n\
             active_border_color         {accent}\n\
             inactive_border_color       {surf}\n\n\
             color0  {surf}\n\
             color1  {c_red}\n\
             color2  {c_green}\n\
             color3  {c_yellow}\n\
             color4  {c_blue}\n\
             color5  {accent}\n\
             color6  {c_cyan}\n\
             color7  {fg}\n\
             color8  {muted}\n\
             color9  {b_red}\n\
             color10 {b_green}\n\
             color11 {b_yellow}\n\
             color12 {b_blue}\n\
             color13 {accent}\n\
             color14 {b_cyan}\n\
             color15 {b_white}\n"
        )
    }

    /// Generate a live accent-synced Minimal Flat Starship prompt (`generated/themes/starship.toml`).
    pub fn render_starship(config: &DalyConfig) -> String {
        let (_bg, _surf, fg, muted, accent) = Self::palette_hex(config);
        let is_dark = config.appearance.theme_mode == daly_config::ThemeMode::Dark;
        let err_color = if is_dark { "#F87171" } else { "#DC2626" };
        let ok_color = if is_dark { "#34D399" } else { "#059669" };
        format!(
            "# Generated by DalyShell — Minimal Flat Starship Prompt (live accent-synced)\n\
             \"$schema\" = 'https://starship.rs/config-schema.json'\n\n\
             add_newline = true\n\
             command_timeout = 800\n\
             format = \"$directory$git_branch$git_status$rust$nodejs$python$golang$docker_context$line_break$character\"\n\
             right_format = \"$cmd_duration\"\n\n\
             [character]\n\
             success_symbol = \"[❯](bold {accent})\"\n\
             error_symbol = \"[❯](bold {err_color})\"\n\
             vimcmd_symbol = \"[❮](bold {ok_color})\"\n\n\
             [directory]\n\
             style = \"bold {fg}\"\n\
             truncation_length = 3\n\
             truncation_symbol = \"…/\"\n\
             truncate_to_repo = true\n\
             format = \"[$path]($style)[$read_only]($read_only_style) \"\n\
             read_only = \" 󰌾\"\n\
             read_only_style = \"{err_color}\"\n\n\
             [git_branch]\n\
             symbol = \"󰘬 \"\n\
             style = \"{muted}\"\n\
             format = \"[$symbol$branch]($style) \"\n\n\
             [git_status]\n\
             style = \"{accent}\"\n\
             format = \"([$all_status$ahead_behind]($style) )\"\n\
             conflicted = \"=\"\n\
             ahead = \"⇡${{count}}\"\n\
             behind = \"⇣${{count}}\"\n\
             diverged = \"⇕\"\n\
             untracked = \"?\"\n\
             stashed = \"*\"\n\
             modified = \"!\"\n\
             staged = \"+\"\n\
             deleted = \"✘\"\n\n\
             [cmd_duration]\n\
             min_time = 2000\n\
             style = \"{muted}\"\n\
             format = \"[$duration]($style)\"\n\n\
             [rust]\n\
             symbol = \"󱘗 \"\n\
             style = \"{muted}\"\n\
             format = \"[$symbol$version]($style) \"\n\n\
             [nodejs]\n\
             symbol = \"󰎙 \"\n\
             style = \"{muted}\"\n\
             format = \"[$symbol$version]($style) \"\n\n\
             [python]\n\
             symbol = \"󰌠 \"\n\
             style = \"{muted}\"\n\
             format = \"[$symbol$version]($style) \"\n\n\
             [golang]\n\
             symbol = \"󰟓 \"\n\
             style = \"{muted}\"\n\
             format = \"[$symbol$version]($style) \"\n\n\
             [docker_context]\n\
             symbol = \"󰡨 \"\n\
             style = \"{muted}\"\n\
             format = \"[$symbol$context]($style) \"\n\
             only_with_files = true\n"
        )
    }

    pub fn render_yazi(config: &DalyConfig) -> String {
        let (bg, surf, fg, muted, accent) = Self::palette_hex(config);
        format!(
            "# Generated by DalyShell — link into ~/.config/yazi/theme.toml\n\
             [mgr]\n\
             cwd = {{ fg = \"{accent}\", bold = true }}\n\
             hovered = {{ bg = \"{surf}\", fg = \"{fg}\", bold = true }}\n\
             preview_hovered = {{ bg = \"{surf}\" }}\n\
             border_style = {{ fg = \"{surf}\" }}\n\n\
             [status]\n\
             overall = {{ bg = \"{bg}\", fg = \"{muted}\" }}\n\
             mode_normal = {{ bg = \"{accent}\", fg = \"{bg}\", bold = true }}\n\n\
             [input]\n\
             border = {{ fg = \"{accent}\" }}\n\
             title = {{ fg = \"{fg}\" }}\n"
        )
    }

    pub fn render_gtk_css(config: &DalyConfig) -> String {
        let (bg, surf, fg, muted, accent) = Self::palette_hex(config);
        format!(
            "/* Generated by DalyShell — import in ~/.config/gtk-4.0/gtk.css & gtk-3.0/gtk.css */\n\
             @define-color accent_bg_color {accent};\n\
             @define-color accent_color {accent};\n\
             @define-color window_bg_color {bg};\n\
             @define-color window_fg_color {fg};\n\
             @define-color view_bg_color {bg};\n\
             @define-color view_fg_color {fg};\n\
             @define-color headerbar_bg_color {bg};\n\
             @define-color headerbar_fg_color {fg};\n\
             @define-color card_bg_color {surf};\n\
             @define-color card_fg_color {fg};\n\
             @define-color popover_bg_color {surf};\n\
             @define-color popover_fg_color {fg};\n\
             @define-color secondary_fg_color {muted};\n"
        )
    }
}

/// Convert short Hyprland direction tokens (`l/r/u/d` or full words) into Hyprland 0.57 Lua directions.
fn lua_direction(raw: &str) -> Option<&'static str> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "l" | "left" => Some("left"),
        "r" | "right" => Some("right"),
        "u" | "up" => Some("up"),
        "d" | "down" => Some("down"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn parses_hyprland_socket2_events() {
        assert_eq!(
            HyprEvent::parse_line("workspacev2>>3,3\n"),
            Some(HyprEvent::WorkspaceChanged("3".into()))
        );
        assert_eq!(
            HyprEvent::parse_line("activewindow>>Alacritty,~/DalyShell"),
            Some(HyprEvent::ActiveWindow {
                class: "Alacritty".into(),
                title: "~/DalyShell".into()
            })
        );
    }

    #[test]
    fn generates_non_destructive_hypr_configs() {
        let mut cfg = DalyConfig::default();
        cfg.window_management.default_layout = LayoutKind::Scrolling;
        cfg.window_management
            .workspace_layouts
            .insert(2, LayoutKind::Monocle);
        cfg.display.preferred_monitor = Some("DP-1".into());

        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("dalyshell-hypr-gen-{nanos}"));
        HyprlandConfigGenerator::write_all(&dir, &cfg).unwrap();

        let lua = fs::read_to_string(dir.join("dalyshell.lua")).unwrap();
        assert!(lua.contains("hl.config("));
        assert!(lua.contains("window_direction_monitor_fallback = true"));
        assert!(lua.contains("hl.workspace_rule({ workspace = \"2\", layout = \"monocle\" })"));
        assert!(lua.contains("hl.layer_rule("));
        assert!(lua.contains("hl.bind(\"SUPER + Space\""));
        assert!(lua.contains("hl.dsp.focus({ direction = \"left\" })"));
        assert!(lua.contains("hl.dsp.window.move({ direction = \"right\" })"));
        assert!(lua.contains("hl.dsp.window.swap({ direction = \"left\" })"));
        assert!(lua.contains("hl.dsp.window.resize({ x = -40, y = 0, relative = true })"));
        assert!(lua.contains("hl.dsp.workspace.swap_monitors({ monitor1 = \"current\", monitor2 = \"+1\" })"));
        assert!(lua.contains("hl.dsp.window.float("));
        assert!(lua.contains("for i = 1, 9 do"));

        let lock = fs::read_to_string(dir.join("hyprlock.conf")).unwrap();
        assert!(lock.contains("background {\n    monitor =\n"));
        assert!(lock.contains("input-field {\n    monitor = DP-1\n"));
        assert!(!lock.contains("input-field {\n    monitor =\n"));

        let layouts = fs::read_to_string(dir.join("layouts.conf")).unwrap();
        assert!(layouts.contains("layout = scrolling"));
        assert!(layouts.contains("workspace = 2, layout:monocle"));

        let layers = fs::read_to_string(dir.join("layers.conf")).unwrap();
        assert!(layers.contains("dalyshell-bar"));

        let keybinds = fs::read_to_string(dir.join("keybinds.conf")).unwrap();
        assert!(keybinds.contains("Space"));
        assert!(keybinds.contains("bind = $dalyMod, 1, workspace, 1"));

        let themes_dir = dir.parent().unwrap().join("themes");
        let kitty = fs::read_to_string(themes_dir.join("kitty.conf")).unwrap();
        assert!(kitty.contains("hide_window_decorations     yes"));
        assert!(kitty.contains("JetBrainsMono Nerd Font"));
        assert!(kitty.contains("cursor_trail                3"));
        assert!(kitty.contains("color15 #FFFFFF"));

        let starship = fs::read_to_string(themes_dir.join("starship.toml")).unwrap();
        assert!(starship.contains("success_symbol"));
        assert!(starship.contains("[git_status]"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn ipc_backend_roundtrips_real_unix_socket() {
        use std::io::{Read, Write};
        use std::os::unix::net::UnixListener;

        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("dalyshell-hypr-ipc-{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        let sock_path = dir.join(".socket.sock");
        let listener = UnixListener::bind(&sock_path).unwrap();

        let srv = std::thread::spawn(move || {
            for _ in 0..6 {
                let Ok((mut stream, _)) = listener.accept() else {
                    break;
                };
                let mut buf = [0u8; 512];
                let n = stream.read(&mut buf).unwrap_or(0);
                let cmd = String::from_utf8_lossy(&buf[..n]);
                let reply = match cmd.trim() {
                    "j/version" => r#"{"tag":"v0.57.2","version":"0.57.2"}"#.to_string(),
                    "j/workspaces" => {
                        r#"[{"id":1,"name":"1","monitor":"HEADLESS-1","windows":1,"tiledLayout":"dwindle"}]"#
                            .to_string()
                    }
                    "j/activeworkspace" => r#"{"id":1,"name":"1"}"#.to_string(),
                    "j/clients" => "[]".to_string(),
                    "j/monitors" => {
                        r#"[{"id":0,"name":"HEADLESS-1","description":"Virtual","width":1280,"height":720,"refreshRate":60.0,"scale":1.0,"focused":true,"activeWorkspace":{"id":1,"name":"1"}}]"#
                            .to_string()
                    }
                    "j/activewindow" => "{}".to_string(),
                    s if s.starts_with("/dispatch ") => "ok".to_string(),
                    _ => "err".to_string(),
                };
                let _ = stream.write_all(reply.as_bytes());
            }
        });

        let backend = HyprlandIpcBackend::with_instance_dir(dir.clone());
        assert_eq!(
            backend.status(),
            CompositorStatus::Connected {
                version: "0.57.2".into()
            }
        );
        let wss = backend.list_workspaces().unwrap();
        assert_eq!(wss.len(), 1);
        assert!(wss[0].active);
        assert_eq!(wss[0].layout, LayoutKind::Dwindle);
        assert_eq!(backend.list_monitors().unwrap()[0].name, "HEADLESS-1");
        assert!(backend.active_window().unwrap().is_none());
        backend.switch_workspace(2).unwrap();

        let _ = srv.join();
        let _ = fs::remove_dir_all(&dir);
    }
}
