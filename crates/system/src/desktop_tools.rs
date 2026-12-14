//! Wayland desktop utility backends: wallpapers (`swww`/`hyprpaper`/`swaybg`),
//! Wallhaven online wallpaper search, clipboard (`wl-copy`/`wl-paste`), screenshots &
//! screen recording (`grim`/`slurp`/`wf-recorder`), screen color picker (`hyprpicker`),
//! session power actions, and real Linux `/proc` + NVIDIA `nvidia-smi` system telemetry.

use daly_config::{WallpaperFitMode, WallpaperTransition};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Expand a leading `~/` against `$HOME`.
pub fn expand_tilde(raw: &str) -> PathBuf {
    if let Some(rest) = raw.strip_prefix("~/")
        && let Ok(home) = std::env::var("HOME")
    {
        return PathBuf::from(home).join(rest);
    }
    PathBuf::from(raw)
}

/// Returns true when a wallpaper path is a live animated/video format (`.mp4`/`.webm`/`.mkv`/`.gif`).
pub fn is_video_wallpaper(path: &Path) -> bool {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    matches!(ext.as_str(), "mp4" | "webm" | "mkv" | "gif")
}

/// Pause or resume any running `mpvpaper` live video wallpaper process (saves 100% RTX GPU in games/fullscreen).
pub fn set_video_wallpaper_paused(paused: bool) {
    #[cfg(target_os = "linux")]
    {
        let sig = if paused { "-STOP" } else { "-CONT" };
        let _ = Command::new("pkill").args([sig, "mpvpaper"]).status();
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = paused;
    }
}

/// Scan local folders for static images (PNG/JPEG/WebP) and live video wallpapers (MP4/WebM/MKV/GIF).
pub fn scan_wallpaper_folders(folders: &[String]) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let mut seen: std::collections::HashSet<(String, u64)> = std::collections::HashSet::new();
    for raw in folders {
        let dir = expand_tilde(raw);
        collect_images_recursive(&dir, 2, &mut seen, &mut found);
    }
    found.sort();
    found
}

fn collect_images_recursive(
    dir: &Path,
    depth: usize,
    seen: &mut std::collections::HashSet<(String, u64)>,
    out: &mut Vec<PathBuf>,
) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() && depth > 0 {
            collect_images_recursive(&path, depth - 1, seen, out);
        } else if path.is_file() {
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            let fname = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            let fsize = entry.metadata().map(|m| m.len()).unwrap_or(0);
            if matches!(
                ext.as_str(),
                "png" | "jpg" | "jpeg" | "webp" | "mp4" | "webm" | "mkv" | "gif"
            ) && seen.insert((fname, fsize))
            {
                out.push(path);
            }
        }
    }
}

/// Apply a wallpaper image on the live Wayland desktop (`swww` -> `hyprpaper` -> `swaymsg` -> `swaybg`).
pub fn apply_wallpaper(
    path: &Path,
    fit: WallpaperFitMode,
    transition: WallpaperTransition,
    transition_ms: u32,
) -> Result<String, String> {
    if !path.exists() {
        return Err(format!("Wallpaper file not found: {}", path.display()));
    }
    let path_str = path.to_string_lossy().to_string();

    #[cfg(target_os = "linux")]
    {
        // Stop any existing live video wallpaper before applying a new wallpaper
        let _ = Command::new("pkill").args(["-x", "mpvpaper"]).status();

        // 0. Live animated / video wallpapers via `mpvpaper`
        if is_video_wallpaper(path) {
            if command_exists("mpvpaper") {
                let mut opts = String::from("no-audio --loop-file=inf --hwdec=auto");
                if fit == WallpaperFitMode::Fill {
                    opts.push_str(" --panscan=1.0");
                }
                let _ = Command::new("mpvpaper")
                    .args(["-o", &opts, "*", &path_str])
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn();
                return Ok("Live wallpaper via mpvpaper".into());
            }
            return Err("Install mpvpaper for live video wallpapers (.mp4/.webm/.gif)".into());
        }

        // 1. Prefer `swww` (or `awww` on newer Arch) for GPU-animated transitions on Hyprland / Wayland
        for (cli, daemon) in [("swww", "swww-daemon"), ("awww", "awww-daemon")] {
            if !command_exists(cli) {
                continue;
            }
            let ready = Command::new(cli)
                .arg("query")
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .is_ok_and(|s| s.success());
            if !ready {
                let _ = Command::new(daemon)
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn();
                for _ in 0..25 {
                    std::thread::sleep(std::time::Duration::from_millis(100));
                    if Command::new(cli)
                        .arg("query")
                        .stdin(Stdio::null())
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .status()
                        .is_ok_and(|s| s.success())
                    {
                        break;
                    }
                }
            }
            let resize = match fit {
                WallpaperFitMode::Fill => "crop",
                WallpaperFitMode::Fit => "fit",
                WallpaperFitMode::Center | WallpaperFitMode::Tile => "no",
            };
            let t_type = match transition {
                WallpaperTransition::Fade => "fade",
                WallpaperTransition::Wipe => "wipe",
                WallpaperTransition::Grow => "grow",
                WallpaperTransition::Instant => "none",
            };
            let dur = format!("{:.2}", (transition_ms as f32 / 1000.0).clamp(0.1, 3.0));
            if let Ok(st) = Command::new(cli)
                .args([
                    "img",
                    &path_str,
                    "--resize",
                    resize,
                    "--transition-type",
                    t_type,
                    "--transition-duration",
                    &dur,
                ])
                .status()
                && st.success()
            {
                return Ok(format!("Applied via {cli}"));
            }
        }

        // 2. Hyprland `hyprpaper` IPC fallback
        if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some()
            && command_exists("hyprctl")
            && command_exists("hyprpaper")
        {
            let _ = Command::new("hyprctl")
                .args(["hyprpaper", "preload", &path_str])
                .output();
            if let Ok(out) = Command::new("hyprctl")
                .args(["hyprpaper", "wallpaper", &format!(",{path_str}")])
                .output()
                && out.status.success()
            {
                return Ok("Applied via hyprpaper".into());
            }
        }

        // 3. Sway live output background (works seamlessly in Docker VNC preview!)
        if std::env::var_os("SWAYSOCK").is_some() {
            let mode = match fit {
                WallpaperFitMode::Fill => "fill",
                WallpaperFitMode::Fit => "fit",
                WallpaperFitMode::Center => "center",
                WallpaperFitMode::Tile => "tile",
            };
            let escaped = path_str.replace('"', "\\\"");
            if let Ok(st) = Command::new("swaymsg")
                .arg(format!("output * bg \"{escaped}\" {mode}"))
                .status()
                && st.success()
            {
                return Ok("Applied live via Sway".into());
            }
        }

        // 4. Generic `swaybg` fallback
        if command_exists("swaybg") {
            let _ = Command::new("pkill").arg("swaybg").status();
            let mode = match fit {
                WallpaperFitMode::Fill => "fill",
                WallpaperFitMode::Fit => "fit",
                WallpaperFitMode::Center => "center",
                WallpaperFitMode::Tile => "tile",
            };
            let _ = Command::new("swaybg")
                .args(["-i", &path_str, "-m", mode])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn();
            return Ok("Applied via swaybg".into());
        }

        Err("No Wayland wallpaper daemon found (install swww, hyprpaper, or swaybg)".into())
    }

    #[cfg(not(target_os = "linux"))]
    {
        let _ = (path_str, fit, transition, transition_ms);
        Ok("Wallpaper saved (Wayland apply runs on Linux)".into())
    }
}

/// Online wallpaper search result returned by Wallhaven public API v1 (no API key required).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OnlineWallpaper {
    pub id: String,
    pub resolution: String,
    pub full_url: String,
    pub thumb_url: String,
    pub local_thumb: Option<PathBuf>,
    pub colors: Vec<String>,
}

fn url_encode_query(input: &str) -> String {
    let mut out = String::with_capacity(input.len() * 2);
    for b in input.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            b' ' => out.push('+'),
            other => out.push_str(&format!("%{other:02X}")),
        }
    }
    out
}

/// Query Wallhaven's public SFW wallpaper search API (`https://wallhaven.cc/api/v1/search`)
/// and cache small thumbnails locally so GPUI can render them instantly.
pub fn search_wallhaven(query: &str, page: u32) -> Result<Vec<OnlineWallpaper>, String> {
    let q = if query.trim().is_empty() {
        "minimalism dark"
    } else {
        query.trim()
    };
    let encoded = url_encode_query(q);
    let url = format!(
        "https://wallhaven.cc/api/v1/search?q={encoded}&purity=100&atleast=1920x1080&sorting=toplist&page={}",
        page.max(1)
    );
    let out = Command::new("curl")
        .args([
            "-fsSL",
            "--max-time",
            "10",
            "-A",
            "DalyShell-DalyPaper/0.1",
            &url,
        ])
        .output()
        .map_err(|e| format!("Failed to invoke curl: {e}"))?;

    if !out.status.success() {
        return Err("Online search unavailable (check internet connection)".into());
    }

    let root: serde_json::Value =
        serde_json::from_slice(&out.stdout).map_err(|e| format!("Invalid Wallhaven JSON: {e}"))?;
    let Some(arr) = root.get("data").and_then(|v| v.as_array()) else {
        return Ok(Vec::new());
    };

    let thumb_dir = std::env::temp_dir().join("dalyshell-wallhaven-thumbs");
    let _ = fs::create_dir_all(&thumb_dir);

    let mut results = Vec::new();
    for item in arr.iter().take(12) {
        let id = item
            .get("id")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let full_url = item
            .get("path")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let thumb_url = item
            .get("thumbs")
            .and_then(|t| t.get("small").or_else(|| t.get("large")))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let resolution = item
            .get("resolution")
            .and_then(|v| v.as_str())
            .unwrap_or("1920x1080")
            .to_string();
        let colors = item
            .get("colors")
            .and_then(|v| v.as_array())
            .map(|c| {
                c.iter()
                    .filter_map(|x| x.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default();

        if id.is_empty() || full_url.is_empty() {
            continue;
        }

        let thumb_path = thumb_dir.join(format!("{id}.jpg"));
        let local_thumb = if thumb_path.exists() {
            Some(thumb_path)
        } else if !thumb_url.is_empty() {
            let ok = Command::new("curl")
                .args([
                    "-fsSL",
                    "--max-time",
                    "6",
                    "-A",
                    "DalyShell-DalyPaper/0.1",
                    "-o",
                    &thumb_path.to_string_lossy(),
                    &thumb_url,
                ])
                .status()
                .map(|s| s.success())
                .unwrap_or(false);
            if ok && thumb_path.exists() {
                Some(thumb_path)
            } else {
                None
            }
        } else {
            None
        };

        results.push(OnlineWallpaper {
            id,
            resolution,
            full_url,
            thumb_url,
            local_thumb,
            colors,
        });
    }
    Ok(results)
}

/// Download a full-resolution wallpaper into `dest_dir` and return its local path.
pub fn download_wallpaper(url: &str, id: &str, dest_dir: &Path) -> Result<PathBuf, String> {
    fs::create_dir_all(dest_dir).map_err(|e| e.to_string())?;
    let ext = if url.to_ascii_lowercase().ends_with(".png") {
        "png"
    } else {
        "jpg"
    };
    let dest = dest_dir.join(format!("wallhaven-{id}.{ext}"));
    let tmp = dest.with_extension("part");
    let st = Command::new("curl")
        .args([
            "-fsSL",
            "--max-time",
            "30",
            "-A",
            "DalyShell-DalyPaper/0.1",
            "-o",
            &tmp.to_string_lossy(),
            url,
        ])
        .status()
        .map_err(|e| format!("Failed to download wallpaper: {e}"))?;
    if !st.success() {
        let _ = fs::remove_file(&tmp);
        return Err("Wallpaper download failed".into());
    }
    fs::rename(&tmp, &dest).map_err(|e| e.to_string())?;
    Ok(dest)
}

/// Copy plain text into the active Wayland (`wl-copy`) or macOS (`pbcopy`) clipboard.
pub fn copy_to_clipboard(text: &str) -> Result<(), String> {
    use std::io::Write;
    let bin = if cfg!(target_os = "macos") {
        "pbcopy"
    } else {
        "wl-copy"
    };
    let mut child = Command::new(bin)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("{bin} unavailable: {e}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(text.as_bytes())
            .map_err(|e| format!("Failed writing clipboard: {e}"))?;
    }
    let _ = child.wait();
    Ok(())
}

/// Read current plain text from Wayland (`wl-paste -n`) or macOS (`pbpaste`).
pub fn read_clipboard_text() -> Option<String> {
    let out = if cfg!(target_os = "macos") {
        Command::new("pbpaste").output().ok()?
    } else {
        Command::new("wl-paste")
            .args(["-n", "--type", "text"])
            .output()
            .ok()?
    };
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    if text.trim().is_empty() {
        None
    } else {
        Some(text)
    }
}

/// Screenshot capture target for `DalyShot`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShotTarget {
    FullScreen,
    Area,
    ActiveWindow,
}

/// Capture a Wayland screenshot using `grim` (+ `slurp` for area), save to
/// `~/Pictures/Screenshots/`, and copy it into the clipboard via `wl-copy`.
pub fn capture_screenshot(target: ShotTarget, delay_secs: u64) -> Result<PathBuf, String> {
    if delay_secs > 0 {
        std::thread::sleep(std::time::Duration::from_secs(delay_secs));
    }
    let dir = expand_tilde("~/Pictures/Screenshots");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let dest = dir.join(format!("shot-{stamp}.png"));

    #[cfg(target_os = "linux")]
    {
        if !command_exists("grim") {
            return Err("grim not installed (install grim + slurp)".into());
        }
        let mut cmd = Command::new("grim");
        match target {
            ShotTarget::FullScreen => {}
            ShotTarget::Area => {
                if !command_exists("slurp") {
                    return Err("slurp not installed for region selection".into());
                }
                let slurp = Command::new("slurp")
                    .output()
                    .map_err(|e| format!("slurp failed: {e}"))?;
                if !slurp.status.success() {
                    return Err("Selection cancelled".into());
                }
                let geom = String::from_utf8_lossy(&slurp.stdout).trim().to_string();
                if geom.is_empty() {
                    return Err("Empty selection".into());
                }
                cmd.args(["-g", &geom]);
            }
            ShotTarget::ActiveWindow => {
                if let Some(geom) = active_window_geometry_linux() {
                    cmd.args(["-g", &geom]);
                }
            }
        }
        let st = cmd
            .arg(&dest)
            .status()
            .map_err(|e| format!("grim failed: {e}"))?;
        if !st.success() {
            return Err("Screenshot capture failed".into());
        }
        if command_exists("wl-copy")
            && let Ok(bytes) = fs::read(&dest)
            && let Ok(mut child) = Command::new("wl-copy")
                .args(["--type", "image/png"])
                .stdin(Stdio::piped())
                .spawn()
        {
            use std::io::Write;
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(&bytes);
            }
            let _ = child.wait();
        }
        let _ = Command::new("notify-send")
            .args([
                "-a",
                "DalyShot",
                "Screenshot Saved",
                &format!("Copied to clipboard · {}", dest.display()),
            ])
            .spawn();
        Ok(dest)
    }

    #[cfg(not(target_os = "linux"))]
    {
        let _ = (target, dest);
        Err("Wayland grim screenshots run on Linux".into())
    }
}

#[cfg(target_os = "linux")]
fn active_window_geometry_linux() -> Option<String> {
    if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some()
        && let Ok(out) = Command::new("hyprctl")
            .args(["activewindow", "-j"])
            .output()
        && out.status.success()
        && let Ok(v) = serde_json::from_slice::<serde_json::Value>(&out.stdout)
    {
        let at = v.get("at")?.as_array()?;
        let sz = v.get("size")?.as_array()?;
        let (x, y) = (at.first()?.as_i64()?, at.get(1)?.as_i64()?);
        let (w, h) = (sz.first()?.as_i64()?, sz.get(1)?.as_i64()?);
        if w > 0 && h > 0 {
            return Some(format!("{x},{y} {w}x{h}"));
        }
    }
    None
}

/// Start `wf-recorder` saving MP4 into `~/Videos/Recordings/` and return PID + output path.
pub fn start_screen_recording() -> Result<(u32, PathBuf), String> {
    #[cfg(target_os = "linux")]
    {
        if !command_exists("wf-recorder") {
            return Err("wf-recorder not installed".into());
        }
        let dir = expand_tilde("~/Videos/Recordings");
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let dest = dir.join(format!("rec-{stamp}.mp4"));
        let child = Command::new("wf-recorder")
            .args(["-f", &dest.to_string_lossy()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("wf-recorder failed: {e}"))?;
        Ok((child.id(), dest))
    }
    #[cfg(not(target_os = "linux"))]
    {
        Err("Screen recording runs on Linux Wayland".into())
    }
}

/// Stop an active `wf-recorder` process cleanly with `SIGINT` so MP4 moov atom finalizes.
pub fn stop_screen_recording(pid: Option<u32>) {
    #[cfg(target_os = "linux")]
    {
        if let Some(p) = pid {
            let _ = Command::new("kill")
                .args(["-INT", &p.to_string()])
                .status();
        } else {
            let _ = Command::new("pkill").args(["-INT", "wf-recorder"]).status();
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = pid;
    }
}

/// Sample a screen pixel using `hyprpicker -n` on Wayland and return `#RRGGBB`.
pub fn pick_screen_color() -> Result<String, String> {
    #[cfg(target_os = "linux")]
    {
        if !command_exists("hyprpicker") {
            return Err("hyprpicker not installed".into());
        }
        let out = Command::new("hyprpicker")
            .args(["-n", "-f", "hex"])
            .output()
            .map_err(|e| format!("hyprpicker failed: {e}"))?;
        if !out.status.success() {
            return Err("Color pick cancelled".into());
        }
        let hex = String::from_utf8_lossy(&out.stdout).trim().to_uppercase();
        if hex.starts_with('#') && hex.len() == 7 {
            let _ = copy_to_clipboard(&hex);
            Ok(hex)
        } else {
            Err("Invalid color output from hyprpicker".into())
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        Err("hyprpicker runs on Linux Wayland".into())
    }
}

/// Session power action for `DalyPower`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PowerAction {
    Lock,
    Sleep,
    Logout,
    Reboot,
    Shutdown,
}

/// Execute a real Linux session/power command safely.
pub fn run_power_action(action: PowerAction) -> Result<String, String> {
    #[cfg(target_os = "linux")]
    {
        match action {
            PowerAction::Lock => {
                if command_exists("hyprlock") {
                    let _ = Command::new("hyprlock").spawn();
                    Ok("Locked with hyprlock".into())
                } else if command_exists("swaylock") {
                    let _ = Command::new("swaylock").spawn();
                    Ok("Locked with swaylock".into())
                } else {
                    Err("No lockscreen installed (install hyprlock)".into())
                }
            }
            PowerAction::Sleep => {
                Command::new("systemctl")
                    .arg("suspend")
                    .spawn()
                    .map_err(|e| e.to_string())?;
                Ok("Suspending system".into())
            }
            PowerAction::Logout => {
                if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some() {
                    let _ = Command::new("hyprctl").args(["dispatch", "exit"]).spawn();
                    Ok("Exiting Hyprland".into())
                } else if std::env::var_os("SWAYSOCK").is_some() {
                    let _ = Command::new("swaymsg").arg("exit").spawn();
                    Ok("Exiting Sway".into())
                } else {
                    let _ = Command::new("loginctl")
                        .args(["terminate-user", &std::env::var("USER").unwrap_or_default()])
                        .spawn();
                    Ok("Logging out".into())
                }
            }
            PowerAction::Reboot => {
                Command::new("systemctl")
                    .arg("reboot")
                    .spawn()
                    .map_err(|e| e.to_string())?;
                Ok("Rebooting".into())
            }
            PowerAction::Shutdown => {
                Command::new("systemctl")
                    .arg("poweroff")
                    .spawn()
                    .map_err(|e| e.to_string())?;
                Ok("Shutting down".into())
            }
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = action;
        Err("Power actions execute on Linux".into())
    }
}

/// Single running process row for `DalyMon`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ProcessEntry {
    pub pid: u32,
    pub name: String,
    pub mem_mb: f32,
    pub cpu_pct: f32,
}

/// Real-time host metrics sampled for `DalyMon`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SystemMetrics {
    pub cpu_percent: f32,
    pub cpu_temp_c: Option<f32>,
    pub mem_used_gb: f32,
    pub mem_total_gb: f32,
    pub swap_used_gb: f32,
    pub swap_total_gb: f32,
    pub gpu_name: Option<String>,
    pub gpu_util_percent: Option<f32>,
    pub gpu_vram_used_mb: Option<u32>,
    pub gpu_vram_total_mb: Option<u32>,
    pub gpu_temp_c: Option<f32>,
    pub net_rx_bytes: u64,
    pub net_tx_bytes: u64,
    pub load_avg: String,
    pub uptime_label: String,
    pub processes: Vec<ProcessEntry>,
}

/// Raw `/proc/stat` totals used to compute delta CPU% across polls.
#[derive(Debug, Clone, Copy, Default)]
pub struct CpuSample {
    pub total: u64,
    pub idle: u64,
}

/// Sample real Linux `/proc`, `/sys/class/thermal`, and `nvidia-smi` metrics for `DalyMon`.
pub fn sample_system_metrics(prev_cpu: Option<CpuSample>) -> (SystemMetrics, Option<CpuSample>) {
    #[cfg(target_os = "linux")]
    {
        let mut m = SystemMetrics::default();

        // CPU delta from /proc/stat
        let cur_cpu = read_proc_cpu_sample();
        if let (Some(prev), Some(cur)) = (prev_cpu, cur_cpu) {
            let dt = cur.total.saturating_sub(prev.total);
            let di = cur.idle.saturating_sub(prev.idle);
            if dt > 0 {
                m.cpu_percent = ((dt.saturating_sub(di)) as f32 / dt as f32 * 100.0).clamp(0.0, 100.0);
            }
        }

        // Memory & Swap from /proc/meminfo
        if let Ok(raw) = fs::read_to_string("/proc/meminfo") {
            let mut total_kb = 0u64;
            let mut avail_kb = 0u64;
            let mut swap_total_kb = 0u64;
            let mut swap_free_kb = 0u64;
            for line in raw.lines() {
                let val = line
                    .split_whitespace()
                    .nth(1)
                    .and_then(|v| v.parse::<u64>().ok())
                    .unwrap_or(0);
                if line.starts_with("MemTotal:") {
                    total_kb = val;
                } else if line.starts_with("MemAvailable:") {
                    avail_kb = val;
                } else if line.starts_with("SwapTotal:") {
                    swap_total_kb = val;
                } else if line.starts_with("SwapFree:") {
                    swap_free_kb = val;
                }
            }
            m.mem_total_gb = total_kb as f32 / (1024.0 * 1024.0);
            m.mem_used_gb = total_kb.saturating_sub(avail_kb) as f32 / (1024.0 * 1024.0);
            m.swap_total_gb = swap_total_kb as f32 / (1024.0 * 1024.0);
            m.swap_used_gb = swap_total_kb.saturating_sub(swap_free_kb) as f32 / (1024.0 * 1024.0);
        }

        // Thermal sensor
        if let Ok(zones) = fs::read_dir("/sys/class/thermal") {
            for z in zones.flatten() {
                let temp_path = z.path().join("temp");
                if let Ok(raw) = fs::read_to_string(temp_path)
                    && let Ok(milli) = raw.trim().parse::<f32>()
                    && milli > 10_000.0
                    && milli < 120_000.0
                {
                    m.cpu_temp_c = Some(milli / 1000.0);
                    break;
                }
            }
        }

        // Network totals from /proc/net/dev (excluding lo)
        if let Ok(raw) = fs::read_to_string("/proc/net/dev") {
            for line in raw.lines().skip(2) {
                let Some((iface, rest)) = line.split_once(':') else {
                    continue;
                };
                if iface.trim() == "lo" {
                    continue;
                }
                let cols: Vec<&str> = rest.split_whitespace().collect();
                if cols.len() >= 9 {
                    m.net_rx_bytes = m
                        .net_rx_bytes
                        .saturating_add(cols[0].parse::<u64>().unwrap_or(0));
                    m.net_tx_bytes = m
                        .net_tx_bytes
                        .saturating_add(cols[8].parse::<u64>().unwrap_or(0));
                }
            }
        }

        // Load average & uptime
        if let Ok(load) = fs::read_to_string("/proc/loadavg") {
            let parts: Vec<&str> = load.split_whitespace().take(3).collect();
            m.load_avg = parts.join(" · ");
        }
        if let Ok(up) = fs::read_to_string("/proc/uptime")
            && let Some(secs) = up
                .split_whitespace()
                .next()
                .and_then(|s| s.parse::<f64>().ok())
        {
            let mins = (secs / 60.0) as u64;
            m.uptime_label = format!("{}h {}m", mins / 60, mins % 60);
        }

        // NVIDIA GPU stats (RTX 3060 Ti etc.) via `nvidia-smi` when installed
        if command_exists("nvidia-smi")
            && let Ok(out) = Command::new("nvidia-smi")
                .args([
                    "--query-gpu=name,utilization.gpu,memory.used,memory.total,temperature.gpu",
                    "--format=csv,noheader,nounits",
                ])
                .output()
            && out.status.success()
            && let Some(line) = String::from_utf8_lossy(&out.stdout).lines().next()
        {
            let cols: Vec<&str> = line.split(',').map(|s| s.trim()).collect();
            if cols.len() >= 5 {
                m.gpu_name = Some(cols[0].to_string());
                m.gpu_util_percent = cols[1].parse::<f32>().ok();
                m.gpu_vram_used_mb = cols[2].parse::<u32>().ok();
                m.gpu_vram_total_mb = cols[3].parse::<u32>().ok();
                m.gpu_temp_c = cols[4].parse::<f32>().ok();
            }
        }

        // Top processes by RSS memory from /proc/<pid>/status
        m.processes = read_top_processes_linux(24);
        (m, cur_cpu)
    }

    #[cfg(not(target_os = "linux"))]
    {
        let _ = prev_cpu;
        let m = SystemMetrics {
            load_avg: "Linux /proc telemetry".into(),
            uptime_label: "macOS preview".into(),
            ..Default::default()
        };
        (m, None)
    }
}

#[cfg(target_os = "linux")]
fn read_proc_cpu_sample() -> Option<CpuSample> {
    let raw = fs::read_to_string("/proc/stat").ok()?;
    let first = raw.lines().next()?;
    let nums: Vec<u64> = first
        .split_whitespace()
        .skip(1)
        .filter_map(|s| s.parse::<u64>().ok())
        .collect();
    if nums.len() < 4 {
        return None;
    }
    let idle = nums[3] + nums.get(4).copied().unwrap_or(0);
    let total: u64 = nums.iter().sum();
    Some(CpuSample { total, idle })
}

#[cfg(target_os = "linux")]
fn read_top_processes_linux(limit: usize) -> Vec<ProcessEntry> {
    let mut list = Vec::new();
    let Ok(entries) = fs::read_dir("/proc") else {
        return list;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(pid_str) = name.to_str() else {
            continue;
        };
        let Ok(pid) = pid_str.parse::<u32>() else {
            continue;
        };
        let Ok(status) = fs::read_to_string(entry.path().join("status")) else {
            continue;
        };
        let mut proc_name = String::new();
        let mut rss_kb = 0u64;
        for line in status.lines() {
            if let Some(rest) = line.strip_prefix("Name:") {
                proc_name = rest.trim().to_string();
            } else if let Some(rest) = line.strip_prefix("VmRSS:") {
                rss_kb = rest
                    .split_whitespace()
                    .next()
                    .and_then(|v| v.parse::<u64>().ok())
                    .unwrap_or(0);
            }
        }
        if !proc_name.is_empty() && rss_kb > 0 {
            list.push(ProcessEntry {
                pid,
                name: proc_name,
                mem_mb: rss_kb as f32 / 1024.0,
                cpu_pct: 0.0,
            });
        }
    }
    list.sort_by(|a, b| b.mem_mb.total_cmp(&a.mem_mb));
    list.truncate(limit);
    list
}

/// Terminate a process gracefully via `SIGTERM`.
pub fn terminate_process(pid: u32) -> Result<(), String> {
    let st = Command::new("kill")
        .args(["-TERM", &pid.to_string()])
        .status()
        .map_err(|e| format!("kill failed: {e}"))?;
    if st.success() {
        Ok(())
    } else {
        Err(format!("Could not terminate PID {pid}"))
    }
}

pub fn command_exists(name: &str) -> bool {
    Command::new("which")
        .arg(name)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}
