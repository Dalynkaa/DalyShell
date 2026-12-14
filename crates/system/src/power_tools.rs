//! Pro daily-driver system backends: PipeWire per-app audio mixer & mic privacy detection,
//! keyboard layout (`EN/RU`), VPN (NetworkManager / WireGuard / Tailscale), Power Profiles,
//! Game Mode (Hyprland + video wallpaper pause), Caffeine (`systemd-inhibit`), OCR (`tesseract`),
//! and media seeking (`playerctl`).

use serde::{Deserialize, Serialize};
#[cfg(target_os = "linux")]
use std::process::{Command, Stdio};

/// Active per-application PipeWire / PulseAudio playback stream (`pactl list sink-inputs`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppAudioStream {
    pub id: u32,
    pub app_name: String,
    pub volume_percent: u8,
    pub muted: bool,
}

/// Active VPN connection summary (WireGuard / NetworkManager / Tailscale).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VpnState {
    pub active: bool,
    pub active_name: Option<String>,
    pub available_connections: Vec<String>,
    pub backend: String,
}

/// Short 2-letter keyboard layout badge (`EN`, `RU`, `UA`, `DE`, etc.) from Hyprland or Sway.
pub fn probe_keyboard_layout() -> String {
    #[cfg(target_os = "linux")]
    {
        if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some()
            && let Ok(out) = Command::new("hyprctl").args(["devices", "-j"]).output()
            && out.status.success()
            && let Ok(val) = serde_json::from_slice::<serde_json::Value>(&out.stdout)
            && let Some(kbs) = val.get("keyboards").and_then(|v| v.as_array())
        {
            let chosen = kbs
                .iter()
                .find(|k| k.get("main").and_then(|m| m.as_bool()).unwrap_or(false))
                .or_else(|| kbs.first());
            if let Some(keymap) = chosen
                .and_then(|k| k.get("active_keymap"))
                .and_then(|s| s.as_str())
            {
                return shorten_keymap_label(keymap);
            }
        }
        if std::env::var_os("SWAYSOCK").is_some()
            && let Ok(out) = Command::new("swaymsg").args(["-t", "get_inputs"]).output()
            && out.status.success()
            && let Ok(arr) = serde_json::from_slice::<Vec<serde_json::Value>>(&out.stdout)
        {
            for inp in arr {
                if inp.get("type").and_then(|v| v.as_str()) == Some("keyboard")
                    && let Some(layout) = inp.get("xkb_active_layout_name").and_then(|v| v.as_str())
                {
                    return shorten_keymap_label(layout);
                }
            }
        }
        "EN".into()
    }
    #[cfg(not(target_os = "linux"))]
    {
        "EN".into()
    }
}

pub fn shorten_keymap_label(raw: &str) -> String {
    let lower = raw.to_ascii_lowercase();
    if lower.contains("russian") || lower == "ru" {
        "RU".into()
    } else if lower.contains("ukrainian") || lower == "ua" {
        "UA".into()
    } else if lower.contains("german") || lower == "de" {
        "DE".into()
    } else if lower.contains("french") || lower == "fr" {
        "FR".into()
    } else if lower.contains("spanish") || lower == "es" {
        "ES".into()
    } else if lower.contains("polish") || lower == "pl" {
        "PL".into()
    } else if lower.contains("japanese") || lower == "jp" {
        "JP".into()
    } else if lower.contains("english") || lower.contains("us") || lower == "en" {
        "EN".into()
    } else {
        let code: String = raw
            .chars()
            .filter(|c| c.is_ascii_alphabetic())
            .take(2)
            .collect();
        if code.is_empty() {
            "EN".into()
        } else {
            code.to_ascii_uppercase()
        }
    }
}

/// Cycle active XKB keyboard layout on Hyprland or Sway.
pub fn switch_keyboard_layout() -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some() {
            let _ = Command::new("hyprctl")
                .args(["switchxkblayout", "all", "next"])
                .status();
            return Ok(());
        }
        if std::env::var_os("SWAYSOCK").is_some() {
            let _ = Command::new("swaymsg")
                .arg("input type:keyboard xkb_switch_layout next")
                .status();
            return Ok(());
        }
    }
    Ok(())
}

/// Detect whether any application currently has an open microphone capture stream on PipeWire.
pub fn is_microphone_active() -> bool {
    #[cfg(target_os = "linux")]
    {
        if let Ok(out) = Command::new("pactl")
            .args(["list", "short", "source-outputs"])
            .output()
            && out.status.success()
        {
            return String::from_utf8_lossy(&out.stdout)
                .lines()
                .any(|l| !l.trim().is_empty() && !l.contains("cava") && !l.contains("peak"));
        }
        false
    }
    #[cfg(not(target_os = "linux"))]
    {
        false
    }
}

/// List active per-application audio playback streams (`pactl -f json list sink-inputs`).
pub fn list_app_audio_streams() -> Vec<AppAudioStream> {
    #[cfg(target_os = "linux")]
    {
        if let Ok(out) = Command::new("pactl")
            .args(["-f", "json", "list", "sink-inputs"])
            .output()
            && out.status.success()
            && let Ok(arr) = serde_json::from_slice::<Vec<serde_json::Value>>(&out.stdout)
        {
            let mut streams = Vec::new();
            for item in arr {
                let Some(id) = item.get("index").and_then(|v| v.as_u64()) else {
                    continue;
                };
                let props = item.get("properties");
                let app_name = props
                    .and_then(|p| {
                        p.get("application.name")
                            .or_else(|| p.get("media.name"))
                            .or_else(|| p.get("node.name"))
                    })
                    .and_then(|v| v.as_str())
                    .unwrap_or("Audio Stream")
                    .to_string();
                let muted = item.get("mute").and_then(|v| v.as_bool()).unwrap_or(false);
                let vol_pct = item
                    .get("volume")
                    .and_then(|v| v.as_object())
                    .and_then(|map| map.values().next())
                    .and_then(|ch| ch.get("value_percent"))
                    .and_then(|s| s.as_str())
                    .and_then(|s| s.trim_end_matches('%').parse::<u8>().ok())
                    .unwrap_or(100)
                    .min(150);
                streams.push(AppAudioStream {
                    id: id as u32,
                    app_name,
                    volume_percent: vol_pct,
                    muted,
                });
            }
            return streams;
        }
        Vec::new()
    }
    #[cfg(not(target_os = "linux"))]
    {
        Vec::new()
    }
}

/// Adjust volume of an individual PipeWire/PulseAudio application stream (`0..=150`).
pub fn set_app_stream_volume(stream_id: u32, volume_percent: u8) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        let pct = volume_percent.min(150);
        let st = Command::new("pactl")
            .args([
                "set-sink-input-volume",
                &stream_id.to_string(),
                &format!("{pct}%"),
            ])
            .status()
            .map_err(|e| format!("pactl failed: {e}"))?;
        if st.success() {
            Ok(())
        } else {
            Err("pactl rejected stream volume".into())
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (stream_id, volume_percent);
        Ok(())
    }
}

/// Probe active VPN connections (Tailscale, WireGuard, or NetworkManager VPN profiles).
pub fn probe_vpn_state() -> VpnState {
    #[cfg(target_os = "linux")]
    {
        let mut state = VpnState::default();
        if let Ok(out) = Command::new("nmcli")
            .args(["-t", "-f", "NAME,TYPE,STATE", "con", "show"])
            .output()
            && out.status.success()
        {
            for line in String::from_utf8_lossy(&out.stdout).lines() {
                let parts: Vec<&str> = line.split(':').collect();
                if parts.len() >= 3 && matches!(parts[1], "vpn" | "wireguard") {
                    state.available_connections.push(parts[0].to_string());
                    state.backend = parts[1].to_string();
                    if parts[2] == "activated" {
                        state.active = true;
                        state.active_name = Some(parts[0].to_string());
                    }
                }
            }
        }
        if !state.active
            && crate::command_exists("tailscale")
            && let Ok(out) = Command::new("tailscale")
                .args(["status", "--json"])
                .output()
            && out.status.success()
            && let Ok(val) = serde_json::from_slice::<serde_json::Value>(&out.stdout)
        {
            let backend_state = val
                .get("BackendState")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            if !state.available_connections.iter().any(|c| c == "Tailscale") {
                state.available_connections.push("Tailscale".into());
            }
            state.backend = "tailscale".into();
            if backend_state == "Running" {
                state.active = true;
                state.active_name = Some("Tailscale".into());
            }
        }
        state
    }
    #[cfg(not(target_os = "linux"))]
    {
        VpnState::default()
    }
}

/// Toggle VPN connection on/off via Tailscale or NetworkManager (`nmcli`).
pub fn toggle_vpn_connection(name: Option<&str>, enable: bool) -> Result<String, String> {
    #[cfg(target_os = "linux")]
    {
        if name == Some("Tailscale") || (name.is_none() && crate::command_exists("tailscale")) {
            let arg = if enable { "up" } else { "down" };
            let st = Command::new("tailscale")
                .arg(arg)
                .status()
                .map_err(|e| format!("tailscale failed: {e}"))?;
            if st.success() {
                return Ok(if enable {
                    "Tailscale connected".into()
                } else {
                    "Tailscale disconnected".into()
                });
            }
        }
        let target = name
            .map(String::from)
            .or_else(|| probe_vpn_state().available_connections.into_iter().next())
            .ok_or_else(|| "No VPN or WireGuard profile configured".to_string())?;
        let action = if enable { "up" } else { "down" };
        let st = Command::new("nmcli")
            .args(["con", action, &target])
            .status()
            .map_err(|e| format!("nmcli failed: {e}"))?;
        if st.success() {
            Ok(format!("VPN {target}: {action}"))
        } else {
            Err(format!("Failed to set VPN {target} {action}"))
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (name, enable);
        Err("VPN toggle is only supported on Linux".into())
    }
}

/// Probe active power profile via `powerprofilesctl`.
pub fn probe_power_profile() -> Option<String> {
    #[cfg(target_os = "linux")]
    {
        let out = Command::new("powerprofilesctl").arg("get").output().ok()?;
        if out.status.success() {
            let val = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if !val.is_empty() {
                return Some(val);
            }
        }
        None
    }
    #[cfg(not(target_os = "linux"))]
    {
        None
    }
}

/// Switch system power profile (`balanced`, `performance`, `power-saver`) via `powerprofilesctl`.
pub fn set_power_profile(profile: &str) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        let valid = match profile {
            "performance" | "balanced" | "power-saver" => profile,
            _ => "balanced",
        };
        if !crate::command_exists("powerprofilesctl") {
            return Ok(());
        }
        let st = Command::new("powerprofilesctl")
            .args(["set", valid])
            .status()
            .map_err(|e| format!("powerprofilesctl failed: {e}"))?;
        if st.success() {
            Ok(())
        } else {
            Err("powerprofilesctl rejected profile".into())
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = profile;
        Ok(())
    }
}

/// Apply live Hyprland Game Mode (disables animations/blur/shadows & pauses live video wallpapers).
pub fn apply_game_mode(
    enabled: bool,
    normal_animations: bool,
    normal_blur: bool,
    normal_shadows: bool,
) {
    crate::set_video_wallpaper_paused(enabled);
    #[cfg(target_os = "linux")]
    {
        if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some()
            && crate::command_exists("hyprctl")
        {
            let batch = if enabled {
                "keyword animations:enabled 0; keyword decoration:blur:enabled 0; keyword decoration:shadow:enabled 0; keyword general:gaps_in 0; keyword general:gaps_out 0; keyword decoration:rounding 0".to_string()
            } else {
                format!(
                    "keyword animations:enabled {}; keyword decoration:blur:enabled {}; keyword decoration:shadow:enabled {}",
                    if normal_animations { 1 } else { 0 },
                    if normal_blur { 1 } else { 0 },
                    if normal_shadows { 1 } else { 0 },
                )
            };
            let _ = Command::new("hyprctl").args(["--batch", &batch]).output();
        }
        let _ = set_power_profile(if enabled { "performance" } else { "balanced" });
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = (normal_animations, normal_blur, normal_shadows);
    }
}

/// Spawn a `systemd-inhibit` idle blocker process (Caffeine) and return its PID.
pub fn start_caffeine_inhibit() -> Option<u32> {
    #[cfg(target_os = "linux")]
    {
        if crate::command_exists("systemd-inhibit") {
            let child = Command::new("systemd-inhibit")
                .args([
                    "--what=idle",
                    "--who=DalyShell",
                    "--why=Caffeine Keep Awake",
                    "sleep",
                    "infinity",
                ])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .ok()?;
            return Some(child.id());
        }
        None
    }
    #[cfg(not(target_os = "linux"))]
    {
        None
    }
}

/// Stop a running `systemd-inhibit` Caffeine guard process.
pub fn stop_caffeine_inhibit(pid: Option<u32>) {
    #[cfg(target_os = "linux")]
    if let Some(p) = pid {
        let _ = Command::new("kill").args(["-TERM", &p.to_string()]).status();
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = pid;
    }
}

/// Capture an area with `slurp` + `grim`, run `tesseract` OCR (English + Russian), and copy to clipboard.
pub fn capture_ocr_to_clipboard() -> Result<String, String> {
    #[cfg(target_os = "linux")]
    {
        if !crate::command_exists("grim") || !crate::command_exists("slurp") {
            return Err("Install grim and slurp for screen OCR".into());
        }
        if !crate::command_exists("tesseract") {
            return Err("Install tesseract (and tesseract-data-eng / rus) for OCR".into());
        }
        let geom_out = Command::new("slurp")
            .output()
            .map_err(|e| format!("slurp failed: {e}"))?;
        if !geom_out.status.success() {
            return Err("Selection cancelled".into());
        }
        let geom = String::from_utf8_lossy(&geom_out.stdout).trim().to_string();
        if geom.is_empty() {
            return Err("Empty selection".into());
        }
        let tmp_img = std::env::temp_dir().join("dalyshell-ocr.png");
        let st = Command::new("grim")
            .args(["-g", &geom, &tmp_img.to_string_lossy()])
            .status()
            .map_err(|e| format!("grim failed: {e}"))?;
        if !st.success() {
            return Err("grim capture failed".into());
        }
        // Prefer eng+rus if Russian traineddata is installed, else fall back to eng.
        let out = Command::new("tesseract")
            .args([&tmp_img.to_string_lossy(), "stdout", "-l", "eng+rus"])
            .output()
            .ok()
            .filter(|o| o.status.success())
            .or_else(|| {
                Command::new("tesseract")
                    .args([&tmp_img.to_string_lossy(), "stdout"])
                    .output()
                    .ok()
            })
            .ok_or_else(|| "tesseract execution failed".to_string())?;
        let _ = std::fs::remove_file(&tmp_img);
        let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if text.is_empty() {
            return Err("No text detected in selected area".into());
        }
        let _ = crate::copy_to_clipboard(&text);
        Ok(text)
    }
    #[cfg(not(target_os = "linux"))]
    {
        Err("Screen OCR is only supported on Linux Wayland".into())
    }
}

/// Seek current MPRIS media player to `seconds` via `playerctl`.
pub fn seek_media_position(seconds: f64) {
    #[cfg(target_os = "linux")]
    if crate::command_exists("playerctl") {
        let secs = format!("{:.1}", seconds.max(0.0));
        let _ = Command::new("playerctl")
            .args(["position", &secs])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = seconds;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortens_keyboard_layout_names_cleanly() {
        assert_eq!(shorten_keymap_label("English (US)"), "EN");
        assert_eq!(shorten_keymap_label("Russian"), "RU");
        assert_eq!(shorten_keymap_label("Ukrainian"), "UA");
        assert_eq!(shorten_keymap_label("German (no dead keys)"), "DE");
    }
}
