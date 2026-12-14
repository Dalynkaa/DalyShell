//! Real Arch Linux (`pacman`), AUR (`paru`/`yay`), and Flatpak (`flatpak`) package management
//! backend powering `DalyPkg` and the update checker in `DalySettings`.

use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PackageSource {
    ArchOfficial,
    Aur,
    Flatpak,
}

impl PackageSource {
    pub const fn label(self) -> &'static str {
        match self {
            Self::ArchOfficial => "Arch",
            Self::Aur => "AUR",
            Self::Flatpak => "Flatpak",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackageEntry {
    /// Package name (pacman/AUR) or Flatpak application ID (e.g. `com.obsproject.Studio`).
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub source: PackageSource,
    pub installed: bool,
    pub size_label: String,
    pub new_version: Option<String>,
    /// Freedesktop / XDG icon name hint (resolved to real SVG/PNG when present on disk).
    #[serde(default)]
    pub icon_hint: Option<String>,
    /// Upstream author / publisher / repository label (e.g. `"Valve"`, `"Zed Industries"`, `"extra"`).
    #[serde(default)]
    pub developer: String,
    /// Optional binary/command used for 1-click Launch when already installed.
    #[serde(default)]
    pub launch_cmd: Option<String>,
    /// Optional upstream high-res PNG icon URL (e.g. Flathub API v2 `128x128` icon).
    #[serde(default)]
    pub icon_url: Option<String>,
    /// Whether publisher / origin is officially verified (Arch Official or Flathub Verified).
    #[serde(default)]
    pub verified: bool,
}

/// Detailed real metadata fetched on demand when opening a package detail page.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PackageDetails {
    pub version: String,
    pub repository: String,
    pub developer: String,
    pub license: String,
    pub homepage: String,
    pub download_size: String,
    pub installed_size: String,
    pub depends: Vec<String>,
    pub votes: Option<u32>,
    pub install_cmd: String,
    pub remove_cmd: String,
    pub long_description: String,
    pub verified: bool,
    /// Cached local path to a real upstream application screenshot (from Flathub AppStream).
    pub screenshot_path: Option<PathBuf>,
}

/// Editorial Spotlight banner for the Explore landing page (COSMIC Store / Flathub pattern).
#[derive(Debug, Clone)]
pub struct SpotlightBanner {
    pub tag: &'static str,
    pub title: &'static str,
    pub subtitle: &'static str,
    pub accent_hex: &'static str,
    pub target_category: CuratedCategory,
    pub featured_pkg_id: &'static str,
}

pub fn spotlight_banners() -> Vec<SpotlightBanner> {
    vec![
        SpotlightBanner {
            tag: "WAYLAND · CREATOR & DEV",
            title: "Modern Wayland Workspace",
            subtitle: "Zed, VS Code, Neovim & Ghostty/Kitty tools — native Wayland speed tuned for DalyShell.",
            accent_hex: "#A78BFA",
            target_category: CuratedCategory::Development,
            featured_pkg_id: "zed",
        },
        SpotlightBanner {
            tag: "NVIDIA RTX · PROTON",
            title: "Arch Linux Gaming Stack",
            subtitle: "Steam, Heroic, Lutris, MangoHud & GameMode with Vulkan shaders & RTX 3060 Ti support.",
            accent_hex: "#34D399",
            target_category: CuratedCategory::Gaming,
            featured_pkg_id: "steam",
        },
    ]
}

/// Flagship visual desktop apps across Arch Official, AUR & Flathub shown above the fold on Explore.
pub fn featured_packages(installed_ids: &HashSet<String>) -> Vec<PackageEntry> {
    let want = [
        "firefox",
        "zed",
        "com.obsproject.Studio",
        "steam",
        "org.telegram.desktop",
        "com.spotify.Client",
    ];
    let all: Vec<PackageEntry> = CuratedCategory::ALL
        .into_iter()
        .flat_map(|c| curated_packages(c, installed_ids))
        .collect();
    want.iter()
        .filter_map(|id| all.iter().find(|p| p.id == *id).cloned())
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CuratedCategory {
    Essentials,
    Gaming,
    Development,
    Communication,
    Media,
}

impl CuratedCategory {
    pub const ALL: [Self; 5] = [
        Self::Essentials,
        Self::Gaming,
        Self::Development,
        Self::Communication,
        Self::Media,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Essentials => "Essentials",
            Self::Gaming => "Gaming & RTX",
            Self::Development => "Development",
            Self::Communication => "Browsers & Chat",
            Self::Media => "Media & Creative",
        }
    }
}

/// Curated showcase packages spanning Official Arch repos, AUR, and Flatpak for `DalyPkg`.
pub fn curated_packages(
    category: CuratedCategory,
    installed_ids: &HashSet<String>,
) -> Vec<PackageEntry> {
    // (id, name, developer, description, source, icon_hint, launch_cmd)
    let raw: &[(&str, &str, &str, &str, PackageSource, &str, &str)] = match category {
        CuratedCategory::Essentials => &[
            ("kitty", "Kitty", "Kovid Goyal", "GPU-accelerated terminal emulator with ligatures & Wayland", PackageSource::ArchOfficial, "kitty", "kitty"),
            ("nautilus", "Files", "GNOME Project", "Minimalist Wayland file manager with GTK4 theming", PackageSource::ArchOfficial, "org.gnome.Nautilus", "nautilus"),
            ("yazi", "Yazi", "sxyazi", "Blazing-fast async Rust terminal file manager", PackageSource::ArchOfficial, "utilities-terminal", "kitty -e yazi"),
            ("btop", "btop++", "Aristocratos", "Modern resource monitor with NVIDIA GPU metrics", PackageSource::ArchOfficial, "utilities-system-monitor", "kitty -e btop"),
            ("mpvpaper", "mpvpaper", "GhostNaN", "Live video wallpaper daemon for Wayland & DalyPaper", PackageSource::Aur, "video-x-generic", ""),
            ("tesseract", "Tesseract OCR", "Tesseract OCR", "On-screen EN/RU text capture engine for DalyShot", PackageSource::ArchOfficial, "accessories-text-editor", ""),
        ],
        CuratedCategory::Gaming => &[
            ("steam", "Steam", "Valve Corporation", "PC gaming platform with Proton & Vulkan shaders", PackageSource::ArchOfficial, "steam", "steam"),
            ("com.heroicgameslauncher.hgl", "Heroic Games", "Heroic Team", "Open-source Epic, GOG & Amazon Games launcher", PackageSource::Flatpak, "com.heroicgameslauncher.hgl", "flatpak run com.heroicgameslauncher.hgl"),
            ("net.lutris.Lutris", "Lutris", "Lutris Project", "Unified Linux game library & Wine/Proton runner", PackageSource::Flatpak, "lutris", "flatpak run net.lutris.Lutris"),
            ("com.usebottles.bottles", "Bottles", "Bottles Devs", "Sandboxed Wine prefixes for Windows launchers", PackageSource::Flatpak, "com.usebottles.bottles", "flatpak run com.usebottles.bottles"),
            ("mangohud", "MangoHud", "FlightlessMango", "Low-overhead Vulkan/OpenGL FPS & RTX telemetry HUD", PackageSource::ArchOfficial, "applications-games", ""),
            ("gamemode", "GameMode", "Feral Interactive", "On-demand Linux CPU governor & GPU performance daemon", PackageSource::ArchOfficial, "preferences-system-performance", ""),
        ],
        CuratedCategory::Development => &[
            ("zed", "Zed", "Zed Industries", "High-performance Rust & GPUI multiplayer code editor", PackageSource::ArchOfficial, "dev.zed.Zed", "zeditor"),
            ("visual-studio-code-bin", "VS Code", "Microsoft", "Visual Studio Code official binary (AUR)", PackageSource::Aur, "visual-studio-code", "code"),
            ("neovim", "Neovim", "Neovim Project", "Hyperextensible Vim-based modal code editor", PackageSource::ArchOfficial, "nvim", "kitty -e nvim"),
            ("com.getpostman.Postman", "Postman", "Postman Inc.", "REST, GraphQL & gRPC API workspace", PackageSource::Flatpak, "postman", "flatpak run com.getpostman.Postman"),
            ("docker", "Docker Engine", "Docker Inc.", "Container runtime & image build platform", PackageSource::ArchOfficial, "docker", ""),
            ("github-cli", "GitHub CLI", "GitHub", "Pull requests, issues & workflows from your terminal", PackageSource::ArchOfficial, "github", ""),
        ],
        CuratedCategory::Communication => &[
            ("zen-browser-bin", "Zen Browser", "Zen Team", "Minimalist vertical-tab browser built on Firefox", PackageSource::Aur, "zen-browser", "zen-browser"),
            ("firefox", "Firefox", "Mozilla", "Fast, privacy-first open Wayland web browser", PackageSource::ArchOfficial, "firefox", "firefox"),
            ("org.telegram.desktop", "Telegram", "Telegram FZ-LLC", "Native instant messaging with fast media sync", PackageSource::Flatpak, "telegram", "flatpak run org.telegram.desktop"),
            ("dev.vencord.Vesktop", "Vesktop", "Vencord", "Wayland-native Discord client with PipeWire screen audio", PackageSource::Flatpak, "discord", "flatpak run dev.vencord.Vesktop"),
            ("md.obsidian.Obsidian", "Obsidian", "Dynalist Inc.", "Local-first Markdown notes & personal knowledge base", PackageSource::Flatpak, "obsidian", "flatpak run md.obsidian.Obsidian"),
            ("com.slack.Slack", "Slack", "Slack Technologies", "Team messaging, channels & huddles", PackageSource::Flatpak, "slack", "flatpak run com.slack.Slack"),
        ],
        CuratedCategory::Media => &[
            ("com.obsproject.Studio", "OBS Studio", "OBS Project", "Hardware NVENC streaming & studio recording", PackageSource::Flatpak, "com.obsproject.Studio", "flatpak run com.obsproject.Studio"),
            ("mpv", "mpv", "mpv Project", "Minimalist hardware-accelerated media player", PackageSource::ArchOfficial, "mpv", "mpv"),
            ("com.spotify.Client", "Spotify", "Spotify AB", "Desktop music streaming & podcasts", PackageSource::Flatpak, "spotify", "flatpak run com.spotify.Client"),
            ("blender", "Blender", "Blender Foundation", "3D modeling & animation with NVIDIA OptiX raytracing", PackageSource::ArchOfficial, "blender", "blender"),
            ("org.gimp.GIMP", "GIMP", "GIMP Team", "Raster graphics & photo retouching studio", PackageSource::Flatpak, "gimp", "flatpak run org.gimp.GIMP"),
            ("org.kde.kdenlive", "Kdenlive", "KDE Community", "Multi-track non-linear video editor", PackageSource::Flatpak, "kdenlive", "flatpak run org.kde.kdenlive"),
        ],
    };

    raw.iter()
        .map(|(id, name, dev, desc, src, icon, cmd)| {
            let is_inst = installed_ids.contains(*id)
                || installed_ids.contains(&id.to_ascii_lowercase());
            PackageEntry {
                id: (*id).into(),
                name: (*name).into(),
                version: String::new(),
                description: (*desc).into(),
                source: *src,
                installed: is_inst,
                size_label: String::new(),
                new_version: None,
                icon_hint: Some((*icon).into()),
                developer: (*dev).into(),
                launch_cmd: if cmd.is_empty() {
                    None
                } else {
                    Some((*cmd).into())
                },
                icon_url: None,
                verified: *src == PackageSource::ArchOfficial,
            }
        })
        .collect()
}

/// Detect available AUR helper (`paru` preferred over `yay`).
pub fn detect_aur_helper() -> Option<&'static str> {
    if crate::command_exists("paru") {
        Some("paru")
    } else if crate::command_exists("yay") {
        Some("yay")
    } else {
        None
    }
}

/// Report which package backends are available on this host (`pacman`, `paru`/`yay`, `flatpak`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PackageBackends {
    pub has_pacman: bool,
    pub aur_helper: Option<String>,
    pub has_flatpak: bool,
}

pub fn probe_package_backends() -> PackageBackends {
    PackageBackends {
        has_pacman: crate::command_exists("pacman"),
        aur_helper: detect_aur_helper().map(String::from),
        has_flatpak: crate::command_exists("flatpak"),
    }
}

/// List explicitly installed Arch/AUR packages + installed Flatpak applications.
pub fn list_installed_packages() -> Vec<PackageEntry> {
    let mut out = Vec::new();
    let foreign: HashSet<String> = Command::new("pacman")
        .args(["-Qmq"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .map(|l| l.trim().to_string())
                .filter(|l| !l.is_empty())
                .collect()
        })
        .unwrap_or_default();

    if let Ok(o) = Command::new("pacman").args(["-Qe"]).output()
        && o.status.success()
    {
        for line in String::from_utf8_lossy(&o.stdout).lines() {
            let mut parts = line.split_whitespace();
            let Some(name) = parts.next() else {
                continue;
            };
            let ver = parts.next().unwrap_or("").to_string();
            let source = if foreign.contains(name) {
                PackageSource::Aur
            } else {
                PackageSource::ArchOfficial
            };
            out.push(PackageEntry {
                id: name.to_string(),
                name: name.to_string(),
                version: ver,
                description: if source == PackageSource::Aur {
                    "Arch User Repository package".into()
                } else {
                    "Arch Linux repository package".into()
                },
                source,
                installed: true,
                size_label: String::new(),
                new_version: None,
                icon_hint: Some(name.to_string()),
                developer: if source == PackageSource::Aur {
                    "AUR".into()
                } else {
                    "Arch Linux".into()
                },
                launch_cmd: None,
                icon_url: None,
                verified: source == PackageSource::ArchOfficial,
            });
        }
    }

    if let Ok(o) = Command::new("flatpak")
        .args(["list", "--app", "--columns=application,name,version,description"])
        .output()
        && o.status.success()
    {
        out.extend(parse_flatpak_tab_rows(&String::from_utf8_lossy(&o.stdout), true));
    }

    out.sort_by_key(|a| a.name.to_ascii_lowercase());
    out
}

/// Check pending updates across Arch (`checkupdates`), AUR (`paru`/`yay -Qua`), and Flatpak.
pub fn check_available_updates() -> Vec<PackageEntry> {
    let mut updates = Vec::new();

    if let Ok(o) = Command::new("checkupdates").output()
        && (o.status.success() || !o.stdout.is_empty())
    {
        updates.extend(parse_checkupdates(
            &String::from_utf8_lossy(&o.stdout),
            PackageSource::ArchOfficial,
        ));
    }

    if let Some(helper) = detect_aur_helper()
        && let Ok(o) = Command::new(helper).args(["-Qua"]).output()
        && !o.stdout.is_empty()
    {
        updates.extend(parse_checkupdates(
            &String::from_utf8_lossy(&o.stdout),
            PackageSource::Aur,
        ));
    }

    if let Ok(o) = Command::new("flatpak")
        .args([
            "remote-ls",
            "--updates",
            "--app",
            "--columns=application,name,version,description",
        ])
        .output()
        && o.status.success()
    {
        for mut entry in parse_flatpak_tab_rows(&String::from_utf8_lossy(&o.stdout), true) {
            entry.new_version = Some(entry.version.clone());
            entry.version = "installed".into();
            updates.push(entry);
        }
    }

    updates
}

/// Unified live search across Official Arch (`pacman -Ss`), AUR (`paru`/`yay -Ssa`), and Flatpak (`flatpak search`).
pub fn search_packages(query: &str, filter: Option<PackageSource>) -> Vec<PackageEntry> {
    let q = query.trim();
    if q.is_empty() {
        return Vec::new();
    }
    let mut results = Vec::new();

    if (filter.is_none() || filter == Some(PackageSource::ArchOfficial))
        && let Ok(o) = Command::new("pacman").args(["-Ss", q]).output()
        && o.status.success()
    {
        results.extend(
            parse_pacman_search(&String::from_utf8_lossy(&o.stdout), PackageSource::ArchOfficial)
                .into_iter()
                .take(200),
        );
    }

    if filter.is_none() || filter == Some(PackageSource::Aur) {
        if let Some(helper) = detect_aur_helper()
            && let Ok(o) = Command::new(helper).args(["-Ssa", q]).output()
            && o.status.success()
        {
            results.extend(
                parse_pacman_search(&String::from_utf8_lossy(&o.stdout), PackageSource::Aur)
                    .into_iter()
                    .take(60),
            );
        } else if crate::command_exists("curl") {
            let encoded: String = q
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
                .collect();
            if !encoded.is_empty() {
                let url = format!("https://aur.archlinux.org/rpc/v5/search/{encoded}");
                if let Ok(o) = Command::new("curl")
                    .args(["-fsSL", "--max-time", "3", &url])
                    .output()
                    && o.status.success()
                    && let Ok(val) = serde_json::from_slice::<serde_json::Value>(&o.stdout)
                    && let Some(arr) = val.get("results").and_then(|v| v.as_array())
                {
                    let mut aur_rows: Vec<(u64, PackageEntry)> = arr
                        .iter()
                        .filter_map(|item| {
                            let name = item.get("Name")?.as_str()?;
                            let ver = item
                                .get("Version")
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .to_string();
                            let desc = item
                                .get("Description")
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .to_string();
                            let votes = item.get("NumVotes").and_then(|v| v.as_u64()).unwrap_or(0);
                            let maintainer = item
                                .get("Maintainer")
                                .and_then(|v| v.as_str())
                                .unwrap_or("AUR")
                                .to_string();
                            Some((
                                votes,
                                PackageEntry {
                                    id: name.to_string(),
                                    name: name.to_string(),
                                    version: ver,
                                    description: desc,
                                    source: PackageSource::Aur,
                                    installed: false,
                                    size_label: format!("★ {votes}"),
                                    new_version: None,
                                    icon_hint: Some(name.to_string()),
                                    developer: maintainer,
                                    launch_cmd: None,
                                    icon_url: None,
                                    verified: false,
                                },
                            ))
                        })
                        .collect();
                    aur_rows.sort_by_key(|a| std::cmp::Reverse(a.0));
                    results.extend(aur_rows.into_iter().take(24).map(|(_, e)| e));
                }
            }
        }
    }

    if filter.is_none() || filter == Some(PackageSource::Flatpak) {
        let mut flatpak_hits = Vec::new();
        if crate::command_exists("flatpak")
            && let Ok(o) = Command::new("flatpak")
                .args([
                    "search",
                    "--columns=application,name,version,description",
                    q,
                ])
                .output()
            && o.status.success()
        {
            flatpak_hits.extend(
                parse_flatpak_tab_rows(&String::from_utf8_lossy(&o.stdout), false)
                    .into_iter()
                    .take(24),
            );
        }
        // Fallback / supplement via official public Flathub API v2 when `flatpak` remote isn't configured yet.
        if flatpak_hits.is_empty() && crate::command_exists("curl") {
            let empty_set = HashSet::new();
            flatpak_hits.extend(search_flathub_api(q, &empty_set, 20));
        }
        results.extend(flatpak_hits);
    }

    let mut seen: HashSet<(PackageSource, String)> = HashSet::new();
    results.retain(|e| seen.insert((e.source, e.id.to_ascii_lowercase())));
    rank_search_results(q, results)
}

/// Rank unified Arch + AUR + Flathub search results like a real App Store:
/// exact app names & verified desktop apps surface first, while `-i18n-` / `-l10n-` / `-debug` noise is filtered/demoted.
pub fn rank_search_results(query: &str, results: Vec<PackageEntry>) -> Vec<PackageEntry> {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return results;
    }
    let wants_i18n = q.contains("i18n") || q.contains("l10n") || q.contains("lang");
    let wants_debug = q.contains("debug") || q.contains("dbg");

    let mut scored: Vec<(i32, PackageEntry)> = results
        .into_iter()
        .filter(|e| {
            let id_l = e.id.to_ascii_lowercase();
            if !wants_i18n
                && (id_l.contains("-i18n-")
                    || id_l.contains("-l10n-")
                    || id_l.ends_with("-i18n")
                    || id_l.ends_with("-l10n"))
            {
                return false;
            }
            if !wants_debug && (id_l.ends_with("-debug") || id_l.ends_with("-dbg")) {
                return false;
            }
            true
        })
        .map(|e| {
            let id_l = e.id.to_ascii_lowercase();
            let name_l = e.name.to_ascii_lowercase();
            let desc_l = e.description.to_ascii_lowercase();
            let mut s: i32 = 0;

            if id_l == q || name_l == q {
                s += 1200;
            } else if name_l.starts_with(&q) || id_l.starts_with(&q) {
                s += 550;
            } else if name_l
                .split(|c: char| !c.is_alphanumeric())
                .any(|w| w == q)
                || id_l
                    .split(|c: char| !c.is_alphanumeric())
                    .any(|w| w == q)
            {
                s += 320;
            } else if name_l.contains(&q) || id_l.contains(&q) {
                s += 180;
            } else if desc_l.contains(&q) {
                s += 40;
            }

            // Prefer primary desktop applications (official Flathub icons, verified publishers)
            if e.icon_url.is_some() || flathub_id_for_package(&e).is_some() {
                s += 240;
            }
            if e.verified {
                s += 90;
            }
            if e.installed {
                s += 50;
            }

            // Demote browser extensions, dev libraries, headers, symbols, and language packs
            if id_l.starts_with("lib32-")
                || id_l.starts_with("python-")
                || id_l.starts_with("perl-")
                || id_l.starts_with("ruby-")
                || id_l.ends_with("-docs")
                || id_l.ends_with("-doc")
                || id_l.ends_with("-headers")
                || id_l.ends_with("-devel")
                || desc_l.starts_with("extension for ")
                || desc_l.contains("firefox extension")
                || desc_l.contains("language pack")
                || desc_l.contains("symbol dumper")
            {
                s -= 420;
            }
            // Gently prefer shorter canonical package names on ties (`firefox` > `firefox-esr-bin`)
            s -= (e.id.len().min(48) as i32) * 2;
            (s, e)
        })
        .collect();

    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.name.cmp(&b.1.name)));
    scored.into_iter().take(36).map(|(_, e)| e).collect()
}

/// Parse standard two-line `pacman -Ss` / `paru -Ssa` output.
pub fn parse_pacman_search(raw: &str, default_src: PackageSource) -> Vec<PackageEntry> {
    let mut out = Vec::new();
    let lines: Vec<&str> = raw.lines().collect();
    let mut i = 0;
    while i < lines.len() {
        let header = lines[i];
        if !header.starts_with(' ') && !header.starts_with('\t') && header.contains('/') {
            let (repo, rest) = header.split_once('/').unwrap_or(("", header));
            let mut toks = rest.split_whitespace();
            if let Some(pkg_name) = toks.next() {
                let ver = toks.next().unwrap_or("").to_string();
                let installed = rest.contains("[installed");
                let desc = lines
                    .get(i + 1)
                    .filter(|l| l.starts_with(' ') || l.starts_with('\t'))
                    .map(|l| l.trim().to_string())
                    .unwrap_or_default();
                let source = if repo.eq_ignore_ascii_case("aur") {
                    PackageSource::Aur
                } else {
                    default_src
                };
                out.push(PackageEntry {
                    id: pkg_name.to_string(),
                    name: pkg_name.to_string(),
                    version: ver,
                    description: desc,
                    source,
                    installed,
                    size_label: repo.to_string(),
                    new_version: None,
                    icon_hint: Some(pkg_name.to_string()),
                    developer: repo.to_string(),
                    launch_cmd: None,
                    icon_url: None,
                    verified: source == PackageSource::ArchOfficial,
                });
                i += 2;
                continue;
            }
        }
        i += 1;
    }
    out
}

/// Parse `checkupdates` / `paru -Qua` lines (`pkg 1.0-1 -> 1.1-1`).
pub fn parse_checkupdates(raw: &str, source: PackageSource) -> Vec<PackageEntry> {
    raw.lines()
        .filter_map(|line| {
            let parts: Vec<&str> = line.split_whitespace().collect();
            if parts.len() >= 4 && parts[2] == "->" {
                Some(PackageEntry {
                    id: parts[0].to_string(),
                    name: parts[0].to_string(),
                    version: parts[1].to_string(),
                    description: format!("Update available ({})", source.label()),
                    source,
                    installed: true,
                    size_label: String::new(),
                    new_version: Some(parts[3].to_string()),
                    icon_hint: Some(parts[0].to_string()),
                    developer: source.label().into(),
                    launch_cmd: None,
                    icon_url: None,
                    verified: source == PackageSource::ArchOfficial,
                })
            } else {
                None
            }
        })
        .collect()
}

/// Parse tab-separated `flatpak list/search --columns=application,name,version,description` output.
pub fn parse_flatpak_tab_rows(raw: &str, installed: bool) -> Vec<PackageEntry> {
    raw.lines()
        .filter_map(|line| {
            let cols: Vec<&str> = line.split('\t').collect();
            let id = cols.first()?.trim();
            if id.is_empty() || id.eq_ignore_ascii_case("Application ID") {
                return None;
            }
            let name = cols
                .get(1)
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .unwrap_or(id);
            let version = cols.get(2).map(|s| s.trim()).unwrap_or("").to_string();
            let desc = cols.get(3).map(|s| s.trim()).unwrap_or("").to_string();
            Some(PackageEntry {
                id: id.to_string(),
                name: name.to_string(),
                version,
                description: desc,
                source: PackageSource::Flatpak,
                installed,
                size_label: "flathub".into(),
                new_version: None,
                icon_hint: Some(id.to_string()),
                developer: "Flathub".into(),
                launch_cmd: Some(format!("flatpak run {id}")),
                icon_url: None,
                verified: false,
            })
        })
        .collect()
}

/// Remove terminal ANSI escape codes so streamed package-manager logs look clean in-app.
pub fn strip_ansi_codes(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            if chars.peek() == Some(&'[') {
                chars.next();
                for ch in chars.by_ref() {
                    if ch.is_ascii_alphabetic() {
                        break;
                    }
                }
            }
            continue;
        }
        if !c.is_control() || c == '\t' {
            out.push(c);
        }
    }
    out
}

/// Extract human-readable stage label and optional `0.0..=1.0` progress fraction from a
/// live `pacman` / `paru` / `yay` / `flatpak` output line.
pub fn parse_pkg_progress_line(line: &str) -> Option<(String, Option<f32>)> {
    let clean = line.trim();
    if clean.is_empty() {
        return None;
    }
    let low = clean.to_ascii_lowercase();

    // Parse explicit percentage like `64%` or `100%`
    let explicit_pct: Option<f32> = clean.split_whitespace().find_map(|tok| {
        let num = tok.strip_suffix('%')?;
        let val = num.parse::<f32>().ok()?;
        (0.0..=100.0).contains(&val).then_some(val / 100.0)
    });

    // Parse `(k/n)` progress counters like `(2/5) installing firefox`
    let ratio_pct: Option<f32> = clean.find('(').and_then(|start| {
        let rest = &clean[start + 1..];
        let end = rest.find(')')?;
        let (a, b) = rest[..end].split_once('/')?;
        let cur = a.trim().parse::<f32>().ok()?;
        let tot = b.trim().parse::<f32>().ok()?;
        (tot > 0.0 && cur <= tot).then_some((cur / tot).clamp(0.0, 1.0))
    });

    if low.contains("synchronizing package databases") {
        return Some(("Synchronizing repositories…".into(), Some(0.12)));
    }
    if low.contains("resolving dependencies") || low.contains("looking for matches") {
        return Some(("Resolving dependencies…".into(), Some(0.22)));
    }
    if low.contains("checking for file conflicts") || low.contains("checking package integrity") {
        return Some(("Verifying packages…".into(), Some(0.68)));
    }
    if low.contains("retrieving packages") || low.contains("downloading") {
        return Some((
            "Downloading packages…".into(),
            explicit_pct.or(Some(0.42)),
        ));
    }
    if low.contains("making package") || low.contains("building") || low.contains("compiling") {
        return Some(("Building AUR package…".into(), explicit_pct.or(Some(0.48))));
    }
    if low.contains("installing") || low.contains("upgrading") {
        let pct = explicit_pct
            .or_else(|| ratio_pct.map(|r| 0.55 + r * 0.38))
            .or(Some(0.74));
        return Some(("Installing…".into(), pct));
    }
    if low.contains("removing") || low.contains("uninstalling") {
        let pct = explicit_pct
            .or_else(|| ratio_pct.map(|r| 0.30 + r * 0.60))
            .or(Some(0.60));
        return Some(("Removing…".into(), pct));
    }
    if low.contains("running post-transaction hooks") {
        return Some(("Finishing system hooks…".into(), Some(0.94)));
    }
    if low.contains("installation complete") || low.contains("uninstall complete") {
        return Some(("Complete".into(), Some(1.0)));
    }
    if let Some(p) = explicit_pct {
        return Some(("Downloading…".into(), Some(p)));
    }
    None
}

fn sanitize_pkg_arg(id: &str) -> Result<String, String> {
    if id.is_empty()
        || !id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '+' | '@'))
    {
        return Err(format!("Invalid package identifier: {id}"));
    }
    Ok(id.to_string())
}

/// Exact shell command that will be executed to install `entry` (shown transparently in Detail View).
pub fn package_install_command(entry: &PackageEntry) -> String {
    let id = &entry.id;
    match entry.source {
        PackageSource::ArchOfficial => format!("sudo pacman -S --needed {id}"),
        PackageSource::Aur => {
            let helper = detect_aur_helper().unwrap_or("paru");
            format!("{helper} -S --needed {id}")
        }
        PackageSource::Flatpak => format!("flatpak install -y flathub {id}"),
    }
}

/// Exact shell command that will be executed to remove `entry`.
pub fn package_remove_command(entry: &PackageEntry) -> String {
    let id = &entry.id;
    match entry.source {
        PackageSource::ArchOfficial | PackageSource::Aur => format!("sudo pacman -Rns {id}"),
        PackageSource::Flatpak => format!("flatpak uninstall -y {id}"),
    }
}

/// Parse `pacman -Si` / `pacman -Qi` / `paru -Si` key-value blocks into structured `PackageDetails`.
pub fn parse_pacman_info(raw: &str, entry: &PackageEntry) -> PackageDetails {
    let mut details = PackageDetails {
        version: entry.version.clone(),
        repository: entry.source.label().into(),
        developer: entry.developer.clone(),
        license: "—".into(),
        homepage: String::new(),
        download_size: "—".into(),
        installed_size: "—".into(),
        depends: Vec::new(),
        votes: None,
        install_cmd: package_install_command(entry),
        remove_cmd: package_remove_command(entry),
        long_description: entry.description.clone(),
        verified: entry.source == PackageSource::ArchOfficial,
        screenshot_path: None,
    };

    for line in raw.lines() {
        let Some((k, v)) = line.split_once(':') else {
            continue;
        };
        let key = k.trim();
        let val = v.trim();
        if val.is_empty() || val == "None" {
            continue;
        }
        match key {
            "Repository" => details.repository = val.to_string(),
            "Version" => details.version = val.to_string(),
            "Description" => details.long_description = val.to_string(),
            "URL" => details.homepage = val.to_string(),
            "Licenses" => details.license = val.to_string(),
            "Download Size" => details.download_size = val.to_string(),
            "Installed Size" => details.installed_size = val.to_string(),
            "Packager" | "Maintainer" => {
                if details.developer.is_empty() || details.developer == "Arch Linux" {
                    details.developer = val.split('<').next().unwrap_or(val).trim().to_string();
                }
            }
            "Votes" => details.votes = val.parse::<u32>().ok(),
            "Depends On" => {
                details.depends = val
                    .split_whitespace()
                    .map(|s| s.to_string())
                    .take(14)
                    .collect();
            }
            _ => {}
        }
    }
    details
}

/// Cache directory for official app icons fetched from Flathub API v2 (shared with `DalyLauncher`).
pub fn pkg_icon_cache_dir() -> PathBuf {
    let base = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))
        .unwrap_or_else(|| PathBuf::from("/tmp"));
    base.join("dalyshell").join("pkg-icons")
}

/// Cache directory for official app screenshots fetched from Flathub AppStream API v2.
pub fn pkg_shot_cache_dir() -> PathBuf {
    let base = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))
        .unwrap_or_else(|| PathBuf::from("/tmp"));
    base.join("dalyshell").join("pkg-shots")
}

/// Map a package entry (Flatpak, Arch Official, or AUR) to its official Flathub AppStream ID when one exists.
pub fn flathub_id_for_package(entry: &PackageEntry) -> Option<&str> {
    if entry.source == PackageSource::Flatpak {
        return Some(entry.id.as_str());
    }
    match entry.id.as_str() {
        "steam" => Some("com.valvesoftware.Steam"),
        "firefox" => Some("org.mozilla.firefox"),
        "zed" => Some("dev.zed.Zed"),
        "neovim" => Some("io.neovim.nvim"),
        "visual-studio-code-bin" | "code" => Some("com.visualstudio.code"),
        "zen-browser-bin" | "zen-browser" => Some("app.zen_browser.zen"),
        "blender" => Some("org.blender.Blender"),
        "mpv" => Some("io.mpv.Mpv"),
        "obs-studio" => Some("com.obsproject.Studio"),
        "gimp" => Some("org.gimp.GIMP"),
        "kdenlive" => Some("org.kde.kdenlive"),
        "telegram-desktop" => Some("org.telegram.desktop"),
        "obsidian" => Some("md.obsidian.Obsidian"),
        "spotify" | "spotify-launcher" => Some("com.spotify.Client"),
        "lutris" => Some("net.lutris.Lutris"),
        "heroic-games-launcher-bin" => Some("com.heroicgameslauncher.hgl"),
        "bottles" => Some("com.usebottles.bottles"),
        "vesktop" | "vesktop-bin" => Some("dev.vencord.Vesktop"),
        "discord" => Some("com.discordapp.Discord"),
        "vlc" => Some("org.videolan.VLC"),
        "inkscape" => Some("org.inkscape.Inkscape"),
        "krita" => Some("org.kde.krita"),
        "libreoffice-fresh" | "libreoffice-still" => Some("org.libreoffice.LibreOffice"),
        "thunderbird" => Some("org.mozilla.Thunderbird"),
        "chromium" => Some("org.chromium.Chromium"),
        "brave-bin" => Some("com.brave.Browser"),
        "bitwarden" => Some("com.bitwarden.desktop"),
        "localsend-bin" => Some("org.localsend.localsend_app"),
        _ => None,
    }
}

fn looks_like_valid_image(bytes: &[u8]) -> bool {
    if bytes.len() < 16 {
        return false;
    }
    let is_png = bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]);
    let is_jpg = bytes.starts_with(&[0xFF, 0xD8, 0xFF]);
    let is_webp = &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP";
    is_png || is_jpg || is_webp
}

fn download_verified_image(url: &str, dest: &Path) -> Option<PathBuf> {
    if !url.starts_with("https://") {
        return None;
    }
    if let Ok(meta) = fs::metadata(dest)
        && meta.is_file()
        && meta.len() > 64
    {
        return Some(dest.to_path_buf());
    }
    if !crate::command_exists("curl") {
        return None;
    }
    let parent = dest.parent()?;
    let _ = fs::create_dir_all(parent);
    let output = Command::new("curl")
        .args(["-fsSL", "--max-time", "5", "--max-filesize", "6291456", url])
        .output()
        .ok()?;
    if !output.status.success() || !looks_like_valid_image(&output.stdout) {
        return None;
    }
    let tmp = dest.with_extension("tmp");
    if fs::write(&tmp, &output.stdout).is_ok() && fs::rename(&tmp, dest).is_ok() {
        Some(dest.to_path_buf())
    } else {
        let _ = fs::remove_file(&tmp);
        None
    }
}

/// Convert simple AppStream HTML markup (`<p>`, `<li>`, `<br>`, entities) into clean plain text.
pub fn strip_html_tags(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut in_tag = false;
    let mut tag_buf = String::new();
    for ch in input.chars() {
        match ch {
            '<' => {
                in_tag = true;
                tag_buf.clear();
            }
            '>' => {
                in_tag = false;
                let lower = tag_buf.trim().to_ascii_lowercase();
                if matches!(lower.as_str(), "/p" | "br" | "br/" | "/li") {
                    if !out.ends_with('\n') && !out.is_empty() {
                        out.push('\n');
                    }
                } else if lower == "li" {
                    if !out.ends_with('\n') && !out.is_empty() {
                        out.push('\n');
                    }
                    out.push_str("• ");
                }
            }
            _ if in_tag => tag_buf.push(ch),
            _ => out.push(ch),
        }
    }
    let decoded = out
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'");
    let lines: Vec<String> = decoded
        .lines()
        .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|l| !l.is_empty())
        .collect();
    lines.join("\n\n")
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FlathubAppstream {
    pub icon_url: Option<String>,
    pub screenshot_url: Option<String>,
    pub developer: Option<String>,
    pub license: Option<String>,
    pub homepage: Option<String>,
    pub version: Option<String>,
    pub summary: Option<String>,
    pub description: Option<String>,
    pub verified: bool,
}

/// Parse public Flathub API v2 `/api/v2/appstream/<app_id>` JSON payload.
pub fn parse_flathub_appstream_json(raw: &[u8]) -> Option<FlathubAppstream> {
    let val: serde_json::Value = serde_json::from_slice(raw).ok()?;
    let icon_url = val
        .get("icon")
        .and_then(|v| v.as_str())
        .filter(|s| s.starts_with("https://"))
        .map(String::from);
    let developer = val
        .get("developer_name")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from);
    let license = val
        .get("project_license")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from);
    let homepage = val
        .get("urls")
        .and_then(|u| u.get("homepage"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from);
    let summary = val
        .get("summary")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from);
    let description = val
        .get("description")
        .and_then(|v| v.as_str())
        .map(strip_html_tags)
        .filter(|s| !s.is_empty());
    let version = val
        .get("releases")
        .and_then(|r| r.as_array())
        .and_then(|a| a.first())
        .and_then(|r| r.get("version"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from);
    let verified = val
        .get("metadata")
        .and_then(|m| m.get("flathub::verification::verified"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    // Choose a sharp medium-to-large screenshot (~752..1200px wide) to balance crispness and speed.
    let screenshot_url = val
        .get("screenshots")
        .and_then(|s| s.as_array())
        .and_then(|arr| arr.first())
        .and_then(|shot| shot.get("sizes"))
        .and_then(|s| s.as_array())
        .and_then(|sizes| {
            let mut candidates: Vec<(u32, String)> = sizes
                .iter()
                .filter_map(|item| {
                    let src = item.get("src")?.as_str()?;
                    if !src.starts_with("https://") {
                        return None;
                    }
                    let w = item
                        .get("width")
                        .and_then(|w| {
                            w.as_str()
                                .and_then(|s| s.parse::<u32>().ok())
                                .or_else(|| w.as_u64().map(|n| n as u32))
                        })
                        .unwrap_or(0);
                    Some((w, src.to_string()))
                })
                .collect();
            candidates.sort_by_key(|(w, _)| (*w as i32 - 800).abs());
            candidates.into_iter().next().map(|(_, src)| src)
        });

    Some(FlathubAppstream {
        icon_url,
        screenshot_url,
        developer,
        license,
        homepage,
        version,
        summary,
        description,
        verified,
    })
}

/// Fetch live AppStream metadata for a Flathub application ID.
pub fn fetch_flathub_appstream(app_id: &str) -> Option<FlathubAppstream> {
    let safe = sanitize_pkg_arg(app_id).ok()?;
    if !crate::command_exists("curl") {
        return None;
    }
    let url = format!("https://flathub.org/api/v2/appstream/{safe}");
    let out = Command::new("curl")
        .args(["-fsSL", "--max-time", "4", &url])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    parse_flathub_appstream_json(&out.stdout)
}

/// Parse Flathub API v2 `hits[]` response (shared by `/api/v2/search` and `/api/v2/collection/*`).
pub fn parse_flathub_hits_json(raw: &[u8], installed_ids: &HashSet<String>) -> Vec<PackageEntry> {
    let Ok(val) = serde_json::from_slice::<serde_json::Value>(raw) else {
        return Vec::new();
    };
    let Some(hits) = val.get("hits").and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    hits.iter()
        .filter_map(|h| {
            let id = h.get("app_id")?.as_str()?.trim();
            if id.is_empty() {
                return None;
            }
            let name = h
                .get("name")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or(id);
            let summary = h
                .get("summary")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .unwrap_or("");
            let dev = h
                .get("developer_name")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("Flathub");
            let icon_url = h
                .get("icon")
                .and_then(|v| v.as_str())
                .filter(|s| s.starts_with("https://"))
                .map(String::from);
            let verified = h
                .get("verification_verified")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);
            let installed = installed_ids.contains(id)
                || installed_ids.contains(&id.to_ascii_lowercase());
            Some(PackageEntry {
                id: id.to_string(),
                name: name.to_string(),
                version: String::new(),
                description: summary.to_string(),
                source: PackageSource::Flatpak,
                installed,
                size_label: "flathub".into(),
                new_version: None,
                icon_hint: Some(id.to_string()),
                developer: dev.to_string(),
                launch_cmd: Some(format!("flatpak run {id}")),
                icon_url,
                verified,
            })
        })
        .collect()
}

/// Live search against public Flathub API v2 (`POST /api/v2/search`).
pub fn search_flathub_api(
    query: &str,
    installed_ids: &HashSet<String>,
    limit: usize,
) -> Vec<PackageEntry> {
    let q = query.trim();
    if q.is_empty() || !crate::command_exists("curl") {
        return Vec::new();
    }
    let body = serde_json::json!({
        "query": q,
        "hits_per_page": limit.clamp(1, 32),
    })
    .to_string();
    let Ok(out) = Command::new("curl")
        .args([
            "-fsSL",
            "--max-time",
            "4",
            "-X",
            "POST",
            "-H",
            "Content-Type: application/json",
            "-d",
            &body,
            "https://flathub.org/api/v2/search",
        ])
        .output()
    else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    parse_flathub_hits_json(&out.stdout, installed_ids)
}

/// Fetch live popular applications from Flathub API v2 (gracefully empty when offline).
pub fn fetch_flathub_popular(installed_ids: &HashSet<String>, limit: usize) -> Vec<PackageEntry> {
    if !crate::command_exists("curl") {
        return Vec::new();
    }
    let url = format!(
        "https://flathub.org/api/v2/collection/popular?page=1&per_page={}",
        limit.clamp(1, 20)
    );
    let Ok(out) = Command::new("curl")
        .args(["-fsSL", "--max-time", "4", &url])
        .output()
    else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    parse_flathub_hits_json(&out.stdout, installed_ids)
}

/// Resolve and (when online) cache the official full-color PNG icon for `pkg`.
///
/// Order:
/// 1. Existing cached PNG in `~/.cache/dalyshell/pkg-icons/` (instant, zero network).
/// 2. Direct `pkg.icon_url` download (from Flathub API v2 search/popular hits).
/// 3. Mapped Flathub AppStream API v2 `128x128` PNG download (covers Steam, Firefox, Zed, OBS, etc.).
/// 4. Local XDG / Flatpak icon theme resolution (`resolve_desktop_icon`).
pub fn ensure_cached_pkg_icon(pkg: &PackageEntry) -> Option<PathBuf> {
    let dir = pkg_icon_cache_dir();
    let cache_key = flathub_id_for_package(pkg).unwrap_or(pkg.id.as_str());
    let safe_key = sanitize_pkg_arg(cache_key).ok();

    if let Some(ref key) = safe_key {
        let p = dir.join(format!("{key}.png"));
        if let Ok(meta) = fs::metadata(&p)
            && meta.is_file()
            && meta.len() > 64
        {
            return Some(p);
        }
    }
    if let Ok(id_key) = sanitize_pkg_arg(&pkg.id) {
        let p = dir.join(format!("{id_key}.png"));
        if let Ok(meta) = fs::metadata(&p)
            && meta.is_file()
            && meta.len() > 64
        {
            return Some(p);
        }
    }

    if let (Some(url), Some(key)) = (pkg.icon_url.as_deref(), safe_key.as_deref()) {
        let dest = dir.join(format!("{key}.png"));
        if let Some(path) = download_verified_image(url, &dest) {
            return Some(path);
        }
    }

    if let (Some(fid), Some(key)) = (flathub_id_for_package(pkg), safe_key.as_deref())
        && let Some(meta) = fetch_flathub_appstream(fid)
        && let Some(url) = meta.icon_url.as_deref()
    {
        let dest = dir.join(format!("{key}.png"));
        if let Some(path) = download_verified_image(url, &dest) {
            return Some(path);
        }
    }

    let hint = pkg.icon_hint.as_deref().unwrap_or(&pkg.id);
    crate::resolve_desktop_icon(hint)
}

/// Fetch real live metadata for a package (`pacman -Qi`/`-Si`, `paru -Si`, AUR RPC v5, `flatpak`, and Flathub AppStream v2).
pub fn fetch_package_details(entry: &PackageEntry) -> PackageDetails {
    let mut details = PackageDetails {
        version: if entry.version.is_empty() {
            "Latest".into()
        } else {
            entry.version.clone()
        },
        repository: match entry.source {
            PackageSource::ArchOfficial => "Arch Official".into(),
            PackageSource::Aur => "AUR".into(),
            PackageSource::Flatpak => "Flathub".into(),
        },
        developer: if entry.developer.is_empty() {
            entry.source.label().into()
        } else {
            entry.developer.clone()
        },
        license: "Open Source".into(),
        homepage: String::new(),
        download_size: "—".into(),
        installed_size: "—".into(),
        depends: Vec::new(),
        votes: None,
        install_cmd: package_install_command(entry),
        remove_cmd: package_remove_command(entry),
        long_description: entry.description.clone(),
        verified: entry.verified || entry.source == PackageSource::ArchOfficial,
        screenshot_path: None,
    };

    let Ok(safe_id) = sanitize_pkg_arg(&entry.id) else {
        return details;
    };

    match entry.source {
        PackageSource::ArchOfficial => {
            if crate::command_exists("pacman") {
                let flag = if entry.installed { "-Qi" } else { "-Si" };
                if let Ok(o) = Command::new("pacman").args([flag, &safe_id]).output()
                    && o.status.success()
                {
                    details = parse_pacman_info(&String::from_utf8_lossy(&o.stdout), entry);
                } else if flag == "-Qi"
                    && let Ok(o) = Command::new("pacman").args(["-Si", &safe_id]).output()
                    && o.status.success()
                {
                    details = parse_pacman_info(&String::from_utf8_lossy(&o.stdout), entry);
                }
            }
        }
        PackageSource::Aur => {
            if let Some(helper) = detect_aur_helper()
                && let Ok(o) = Command::new(helper).args(["-Si", &safe_id]).output()
                && o.status.success()
            {
                details = parse_pacman_info(&String::from_utf8_lossy(&o.stdout), entry);
            } else if crate::command_exists("curl") {
                // Fallback to official public AUR RPC v5 JSON API (read-only, 3s timeout)
                let url = format!("https://aur.archlinux.org/rpc/v5/info?arg[]={safe_id}");
                if let Ok(o) = Command::new("curl")
                    .args(["-fsSL", "--max-time", "3", &url])
                    .output()
                    && o.status.success()
                    && let Ok(val) = serde_json::from_slice::<serde_json::Value>(&o.stdout)
                    && let Some(r) = val
                        .get("results")
                        .and_then(|v| v.as_array())
                        .and_then(|a| a.first())
                {
                    if let Some(v) = r.get("Version").and_then(|v| v.as_str()) {
                        details.version = v.to_string();
                    }
                    if let Some(d) = r.get("Description").and_then(|v| v.as_str()) {
                        details.long_description = d.to_string();
                    }
                    if let Some(u) = r.get("URL").and_then(|v| v.as_str()) {
                        details.homepage = u.to_string();
                    }
                    if let Some(m) = r.get("Maintainer").and_then(|v| v.as_str()) {
                        details.developer = m.to_string();
                    }
                    if let Some(v) = r.get("NumVotes").and_then(|v| v.as_u64()) {
                        details.votes = Some(v as u32);
                    }
                    if let Some(lics) = r.get("License").and_then(|v| v.as_array()) {
                        let joined: Vec<&str> = lics.iter().filter_map(|x| x.as_str()).collect();
                        if !joined.is_empty() {
                            details.license = joined.join(", ");
                        }
                    }
                    if let Some(deps) = r.get("Depends").and_then(|v| v.as_array()) {
                        details.depends = deps
                            .iter()
                            .filter_map(|x| x.as_str().map(String::from))
                            .take(14)
                            .collect();
                    }
                }
            }
        }
        PackageSource::Flatpak => {
            if crate::command_exists("flatpak") {
                let args: &[&str] = if entry.installed {
                    &["info", &safe_id]
                } else {
                    &["remote-info", "flathub", &safe_id]
                };
                if let Ok(o) = Command::new("flatpak").args(args).output()
                    && o.status.success()
                {
                    for line in String::from_utf8_lossy(&o.stdout).lines() {
                        if let Some((k, v)) = line.split_once(':') {
                            let val = v.trim();
                            match k.trim() {
                                "Version" if !val.is_empty() => details.version = val.to_string(),
                                "License" if !val.is_empty() => details.license = val.to_string(),
                                "Installed" if !val.is_empty() => {
                                    details.installed_size = val.to_string()
                                }
                                "Download" if !val.is_empty() => {
                                    details.download_size = val.to_string()
                                }
                                "Origin" if !val.is_empty() => {
                                    details.repository = val.to_string();
                                }
                                _ => {}
                            }
                        }
                    }
                }
            }
        }
    }

    // Enrich with real Flathub AppStream data (verified badge, rich description, homepage, icon & screenshot).
    if let Some(fid) = flathub_id_for_package(entry)
        && let Some(meta) = fetch_flathub_appstream(fid)
    {
        if (details.version.is_empty() || details.version == "Latest")
            && let Some(v) = meta.version
        {
            details.version = v;
        }
        if (details.license.is_empty() || details.license == "Open Source" || details.license == "—")
            && let Some(l) = meta.license
        {
            details.license = l;
        }
        if details.homepage.is_empty()
            && let Some(h) = meta.homepage
        {
            details.homepage = h;
        }
        if (details.developer.is_empty()
            || details.developer == "Flathub"
            || details.developer == "Arch Linux")
            && let Some(dev) = meta.developer
        {
            details.developer = dev;
        }
        if let Some(desc) = meta.description
            && desc.len() > details.long_description.len()
        {
            details.long_description = desc;
        }
        details.verified = details.verified || meta.verified;

        if let Ok(safe_fid) = sanitize_pkg_arg(fid) {
            if let Some(icon_url) = meta.icon_url.as_deref() {
                let icon_dest = pkg_icon_cache_dir().join(format!("{safe_fid}.png"));
                let _ = download_verified_image(icon_url, &icon_dest);
            }
            if let Some(shot_url) = meta.screenshot_url.as_deref() {
                let shot_dest = pkg_shot_cache_dir().join(format!("{safe_fid}.png"));
                details.screenshot_path = download_verified_image(shot_url, &shot_dest);
            }
        }
    }

    details
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PackageOpKind {
    Install,
    Remove,
    UpdateAll,
}

/// Real-time progress or completion event emitted by a native in-app package operation.
#[derive(Debug, Clone)]
pub enum PackageJobEvent {
    Progress {
        stage: String,
        percent: Option<f32>,
        log_line: Option<String>,
    },
    Finished {
        ok: bool,
        summary: String,
    },
}

/// Cooperative cancellation handle for a running in-app package job.
#[derive(Clone, Default)]
pub struct PackageJobCancel {
    cancelled: Arc<AtomicBool>,
    child_pid: Arc<AtomicU32>,
}

impl PackageJobCancel {
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
        let pid = self.child_pid.load(Ordering::SeqCst);
        if pid > 0 {
            let _ = Command::new("kill")
                .args(["-TERM", &pid.to_string()])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
    }
}

fn flatpak_has_remote(scope: &str, remote: &str) -> bool {
    Command::new("flatpak")
        .args(["remotes", scope, "--columns=name"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .is_some_and(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .any(|l| l.trim().eq_ignore_ascii_case(remote))
        })
}

fn build_native_steps(
    kind: PackageOpKind,
    entry: Option<&PackageEntry>,
) -> Result<Vec<(String, Vec<String>)>, String> {
    let is_root = std::env::var("EUID").ok().as_deref() == Some("0")
        || Command::new("id")
            .arg("-u")
            .output()
            .ok()
            .is_some_and(|o| String::from_utf8_lossy(&o.stdout).trim() == "0");
    let has_pkexec = crate::command_exists("pkexec");

    let privileged_pacman = |pacman_args: Vec<String>| -> Result<(String, Vec<String>), String> {
        if !crate::command_exists("pacman") {
            return Err("pacman is not installed on this host".into());
        }
        if is_root {
            Ok(("pacman".into(), pacman_args))
        } else if has_pkexec {
            let mut args = vec!["pacman".into()];
            args.extend(pacman_args);
            Ok(("pkexec".into(), args))
        } else {
            Err("Install polkit (pkexec) for graphical authentication".into())
        }
    };

    match kind {
        PackageOpKind::Install => {
            let e = entry.ok_or_else(|| "Missing package entry".to_string())?;
            let id = sanitize_pkg_arg(&e.id)?;
            match e.source {
                PackageSource::ArchOfficial => Ok(vec![privileged_pacman(vec![
                    "-S".into(),
                    "--needed".into(),
                    "--noconfirm".into(),
                    id,
                ])?]),
                PackageSource::Aur => {
                    let helper = detect_aur_helper()
                        .ok_or_else(|| "Install paru or yay for AUR packages".to_string())?;
                    if !is_root && !has_pkexec {
                        return Err("Install polkit (pkexec) for AUR authentication".into());
                    }
                    let mut args = vec![
                        "-S".into(),
                        "--needed".into(),
                        "--noconfirm".into(),
                    ];
                    if helper == "paru" {
                        args.push("--skipreview".into());
                    } else {
                        args.extend([
                            "--answerdiff".into(),
                            "None".into(),
                            "--answerclean".into(),
                            "None".into(),
                        ]);
                    }
                    if !is_root {
                        args.extend(["--sudo".into(), "pkexec".into()]);
                    }
                    args.push(id);
                    Ok(vec![(helper.into(), args)])
                }
                PackageSource::Flatpak => {
                    if !crate::command_exists("flatpak") {
                        return Err("Install flatpak to add Flathub applications".into());
                    }
                    let mut steps = Vec::new();
                    let use_system =
                        !flatpak_has_remote("--user", "flathub")
                            && flatpak_has_remote("--system", "flathub");
                    let scope = if use_system { "--system" } else { "--user" };
                    if !use_system && !flatpak_has_remote("--user", "flathub") {
                        steps.push((
                            "flatpak".into(),
                            vec![
                                "remote-add".into(),
                                "--if-not-exists".into(),
                                "--user".into(),
                                "flathub".into(),
                                "https://dl.flathub.org/repo/flathub.flatpakrepo".into(),
                            ],
                        ));
                    }
                    steps.push((
                        "flatpak".into(),
                        vec![
                            "install".into(),
                            "-y".into(),
                            "--noninteractive".into(),
                            scope.into(),
                            "flathub".into(),
                            id,
                        ],
                    ));
                    Ok(steps)
                }
            }
        }
        PackageOpKind::Remove => {
            let e = entry.ok_or_else(|| "Missing package entry".to_string())?;
            let id = sanitize_pkg_arg(&e.id)?;
            match e.source {
                PackageSource::ArchOfficial | PackageSource::Aur => Ok(vec![privileged_pacman(
                    vec!["-Rns".into(), "--noconfirm".into(), id],
                )?]),
                PackageSource::Flatpak => {
                    if !crate::command_exists("flatpak") {
                        return Err("flatpak is not installed on this host".into());
                    }
                    Ok(vec![(
                        "flatpak".into(),
                        vec![
                            "uninstall".into(),
                            "-y".into(),
                            "--noninteractive".into(),
                            id,
                        ],
                    )])
                }
            }
        }
        PackageOpKind::UpdateAll => {
            let mut steps = Vec::new();
            if let Some(helper) = detect_aur_helper() {
                if is_root || has_pkexec {
                    let mut args = vec!["-Syu".into(), "--noconfirm".into()];
                    if helper == "paru" {
                        args.push("--skipreview".into());
                    } else {
                        args.extend([
                            "--answerdiff".into(),
                            "None".into(),
                            "--answerclean".into(),
                            "None".into(),
                        ]);
                    }
                    if !is_root {
                        args.extend(["--sudo".into(), "pkexec".into()]);
                    }
                    steps.push((helper.into(), args));
                }
            } else if crate::command_exists("pacman") {
                steps.push(privileged_pacman(vec!["-Syu".into(), "--noconfirm".into()])?);
            }
            if crate::command_exists("flatpak") {
                steps.push((
                    "flatpak".into(),
                    vec!["update".into(), "-y".into(), "--noninteractive".into()],
                ));
            }
            if steps.is_empty() {
                return Err("No package manager available on this host".into());
            }
            Ok(steps)
        }
    }
}

fn pump_stream_lines<R: Read>(mut reader: R, mut on_line: impl FnMut(String)) {
    let mut chunk = [0u8; 512];
    let mut buf = Vec::with_capacity(512);
    loop {
        match reader.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                for &b in &chunk[..n] {
                    if b == b'\n' || b == b'\r' {
                        if !buf.is_empty() {
                            let s = strip_ansi_codes(&String::from_utf8_lossy(&buf));
                            let trimmed = s.trim();
                            if !trimmed.is_empty() {
                                on_line(trimmed.to_string());
                            }
                            buf.clear();
                        }
                    } else {
                        buf.push(b);
                        if buf.len() > 4096 {
                            buf.clear();
                        }
                    }
                }
            }
            Err(_) => break,
        }
    }
    if !buf.is_empty() {
        let s = strip_ansi_codes(&String::from_utf8_lossy(&buf));
        let trimmed = s.trim();
        if !trimmed.is_empty() {
            on_line(trimmed.to_string());
        }
    }
}

/// Execute an Arch (`pkexec pacman`), AUR (`paru`/`yay --sudo pkexec`), or Flatpak operation
/// natively in the background — zero external terminal windows — streaming live progress events.
pub fn spawn_package_operation<F>(
    kind: PackageOpKind,
    entry: Option<PackageEntry>,
    on_event: F,
) -> Result<PackageJobCancel, String>
where
    F: Fn(PackageJobEvent) + Send + Sync + 'static,
{
    let steps = build_native_steps(kind, entry.as_ref())?;
    let label = match (&kind, &entry) {
        (PackageOpKind::Install, Some(e)) => e.name.clone(),
        (PackageOpKind::Remove, Some(e)) => e.name.clone(),
        _ => "System packages".into(),
    };

    let cancel = PackageJobCancel::default();
    let cancel_bg = cancel.clone();
    let emit = Arc::new(on_event);

    thread::spawn(move || {
        let total_steps = steps.len().max(1);
        let last_err = Arc::new(Mutex::new(String::new()));

        for (step_idx, (prog, args)) in steps.into_iter().enumerate() {
            if cancel_bg.cancelled.load(Ordering::SeqCst) {
                emit(PackageJobEvent::Finished {
                    ok: false,
                    summary: "Operation cancelled".into(),
                });
                return;
            }

            let initial_stage = if prog == "pkexec" || args.iter().any(|a| a == "pkexec") {
                "Waiting for Polkit authentication…".to_string()
            } else {
                format!("Running {prog}…")
            };
            emit(PackageJobEvent::Progress {
                stage: initial_stage,
                percent: Some((step_idx as f32 / total_steps as f32) * 0.15 + 0.04),
                log_line: Some(format!("$ {prog} {}", args.join(" "))),
            });

            let mut child = match Command::new(&prog)
                .args(&args)
                .env("LC_ALL", "C")
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
            {
                Ok(c) => c,
                Err(e) => {
                    emit(PackageJobEvent::Finished {
                        ok: false,
                        summary: format!("Failed to start {prog}: {e}"),
                    });
                    return;
                }
            };

            cancel_bg.child_pid.store(child.id(), Ordering::SeqCst);

            let out_handle = child.stdout.take().map(|stdout| {
                let emit_c = Arc::clone(&emit);
                thread::spawn(move || {
                    pump_stream_lines(stdout, |line| {
                        let (stage, pct) = parse_pkg_progress_line(&line)
                            .unwrap_or_else(|| (String::new(), None));
                        emit_c(PackageJobEvent::Progress {
                            stage,
                            percent: pct,
                            log_line: Some(line),
                        });
                    });
                })
            });

            let err_handle = child.stderr.take().map(|stderr| {
                let emit_c = Arc::clone(&emit);
                let last_err_c = Arc::clone(&last_err);
                thread::spawn(move || {
                    pump_stream_lines(stderr, |line| {
                        if let Ok(mut g) = last_err_c.lock() {
                            *g = line.clone();
                        }
                        let (stage, pct) = parse_pkg_progress_line(&line)
                            .unwrap_or_else(|| (String::new(), None));
                        emit_c(PackageJobEvent::Progress {
                            stage,
                            percent: pct,
                            log_line: Some(line),
                        });
                    });
                })
            });

            let status = child.wait();
            cancel_bg.child_pid.store(0, Ordering::SeqCst);
            if let Some(h) = out_handle {
                let _ = h.join();
            }
            if let Some(h) = err_handle {
                let _ = h.join();
            }

            if cancel_bg.cancelled.load(Ordering::SeqCst) {
                emit(PackageJobEvent::Finished {
                    ok: false,
                    summary: "Operation cancelled".into(),
                });
                return;
            }

            match status {
                Ok(st) if st.success() => {}
                Ok(st) => {
                    let code = st.code().unwrap_or(-1);
                    let detail = last_err
                        .lock()
                        .ok()
                        .map(|g| g.clone())
                        .unwrap_or_default();
                    let summary = if code == 126 || code == 127 || detail.to_ascii_lowercase().contains("dismissed") {
                        "Authentication cancelled".into()
                    } else if !detail.is_empty() {
                        detail
                    } else {
                        format!("{prog} exited with status {code}")
                    };
                    emit(PackageJobEvent::Finished { ok: false, summary });
                    return;
                }
                Err(e) => {
                    emit(PackageJobEvent::Finished {
                        ok: false,
                        summary: format!("{prog} failed: {e}"),
                    });
                    return;
                }
            }
        }

        let summary = match kind {
            PackageOpKind::Install => format!("Installed {label}"),
            PackageOpKind::Remove => format!("Removed {label}"),
            PackageOpKind::UpdateAll => "System packages are up to date".into(),
        };
        emit(PackageJobEvent::Finished { ok: true, summary });
    });

    Ok(cancel)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_pacman_and_aur_search_results() {
        let sample = "\
extra/kitty 0.36.4-1 [installed]
    A modern, hackable, featureful, OpenGL-based terminal emulator
aur/zen-browser-bin 1.0.1-1 (+412 18.4)
    Performance oriented Firefox-based web browser
";
        let rows = parse_pacman_search(sample, PackageSource::ArchOfficial);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].name, "kitty");
        assert!(rows[0].installed);
        assert_eq!(rows[0].source, PackageSource::ArchOfficial);
        assert_eq!(rows[1].name, "zen-browser-bin");
        assert!(!rows[1].installed);
        assert_eq!(rows[1].source, PackageSource::Aur);
    }

    #[test]
    fn parses_flatpak_and_checkupdates_rows() {
        let fp = "com.obsproject.Studio\tOBS Studio\t30.2.3\tLive streaming and recording\n";
        let parsed = parse_flatpak_tab_rows(fp, false);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].id, "com.obsproject.Studio");
        assert_eq!(parsed[0].source, PackageSource::Flatpak);

        let upd = "linux 6.11.4-1 -> 6.11.5-1\nhyprland 0.57.0-1 -> 0.57.1-1\n";
        let ups = parse_checkupdates(upd, PackageSource::ArchOfficial);
        assert_eq!(ups.len(), 2);
        assert_eq!(ups[1].new_version.as_deref(), Some("0.57.1-1"));
    }

    #[test]
    fn parses_pacman_detail_info() {
        let info = "\
Repository      : extra
Name            : kitty
Version         : 0.37.0-1
Description     : A modern, hackable, featureful, OpenGL-based terminal emulator
URL             : https://sw.kovidgoyal.net/kitty/
Licenses        : GPL-3.0-only
Depends On      : python3  freetype2  fontconfig  wayland
Download Size   : 14.20 MiB
Installed Size  : 42.10 MiB
Packager        : Arch Dev <dev@archlinux.org>
";
        let entry = PackageEntry {
            id: "kitty".into(),
            name: "Kitty".into(),
            version: String::new(),
            description: String::new(),
            source: PackageSource::ArchOfficial,
            installed: false,
            size_label: String::new(),
            new_version: None,
            icon_hint: None,
            developer: String::new(),
            launch_cmd: None,
            icon_url: None,
            verified: false,
        };
        let d = parse_pacman_info(info, &entry);
        assert_eq!(d.version, "0.37.0-1");
        assert_eq!(d.download_size, "14.20 MiB");
        assert_eq!(d.license, "GPL-3.0-only");
        assert_eq!(d.depends.len(), 4);
        assert_eq!(d.install_cmd, "sudo pacman -S --needed kitty");
    }

    #[test]
    fn strips_html_and_parses_flathub_appstream_and_search() {
        let html = "<p>Free &amp; open source studio.</p><ul><li>NVENC capture</li><li>Scenes</li></ul>";
        let clean = strip_html_tags(html);
        assert!(clean.contains("Free & open source studio."));
        assert!(clean.contains("• NVENC capture"));

        let appstream = br#"{
            "icon": "https://dl.flathub.org/media/obs/128x128/obs.png",
            "developer_name": "OBS Project",
            "project_license": "GPL-2.0-or-later",
            "urls": {"homepage": "https://obsproject.com"},
            "releases": [{"version": "31.0.1"}],
            "description": "<p>Live stream &amp; record.</p>",
            "metadata": {"flathub::verification::verified": true},
            "screenshots": [{"sizes": [
                {"width": "624", "src": "https://dl.flathub.org/media/obs/624.png"},
                {"width": "752", "src": "https://dl.flathub.org/media/obs/752.png"}
            ]}]
        }"#;
        let meta = parse_flathub_appstream_json(appstream).expect("valid appstream");
        assert!(meta.verified);
        assert_eq!(meta.version.as_deref(), Some("31.0.1"));
        assert_eq!(
            meta.screenshot_url.as_deref(),
            Some("https://dl.flathub.org/media/obs/752.png")
        );

        let search_json = br#"{"hits":[{
            "app_id": "com.obsproject.Studio",
            "name": "OBS Studio",
            "summary": "Live stream and record videos",
            "developer_name": "OBS Project",
            "icon": "https://dl.flathub.org/media/obs/128x128/obs.png",
            "verification_verified": true
        }]}"#;
        let hits = parse_flathub_hits_json(search_json, &HashSet::new());
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].name, "OBS Studio");
        assert!(hits[0].verified);
        assert!(hits[0].icon_url.is_some());
    }

    #[test]
    fn ranks_exact_apps_above_i18n_and_plugin_noise() {
        let mk = |id: &str, name: &str, desc: &str, src: PackageSource| PackageEntry {
            id: id.into(),
            name: name.into(),
            version: String::new(),
            description: desc.into(),
            source: src,
            installed: false,
            size_label: String::new(),
            new_version: None,
            icon_hint: Some(id.into()),
            developer: String::new(),
            launch_cmd: None,
            icon_url: None,
            verified: src == PackageSource::ArchOfficial,
        };
        let raw = vec![
            mk("browserpass-firefox", "browserpass-firefox", "Firefox extension for Browserpass", PackageSource::ArchOfficial),
            mk("firefox-developer-edition-i18n-bg", "firefox-developer-edition-i18n-bg", "Bulgarian language pack", PackageSource::ArchOfficial),
            mk("dump_syms", "dump_syms", "Symbol dumper for Firefox", PackageSource::ArchOfficial),
            mk("firefox", "firefox", "Fast, Private & Safe Web Browser", PackageSource::ArchOfficial),
            mk("org.mozilla.firefox", "Firefox", "Fast, Private & Safe Web Browser", PackageSource::Flatpak),
        ];
        let ranked = rank_search_results("firefox", raw);
        assert!(!ranked.iter().any(|p| p.id.contains("-i18n-")));
        assert!(ranked[0].id == "firefox" || ranked[0].id == "org.mozilla.firefox");
        assert!(ranked[1].id == "firefox" || ranked[1].id == "org.mozilla.firefox");
    }

    #[test]
    fn parses_live_pacman_and_flatpak_progress_and_strips_ansi() {
        assert_eq!(strip_ansi_codes("\x1b[1;32m::\x1b[0m Installing"), ":: Installing");
        let (stage, pct) = parse_pkg_progress_line("(2/4) installing firefox").unwrap();
        assert_eq!(stage, "Installing…");
        assert!(pct.unwrap() > 0.7);
        let (stage2, pct2) = parse_pkg_progress_line("Downloading 65%").unwrap();
        assert_eq!(stage2, "Downloading packages…");
        assert!((pct2.unwrap() - 0.65).abs() < 0.01);
        let (stage3, _) = parse_pkg_progress_line("Running post-transaction hooks...").unwrap();
        assert_eq!(stage3, "Finishing system hooks…");
    }
}
