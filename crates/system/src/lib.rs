//! Real system integrations (Audio, Network, Bluetooth, Battery, Brightness,
//! Notifications, MPRIS2, Wallpapers, Wallhaven search, Clipboard, Screenshots,
//! Color Picker, System Monitor), `.desktop` / `.app` discovery, fuzzy matching,
//! and a recursive-descent calculator.

pub mod desktop_tools;
pub mod pkg;
pub mod power_tools;
pub use desktop_tools::*;
pub use pkg::*;
pub use power_tools::*;

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

/// Explicit availability status so non-Linux hosts never pretend mocked data is real.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum ServiceAvailability {
    Available,
    Unavailable { reason: String },
    UnsupportedPlatform,
}

impl ServiceAvailability {
    /// Clean human-readable label for UI subtitles and badges (never raw Rust Debug formatting).
    pub fn display_label(&self) -> String {
        match self {
            Self::Available => "Connected".into(),
            Self::Unavailable { reason } => reason.clone(),
            Self::UnsupportedPlatform => "Available on Linux".into(),
        }
    }
}

/// PipeWire / PulseAudio audio endpoint (output sink or input source).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AudioDevice {
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AudioState {
    pub availability: ServiceAvailability,
    pub volume_percent: u8,
    pub muted: bool,
    pub default_sink: Option<String>,
    #[serde(default)]
    pub input_volume_percent: u8,
    #[serde(default)]
    pub input_muted: bool,
    #[serde(default)]
    pub default_source: Option<String>,
    #[serde(default)]
    pub outputs: Vec<AudioDevice>,
    #[serde(default)]
    pub inputs: Vec<AudioDevice>,
}

impl Default for AudioState {
    fn default() -> Self {
        Self {
            availability: ServiceAvailability::UnsupportedPlatform,
            volume_percent: 0,
            muted: false,
            default_sink: None,
            input_volume_percent: 0,
            input_muted: false,
            default_source: None,
            outputs: Vec::new(),
            inputs: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WifiNetwork {
    pub ssid: String,
    pub signal: u8,
    pub security: String,
    pub in_use: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NetworkState {
    pub availability: ServiceAvailability,
    pub wifi_enabled: bool,
    pub connected_ssid: Option<String>,
    pub ip_address: Option<String>,
    #[serde(default)]
    pub ethernet_connected: bool,
    #[serde(default)]
    pub active_interface: Option<String>,
}

impl Default for NetworkState {
    fn default() -> Self {
        Self {
            availability: ServiceAvailability::UnsupportedPlatform,
            wifi_enabled: false,
            connected_ssid: None,
            ip_address: None,
            ethernet_connected: false,
            active_interface: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BluetoothDevice {
    pub mac: String,
    pub name: String,
    pub connected: bool,
    pub paired: bool,
    pub battery_percent: Option<u8>,
}

/// Real host hardware & OS diagnostics for Settings -> About.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HostInfo {
    pub os_name: String,
    pub kernel: String,
    pub cpu_model: String,
    pub memory_total_gb: String,
    pub uptime: String,
    pub hostname: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BluetoothState {
    pub availability: ServiceAvailability,
    pub powered: bool,
    pub connected_devices: Vec<String>,
}

impl Default for BluetoothState {
    fn default() -> Self {
        Self {
            availability: ServiceAvailability::UnsupportedPlatform,
            powered: false,
            connected_devices: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BatteryState {
    pub availability: ServiceAvailability,
    pub percent: Option<u8>,
    pub charging: bool,
    pub time_remaining_mins: Option<u32>,
}

impl Default for BatteryState {
    fn default() -> Self {
        Self {
            availability: ServiceAvailability::UnsupportedPlatform,
            percent: None,
            charging: false,
            time_remaining_mins: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrightnessState {
    pub availability: ServiceAvailability,
    pub percent: Option<u8>,
}

impl Default for BrightnessState {
    fn default() -> Self {
        Self {
            availability: ServiceAvailability::UnsupportedPlatform,
            percent: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SystemTelemetry {
    pub availability: ServiceAvailability,
    pub memory_used_mb: u64,
    pub memory_total_mb: u64,
    pub load_avg_1m: f32,
}

impl Default for SystemTelemetry {
    fn default() -> Self {
        Self {
            availability: ServiceAvailability::UnsupportedPlatform,
            memory_used_mb: 0,
            memory_total_mb: 0,
            load_avg_1m: 0.0,
        }
    }
}

/// Aggregated hardware/system status snapshot.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct SystemSnapshot {
    pub audio: AudioState,
    pub network: NetworkState,
    pub bluetooth: BluetoothState,
    pub battery: BatteryState,
    pub brightness: BrightnessState,
    pub telemetry: SystemTelemetry,
    #[serde(default)]
    pub keyboard_layout: String,
    #[serde(default)]
    pub mic_active: bool,
    #[serde(default)]
    pub app_audio_streams: Vec<AppAudioStream>,
    #[serde(default)]
    pub vpn: VpnState,
    #[serde(default)]
    pub power_profile: Option<String>,
    #[serde(default)]
    pub pending_updates_count: u32,
}

/// Freedesktop notification record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotificationItem {
    pub id: u32,
    pub app_name: String,
    pub summary: String,
    pub body: String,
    pub urgency: NotificationUrgency,
    pub timestamp_unix: i64,
    pub actions: Vec<(String, String)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum NotificationUrgency {
    Low,
    #[default]
    Normal,
    Critical,
}

/// Discovered desktop application entry (`.desktop`, Flatpak exports, AppImage, or macOS `.app`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesktopAppEntry {
    pub id: String,
    pub name: String,
    pub comment: String,
    pub exec: String,
    pub icon: Option<String>,
    pub categories: Vec<String>,
    pub terminal: bool,
    #[serde(default)]
    pub generic_name: String,
    #[serde(default)]
    pub localized_name: Option<String>,
    #[serde(default)]
    pub keywords: Vec<String>,
    #[serde(default)]
    pub wm_class: Option<String>,
    #[serde(default)]
    pub exec_bin: String,
    #[serde(default)]
    pub is_flatpak: bool,
}

/// Probe real system state for the current host OS.
pub fn probe_system_snapshot() -> SystemSnapshot {
    #[cfg(target_os = "linux")]
    {
        linux::probe_all()
    }
    #[cfg(not(target_os = "linux"))]
    {
        SystemSnapshot::default()
    }
}

/// Toggle Wi-Fi via NetworkManager (`nmcli`) on Linux.
pub fn set_wifi_enabled(enabled: bool) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        linux::set_wifi_enabled(enabled)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = enabled;
        Err("Wi-Fi control is only supported on Linux".to_string())
    }
}

/// Toggle Bluetooth power (`bluetoothctl`) on Linux.
pub fn set_bluetooth_enabled(enabled: bool) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        linux::set_bluetooth_enabled(enabled)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = enabled;
        Err("Bluetooth control is only supported on Linux".to_string())
    }
}

/// Set default PipeWire sink volume (`0..=150`) via `wpctl`.
pub fn set_audio_volume(percent: u8) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        linux::set_audio_volume(percent)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = percent;
        Err("Audio volume control is only supported on Linux PipeWire".to_string())
    }
}

/// Mute or unmute default PipeWire output sink (`wpctl`).
pub fn set_audio_muted(muted: bool) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        linux::set_audio_muted(muted)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = muted;
        Err("Audio mute control is only supported on Linux PipeWire".to_string())
    }
}

/// Set default PipeWire microphone volume (`0..=150`) via `wpctl`.
pub fn set_mic_volume(percent: u8) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        linux::set_mic_volume(percent)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = percent;
        Err("Microphone volume control is only supported on Linux PipeWire".to_string())
    }
}

/// Mute or unmute default PipeWire microphone source (`wpctl`).
pub fn set_mic_muted(muted: bool) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        linux::set_mic_muted(muted)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = muted;
        Err("Microphone mute control is only supported on Linux PipeWire".to_string())
    }
}

/// Switch default PipeWire output sink or input source by numeric WirePlumber node ID.
pub fn set_default_audio_node(node_id: &str) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        linux::set_default_audio_node(node_id)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = node_id;
        Err("Audio device switching is only supported on Linux PipeWire".to_string())
    }
}

/// Play a short system audio feedback chime (if a Freedesktop sound file + player exist).
pub fn play_test_sound() -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        linux::play_test_sound()
    }
    #[cfg(not(target_os = "linux"))]
    {
        Err("Test sound playback is only supported on Linux".to_string())
    }
}

/// Scan nearby Wi-Fi networks via NetworkManager (`nmcli`).
pub fn scan_wifi_networks() -> Result<Vec<WifiNetwork>, String> {
    #[cfg(target_os = "linux")]
    {
        linux::scan_wifi_networks()
    }
    #[cfg(not(target_os = "linux"))]
    {
        Err("Wi-Fi scanning is only supported on Linux".to_string())
    }
}

/// Connect to a known/open Wi-Fi SSID via NetworkManager (`nmcli`).
pub fn connect_wifi_ssid(ssid: &str) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        linux::connect_wifi_ssid(ssid)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = ssid;
        Err("Wi-Fi connection control is only supported on Linux".to_string())
    }
}

/// List known/paired Bluetooth devices via BlueZ (`bluetoothctl`).
pub fn list_bluetooth_devices() -> Result<Vec<BluetoothDevice>, String> {
    #[cfg(target_os = "linux")]
    {
        linux::list_bluetooth_devices()
    }
    #[cfg(not(target_os = "linux"))]
    {
        Err("Bluetooth device management is only supported on Linux".to_string())
    }
}

/// Connect or disconnect a Bluetooth device by MAC address via `bluetoothctl`.
pub fn set_bluetooth_device_connected(mac: &str, connect: bool) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        linux::set_bluetooth_device_connected(mac, connect)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (mac, connect);
        Err("Bluetooth device control is only supported on Linux".to_string())
    }
}

/// Apply Night Light color temperature via `hyprsunset` or `wlsunset` when installed.
pub fn apply_night_light(enabled: bool, kelvin: u32) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        linux::apply_night_light(enabled, kelvin)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (enabled, kelvin);
        Ok(())
    }
}

/// Logical pixel size of a monitor accounting for both fractional scale and 90°/270° rotation.
pub fn monitor_logical_size(m: &daly_config::MonitorLayoutConfig) -> (i32, i32) {
    let sc = m.scale.clamp(0.5, 3.0);
    let lw = ((m.width.max(320) as f32) / sc).round().max(320.0) as i32;
    let lh = ((m.height.max(240) as f32) / sc).round().max(240.0) as i32;
    if m.transform % 2 == 1 {
        (lh, lw)
    } else {
        (lw, lh)
    }
}

/// Magnetic edge & alignment snapping while dragging monitor `idx` on a Display Arrangement canvas.
/// Returns `(snapped_guide_x, snapped_guide_y)` in logical desktop coordinates when snapped.
pub fn snap_monitor_during_drag(
    monitors: &mut [daly_config::MonitorLayoutConfig],
    idx: usize,
    snap_px: i32,
) -> (Option<i32>, Option<i32>) {
    if idx >= monitors.len() || monitors.len() < 2 {
        return (None, None);
    }
    let (aw, ah) = monitor_logical_size(&monitors[idx]);
    let ax = monitors[idx].x;
    let ay = monitors[idx].y;

    let mut best_dx: Option<(i32, i32, i32)> = None;
    let mut best_dy: Option<(i32, i32, i32)> = None;

    for (j, other) in monitors.iter().enumerate() {
        if j == idx {
            continue;
        }
        let (bw, bh) = monitor_logical_size(other);
        let bx = other.x;
        let by = other.y;

        let x_cands = [
            (bx + bw, bx + bw),
            (bx - aw, bx),
            (bx, bx),
            (bx + bw - aw, bx + bw),
            (bx + (bw - aw) / 2, bx + bw / 2),
        ];
        for (cand_x, guide) in x_cands {
            let d = (cand_x - ax).abs();
            if d <= snap_px && best_dx.is_none_or(|(bd, _, _)| d < bd) {
                best_dx = Some((d, cand_x, guide));
            }
        }

        let y_cands = [
            (by + bh, by + bh),
            (by - ah, by),
            (by, by),
            (by + bh - ah, by + bh),
            (by + (bh - ah) / 2, by + bh / 2),
        ];
        for (cand_y, guide) in y_cands {
            let d = (cand_y - ay).abs();
            if d <= snap_px && best_dy.is_none_or(|(bd, _, _)| d < bd) {
                best_dy = Some((d, cand_y, guide));
            }
        }
    }

    let guide_x = best_dx.map(|(_, nx, gx)| {
        monitors[idx].x = nx;
        gx
    });
    let guide_y = best_dy.map(|(_, ny, gy)| {
        monitors[idx].y = ny;
        gy
    });
    (guide_x, guide_y)
}

/// Mathematically guarantee ZERO overlapping monitors and ZERO floating gaps (macOS / Windows 11
/// arrangement invariant), then normalize coordinates so `min_x == 0` and `min_y == 0`.
pub fn resolve_monitor_layout(monitors: &mut [daly_config::MonitorLayoutConfig], anchor_idx: usize) {
    let n = monitors.len();
    if n == 0 {
        return;
    }
    if n == 1 {
        monitors[0].x = 0;
        monitors[0].y = 0;
        return;
    }

    let anchor = anchor_idx.min(n - 1);
    let mut placed = vec![false; n];
    placed[anchor] = true;

    let mut order: Vec<usize> = (0..n).filter(|&i| i != anchor).collect();
    let (anc_w, anc_h) = monitor_logical_size(&monitors[anchor]);
    let anc_cx = monitors[anchor].x + anc_w / 2;
    let anc_cy = monitors[anchor].y + anc_h / 2;
    order.sort_by_key(|&i| {
        let (w, h) = monitor_logical_size(&monitors[i]);
        let dx = (monitors[i].x + w / 2 - anc_cx) as i64;
        let dy = (monitors[i].y + h / 2 - anc_cy) as i64;
        dx * dx + dy * dy
    });

    for idx in order {
        let (aw, ah) = monitor_logical_size(&monitors[idx]);
        let mut ax = monitors[idx].x;
        let mut ay = monitors[idx].y;

        let is_valid_pos = |cx: i32,
                            cy: i32,
                            placed: &[bool],
                            mons: &[daly_config::MonitorLayoutConfig]|
         -> (bool, bool) {
            let mut overlaps = false;
            let mut touches = false;
            for (j, other) in mons.iter().enumerate() {
                if !placed[j] {
                    continue;
                }
                let (bw, bh) = monitor_logical_size(other);
                let ox = (cx + aw).min(other.x + bw) - cx.max(other.x);
                let oy = (cy + ah).min(other.y + bh) - cy.max(other.y);
                if ox > 0 && oy > 0 {
                    overlaps = true;
                } else if (ox == 0 && oy > 0) || (oy == 0 && ox > 0) {
                    touches = true;
                }
            }
            (overlaps, touches)
        };

        let (overlaps, touches) = is_valid_pos(ax, ay, &placed, monitors);
        if overlaps || !touches {
            let mut best: Option<(i64, i32, i32)> = None;
            for (j, other) in monitors.iter().enumerate() {
                if !placed[j] {
                    continue;
                }
                let (bw, bh) = monitor_logical_size(other);
                let clamped_y = ay.clamp(other.y - ah + 40.min(ah), other.y + bh - 40.min(bh));
                let clamped_x = ax.clamp(other.x - aw + 40.min(aw), other.x + bw - 40.min(bw));

                let dx_c = (ax + aw / 2) - (other.x + bw / 2);
                let dy_c = (ay + ah / 2) - (other.y + bh / 2);
                let horiz_ratio = dx_c.abs() as f64 / ((aw + bw).max(1) as f64 * 0.5);
                let vert_ratio = dy_c.abs() as f64 / ((ah + bh).max(1) as f64 * 0.5);
                let prefer_horizontal = horiz_ratio >= vert_ratio;

                // (cx, cy, is_horizontal_attach)
                let candidates = [
                    (other.x + bw, clamped_y, true),
                    (other.x + bw, other.y, true),
                    (other.x + bw, other.y + bh - ah, true),
                    (other.x - aw, clamped_y, true),
                    (other.x - aw, other.y, true),
                    (other.x - aw, other.y + bh - ah, true),
                    (clamped_x, other.y + bh, false),
                    (other.x, other.y + bh, false),
                    (clamped_x, other.y - ah, false),
                    (other.x, other.y - ah, false),
                ];

                for (cx, cy, is_horiz) in candidates {
                    let (ov, _) = is_valid_pos(cx, cy, &placed, monitors);
                    if !ov {
                        let dx = (cx - ax) as i64;
                        let dy = (cy - ay) as i64;
                        let raw_dist2 = dx * dx + dy * dy;
                        let score = if is_horiz == prefer_horizontal {
                            raw_dist2
                        } else {
                            raw_dist2.saturating_mul(6).saturating_add(500_000)
                        };
                        if best.is_none_or(|(bd, _, _)| score < bd) {
                            best = Some((score, cx, cy));
                        }
                    }
                }
            }
            if let Some((_, nx, ny)) = best {
                ax = nx;
                ay = ny;
            }
        }

        monitors[idx].x = ax;
        monitors[idx].y = ay;
        placed[idx] = true;
    }

    let min_x = monitors.iter().map(|m| m.x).min().unwrap_or(0);
    let min_y = monitors.iter().map(|m| m.y).min().unwrap_or(0);
    for m in monitors.iter_mut() {
        m.x -= min_x;
        m.y -= min_y;
    }
}

/// Parse Hyprland `availableModes` (e.g. `["3840x2160@60.00Hz", "2560x1440@144.00Hz"]`)
/// into unique sorted resolutions (largest first) and refresh rates supported for `(cur_w, cur_h)`.
pub fn parse_monitor_modes(
    available: &[String],
    cur_w: u32,
    cur_h: u32,
    cur_hz: f32,
) -> (Vec<(u32, u32)>, Vec<f32>) {
    let mut parsed: Vec<(u32, u32, f32)> = Vec::new();
    for raw in available {
        let s = raw.trim().trim_end_matches("Hz").trim_end_matches("hz");
        let Some((wh, hz_s)) = s.split_once('@') else {
            continue;
        };
        let Some((w_s, h_s)) = wh.split_once('x') else {
            continue;
        };
        if let (Ok(w), Ok(h), Ok(hz)) = (
            w_s.trim().parse::<u32>(),
            h_s.trim().parse::<u32>(),
            hz_s.trim().parse::<f32>(),
        ) && w >= 640
            && h >= 480
            && hz >= 24.0
        {
            parsed.push((w, h, hz));
        }
    }

    let mut resolutions: Vec<(u32, u32)> = Vec::new();
    for &(w, h, _) in &parsed {
        if !resolutions.contains(&(w, h)) {
            resolutions.push((w, h));
        }
    }
    if cur_w > 0 && cur_h > 0 && !resolutions.contains(&(cur_w, cur_h)) {
        resolutions.push((cur_w, cur_h));
    }
    resolutions.sort_by_key(|&(w, h)| std::cmp::Reverse((w as u64) * (h as u64)));
    resolutions.truncate(6);

    let mut rates: Vec<f32> = Vec::new();
    for &(w, h, hz) in &parsed {
        if w == cur_w && h == cur_h && !rates.iter().any(|r| (r - hz).abs() < 1.5) {
            rates.push(hz);
        }
    }
    if cur_hz > 1.0 && !rates.iter().any(|r| (r - cur_hz).abs() < 1.5) {
        rates.push(cur_hz);
    }
    if rates.is_empty() {
        rates = vec![60.0, 120.0, 144.0];
    }
    rates.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    rates.truncate(6);

    (resolutions, rates)
}

/// Atomically apply an entire overlap-resolved multi-monitor layout in a single Hyprland 0.57
/// `hyprctl eval` transaction (eliminates transient overlap warnings between monitors!).
pub fn apply_monitor_layout_atomic(
    monitors: &[daly_config::MonitorLayoutConfig],
) -> Result<(), String> {
    if monitors.is_empty() {
        return Ok(());
    }
    let mut clean = monitors.to_vec();
    resolve_monitor_layout(&mut clean, 0);
    #[cfg(target_os = "linux")]
    {
        linux::apply_monitor_layout_atomic(&clean)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = clean;
        Ok(())
    }
}

/// Briefly identify monitors with Hyprland / desktop notifications showing their number & output name.
pub fn identify_monitors(monitors: &[daly_config::MonitorLayoutConfig]) {
    #[cfg(target_os = "linux")]
    {
        let summary: Vec<String> = monitors
            .iter()
            .enumerate()
            .map(|(i, m)| {
                format!(
                    "#{} {} ({}×{} · {:.2}×)",
                    i + 1,
                    m.name,
                    m.width,
                    m.height,
                    m.scale
                )
            })
            .collect();
        let text = summary.join("   |   ");
        if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some() {
            let _ = std::process::Command::new("hyprctl")
                .args([
                    "notify",
                    "1",
                    "3500",
                    "rgb(A78BFA)",
                    &format!("fontsize:16  {text}"),
                ])
                .status();
        } else if command_exists("notify-send") {
            let _ = std::process::Command::new("notify-send")
                .args(["-a", "DalySettings", "Display Layout", &text])
                .status();
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = monitors;
    }
}

/// Apply live monitor resolution, refresh rate, position, scale, and rotation via
/// Hyprland 0.57 Lua (`hyprctl eval 'hl.monitor(...)'`), with fallback to legacy `hyprctl keyword monitor` and Sway.
#[allow(clippy::too_many_arguments)]
pub fn apply_monitor_config_full(
    name: &str,
    width: u32,
    height: u32,
    refresh_hz: f32,
    position: Option<(i32, i32)>,
    scale: f32,
    transform: u8,
) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        linux::apply_monitor_config_full(
            name, width, height, refresh_hz, position, scale, transform,
        )
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (name, width, height, refresh_hz, position, scale, transform);
        Err("Monitor mode switching is only supported on Linux Hyprland".to_string())
    }
}

/// Apply live monitor resolution, refresh rate, and scale (preserving auto position & 0° transform).
pub fn apply_monitor_config(
    name: &str,
    width: u32,
    height: u32,
    refresh_hz: f32,
    scale: f32,
) -> Result<(), String> {
    apply_monitor_config_full(name, width, height, refresh_hz, None, scale, 0)
}

/// Probe real host OS, kernel, CPU, RAM, and uptime details.
pub fn probe_host_info() -> HostInfo {
    #[cfg(target_os = "linux")]
    {
        linux::probe_host_info()
    }
    #[cfg(not(target_os = "linux"))]
    {
        let kernel = std::process::Command::new("uname")
            .arg("-r")
            .output()
            .ok()
            .and_then(|o| String::from_utf8(o.stdout).ok())
            .map(|s| s.trim().to_string())
            .unwrap_or_else(|| "Unknown".into());
        let hostname = std::process::Command::new("hostname")
            .output()
            .ok()
            .and_then(|o| String::from_utf8(o.stdout).ok())
            .map(|s| s.trim().to_string())
            .unwrap_or_else(|| "localhost".into());
        HostInfo {
            os_name: format!("{} ({})", std::env::consts::OS, std::env::consts::ARCH),
            kernel,
            cpu_model: std::env::consts::ARCH.to_string(),
            memory_total_gb: "—".into(),
            uptime: "—".into(),
            hostname,
        }
    }
}

/// Set display backlight brightness (`5..=100`) via `brightnessctl` or `/sys/class/backlight`.
pub fn set_brightness_percent(percent: u8) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        linux::set_brightness_percent(percent)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = percent;
        Err("Backlight brightness control is only supported on Linux".to_string())
    }
}

/// Scan installed desktop applications on the current host (`.desktop` on Linux, `.app` on macOS).
pub fn scan_applications() -> Vec<DesktopAppEntry> {
    #[cfg(target_os = "linux")]
    {
        linux::scan_desktop_files()
    }
    #[cfg(target_os = "macos")]
    {
        macos::scan_app_bundles()
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        Vec::new()
    }
}

/// Launch a desktop application command in a detached background process.
pub fn launch_command(cmd: &str) -> Result<(), String> {
    let trimmed = cmd.trim();
    if trimmed.is_empty() {
        return Err("empty command".to_string());
    }
    #[cfg(target_os = "macos")]
    {
        if trimmed.ends_with(".app") {
            std::process::Command::new("open")
                .arg(trimmed)
                .spawn()
                .map_err(|e| e.to_string())?;
            return Ok(());
        }
    }
    std::process::Command::new("sh")
        .arg("-c")
        .arg(trimmed)
        .spawn()
        .map_err(|e| e.to_string())?;
    Ok(())
}

/// Search files and dev projects under specified roots (bounded for responsiveness).
pub fn search_files(query: &str, roots: &[PathBuf], limit: usize) -> Vec<(PathBuf, i32)> {
    let needle = query.trim().to_ascii_lowercase();
    if needle.is_empty() || limit == 0 {
        return Vec::new();
    }
    let mut results = Vec::new();
    for root in roots {
        if !root.exists() {
            continue;
        }
        walk_dir_bounded(root, 0, 3, &needle, &mut results, limit * 4);
    }
    results.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    results.truncate(limit);
    results
}

fn walk_dir_bounded(
    dir: &Path,
    depth: usize,
    max_depth: usize,
    needle: &str,
    out: &mut Vec<(PathBuf, i32)>,
    cap: usize,
) {
    if depth > max_depth || out.len() >= cap {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        if out.len() >= cap {
            break;
        }
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if name.starts_with('.') || name == "target" || name == "node_modules" {
            continue;
        }
        if let Some(score) = fuzzy_score(needle, name) {
            out.push((path.clone(), score));
        }
        if path.is_dir() && depth < max_depth {
            walk_dir_bounded(&path, depth + 1, max_depth, needle, out, cap);
        }
    }
}

/// Case-insensitive fuzzy subsequence scorer favoring consecutive & word-boundary matches.
pub fn fuzzy_score(query: &str, candidate: &str) -> Option<i32> {
    let q: Vec<char> = query.trim().to_ascii_lowercase().chars().collect();
    if q.is_empty() {
        return Some(0);
    }
    let c: Vec<char> = candidate.to_ascii_lowercase().chars().collect();
    let mut qi = 0usize;
    let mut score = 0i32;
    let mut consecutive = 0i32;

    for (ci, &ch) in c.iter().enumerate() {
        if qi < q.len() && ch == q[qi] {
            consecutive += 1;
            score += 10 + consecutive * 6;
            if ci == 0 || matches!(c[ci - 1], ' ' | '-' | '_' | '.' | '/') {
                score += 15;
            }
            qi += 1;
        } else {
            consecutive = 0;
        }
    }

    if qi == q.len() {
        score -= (c.len() as i32 - q.len() as i32).max(0);
        Some(score)
    } else {
        None
    }
}

/// Launch a discovered `DesktopAppEntry`, wrapping `Terminal=true` apps inside the user's terminal.
pub fn launch_desktop_app(app: &DesktopAppEntry) -> Result<(), String> {
    if !app.terminal {
        return launch_command(&app.exec);
    }
    let cmd = app.exec.trim();
    if cmd.is_empty() {
        return Err("empty command".into());
    }
    for (bin, flag) in [("kitty", "-e"), ("alacritty", "-e"), ("foot", "-e")] {
        if command_exists(bin) {
            std::process::Command::new(bin)
                .args([flag, "sh", "-c", cmd])
                .spawn()
                .map_err(|e| e.to_string())?;
            return Ok(());
        }
    }
    launch_command(cmd)
}

/// Convert Russian QWERTY physical layout typos (`"ашкуащч"` -> `"firefox"`) for bilingual search.
pub fn ru_layout_to_en(input: &str) -> Option<String> {
    let mut converted = String::with_capacity(input.len());
    let mut changed = false;
    for ch in input.chars() {
        let mapped = match ch.to_lowercase().next().unwrap_or(ch) {
            'й' => Some('q'),
            'ц' => Some('w'),
            'у' => Some('e'),
            'к' => Some('r'),
            'е' => Some('t'),
            'н' => Some('y'),
            'г' => Some('u'),
            'ш' => Some('i'),
            'щ' => Some('o'),
            'з' => Some('p'),
            'ф' => Some('a'),
            'ы' => Some('s'),
            'в' => Some('d'),
            'а' => Some('f'),
            'п' => Some('g'),
            'р' => Some('h'),
            'о' => Some('j'),
            'л' => Some('k'),
            'д' => Some('l'),
            'я' => Some('z'),
            'ч' => Some('x'),
            'с' => Some('c'),
            'м' => Some('v'),
            'и' => Some('b'),
            'т' => Some('n'),
            'ь' => Some('m'),
            _ => None,
        };
        if let Some(m) = mapped {
            converted.push(m);
            changed = true;
        } else {
            converted.push(ch);
        }
    }
    changed.then_some(converted)
}

/// Weighted multi-field matcher across `name`, `localized_name` (`Name[ru]`), `exec_bin`, `wm_class`,
/// `generic_name`, `keywords`, `comment`, and `categories` — with bilingual RU↔EN layout tolerance.
pub fn score_desktop_app(query: &str, app: &DesktopAppEntry) -> Option<i32> {
    let q = query.trim();
    if q.is_empty() {
        return Some(0);
    }
    let best_direct = score_app_single_query(q, app);
    let best_translit = ru_layout_to_en(q)
        .and_then(|en| score_app_single_query(&en, app))
        .map(|s| s - 8);
    match (best_direct, best_translit) {
        (Some(a), Some(b)) => Some(a.max(b)),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    }
}

fn score_app_single_query(q: &str, app: &DesktopAppEntry) -> Option<i32> {
    let ql = q.to_ascii_lowercase();
    let mut best: Option<i32> = None;
    let mut consider = |score: i32| {
        best = Some(best.map_or(score, |cur| cur.max(score)));
    };

    // 1. Primary display name (highest weight)
    let name_l = app.name.to_ascii_lowercase();
    if name_l == ql {
        consider(340);
    } else if name_l.starts_with(&ql) {
        consider(260 - (name_l.len().saturating_sub(ql.len()) as i32));
    } else if let Some(sc) = fuzzy_score(q, &app.name) {
        consider(120 + sc);
    }

    // 2. Localized name (e.g. `Name[ru]=Файлы`)
    if let Some(loc) = &app.localized_name {
        let loc_l = loc.to_lowercase();
        if loc_l == q.to_lowercase() {
            consider(320);
        } else if loc_l.starts_with(&q.to_lowercase()) {
            consider(245);
        } else if let Some(sc) = fuzzy_score(q, loc) {
            consider(110 + sc);
        }
    }

    // 3. Executable binary name & StartupWMClass (e.g. "code", "nautilus", "vesktop", "kitty")
    if !app.exec_bin.is_empty() {
        let bin_l = app.exec_bin.to_ascii_lowercase();
        if bin_l == ql {
            consider(280);
        } else if bin_l.starts_with(&ql) {
            consider(210);
        } else if let Some(sc) = fuzzy_score(q, &app.exec_bin) {
            consider(85 + sc);
        }
    }
    if let Some(wm) = &app.wm_class {
        let wm_l = wm.to_ascii_lowercase();
        if wm_l == ql {
            consider(250);
        } else if wm_l.starts_with(&ql) {
            consider(185);
        } else if let Some(sc) = fuzzy_score(q, wm) {
            consider(75 + sc);
        }
    }

    // 4. GenericName ("Web Browser", "File Manager", "Terminal Emulator")
    if !app.generic_name.is_empty()
        && let Some(sc) = fuzzy_score(q, &app.generic_name)
    {
        consider(65 + sc);
    }

    // 5. Keywords ("browser;internet;web", "discord;chat;voice")
    for kw in &app.keywords {
        let kw_l = kw.to_lowercase();
        if kw_l == q.to_lowercase() {
            consider(190);
        } else if kw_l.starts_with(&q.to_lowercase()) {
            consider(135);
        } else if let Some(sc) = fuzzy_score(q, kw) {
            consider(55 + sc);
        }
    }

    // 6. Comment & Categories
    if !app.comment.is_empty()
        && let Some(sc) = fuzzy_score(q, &app.comment)
    {
        consider(30 + sc);
    }
    for cat in &app.categories {
        if cat.eq_ignore_ascii_case(q) {
            consider(110);
        } else if let Some(sc) = fuzzy_score(q, cat) {
            consider(20 + sc);
        }
    }

    best
}

/// Parse standard Freedesktop `.desktop` file content into `DesktopAppEntry`.
pub fn parse_desktop_entry(id: &str, content: &str) -> Option<DesktopAppEntry> {
    let mut in_desktop_entry = false;
    let mut name = None;
    let mut localized_name = None;
    let mut generic_name = String::new();
    let mut comment = String::new();
    let mut exec = None;
    let mut try_exec = None;
    let mut icon = None;
    let mut wm_class = None;
    let mut categories = Vec::new();
    let mut keywords = Vec::new();
    let mut no_display = false;
    let mut hidden = false;
    let mut terminal = false;
    let mut only_show_in = Vec::new();
    let mut entry_type = String::new();

    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            in_desktop_entry = trimmed == "[Desktop Entry]";
            continue;
        }
        if !in_desktop_entry {
            continue;
        }
        let Some((key, val)) = trimmed.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let val = val.trim();
        match key {
            "Type" => entry_type = val.to_string(),
            "Name" => name = Some(val.to_string()),
            "Name[ru]" | "Name[ru_RU]" => {
                if localized_name.is_none() {
                    localized_name = Some(val.to_string());
                }
            }
            "GenericName" => generic_name = val.to_string(),
            "Comment" => comment = val.to_string(),
            "Exec" => exec = Some(clean_desktop_exec(val)),
            "TryExec" => try_exec = Some(val.to_string()),
            "Icon" => icon = Some(val.to_string()),
            "StartupWMClass" => wm_class = Some(val.to_string()),
            "Categories" => {
                categories = val
                    .split(';')
                    .filter(|s| !s.is_empty())
                    .map(ToString::to_string)
                    .collect();
            }
            "Keywords" | "Keywords[ru]" => {
                keywords.extend(
                    val.split(';')
                        .filter(|s| !s.trim().is_empty())
                        .map(|s| s.trim().to_string()),
                );
            }
            "OnlyShowIn" => {
                only_show_in = val
                    .split(';')
                    .filter(|s| !s.is_empty())
                    .map(|s| s.to_ascii_lowercase())
                    .collect();
            }
            "NoDisplay" => no_display = val.eq_ignore_ascii_case("true"),
            "Hidden" => hidden = val.eq_ignore_ascii_case("true"),
            "Terminal" => terminal = val.eq_ignore_ascii_case("true"),
            _ => {}
        }
    }

    if entry_type != "Application" || no_display || hidden || is_noisy_diagnostic_desktop(id) {
        return None;
    }
    if !only_show_in.is_empty()
        && !only_show_in
            .iter()
            .any(|de| matches!(de.as_str(), "hyprland" | "sway" | "wlroots" | "dalyshell"))
    {
        return None;
    }
    if let Some(te) = &try_exec {
        let p = Path::new(te);
        let ok = if p.is_absolute() {
            p.exists()
        } else {
            command_exists(te)
        };
        if !ok {
            return None;
        }
    }

    let exec_str = exec?;
    let is_flatpak = exec_str.contains("flatpak run ") || id.split('.').count() >= 3;
    let exec_bin = extract_exec_binary(&exec_str);
    if comment.is_empty() && !generic_name.is_empty() {
        comment = generic_name.clone();
    }

    Some(DesktopAppEntry {
        id: id.to_string(),
        name: name?,
        comment,
        exec: exec_str,
        icon,
        categories,
        terminal,
        generic_name,
        localized_name,
        keywords,
        wm_class,
        exec_bin,
        is_flatpak,
    })
}

fn extract_exec_binary(exec: &str) -> String {
    let tokens: Vec<&str> = exec.split_whitespace().collect();
    if let Some(pos) = tokens.iter().position(|t| *t == "flatpak") {
        for tok in tokens.iter().skip(pos + 1) {
            if !tok.starts_with('-') && *tok != "run" && tok.contains('.') {
                return tok.rsplit('.').next().unwrap_or(tok).to_string();
            }
        }
    }
    for tok in tokens {
        if tok == "env" || tok.contains('=') {
            continue;
        }
        let clean = tok.trim_matches('"').trim_matches('\'');
        return Path::new(clean)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(clean)
            .to_string();
    }
    String::new()
}

fn is_noisy_diagnostic_desktop(id: &str) -> bool {
    let lower = id.to_ascii_lowercase();
    if lower.starts_with("org.freedesktop.ibus")
        || lower.starts_with("kcm_")
        || lower.starts_with("xdg-desktop-portal")
        || lower.starts_with("avahi-")
        || lower.starts_with("qt5-")
        || lower.starts_with("qt6-")
    {
        return true;
    }
    matches!(
        lower.as_str(),
        "qv4l2.desktop"
            | "qvidcap.desktop"
            | "avahi-discover.desktop"
            | "bssh.desktop"
            | "bvnc.desktop"
            | "lstopo.desktop"
            | "uxterm.desktop"
            | "xterm.desktop"
            | "cmake-gui.desktop"
            | "assistant.desktop"
            | "designer.desktop"
            | "linguist.desktop"
            | "qdbusviewer.desktop"
    )
}

fn clean_desktop_exec(raw: &str) -> String {
    raw.split_whitespace()
        .filter(|tok| !matches!(*tok, "%u" | "%U" | "%f" | "%F" | "%i" | "%c" | "%k"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Resolve a Freedesktop `.desktop` `Icon=` name or path to a raster icon file (`.png`/`.webp`/`.jpg`)
/// suitable for full-color rendering in GPUI `img()`. Multi-color `.svg` icons are skipped here because
/// GPUI's `svg()` renders monochrome alpha masks; callers fall back to crisp Lucide category glyphs.
pub fn resolve_desktop_icon(icon: &str) -> Option<PathBuf> {
    let name = icon.trim();
    if name.is_empty() {
        return None;
    }
    let direct = PathBuf::from(name);
    if direct.is_absolute()
        && direct.is_file()
        && matches!(
            direct.extension().and_then(|e| e.to_str()),
            Some("png" | "jpg" | "jpeg" | "webp")
        )
    {
        return Some(direct);
    }

    let mut search_dirs: Vec<PathBuf> = Vec::new();
    if let Ok(home) = std::env::var("HOME") {
        let home_p = PathBuf::from(&home);
        // Cached full-color icons downloaded by DalyPkg (Flathub / Arch)
        search_dirs.push(home_p.join(".cache/dalyshell/pkg-icons"));
        for base in [
            home_p.join(".local/share/icons/hicolor"),
            home_p.join(".local/share/flatpak/exports/share/icons/hicolor"),
        ] {
            for sz in [
                "128x128/apps",
                "64x64/apps",
                "48x48/apps",
                "256x256/apps",
                "32x32/apps",
            ] {
                search_dirs.push(base.join(sz));
            }
        }
    }
    for base in [
        "/var/lib/flatpak/exports/share/icons/hicolor",
        "/usr/share/icons/hicolor",
        "/usr/share/icons/Papirus-Dark",
        "/usr/share/icons/Papirus",
        "/usr/share/icons/breeze-dark",
        "/usr/share/icons/breeze",
        "/usr/share/icons/Adwaita",
    ] {
        let bp = PathBuf::from(base);
        for sz in [
            "128x128/apps",
            "64x64/apps",
            "48x48/apps",
            "256x256/apps",
            "32x32/apps",
        ] {
            search_dirs.push(bp.join(sz));
        }
    }
    search_dirs.push(PathBuf::from("/usr/share/pixmaps"));

    for dir in search_dirs {
        for ext in ["png", "webp", "jpg"] {
            let candidate = dir.join(format!("{name}.{ext}"));
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

/// Safe recursive-descent math expression evaluator (`+ - * / % ^ ( )`, `sqrt`, `abs`, `sin`, `cos`, `round`, `pi`, `e`).
pub fn evaluate_math(input: &str) -> Option<f64> {
    let trimmed = input.trim().trim_start_matches('=').trim();
    if trimmed.is_empty() {
        return None;
    }
    let tokens = tokenize_math(trimmed)?;
    let mut parser = MathParser {
        tokens: &tokens,
        pos: 0,
    };
    let val = parser.parse_expr()?;
    if parser.pos != tokens.len() || !val.is_finite() {
        return None;
    }
    Some(val)
}

pub fn format_math_result(val: f64) -> String {
    if (val - val.round()).abs() < 1e-10 && val.abs() < 1e15 {
        format!("{}", val.round() as i64)
    } else {
        let s = format!("{val:.8}");
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

#[derive(Debug, Clone, PartialEq)]
enum MathTok {
    Num(f64),
    Ident(String),
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    Caret,
    LParen,
    RParen,
}

fn tokenize_math(s: &str) -> Option<Vec<MathTok>> {
    let mut out = Vec::new();
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        if ch.is_whitespace() {
            i += 1;
            continue;
        }
        if ch.is_ascii_digit() || ch == '.' {
            let start = i;
            while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '.') {
                i += 1;
            }
            let num: f64 = chars[start..i].iter().collect::<String>().parse().ok()?;
            out.push(MathTok::Num(num));
            continue;
        }
        if ch.is_ascii_alphabetic() {
            let start = i;
            while i < chars.len() && chars[i].is_ascii_alphanumeric() {
                i += 1;
            }
            let ident: String = chars[start..i].iter().collect();
            out.push(MathTok::Ident(ident.to_ascii_lowercase()));
            continue;
        }
        let tok = match ch {
            '+' => MathTok::Plus,
            '-' => MathTok::Minus,
            '*' => MathTok::Star,
            '/' => MathTok::Slash,
            '%' => MathTok::Percent,
            '^' => MathTok::Caret,
            '(' => MathTok::LParen,
            ')' => MathTok::RParen,
            _ => return None,
        };
        out.push(tok);
        i += 1;
    }
    Some(out)
}

struct MathParser<'a> {
    tokens: &'a [MathTok],
    pos: usize,
}

impl<'a> MathParser<'a> {
    fn peek(&self) -> Option<&MathTok> {
        self.tokens.get(self.pos)
    }

    fn next(&mut self) -> Option<MathTok> {
        let tok = self.tokens.get(self.pos).cloned()?;
        self.pos += 1;
        Some(tok)
    }

    fn parse_expr(&mut self) -> Option<f64> {
        let mut lhs = self.parse_term()?;
        while let Some(tok) = self.peek() {
            match tok {
                MathTok::Plus => {
                    self.next();
                    lhs += self.parse_term()?;
                }
                MathTok::Minus => {
                    self.next();
                    lhs -= self.parse_term()?;
                }
                _ => break,
            }
        }
        Some(lhs)
    }

    fn parse_term(&mut self) -> Option<f64> {
        let mut lhs = self.parse_power()?;
        while let Some(tok) = self.peek() {
            match tok {
                MathTok::Star => {
                    self.next();
                    lhs *= self.parse_power()?;
                }
                MathTok::Slash => {
                    self.next();
                    let rhs = self.parse_power()?;
                    if rhs == 0.0 {
                        return None;
                    }
                    lhs /= rhs;
                }
                MathTok::Percent => {
                    self.next();
                    let rhs = self.parse_power()?;
                    if rhs == 0.0 {
                        return None;
                    }
                    lhs %= rhs;
                }
                _ => break,
            }
        }
        Some(lhs)
    }

    fn parse_power(&mut self) -> Option<f64> {
        let base = self.parse_unary()?;
        if matches!(self.peek(), Some(MathTok::Caret)) {
            self.next();
            let exp = self.parse_power()?;
            Some(base.powf(exp))
        } else {
            Some(base)
        }
    }

    fn parse_unary(&mut self) -> Option<f64> {
        match self.peek() {
            Some(MathTok::Minus) => {
                self.next();
                Some(-self.parse_unary()?)
            }
            Some(MathTok::Plus) => {
                self.next();
                self.parse_unary()
            }
            _ => self.parse_primary(),
        }
    }

    fn parse_primary(&mut self) -> Option<f64> {
        match self.next()? {
            MathTok::Num(n) => Some(n),
            MathTok::LParen => {
                let v = self.parse_expr()?;
                if !matches!(self.next(), Some(MathTok::RParen)) {
                    return None;
                }
                Some(v)
            }
            MathTok::Ident(name) => match name.as_str() {
                "pi" => Some(std::f64::consts::PI),
                "e" => Some(std::f64::consts::E),
                func => {
                    if !matches!(self.next(), Some(MathTok::LParen)) {
                        return None;
                    }
                    let arg = self.parse_expr()?;
                    if !matches!(self.next(), Some(MathTok::RParen)) {
                        return None;
                    }
                    match func {
                        "sqrt" => (arg >= 0.0).then(|| arg.sqrt()),
                        "abs" => Some(arg.abs()),
                        "sin" => Some(arg.sin()),
                        "cos" => Some(arg.cos()),
                        "round" => Some(arg.round()),
                        "floor" => Some(arg.floor()),
                        "ceil" => Some(arg.ceil()),
                        _ => None,
                    }
                }
            },
            _ => None,
        }
    }
}

#[cfg(target_os = "macos")]
mod macos {
    use super::*;

    pub fn scan_app_bundles() -> Vec<DesktopAppEntry> {
        let mut apps = Vec::new();
        let dirs = [
            PathBuf::from("/Applications"),
            PathBuf::from("/System/Applications"),
        ];
        for dir in dirs {
            let Ok(entries) = fs::read_dir(&dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|s| s.to_str()) == Some("app")
                    && let Some(stem) = path.file_stem().and_then(|s| s.to_str())
                {
                    apps.push(DesktopAppEntry {
                        id: stem.to_string(),
                        name: stem.to_string(),
                        comment: "macOS Application".to_string(),
                        exec: path.to_string_lossy().to_string(),
                        icon: None,
                        categories: vec!["Application".to_string()],
                        terminal: false,
                        generic_name: String::new(),
                        localized_name: None,
                        keywords: Vec::new(),
                        wm_class: None,
                        exec_bin: stem.to_ascii_lowercase(),
                        is_flatpak: false,
                    });
                }
            }
        }
        apps.sort_by(|a, b| a.name.cmp(&b.name));
        apps
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use super::*;
    use std::process::Command;

    pub fn probe_all() -> SystemSnapshot {
        SystemSnapshot {
            audio: probe_audio(),
            network: probe_network(),
            bluetooth: probe_bluetooth(),
            battery: probe_battery(),
            brightness: probe_brightness(),
            telemetry: probe_telemetry(),
            keyboard_layout: crate::power_tools::probe_keyboard_layout(),
            mic_active: crate::power_tools::is_microphone_active(),
            app_audio_streams: crate::power_tools::list_app_audio_streams(),
            vpn: crate::power_tools::probe_vpn_state(),
            power_profile: crate::power_tools::probe_power_profile(),
            pending_updates_count: 0,
        }
    }

    fn parse_wpctl_section(status_text: &str, section: &str) -> Vec<AudioDevice> {
        let mut in_audio = false;
        let mut in_section = false;
        let mut devices = Vec::new();
        for raw in status_text.lines() {
            let trimmed = raw.trim();
            if trimmed == "Audio" {
                in_audio = true;
                continue;
            }
            if trimmed == "Video" || trimmed == "Settings" {
                in_audio = false;
                in_section = false;
                continue;
            }
            if !in_audio {
                continue;
            }
            let cleaned = trimmed.trim_start_matches(['├', '│', '└', '─', ' ']);
            if cleaned.starts_with(section) && cleaned.ends_with(':') {
                in_section = true;
                continue;
            }
            if in_section {
                if cleaned.is_empty() || (cleaned.ends_with(':') && !cleaned.contains('.')) {
                    in_section = false;
                    continue;
                }
                let is_default = cleaned.starts_with('*');
                let rest = cleaned.trim_start_matches('*').trim();
                if let Some((id_str, name_part)) = rest.split_once('.') {
                    let id = id_str.trim();
                    if id.chars().all(|c| c.is_ascii_digit()) && !id.is_empty() {
                        let name = name_part
                            .split('[')
                            .next()
                            .unwrap_or(name_part)
                            .trim()
                            .to_string();
                        if !name.is_empty() {
                            devices.push(AudioDevice {
                                id: id.to_string(),
                                name,
                                is_default,
                            });
                        }
                    }
                }
            }
        }
        devices
    }

    fn probe_audio() -> AudioState {
        let Ok(out) = Command::new("wpctl")
            .args(["get-volume", "@DEFAULT_AUDIO_SINK@"])
            .output()
        else {
            return AudioState {
                availability: ServiceAvailability::Unavailable {
                    reason: "PipeWire (wpctl) not installed".into(),
                },
                ..Default::default()
            };
        };
        if !out.status.success() {
            return AudioState {
                availability: ServiceAvailability::Unavailable {
                    reason: "No PipeWire audio output active".into(),
                },
                ..Default::default()
            };
        }
        let text = String::from_utf8_lossy(&out.stdout);
        let muted = text.contains("[MUTED]");
        let volume_percent = text
            .split_whitespace()
            .nth(1)
            .and_then(|v| v.parse::<f32>().ok())
            .map(|v| (v * 100.0).round().clamp(0.0, 150.0) as u8)
            .unwrap_or(0);

        let (input_volume_percent, input_muted) = Command::new("wpctl")
            .args(["get-volume", "@DEFAULT_AUDIO_SOURCE@"])
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| {
                let s = String::from_utf8_lossy(&o.stdout);
                let m = s.contains("[MUTED]");
                let pct = s
                    .split_whitespace()
                    .nth(1)
                    .and_then(|v| v.parse::<f32>().ok())
                    .map(|v| (v * 100.0).round().clamp(0.0, 150.0) as u8)
                    .unwrap_or(0);
                (pct, m)
            })
            .unwrap_or((0, false));

        let status_txt = Command::new("wpctl")
            .arg("status")
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
            .unwrap_or_default();
        let outputs = parse_wpctl_section(&status_txt, "Sinks");
        let inputs = parse_wpctl_section(&status_txt, "Sources");
        let default_sink = outputs
            .iter()
            .find(|d| d.is_default)
            .map(|d| d.name.clone())
            .or_else(|| Some("Default PipeWire Sink".into()));
        let default_source = inputs.iter().find(|d| d.is_default).map(|d| d.name.clone());

        AudioState {
            availability: ServiceAvailability::Available,
            volume_percent,
            muted,
            default_sink,
            input_volume_percent,
            input_muted,
            default_source,
            outputs,
            inputs,
        }
    }

    pub fn set_audio_volume(percent: u8) -> Result<(), String> {
        let level = format!("{:.2}", (percent as f32 / 100.0).clamp(0.0, 1.5));
        let status = Command::new("wpctl")
            .args(["set-volume", "@DEFAULT_AUDIO_SINK@", &level])
            .status()
            .map_err(|e| e.to_string())?;
        if status.success() {
            Ok(())
        } else {
            Err("PipeWire output volume failed".into())
        }
    }

    pub fn set_audio_muted(muted: bool) -> Result<(), String> {
        let flag = if muted { "1" } else { "0" };
        let status = Command::new("wpctl")
            .args(["set-mute", "@DEFAULT_AUDIO_SINK@", flag])
            .status()
            .map_err(|e| e.to_string())?;
        if status.success() {
            Ok(())
        } else {
            Err("PipeWire mute toggle failed".into())
        }
    }

    pub fn set_mic_volume(percent: u8) -> Result<(), String> {
        let level = format!("{:.2}", (percent as f32 / 100.0).clamp(0.0, 1.5));
        let status = Command::new("wpctl")
            .args(["set-volume", "@DEFAULT_AUDIO_SOURCE@", &level])
            .status()
            .map_err(|e| e.to_string())?;
        if status.success() {
            Ok(())
        } else {
            Err("PipeWire mic volume failed".into())
        }
    }

    pub fn set_mic_muted(muted: bool) -> Result<(), String> {
        let flag = if muted { "1" } else { "0" };
        let status = Command::new("wpctl")
            .args(["set-mute", "@DEFAULT_AUDIO_SOURCE@", flag])
            .status()
            .map_err(|e| e.to_string())?;
        if status.success() {
            Ok(())
        } else {
            Err("PipeWire mic mute failed".into())
        }
    }

    pub fn set_default_audio_node(node_id: &str) -> Result<(), String> {
        let status = Command::new("wpctl")
            .args(["set-default", node_id])
            .status()
            .map_err(|e| e.to_string())?;
        if status.success() {
            Ok(())
        } else {
            Err("Failed to switch default audio device".into())
        }
    }

    pub fn play_test_sound() -> Result<(), String> {
        let sounds = [
            "/usr/share/sounds/freedesktop/stereo/audio-volume-change.oga",
            "/usr/share/sounds/freedesktop/stereo/message.oga",
            "/usr/share/sounds/freedesktop/stereo/bell.oga",
        ];
        if let Some(file) = sounds.iter().find(|p| Path::new(p).is_file())
            && Command::new("pw-play").arg(file).spawn().is_ok()
        {
            return Ok(());
        }
        if Command::new("canberra-gtk-play")
            .args(["-i", "audio-volume-change"])
            .spawn()
            .is_ok()
        {
            return Ok(());
        }
        Err("Install pipewire (pw-play) + sound-theme-freedesktop for test audio".into())
    }

    fn probe_network() -> NetworkState {
        let Ok(out) = Command::new("nmcli")
            .args(["-t", "-f", "DEVICE,TYPE,STATE,CONNECTION", "dev"])
            .output()
        else {
            return NetworkState {
                availability: ServiceAvailability::Unavailable {
                    reason: "NetworkManager (nmcli) not installed".into(),
                },
                ..Default::default()
            };
        };
        if !out.status.success() {
            return NetworkState {
                availability: ServiceAvailability::Unavailable {
                    reason: "NetworkManager daemon inactive".into(),
                },
                ..Default::default()
            };
        }
        let text = String::from_utf8_lossy(&out.stdout);
        let mut wifi_enabled = false;
        let mut connected_ssid = None;
        let mut ethernet_connected = false;
        let mut active_interface = None;
        for line in text.lines() {
            let parts: Vec<_> = line.split(':').collect();
            if parts.len() >= 4 {
                let (dev, kind, state, conn) = (parts[0], parts[1], parts[2], parts[3]);
                if kind == "wifi" {
                    wifi_enabled = state != "unavailable";
                    if state == "connected" && !conn.is_empty() {
                        connected_ssid = Some(conn.to_string());
                        active_interface = Some(dev.to_string());
                    }
                } else if kind == "ethernet" && state == "connected" {
                    ethernet_connected = true;
                    if active_interface.is_none() {
                        active_interface = Some(dev.to_string());
                    }
                }
            }
        }
        let ip_address = active_interface.as_deref().and_then(|iface| {
            Command::new("nmcli")
                .args(["-g", "IP4.ADDRESS", "dev", "show", iface])
                .output()
                .ok()
                .filter(|o| o.status.success())
                .and_then(|o| {
                    String::from_utf8_lossy(&o.stdout)
                        .lines()
                        .next()
                        .map(|s| s.split('/').next().unwrap_or(s).trim().to_string())
                        .filter(|s| !s.is_empty())
                })
        });
        NetworkState {
            availability: ServiceAvailability::Available,
            wifi_enabled,
            connected_ssid,
            ip_address,
            ethernet_connected,
            active_interface,
        }
    }

    pub fn scan_wifi_networks() -> Result<Vec<WifiNetwork>, String> {
        let out = Command::new("nmcli")
            .args([
                "-t",
                "-f",
                "IN-USE,SSID,SIGNAL,SECURITY",
                "dev",
                "wifi",
                "list",
                "--rescan",
                "auto",
            ])
            .output()
            .map_err(|_| "NetworkManager (nmcli) unavailable".to_string())?;
        if !out.status.success() {
            return Err("Wi-Fi scan failed".into());
        }
        let mut nets = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for line in String::from_utf8_lossy(&out.stdout).lines() {
            let parts: Vec<_> = line.split(':').collect();
            if parts.len() >= 4 {
                let in_use = parts[0].trim() == "*";
                let ssid = parts[1].trim().to_string();
                if ssid.is_empty() || !seen.insert(ssid.clone()) {
                    continue;
                }
                let signal = parts[2].trim().parse::<u8>().unwrap_or(0);
                let security = parts[3].trim().to_string();
                nets.push(WifiNetwork {
                    ssid,
                    signal,
                    security: if security.is_empty() {
                        "Open".into()
                    } else {
                        security
                    },
                    in_use,
                });
            }
        }
        nets.sort_by(|a, b| {
            b.in_use
                .cmp(&a.in_use)
                .then_with(|| b.signal.cmp(&a.signal))
        });
        Ok(nets)
    }

    pub fn connect_wifi_ssid(ssid: &str) -> Result<(), String> {
        let status = Command::new("nmcli")
            .args(["dev", "wifi", "connect", ssid])
            .status()
            .map_err(|e| e.to_string())?;
        if status.success() {
            Ok(())
        } else {
            Err(format!("Could not connect to {ssid}"))
        }
    }

    pub fn set_wifi_enabled(enabled: bool) -> Result<(), String> {
        let arg = if enabled { "on" } else { "off" };
        let status = Command::new("nmcli")
            .args(["radio", "wifi", arg])
            .status()
            .map_err(|e| e.to_string())?;
        if status.success() {
            Ok(())
        } else {
            Err("nmcli radio wifi failed".into())
        }
    }

    fn probe_bluetooth() -> BluetoothState {
        let Ok(out) = Command::new("bluetoothctl").arg("show").output() else {
            return BluetoothState {
                availability: ServiceAvailability::Unavailable {
                    reason: "BlueZ (bluetoothctl) not installed".into(),
                },
                ..Default::default()
            };
        };
        if !out.status.success() {
            return BluetoothState {
                availability: ServiceAvailability::Unavailable {
                    reason: "No Bluetooth adapter detected".into(),
                },
                ..Default::default()
            };
        }
        let text = String::from_utf8_lossy(&out.stdout);
        let powered = text.lines().any(|l| l.trim() == "Powered: yes");
        let connected_devices = list_bluetooth_devices()
            .unwrap_or_default()
            .into_iter()
            .filter(|d| d.connected)
            .map(|d| d.name)
            .collect();
        BluetoothState {
            availability: ServiceAvailability::Available,
            powered,
            connected_devices,
        }
    }

    pub fn list_bluetooth_devices() -> Result<Vec<BluetoothDevice>, String> {
        let out = Command::new("bluetoothctl")
            .arg("devices")
            .output()
            .map_err(|_| "bluetoothctl unavailable".to_string())?;
        if !out.status.success() {
            return Err("No Bluetooth controller".into());
        }
        let mut devices = Vec::new();
        for line in String::from_utf8_lossy(&out.stdout).lines() {
            let trimmed = line.trim();
            if let Some(rest) = trimmed.strip_prefix("Device ")
                && let Some((mac, name)) = rest.split_once(' ')
            {
                let info = Command::new("bluetoothctl")
                    .args(["info", mac])
                    .output()
                    .ok()
                    .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
                    .unwrap_or_default();
                let connected = info.lines().any(|l| l.trim() == "Connected: yes");
                let paired = info.lines().any(|l| l.trim() == "Paired: yes");
                let battery_percent = info.lines().find_map(|l| {
                    let l = l.trim();
                    if l.starts_with("Battery Percentage:") {
                        l.split('(')
                            .nth(1)
                            .and_then(|s| s.split(')').next())
                            .and_then(|n| n.trim().parse::<u8>().ok())
                    } else {
                        None
                    }
                });
                devices.push(BluetoothDevice {
                    mac: mac.to_string(),
                    name: name.trim().to_string(),
                    connected,
                    paired,
                    battery_percent,
                });
            }
        }
        devices.sort_by(|a, b| {
            b.connected
                .cmp(&a.connected)
                .then_with(|| a.name.cmp(&b.name))
        });
        Ok(devices)
    }

    pub fn set_bluetooth_device_connected(mac: &str, connect: bool) -> Result<(), String> {
        let verb = if connect { "connect" } else { "disconnect" };
        let status = Command::new("bluetoothctl")
            .args([verb, mac])
            .status()
            .map_err(|e| e.to_string())?;
        if status.success() {
            Ok(())
        } else {
            Err(format!("Bluetooth {verb} failed"))
        }
    }

    pub fn set_bluetooth_enabled(enabled: bool) -> Result<(), String> {
        let arg = if enabled { "on" } else { "off" };
        let status = Command::new("bluetoothctl")
            .args(["power", arg])
            .status()
            .map_err(|e| e.to_string())?;
        if status.success() {
            Ok(())
        } else {
            Err("bluetoothctl power failed".into())
        }
    }

    pub fn apply_night_light(enabled: bool, kelvin: u32) -> Result<(), String> {
        let _ = Command::new("pkill").args(["-x", "hyprsunset"]).status();
        let _ = Command::new("pkill").args(["-x", "wlsunset"]).status();
        if !enabled {
            return Ok(());
        }
        let k = kelvin.clamp(2500, 6500).to_string();
        if Command::new("hyprsunset").args(["-t", &k]).spawn().is_ok() {
            return Ok(());
        }
        if Command::new("wlsunset").args(["-T", &k]).spawn().is_ok() {
            return Ok(());
        }
        Ok(())
    }

    pub fn apply_monitor_layout_atomic(
        monitors: &[daly_config::MonitorLayoutConfig],
    ) -> Result<(), String> {
        if monitors.is_empty() {
            return Ok(());
        }
        if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some() {
            let build_lua = |use_preferred: bool| -> String {
                monitors
                    .iter()
                    .filter_map(|m| {
                        let safe_name: String = m
                            .name
                            .chars()
                            .filter(|c| {
                                c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | ':')
                            })
                            .collect();
                        if safe_name.is_empty() {
                            return None;
                        }
                        let mode = if !use_preferred
                            && m.width > 0
                            && m.height > 0
                            && m.refresh_hz > 1.0
                        {
                            format!("{}x{}@{:.2}", m.width, m.height, m.refresh_hz)
                        } else {
                            "preferred".to_string()
                        };
                        let sc = m.scale.clamp(0.5, 3.0);
                        let tr = m.transform % 8;
                        Some(format!(
                            "hl.monitor({{ output = \"{safe_name}\", mode = \"{mode}\", position = \"{}x{}\", scale = {sc:.2}, transform = {tr} }})",
                            m.x, m.y
                        ))
                    })
                    .collect::<Vec<_>>()
                    .join("; ")
            };

            let run_eval = |lua: &str| -> bool {
                if lua.is_empty() {
                    return false;
                }
                Command::new("hyprctl")
                    .args(["eval", lua])
                    .output()
                    .ok()
                    .is_some_and(|o| {
                        let out = String::from_utf8_lossy(&o.stdout).to_ascii_lowercase();
                        let err = String::from_utf8_lossy(&o.stderr).to_ascii_lowercase();
                        o.status.success()
                            && !out.contains("error")
                            && !out.contains("invalid")
                            && !out.contains("unknown")
                            && !err.contains("error")
                    })
            };

            if run_eval(&build_lua(false)) || run_eval(&build_lua(true)) {
                return Ok(());
            }

            let batch: Vec<String> = monitors
                .iter()
                .map(|m| {
                    let mode = if m.width > 0 && m.height > 0 && m.refresh_hz > 1.0 {
                        format!("{}x{}@{:.2}", m.width, m.height, m.refresh_hz)
                    } else {
                        "preferred".to_string()
                    };
                    format!(
                        "keyword monitor {},{mode},{}x{},{:.2},transform,{}",
                        m.name,
                        m.x,
                        m.y,
                        m.scale.clamp(0.5, 3.0),
                        m.transform % 8
                    )
                })
                .collect();
            let joined = batch.join("; ");
            if let Ok(o) = Command::new("hyprctl").args(["--batch", &joined]).output()
                && o.status.success()
            {
                return Ok(());
            }
            return Err("Failed to apply multi-monitor layout via hyprctl".into());
        }

        if std::env::var_os("SWAYSOCK").is_some() {
            let cmds: Vec<String> = monitors
                .iter()
                .map(|m| {
                    format!(
                        "output {} pos {} {} scale {:.2}",
                        m.name,
                        m.x,
                        m.y,
                        m.scale.clamp(0.5, 3.0)
                    )
                })
                .collect();
            let status = Command::new("swaymsg")
                .arg(cmds.join("; "))
                .status()
                .map_err(|e| e.to_string())?;
            if status.success() {
                return Ok(());
            }
            return Err("Failed to apply multi-monitor layout via swaymsg".into());
        }

        Err("No supported Wayland compositor active".into())
    }

    pub fn apply_monitor_config_full(
        name: &str,
        width: u32,
        height: u32,
        refresh_hz: f32,
        position: Option<(i32, i32)>,
        scale: f32,
        transform: u8,
    ) -> Result<(), String> {
        let safe_name: String = name
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | ':'))
            .collect();
        if safe_name.is_empty() {
            return Err("Invalid monitor output name".into());
        }
        let scale = scale.clamp(0.5, 3.0);
        let transform = transform % 8;

        if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some() {
            let explicit_mode = if width > 0 && height > 0 && refresh_hz > 1.0 {
                format!("{width}x{height}@{refresh_hz:.2}")
            } else {
                "preferred".to_string()
            };
            let pos = match position {
                Some((x, y)) => format!("{x}x{y}"),
                None => "auto".to_string(),
            };

            let run_eval = |mode: &str| -> bool {
                let lua = format!(
                    "hl.monitor({{ output = \"{safe_name}\", mode = \"{mode}\", position = \"{pos}\", scale = {scale:.2}, transform = {transform} }})"
                );
                Command::new("hyprctl")
                    .args(["eval", &lua])
                    .output()
                    .ok()
                    .is_some_and(|o| {
                        let out = String::from_utf8_lossy(&o.stdout).to_ascii_lowercase();
                        let err = String::from_utf8_lossy(&o.stderr).to_ascii_lowercase();
                        o.status.success()
                            && !out.contains("error")
                            && !out.contains("invalid")
                            && !out.contains("unknown")
                            && !err.contains("error")
                    })
            };

            // 1. Native Hyprland 0.57+ Lua runtime call (`hyprctl eval`)
            if run_eval(&explicit_mode)
                || (explicit_mode != "preferred" && run_eval("preferred"))
            {
                return Ok(());
            }

            // 2. Fallback for legacy Hyprland (<0.57 `.conf` keyword)
            for mode in [&explicit_mode, "preferred"] {
                let spec = format!(
                    "{safe_name},{mode},{pos},{scale:.2},transform,{transform}"
                );
                if let Ok(o) = Command::new("hyprctl")
                    .args(["keyword", "monitor", &spec])
                    .output()
                {
                    let out = String::from_utf8_lossy(&o.stdout).to_ascii_lowercase();
                    if o.status.success() && out.trim() == "ok" {
                        return Ok(());
                    }
                }
            }
            return Err(format!("hyprctl monitor update failed for {safe_name}"));
        }
        if std::env::var_os("SWAYSOCK").is_some() {
            let status = Command::new("swaymsg")
                .arg(format!("output {safe_name} scale {scale:.2}"))
                .status()
                .map_err(|e| e.to_string())?;
            if status.success() {
                return Ok(());
            }
            return Err(format!("swaymsg output scale failed for {safe_name}"));
        }
        Err("No supported Wayland compositor active".into())
    }

    pub fn probe_host_info() -> HostInfo {
        let os_name = fs::read_to_string("/etc/os-release")
            .ok()
            .and_then(|s| {
                s.lines()
                    .find_map(|l| l.strip_prefix("PRETTY_NAME="))
                    .map(|v| v.trim_matches('"').to_string())
            })
            .unwrap_or_else(|| "Linux".into());
        let kernel = Command::new("uname")
            .arg("-r")
            .output()
            .ok()
            .and_then(|o| String::from_utf8(o.stdout).ok())
            .map(|s| s.trim().to_string())
            .unwrap_or_else(|| "Unknown".into());
        let cpu_model = fs::read_to_string("/proc/cpuinfo")
            .ok()
            .and_then(|s| {
                s.lines().find_map(|l| {
                    l.strip_prefix("model name")
                        .and_then(|r| r.split_once(':'))
                        .map(|(_, v)| v.trim().to_string())
                })
            })
            .unwrap_or_else(|| std::env::consts::ARCH.to_string());
        let memory_total_gb = fs::read_to_string("/proc/meminfo")
            .ok()
            .and_then(|s| {
                s.lines()
                    .find(|l| l.starts_with("MemTotal:"))
                    .and_then(|l| l.split_whitespace().nth(1))
                    .and_then(|v| v.parse::<f64>().ok())
                    .map(|kb| format!("{:.1} GiB", kb / 1024.0 / 1024.0))
            })
            .unwrap_or_else(|| "—".into());
        let uptime = fs::read_to_string("/proc/uptime")
            .ok()
            .and_then(|s| s.split_whitespace().next()?.parse::<f64>().ok())
            .map(|secs| {
                let mins = (secs / 60.0) as u64;
                let h = mins / 60;
                let m = mins % 60;
                if h > 0 {
                    format!("{h}h {m}m")
                } else {
                    format!("{m}m")
                }
            })
            .unwrap_or_else(|| "—".into());
        let hostname = fs::read_to_string("/etc/hostname")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "archlinux".into());
        HostInfo {
            os_name,
            kernel,
            cpu_model,
            memory_total_gb,
            uptime,
            hostname,
        }
    }

    fn probe_battery() -> BatteryState {
        let Ok(entries) = fs::read_dir("/sys/class/power_supply") else {
            return BatteryState {
                availability: ServiceAvailability::Unavailable {
                    reason: "no power_supply sysfs".into(),
                },
                ..Default::default()
            };
        };
        for entry in entries.flatten() {
            let p = entry.path();
            let kind = fs::read_to_string(p.join("type")).unwrap_or_default();
            if kind.trim() == "Battery" {
                let cap = fs::read_to_string(p.join("capacity"))
                    .ok()
                    .and_then(|s| s.trim().parse::<u8>().ok());
                let status = fs::read_to_string(p.join("status")).unwrap_or_default();
                return BatteryState {
                    availability: ServiceAvailability::Available,
                    percent: cap,
                    charging: status.trim().eq_ignore_ascii_case("charging"),
                    time_remaining_mins: None,
                };
            }
        }
        BatteryState {
            availability: ServiceAvailability::Unavailable {
                reason: "AC powered (no battery)".into(),
            },
            ..Default::default()
        }
    }

    fn probe_brightness() -> BrightnessState {
        let Ok(entries) = fs::read_dir("/sys/class/backlight") else {
            return BrightnessState {
                availability: ServiceAvailability::Unavailable {
                    reason: "no backlight device".into(),
                },
                ..Default::default()
            };
        };
        for entry in entries.flatten() {
            let p = entry.path();
            let cur = fs::read_to_string(p.join("brightness"))
                .ok()
                .and_then(|s| s.trim().parse::<f32>().ok());
            let max = fs::read_to_string(p.join("max_brightness"))
                .ok()
                .and_then(|s| s.trim().parse::<f32>().ok());
            if let (Some(c), Some(m)) = (cur, max)
                && m > 0.0
            {
                return BrightnessState {
                    availability: ServiceAvailability::Available,
                    percent: Some(((c / m) * 100.0).round().clamp(0.0, 100.0) as u8),
                };
            }
        }
        BrightnessState {
            availability: ServiceAvailability::Unavailable {
                reason: "no backlight device".into(),
            },
            ..Default::default()
        }
    }

    pub fn set_brightness_percent(percent: u8) -> Result<(), String> {
        let arg = format!("{}%", percent.clamp(5, 100));
        let status = Command::new("brightnessctl")
            .args(["set", &arg])
            .status()
            .map_err(|e| e.to_string())?;
        if status.success() {
            Ok(())
        } else {
            Err("brightnessctl failed".into())
        }
    }

    fn probe_telemetry() -> SystemTelemetry {
        let Ok(meminfo) = fs::read_to_string("/proc/meminfo") else {
            return SystemTelemetry::default();
        };
        let mut total_kb = 0u64;
        let mut avail_kb = 0u64;
        for line in meminfo.lines() {
            if let Some(rest) = line.strip_prefix("MemTotal:") {
                total_kb = rest
                    .split_whitespace()
                    .next()
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(0);
            } else if let Some(rest) = line.strip_prefix("MemAvailable:") {
                avail_kb = rest
                    .split_whitespace()
                    .next()
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(0);
            }
        }
        let load_avg_1m = fs::read_to_string("/proc/loadavg")
            .ok()
            .and_then(|s| s.split_whitespace().next()?.parse::<f32>().ok())
            .unwrap_or(0.0);

        SystemTelemetry {
            availability: ServiceAvailability::Available,
            memory_used_mb: total_kb.saturating_sub(avail_kb) / 1024,
            memory_total_mb: total_kb / 1024,
            load_avg_1m,
        }
    }

    pub fn scan_desktop_files() -> Vec<DesktopAppEntry> {
        let mut dirs = Vec::new();
        if let Ok(home) = std::env::var("HOME") {
            let h = PathBuf::from(&home);
            dirs.push(h.join(".local/share/applications"));
            dirs.push(h.join(".local/share/flatpak/exports/share/applications"));
        }
        let data_dirs = std::env::var("XDG_DATA_DIRS").unwrap_or_default();
        for d in data_dirs.split(':').filter(|s| !s.is_empty()) {
            dirs.push(PathBuf::from(d).join("applications"));
        }
        for extra in [
            "/var/lib/flatpak/exports/share/applications",
            "/usr/local/share/applications",
            "/usr/share/applications",
            "/var/lib/snapd/desktop/applications",
        ] {
            let p = PathBuf::from(extra);
            if !dirs.contains(&p) {
                dirs.push(p);
            }
        }

        let mut seen_files = std::collections::HashSet::new();
        let mut seen_apps = std::collections::HashSet::new();
        let mut out = Vec::new();

        fn scan_dir_depth(
            dir: &Path,
            depth: usize,
            seen_files: &mut std::collections::HashSet<String>,
            seen_apps: &mut std::collections::HashSet<(String, String)>,
            out: &mut Vec<DesktopAppEntry>,
        ) {
            let Ok(entries) = fs::read_dir(dir) else {
                return;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() && depth > 0 {
                    scan_dir_depth(&path, depth - 1, seen_files, seen_apps, out);
                    continue;
                }
                if path.extension().and_then(|s| s.to_str()) != Some("desktop") {
                    continue;
                }
                let Some(fname) = path.file_name().and_then(|s| s.to_str()) else {
                    continue;
                };
                if !seen_files.insert(fname.to_string()) {
                    continue;
                }
                if let Ok(raw) = fs::read_to_string(&path)
                    && let Some(parsed) = parse_desktop_entry(fname, &raw)
                {
                    let dedup_key = (
                        parsed.name.to_ascii_lowercase(),
                        parsed.exec_bin.to_ascii_lowercase(),
                    );
                    if seen_apps.insert(dedup_key) {
                        out.push(parsed);
                    }
                }
            }
        }

        for dir in dirs {
            scan_dir_depth(&dir, 1, &mut seen_files, &mut seen_apps, &mut out);
        }

        if let Ok(home) = std::env::var("HOME")
            && let Ok(entries) = fs::read_dir(PathBuf::from(home).join("Applications"))
        {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_file()
                    && path
                        .extension()
                        .and_then(|e| e.to_str())
                        .is_some_and(|e| e.eq_ignore_ascii_case("appimage"))
                    && let Some(stem) = path.file_stem().and_then(|s| s.to_str())
                {
                    let name = stem.replace(['-', '_'], " ");
                    out.push(DesktopAppEntry {
                        id: format!("appimage:{stem}"),
                        name,
                        comment: "AppImage Application".into(),
                        exec: format!("\"{}\"", path.display()),
                        icon: None,
                        categories: vec!["AppImage".into()],
                        terminal: false,
                        generic_name: "AppImage".into(),
                        localized_name: None,
                        keywords: vec!["appimage".into()],
                        wm_class: None,
                        exec_bin: stem.to_ascii_lowercase(),
                        is_flatpak: false,
                    });
                }
            }
        }

        out.sort_by_key(|a| a.name.to_ascii_lowercase());
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn math_evaluator_handles_precedence_and_functions() {
        assert_eq!(evaluate_math("2 + 3 * 4"), Some(14.0));
        assert_eq!(evaluate_math("= (256 * 4) / 2"), Some(512.0));
        assert_eq!(evaluate_math("sqrt(81) + 2^3"), Some(17.0));
        assert!(evaluate_math("1 / 0").is_none());
        assert_eq!(format_math_result(1024.0), "1024");
    }

    #[test]
    fn fuzzy_matcher_ranks_prefix_higher() {
        let a = fuzzy_score("alac", "Alacritty").unwrap();
        let b = fuzzy_score("alac", "A Local App Client").unwrap();
        assert!(a > b);
        assert!(fuzzy_score("zzz", "Alacritty").is_none());
    }

    #[test]
    fn parses_freedesktop_desktop_file() {
        let sample = r#"
[Desktop Entry]
Type=Application
Name=Alacritty
Comment=GPU terminal emulator
Exec=alacritty %u
Icon=Alacritty
Categories=System;TerminalEmulator;
Terminal=false
"#;
        let parsed = parse_desktop_entry("Alacritty.desktop", sample).unwrap();
        assert_eq!(parsed.name, "Alacritty");
        assert_eq!(parsed.exec, "alacritty");
        assert_eq!(parsed.icon.as_deref(), Some("Alacritty"));
    }

    #[test]
    fn multi_field_and_russian_layout_matcher_finds_apps() {
        let content = "\
[Desktop Entry]
Type=Application
Name=Files
Name[ru]=Файлы
GenericName=File Manager
Comment=Access and organize files
Keywords=folder;manager;explore;disk;nautilus;
Exec=nautilus --new-window %U
StartupWMClass=org.gnome.Nautilus
Icon=org.gnome.Nautilus
";
        let files_app = parse_desktop_entry("org.gnome.Nautilus.desktop", content).unwrap();
        assert!(score_desktop_app("nautilus", &files_app).is_some());
        assert!(score_desktop_app("manager", &files_app).is_some());
        assert!(score_desktop_app("файлы", &files_app).is_some());

        let ff = parse_desktop_entry(
            "firefox.desktop",
            "[Desktop Entry]\nType=Application\nName=Firefox\nGenericName=Web Browser\nKeywords=internet;web;\nExec=firefox %u\n",
        )
        .unwrap();
        assert!(score_desktop_app("ашкуащч", &ff).is_some());
        assert!(score_desktop_app("browser", &ff).is_some());
    }

    #[test]
    fn monitor_layout_resolves_4k_scaling_without_overlap() {
        use daly_config::MonitorLayoutConfig;
        let mut mons = vec![
            MonitorLayoutConfig {
                name: "DP-1".into(),
                width: 3840,
                height: 2160,
                refresh_hz: 60.0,
                scale: 1.5, // logical 2560x1440
                x: 0,
                y: 0,
                transform: 0,
            },
            MonitorLayoutConfig {
                name: "HDMI-A-1".into(),
                width: 1920,
                height: 1080,
                refresh_hz: 144.0,
                scale: 1.0, // logical 1920x1080
                x: 1200,    // overlapping DP-1!
                y: 200,
                transform: 0,
            },
        ];
        resolve_monitor_layout(&mut mons, 0);
        assert_eq!(mons[0].x, 0);
        assert_eq!(mons[1].x, 2560);
        assert_eq!(mons[1].y, 200);

        let modes = vec![
            "3840x2160@60.00Hz".into(),
            "3840x2160@144.00Hz".into(),
            "2560x1440@144.00Hz".into(),
        ];
        let (res, rates) = parse_monitor_modes(&modes, 3840, 2160, 60.0);
        assert_eq!(res[0], (3840, 2160));
        assert_eq!(res[1], (2560, 1440));
        assert_eq!(rates.len(), 2);
    }
}
