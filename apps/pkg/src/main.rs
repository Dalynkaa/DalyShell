//! `DalyPkg` — Minimalist Visual App Store & Package Manager for Arch Linux (`pacman`),
//! AUR (`paru`/`yay` + AUR RPC v5), and Flatpak (`flatpak` / Flathub).
//!
//! Layout inspired by COSMIC Store, Bazaar/Flathub, and Raycast Store in DalyShell's
//! Flat Dark Minimalism language:
//! - Persistent global top search bar (`/` from anywhere) + inline source filter pills
//! - Sidebar with primary views (`Explore`, `Installed`, `Updates`) + direct Categories
//! - Visual-first icon cards in full-bleed fluid rows (zero wasted viewport space)
//! - Full Package Detail view with live `pacman -Si`/AUR RPC/`flatpak` metadata & transparent CLI command

use daly_config::{ConfigStore, DalyConfig, ThemeMode};
use daly_ipc::{IpcEvent, ShellSnapshot};
use daly_system::pkg::{
    CuratedCategory, PackageBackends, PackageDetails, PackageEntry, PackageJobCancel,
    PackageJobEvent, PackageOpKind, PackageSource, SpotlightBanner, check_available_updates,
    curated_packages, ensure_cached_pkg_icon, featured_packages, fetch_flathub_popular,
    fetch_package_details, flathub_id_for_package, list_installed_packages, pkg_icon_cache_dir,
    probe_package_backends, search_packages, spawn_package_operation, spotlight_banners,
};
use daly_system::{copy_to_clipboard, launch_command, resolve_desktop_icon};
use daly_theme::{ColorRgba, ThemeTokens};
use daly_wayland::{ShellSurfaceSpec, spawn_window};
use daly_widgets::icons::{Icon, IconName};
use daly_widgets::ipc_bridge::{BridgeMsg, CoreIpcBridge};
use daly_widgets::{
    Badge, BadgeTone, Button, ButtonSize, ButtonVariant, Kbd, SearchField, app_window_border_color,
    flat_footer_bg, flat_header_bg, flat_surface_bg_themed, hsla, needs_client_window_rounding,
    set_theme, theme,
};
use gpui::prelude::FluentBuilder;
use gpui::{
    App, AppContext, Context, FocusHandle, Focusable, FontWeight, InteractiveElement, IntoElement,
    KeyDownEvent, MouseButton, ObjectFit, ParentElement, QuitMode, Render,
    StatefulInteractiveElement, Styled, StyledImage, Window, div, img, px,
};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::Duration;
use tracing_subscriber::EnvFilter;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NavSection {
    Explore,
    Category(CuratedCategory),
    Search,
    Installed,
    Updates,
}

impl NavSection {
    fn title(self) -> &'static str {
        match self {
            Self::Explore => "Explore",
            Self::Category(c) => c.label(),
            Self::Search => "Search Results",
            Self::Installed => "Installed",
            Self::Updates => "Updates",
        }
    }
}

fn category_icon(cat: CuratedCategory) -> IconName {
    match cat {
        CuratedCategory::Essentials => IconName::Terminal,
        CuratedCategory::Gaming => IconName::Gamepad,
        CuratedCategory::Development => IconName::Layers,
        CuratedCategory::Communication => IconName::Sparkles,
        CuratedCategory::Media => IconName::Music,
    }
}

/// Curated calm monochrome/muted glyph + subtle icon tint for apps without an installed XDG icon.
fn fallback_icon_style(pkg: &PackageEntry, t: &ThemeTokens) -> (IconName, ColorRgba) {
    let low = pkg.id.to_ascii_lowercase();
    if low.contains("kitty")
        || low.contains("alacritty")
        || low.contains("yazi")
        || low.contains("nvim")
        || low.contains("neovim")
        || low.contains("github")
    {
        (IconName::Terminal, ColorRgba::from_rgb8(147, 197, 253))
    } else if low.contains("nautilus") || low.contains("files") {
        (IconName::Folder, ColorRgba::from_rgb8(110, 231, 183))
    } else if low.contains("steam")
        || low.contains("heroic")
        || low.contains("lutris")
        || low.contains("bottles")
        || low.contains("mango")
        || low.contains("gamemode")
    {
        (IconName::Gamepad, ColorRgba::from_rgb8(110, 231, 183))
    } else if low.contains("btop") || low.contains("mon") {
        (IconName::Gauge, ColorRgba::from_rgb8(251, 191, 36))
    } else if low.contains("mpvpaper") || low.contains("gimp") || low.contains("blender") {
        (IconName::Image, ColorRgba::from_rgb8(196, 181, 253))
    } else if low.contains("tesseract") || low.contains("obsidian") {
        (IconName::ScanText, ColorRgba::from_rgb8(196, 181, 253))
    } else if low.contains("zed")
        || low.contains("code")
        || low.contains("docker")
        || low.contains("postman")
    {
        (IconName::Layers, ColorRgba::from_rgb8(147, 197, 253))
    } else if low.contains("spotify") || low.contains("mpv") {
        (IconName::Music, ColorRgba::from_rgb8(110, 231, 183))
    } else if low.contains("obs") || low.contains("kdenlive") {
        (IconName::Monitor, ColorRgba::from_rgb8(248, 113, 113))
    } else if low.contains("firefox")
        || low.contains("zen")
        || low.contains("telegram")
        || low.contains("vesktop")
        || low.contains("slack")
    {
        (IconName::Sparkles, ColorRgba::from_rgb8(167, 139, 250))
    } else {
        match pkg.source {
            PackageSource::ArchOfficial => (IconName::Package, t.text.secondary),
            PackageSource::Aur => (IconName::Package, ColorRgba::from_rgb8(167, 139, 250)),
            PackageSource::Flatpak => (IconName::Package, ColorRgba::from_rgb8(110, 231, 183)),
        }
    }
}

fn source_short_color(src: PackageSource, t: &ThemeTokens) -> ColorRgba {
    match src {
        PackageSource::ArchOfficial => t.text.muted,
        PackageSource::Aur => t.accent.default,
        PackageSource::Flatpak => t.status.success,
    }
}

fn source_badge(src: PackageSource) -> Badge {
    match src {
        PackageSource::ArchOfficial => Badge::new("Arch", BadgeTone::Neutral),
        PackageSource::Aur => Badge::new("AUR", BadgeTone::Accent),
        PackageSource::Flatpak => Badge::new("Flatpak", BadgeTone::Success),
    }
}

#[derive(Debug, Clone)]
struct QueuedPkgJob {
    kind: PackageOpKind,
    pkg: Option<PackageEntry>,
}

struct ActivePkgJob {
    kind: PackageOpKind,
    pkg_id: Option<String>,
    pkg_name: String,
    stage: String,
    progress: f32,
    cancel: PackageJobCancel,
}

struct PkgView {
    focus_handle: FocusHandle,
    snapshot: ShellSnapshot,
    _bridge: CoreIpcBridge,
    section: NavSection,
    prev_section: NavSection,
    source_filter: Option<PackageSource>,
    query: String,
    search_focused: bool,
    backends: PackageBackends,
    installed: Vec<PackageEntry>,
    installed_ids: HashSet<String>,
    updates: Vec<PackageEntry>,
    search_results: Vec<PackageEntry>,
    popular_flathub: Vec<PackageEntry>,
    icon_cache: HashMap<String, Option<PathBuf>>,
    icons_in_flight: HashSet<String>,
    search_gen: u64,
    /// Active package detail page (COSMIC Store / Raycast Store drill-down).
    selected_pkg: Option<PackageEntry>,
    selected_details: Option<PackageDetails>,
    loading_details: bool,
    loading_installed: bool,
    loading_updates: bool,
    loading_search: bool,
    /// Native in-app package install/remove/update runner (zero external terminals).
    active_job: Option<ActivePkgJob>,
    job_queue: VecDeque<QueuedPkgJob>,
    job_logs: Vec<String>,
    show_log_drawer: bool,
    status_note: Option<String>,
    status_ok: Option<bool>,
    saw_wayland_focus: bool,
}

impl Focusable for PkgView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl PkgView {
    fn new(
        window: &mut Window,
        cx: &mut Context<Self>,
        initial_cfg: DalyConfig,
        initial_detail: Option<String>,
        initial_search: Option<String>,
    ) -> Self {
        cx.observe_window_activation(window, |view, _, cx| {
            view.saw_wayland_focus = true;
            cx.notify();
        })
        .detach();

        let (bridge, mut rx) = CoreIpcBridge::connect();
        let snapshot = ShellSnapshot::with_config(initial_cfg);

        cx.spawn(async move |this, cx| {
            while let Some(msg) = std::future::poll_fn(|w| rx.poll_recv(w)).await {
                let _ = this.update(cx, |v, cx| {
                    match msg {
                        BridgeMsg::Connected(snap) => v.snapshot = *snap,
                        BridgeMsg::Event(IpcEvent::StateUpdated { snapshot }) => {
                            v.snapshot = *snapshot;
                        }
                        BridgeMsg::Event(IpcEvent::ConfigUpdated { config }) => {
                            v.snapshot.config = *config;
                        }
                        _ => {}
                    }
                    set_theme(
                        cx,
                        ThemeTokens::from_config(
                            &v.snapshot.config.appearance,
                            &v.snapshot.config.effects,
                        ),
                    );
                    cx.notify();
                });
            }
        })
        .detach();

        let backends = probe_package_backends();
        let mut view = Self {
            focus_handle: cx.focus_handle(),
            snapshot,
            _bridge: bridge,
            section: NavSection::Explore,
            prev_section: NavSection::Explore,
            source_filter: None,
            query: String::new(),
            search_focused: false,
            backends,
            installed: Vec::new(),
            installed_ids: HashSet::new(),
            updates: Vec::new(),
            search_results: Vec::new(),
            popular_flathub: Vec::new(),
            icon_cache: HashMap::new(),
            icons_in_flight: HashSet::new(),
            search_gen: 0,
            selected_pkg: None,
            selected_details: None,
            loading_details: false,
            loading_installed: false,
            loading_updates: false,
            loading_search: false,
            active_job: None,
            job_queue: VecDeque::new(),
            job_logs: Vec::new(),
            show_log_drawer: false,
            status_note: None,
            status_ok: None,
            saw_wayland_focus: false,
        };
        view.refresh_installed(cx);
        view.refresh_updates(cx);
        view.refresh_popular_flathub(cx);

        // Prefetch official PNG app icons for Explore sections immediately in the background.
        let empty = HashSet::new();
        let mut explore_pkgs = Vec::new();
        for cat in CuratedCategory::ALL {
            explore_pkgs.extend(curated_packages(cat, &empty));
        }
        view.prefetch_icons_for(&explore_pkgs, cx);

        if let Some(target_id) = initial_detail {
            let found = explore_pkgs
                .iter()
                .find(|p| p.id.eq_ignore_ascii_case(&target_id))
                .cloned()
                .unwrap_or_else(|| {
                    let is_fp = target_id.matches('.').count() >= 2;
                    PackageEntry {
                        id: target_id.clone(),
                        name: target_id.clone(),
                        version: String::new(),
                        description: String::new(),
                        source: if is_fp {
                            PackageSource::Flatpak
                        } else {
                            PackageSource::ArchOfficial
                        },
                        installed: false,
                        size_label: String::new(),
                        new_version: None,
                        icon_hint: Some(target_id.clone()),
                        developer: String::new(),
                        launch_cmd: if is_fp {
                            Some(format!("flatpak run {target_id}"))
                        } else {
                            None
                        },
                        icon_url: None,
                        verified: false,
                    }
                });
            view.open_detail(found, cx);
        } else if let Some(q) = initial_search
            && !q.trim().is_empty()
        {
            view.query = q.trim().to_string();
            view.run_search(cx);
        }
        view
    }

    /// Synchronous instant lookup (cached PNG on disk or local XDG icon — zero network blocking).
    fn peek_icon_local(&mut self, pkg: &PackageEntry) -> Option<PathBuf> {
        if let Some(cached) = self.icon_cache.get(&pkg.id) {
            return cached.clone();
        }
        let dir = pkg_icon_cache_dir();
        if let Some(fid) = flathub_id_for_package(pkg) {
            let p = dir.join(format!("{fid}.png"));
            if p.is_file() {
                self.icon_cache.insert(pkg.id.clone(), Some(p.clone()));
                return Some(p);
            }
        }
        let p_id = dir.join(format!("{}.png", pkg.id));
        if p_id.is_file() {
            self.icon_cache.insert(pkg.id.clone(), Some(p_id.clone()));
            return Some(p_id);
        }
        let hint = pkg.icon_hint.as_deref().unwrap_or(&pkg.id);
        if let Some(local) = resolve_desktop_icon(hint) {
            let lower = local.to_string_lossy().to_ascii_lowercase();
            if lower.ends_with(".png") || lower.ends_with(".webp") || lower.ends_with(".jpg") {
                return Some(local);
            }
        }
        None
    }

    /// Fetch official high-res PNG icons from Flathub API v2 / XDG in parallel background tasks.
    fn prefetch_icons_for(&mut self, pkgs: &[PackageEntry], cx: &mut Context<Self>) {
        let mut to_fetch = Vec::new();
        for pkg in pkgs {
            if self.icon_cache.contains_key(&pkg.id) || self.icons_in_flight.contains(&pkg.id) {
                continue;
            }
            // Only spawn remote fetch if a Flathub ID, direct icon_url, or local XDG lookup makes sense.
            if pkg.icon_url.is_some()
                || flathub_id_for_package(pkg).is_some()
                || pkg.icon_hint.is_some()
            {
                self.icons_in_flight.insert(pkg.id.clone());
                to_fetch.push(pkg.clone());
            }
        }
        if to_fetch.is_empty() {
            return;
        }
        // Run small batches of up to 4 concurrent downloads so icons pop in swiftly without saturating network.
        for chunk in to_fetch.chunks(4) {
            let batch: Vec<PackageEntry> = chunk.to_vec();
            cx.spawn(async move |this, cx| {
                let mut handles = Vec::with_capacity(batch.len());
                for pkg in batch {
                    let id = pkg.id.clone();
                    let task = cx
                        .background_executor()
                        .spawn(async move { (id, ensure_cached_pkg_icon(&pkg)) });
                    handles.push(task);
                }
                let mut resolved = Vec::with_capacity(handles.len());
                for h in handles {
                    resolved.push(h.await);
                }
                let _ = this.update(cx, |v, cx| {
                    for (id, path) in resolved {
                        v.icons_in_flight.remove(&id);
                        v.icon_cache.insert(id, path);
                    }
                    cx.notify();
                });
            })
            .detach();
        }
    }

    fn refresh_popular_flathub(&mut self, cx: &mut Context<Self>) {
        let installed_ids = self.installed_ids.clone();
        cx.spawn(async move |this, cx| {
            let popular = cx
                .background_executor()
                .spawn(async move { fetch_flathub_popular(&installed_ids, 12) })
                .await;
            let _ = this.update(cx, |v, cx| {
                if !popular.is_empty() {
                    v.prefetch_icons_for(&popular, cx);
                    v.popular_flathub = popular;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn render_app_icon(
        &mut self,
        pkg: &PackageEntry,
        size_px: f32,
        radius_px: f32,
        is_dark: bool,
        t: &ThemeTokens,
    ) -> gpui::AnyElement {
        let icon_path = self.peek_icon_local(pkg);
        if let Some(path) = icon_path {
            let lower = path.to_string_lossy().to_ascii_lowercase();
            if lower.ends_with(".png") || lower.ends_with(".jpg") || lower.ends_with(".webp") {
                let neutral_bg = if is_dark {
                    ColorRgba::new(1.0, 1.0, 1.0, 0.05)
                } else {
                    ColorRgba::new(0.0, 0.0, 0.0, 0.04)
                };
                return div()
                    .w(px(size_px))
                    .h(px(size_px))
                    .rounded(px(radius_px))
                    .bg(hsla(neutral_bg))
                    .flex()
                    .items_center()
                    .justify_center()
                    .flex_shrink_0()
                    .overflow_hidden()
                    .child(
                        img(path)
                            .w(px(size_px * 0.78))
                            .h(px(size_px * 0.78))
                            .rounded(px((radius_px - 3.0).max(4.0)))
                            .object_fit(ObjectFit::Contain),
                    )
                    .into_any_element();
            }
        }

        let (fallback_ico, tint) = fallback_icon_style(pkg, t);
        let tile_bg = tint.with_alpha(if is_dark { 0.14 } else { 0.16 });
        div()
            .w(px(size_px))
            .h(px(size_px))
            .rounded(px(radius_px))
            .bg(hsla(tile_bg))
            .flex()
            .items_center()
            .justify_center()
            .flex_shrink_0()
            .child(Icon::new(fallback_ico).size(size_px * 0.45).color(tint))
            .into_any_element()
    }

    fn open_detail(&mut self, pkg: PackageEntry, cx: &mut Context<Self>) {
        self.prefetch_icons_for(std::slice::from_ref(&pkg), cx);
        let pkg_id = pkg.id.clone();
        let pkg_bg = pkg.clone();
        self.selected_pkg = Some(pkg);
        self.selected_details = None;
        self.loading_details = true;
        self.search_focused = false;
        cx.notify();

        cx.spawn(async move |this, cx| {
            let (details, icon_path) = cx
                .background_executor()
                .spawn(async move {
                    let details = fetch_package_details(&pkg_bg);
                    let icon = ensure_cached_pkg_icon(&pkg_bg);
                    (details, icon)
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                if let Some(p) = icon_path {
                    v.icon_cache.insert(pkg_id.clone(), Some(p));
                }
                if v.selected_pkg.as_ref().is_some_and(|p| p.id == pkg_id) {
                    v.selected_details = Some(details);
                    v.loading_details = false;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn refresh_installed(&mut self, cx: &mut Context<Self>) {
        self.loading_installed = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let list = cx
                .background_executor()
                .spawn(async move { list_installed_packages() })
                .await;
            let _ = this.update(cx, |v, cx| {
                v.installed_ids = list.iter().map(|p| p.id.clone()).collect();
                v.installed = list;
                v.loading_installed = false;
                cx.notify();
            });
        })
        .detach();
    }

    fn refresh_updates(&mut self, cx: &mut Context<Self>) {
        self.loading_updates = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let list = cx
                .background_executor()
                .spawn(async move { check_available_updates() })
                .await;
            let _ = this.update(cx, |v, cx| {
                v.updates = list;
                v.loading_updates = false;
                cx.notify();
            });
        })
        .detach();
    }

    fn run_search(&mut self, cx: &mut Context<Self>) {
        let q = self.query.trim().to_string();
        if q.is_empty() {
            self.search_results.clear();
            self.loading_search = false;
            if self.section == NavSection::Search {
                self.section = self.prev_section;
            }
            cx.notify();
            return;
        }
        if self.section != NavSection::Search && self.section != NavSection::Installed {
            self.prev_section = self.section;
            self.section = NavSection::Search;
        }
        self.selected_pkg = None;
        let filter = self.source_filter;
        self.loading_search = true;
        self.status_note = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let mut results = cx
                .background_executor()
                .spawn(async move { search_packages(&q, filter) })
                .await;
            let _ = this.update(cx, |v, cx| {
                for r in &mut results {
                    if v.installed_ids.contains(&r.id) {
                        r.installed = true;
                    }
                }
                v.prefetch_icons_for(&results, cx);
                v.search_results = results;
                v.loading_search = false;
                cx.notify();
            });
        })
        .detach();
    }

    fn enqueue_job(
        &mut self,
        kind: PackageOpKind,
        pkg: Option<PackageEntry>,
        cx: &mut Context<Self>,
    ) {
        if let Some(ref p) = pkg {
            if self
                .active_job
                .as_ref()
                .and_then(|j| j.pkg_id.as_deref())
                == Some(p.id.as_str())
                || self
                    .job_queue
                    .iter()
                    .any(|j| j.pkg.as_ref().map(|x| x.id.as_str()) == Some(p.id.as_str()))
            {
                return;
            }
        } else if self
            .active_job
            .as_ref()
            .is_some_and(|j| j.kind == PackageOpKind::UpdateAll)
            || self
                .job_queue
                .iter()
                .any(|j| j.kind == PackageOpKind::UpdateAll)
        {
            return;
        }
        self.job_queue.push_back(QueuedPkgJob { kind, pkg });
        self.pump_next_job(cx);
    }

    fn pump_next_job(&mut self, cx: &mut Context<Self>) {
        if self.active_job.is_some() {
            cx.notify();
            return;
        }
        let Some(next) = self.job_queue.pop_front() else {
            cx.notify();
            return;
        };

        let pkg_id = next.pkg.as_ref().map(|p| p.id.clone());
        let pkg_name = next
            .pkg
            .as_ref()
            .map(|p| p.name.clone())
            .unwrap_or_else(|| "System packages".into());
        let verb = match next.kind {
            PackageOpKind::Install => "Installing",
            PackageOpKind::Remove => "Removing",
            PackageOpKind::UpdateAll => "Updating",
        };

        self.job_logs.clear();
        self.status_note = None;
        self.status_ok = None;

        let (tx, rx) = mpsc::channel::<PackageJobEvent>();
        match spawn_package_operation(next.kind, next.pkg.clone(), move |ev| {
            let _ = tx.send(ev);
        }) {
            Ok(cancel) => {
                self.active_job = Some(ActivePkgJob {
                    kind: next.kind,
                    pkg_id: pkg_id.clone(),
                    pkg_name: pkg_name.clone(),
                    stage: format!("{verb} {pkg_name}…"),
                    progress: 0.06,
                    cancel,
                });
                cx.notify();

                let job_kind = next.kind;
                cx.spawn(async move |this, cx| {
                    loop {
                        cx.background_executor()
                            .timer(Duration::from_millis(60))
                            .await;
                        let mut batch = Vec::new();
                        let mut disconnected = false;
                        loop {
                            match rx.try_recv() {
                                Ok(ev) => batch.push(ev),
                                Err(mpsc::TryRecvError::Empty) => break,
                                Err(mpsc::TryRecvError::Disconnected) => {
                                    disconnected = true;
                                    break;
                                }
                            }
                        }

                        if batch.is_empty() && !disconnected {
                            continue;
                        }

                        let mut done = disconnected;
                        let _ = this.update(cx, |v, cx| {
                            for ev in batch {
                                match ev {
                                    PackageJobEvent::Progress {
                                        stage,
                                        percent,
                                        log_line,
                                    } => {
                                        if let Some(line) = log_line {
                                            v.job_logs.push(line);
                                            if v.job_logs.len() > 140 {
                                                let drop_n = v.job_logs.len() - 140;
                                                v.job_logs.drain(0..drop_n);
                                            }
                                        }
                                        if let Some(job) = v.active_job.as_mut() {
                                            if !stage.is_empty() {
                                                job.stage = stage;
                                            }
                                            if let Some(p) = percent {
                                                job.progress = p.clamp(job.progress, 0.98);
                                            } else {
                                                job.progress = (job.progress + 0.015).min(0.92);
                                            }
                                        }
                                    }
                                    PackageJobEvent::Finished { ok, summary } => {
                                        done = true;
                                        v.active_job = None;
                                        v.status_note = Some(summary);
                                        v.status_ok = Some(ok);
                                        if ok {
                                            if let Some(ref pid) = pkg_id {
                                                match job_kind {
                                                    PackageOpKind::Install => {
                                                        v.installed_ids.insert(pid.clone());
                                                        if let Some(sel) = v.selected_pkg.as_mut()
                                                            && sel.id == *pid
                                                        {
                                                            sel.installed = true;
                                                        }
                                                        for r in &mut v.search_results {
                                                            if r.id == *pid {
                                                                r.installed = true;
                                                            }
                                                        }
                                                    }
                                                    PackageOpKind::Remove => {
                                                        v.installed_ids.remove(pid);
                                                        if let Some(sel) = v.selected_pkg.as_mut()
                                                            && sel.id == *pid
                                                        {
                                                            sel.installed = false;
                                                        }
                                                        for r in &mut v.search_results {
                                                            if r.id == *pid {
                                                                r.installed = false;
                                                            }
                                                        }
                                                    }
                                                    PackageOpKind::UpdateAll => {}
                                                }
                                            }
                                            v.refresh_installed(cx);
                                            v.refresh_updates(cx);
                                        }
                                        v.pump_next_job(cx);
                                    }
                                }
                            }
                            cx.notify();
                        });

                        if done {
                            break;
                        }
                    }
                })
                .detach();
            }
            Err(err) => {
                self.status_note = Some(err);
                self.status_ok = Some(false);
                self.pump_next_job(cx);
            }
        }
    }

    fn trigger_install(&mut self, pkg: &PackageEntry, cx: &mut Context<Self>) {
        self.enqueue_job(PackageOpKind::Install, Some(pkg.clone()), cx);
    }

    fn trigger_remove(&mut self, pkg: &PackageEntry, cx: &mut Context<Self>) {
        self.enqueue_job(PackageOpKind::Remove, Some(pkg.clone()), cx);
    }

    fn trigger_update_all(&mut self, cx: &mut Context<Self>) {
        self.enqueue_job(PackageOpKind::UpdateAll, None, cx);
    }

    fn schedule_debounced_search(&mut self, cx: &mut Context<Self>) {
        if self.section == NavSection::Installed {
            return;
        }
        let trimmed = self.query.trim().to_string();
        if trimmed.len() < 2 {
            return;
        }
        self.search_gen = self.search_gen.wrapping_add(1);
        let seq = self.search_gen;
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(280))
                .await;
            let _ = this.update(cx, |v, cx| {
                if v.search_gen == seq && v.query.trim().len() >= 2 {
                    v.run_search(cx);
                }
            });
        })
        .detach();
    }

    fn on_key_down(&mut self, ev: &KeyDownEvent, _window: &mut Window, cx: &mut Context<Self>) {
        let k = ev.keystroke.key.as_str();
        if self.search_focused {
            match k {
                "escape" => {
                    self.search_focused = false;
                    cx.notify();
                }
                "enter" => {
                    self.search_gen = self.search_gen.wrapping_add(1);
                    self.run_search(cx);
                }
                "backspace" => {
                    self.query.pop();
                    if self.query.is_empty() && self.section == NavSection::Search {
                        self.section = self.prev_section;
                    } else {
                        self.schedule_debounced_search(cx);
                    }
                    cx.notify();
                }
                _ => {
                    if let Some(ch) = &ev.keystroke.key_char
                        && !ev.keystroke.modifiers.control
                        && !ev.keystroke.modifiers.platform
                        && !ch.chars().any(|c| c.is_control())
                    {
                        self.query.push_str(ch);
                        self.schedule_debounced_search(cx);
                        cx.notify();
                    }
                }
            }
            return;
        }

        match k {
            "escape" if self.selected_pkg.is_some() => {
                self.selected_pkg = None;
                self.selected_details = None;
                cx.notify();
            }
            "/" => {
                self.search_focused = true;
                cx.notify();
            }
            "r" => {
                self.refresh_installed(cx);
                self.refresh_updates(cx);
            }
            _ => {}
        }
    }

    /// Render a single visual-first app card (icon tile + title/source + tagline + compact action pill).
    #[allow(clippy::too_many_arguments)]
    fn render_app_card(
        &mut self,
        id_prefix: &'static str,
        idx: usize,
        pkg: PackageEntry,
        is_dark: bool,
        card_bg: ColorRgba,
        card_hover: ColorRgba,
        t: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let icon_el = self.render_app_icon(&pkg, 44.0, 11.0, is_dark, t);
        let pkg_open = pkg.clone();
        let pkg_act = pkg.clone();
        let installed = pkg.installed;
        let src_col = source_short_color(pkg.source, t);
        let active_progress = self
            .active_job
            .as_ref()
            .filter(|j| j.pkg_id.as_deref() == Some(pkg.id.as_str()))
            .map(|j| j.progress);
        let is_queued = self
            .job_queue
            .iter()
            .any(|j| j.pkg.as_ref().map(|p| p.id.as_str()) == Some(pkg.id.as_str()));

        div()
            .id((id_prefix, idx as u64))
            .relative()
            .overflow_hidden()
            .flex_1()
            .min_w_0()
            .p(px(12.0))
            .rounded(px(12.0))
            .bg(hsla(card_bg))
            .hover(move |s| s.bg(hsla(card_hover)))
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |v, _, _, cx| {
                    v.open_detail(pkg_open.clone(), cx);
                }),
            )
            .flex()
            .items_center()
            .gap(px(12.0))
            .child(icon_el)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(2.5))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .min_w_0()
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(13.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(hsla(t.text.primary))
                                    .child(pkg.name.clone()),
                            )
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .text_size(px(10.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(hsla(src_col))
                                    .child(pkg.source.label()),
                            ),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(px(11.5))
                            .text_color(hsla(t.text.secondary))
                            .child(pkg.description.clone()),
                    ),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(if let Some(p) = active_progress {
                        let pct = (p * 100.0).round() as u32;
                        div()
                            .h(px(26.0))
                            .px(px(10.0))
                            .rounded(px(7.0))
                            .bg(hsla(t.accent.default.with_alpha(0.16)))
                            .font_family(t.font_mono.clone())
                            .text_size(px(11.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(hsla(t.accent.default))
                            .flex()
                            .items_center()
                            .child(format!("{pct}%"))
                            .into_any_element()
                    } else if is_queued {
                        div()
                            .h(px(26.0))
                            .px(px(10.0))
                            .rounded(px(7.0))
                            .bg(hsla(card_hover))
                            .text_size(px(11.0))
                            .text_color(hsla(t.text.muted))
                            .flex()
                            .items_center()
                            .child("Queued")
                            .into_any_element()
                    } else if installed {
                        if let Some(cmd) = pkg.launch_cmd.clone() {
                            Button::new((id_prefix, (idx as u64) + 10_000), "Open")
                                .variant(ButtonVariant::Secondary)
                                .size(ButtonSize::Sm)
                                .on_click(cx.listener(move |v, _, _, cx| {
                                    let _ = launch_command(&cmd);
                                    v.status_note = Some(format!("Launched {}", pkg_act.name));
                                    v.status_ok = Some(true);
                                    cx.notify();
                                }))
                                .into_any_element()
                        } else {
                            Button::new((id_prefix, (idx as u64) + 10_000), "Installed")
                                .variant(ButtonVariant::Ghost)
                                .size(ButtonSize::Sm)
                                .on_click(cx.listener(move |v, _, _, cx| {
                                    v.open_detail(pkg_act.clone(), cx);
                                }))
                                .into_any_element()
                        }
                    } else {
                        Button::new((id_prefix, (idx as u64) + 10_000), "Get")
                            .variant(ButtonVariant::Secondary)
                            .size(ButtonSize::Sm)
                            .on_click(cx.listener(move |v, _, _, cx| {
                                v.trigger_install(&pkg_act, cx);
                            }))
                            .into_any_element()
                    }),
            )
            .when_some(active_progress, |d, p| {
                d.child(
                    div()
                        .absolute()
                        .left_0()
                        .bottom_0()
                        .h(px(2.0))
                        .w(gpui::relative(p.clamp(0.05, 1.0)))
                        .bg(hsla(t.accent.default)),
                )
            })
    }

    /// Render a list of packages in fluid 100%-width 2-column (or 1-column when narrow) rows.
    #[allow(clippy::too_many_arguments)]
    fn render_fluid_card_grid(
        &mut self,
        id_prefix: &'static str,
        pkgs: Vec<PackageEntry>,
        cols: usize,
        is_dark: bool,
        card_bg: ColorRgba,
        card_hover: ColorRgba,
        t: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let cols = cols.max(1);
        let mut col_container = div().flex_shrink_0().w_full().flex().flex_col().gap(px(8.0));
        let mut idx = 0usize;
        for chunk in pkgs.chunks(cols) {
            let mut row = div().w_full().flex().items_stretch().gap(px(8.0));
            for pkg in chunk {
                let card = self.render_app_card(
                    id_prefix,
                    idx,
                    pkg.clone(),
                    is_dark,
                    card_bg,
                    card_hover,
                    t,
                    cx,
                );
                row = row.child(card);
                idx += 1;
            }
            // Keep trailing incomplete rows aligned to the same column width
            for _ in chunk.len()..cols {
                row = row.child(div().flex_1().min_w_0());
            }
            col_container = col_container.child(row);
        }
        col_container.into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn render_spotlight_row(
        &mut self,
        banners: Vec<SpotlightBanner>,
        narrow: bool,
        is_dark: bool,
        t: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let mut row = div()
            .flex_shrink_0()
            .w_full()
            .flex()
            .when(narrow, |d| d.flex_col())
            .gap(px(10.0));

        for (i, b) in banners.into_iter().enumerate() {
            let accent = ColorRgba::from_hex(b.accent_hex).unwrap_or(t.accent.default);
            let bg = accent.with_alpha(if is_dark { 0.08 } else { 0.10 });
            let bg_hover = accent.with_alpha(if is_dark { 0.125 } else { 0.15 });
            let cat = b.target_category;

            // Preview cluster of 3 real icons from this curated collection (COSMIC / App Store visual anchor)
            let preview_pkgs: Vec<PackageEntry> = curated_packages(cat, &self.installed_ids)
                .into_iter()
                .take(3)
                .collect();
            let mut preview_icons = Vec::with_capacity(preview_pkgs.len());
            for p in &preview_pkgs {
                preview_icons.push(self.render_app_icon(p, 26.0, 7.0, is_dark, t));
            }

            row = row.child(
                div()
                    .id(("pkg-spot", i as u64))
                    .flex_1()
                    .min_w_0()
                    .p(px(18.0))
                    .rounded(px(14.0))
                    .bg(hsla(bg))
                    .hover(move |s| s.bg(hsla(bg_hover)))
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |v, _, _, cx| {
                            v.section = NavSection::Category(cat);
                            v.selected_pkg = None;
                            cx.notify();
                        }),
                    )
                    .flex()
                    .flex_col()
                    .justify_between()
                    .gap(px(14.0))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(5.0))
                            .child(
                                div()
                                    .font_family(t.font_mono.clone())
                                    .text_size(px(10.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(hsla(accent))
                                    .child(b.tag),
                            )
                            .child(
                                div()
                                    .text_size(px(16.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(hsla(t.text.primary))
                                    .child(b.title),
                            )
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(hsla(t.text.secondary))
                                    .child(b.subtitle),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .children(preview_icons),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(4.0))
                                    .text_size(px(11.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(hsla(t.text.primary))
                                    .child(format!("Browse {}", cat.label()))
                                    .child(
                                        Icon::new(IconName::ChevronRight)
                                            .size(12.5)
                                            .color(t.text.secondary),
                                    ),
                            ),
                    ),
            );
        }
        row.into_any_element()
    }

    /// Full COSMIC Store / Raycast Store Package Detail View.
    fn render_detail_view(
        &mut self,
        pkg: PackageEntry,
        is_dark: bool,
        card_bg: ColorRgba,
        pill_bg: ColorRgba,
        t: &ThemeTokens,
        cx: &mut Context<Self>,
    ) -> gpui::AnyElement {
        let icon_el = self.render_app_icon(&pkg, 64.0, 16.0, is_dark, t);
        let details = self.selected_details.clone();
        let pkg_install = pkg.clone();
        let pkg_remove = pkg.clone();
        let cmd_str = details
            .as_ref()
            .map(|d| {
                if pkg.installed {
                    d.remove_cmd.clone()
                } else {
                    d.install_cmd.clone()
                }
            })
            .unwrap_or_else(|| daly_system::pkg::package_install_command(&pkg));
        let cmd_copy = cmd_str.clone();

        let version_val = details
            .as_ref()
            .map(|d| d.version.clone())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| {
                if self.loading_details {
                    "Loading…".into()
                } else if pkg.version.is_empty() {
                    "Latest".into()
                } else {
                    pkg.version.clone()
                }
            });
        let repo_val = details
            .as_ref()
            .map(|d| d.repository.clone())
            .unwrap_or_else(|| pkg.source.label().into());
        let size_val = details
            .as_ref()
            .map(|d| {
                if d.installed_size != "—" {
                    d.installed_size.clone()
                } else {
                    d.download_size.clone()
                }
            })
            .unwrap_or_else(|| "—".into());
        let lic_val = details
            .as_ref()
            .map(|d| d.license.clone())
            .unwrap_or_else(|| "—".into());
        let dev_val = details
            .as_ref()
            .map(|d| d.developer.clone())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| {
                if pkg.developer.is_empty() {
                    pkg.source.label().into()
                } else {
                    pkg.developer.clone()
                }
            });
        let desc_val = details
            .as_ref()
            .map(|d| d.long_description.clone())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| pkg.description.clone());
        let depends = details
            .as_ref()
            .map(|d| d.depends.clone())
            .unwrap_or_default();
        let homepage = details
            .as_ref()
            .map(|d| d.homepage.clone())
            .unwrap_or_default();
        let votes = details.as_ref().and_then(|d| d.votes);
        let verified = details.as_ref().map(|d| d.verified).unwrap_or(pkg.verified);
        let screenshot_path = details.as_ref().and_then(|d| d.screenshot_path.clone());
        let active_here = self
            .active_job
            .as_ref()
            .filter(|j| j.pkg_id.as_deref() == Some(pkg.id.as_str()))
            .map(|j| (j.stage.clone(), j.progress));
        let queued_here = self
            .job_queue
            .iter()
            .any(|j| j.pkg.as_ref().map(|p| p.id.as_str()) == Some(pkg.id.as_str()));

        div()
            .flex_shrink_0()
            .w_full()
            .max_w(px(940.0))
            .flex()
            .flex_col()
            .gap(px(14.0))
            // Hero Banner (with inline in-app progress bar when installing/removing)
            .child(
                div()
                    .w_full()
                    .p(px(20.0))
                    .rounded(px(14.0))
                    .bg(hsla(card_bg))
                    .flex()
                    .flex_col()
                    .gap(px(14.0))
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(16.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(16.0))
                                    .min_w_0()
                                    .flex_1()
                                    .child(icon_el)
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap(px(4.0))
                                            .min_w_0()
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(8.0))
                                                    .child(
                                                        div()
                                                            .text_size(px(20.0))
                                                            .font_weight(FontWeight::SEMIBOLD)
                                                            .child(pkg.name.clone()),
                                                    )
                                                    .child(source_badge(pkg.source)),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(6.0))
                                                    .child(
                                                        div()
                                                            .text_size(px(12.5))
                                                            .text_color(hsla(t.text.secondary))
                                                            .child(if let Some(v) = votes {
                                                                format!("{dev_val} · {v} AUR votes")
                                                            } else {
                                                                dev_val
                                                            }),
                                                    )
                                                    .when(verified, |d| {
                                                        d.child(
                                                            div()
                                                                .px(px(6.0))
                                                                .py(px(1.5))
                                                                .rounded(px(5.0))
                                                                .bg(hsla(
                                                                    t.status.success.with_alpha(0.14),
                                                                ))
                                                                .flex()
                                                                .items_center()
                                                                .gap(px(3.5))
                                                                .child(
                                                                    Icon::new(IconName::Check)
                                                                        .size(10.5)
                                                                        .color(t.status.success),
                                                                )
                                                                .child(
                                                                    div()
                                                                        .text_size(px(10.0))
                                                                        .font_weight(
                                                                            FontWeight::MEDIUM,
                                                                        )
                                                                        .text_color(hsla(
                                                                            t.status.success,
                                                                        ))
                                                                        .child("Verified"),
                                                                ),
                                                        )
                                                    }),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .flex_shrink_0()
                                    .when(active_here.is_some(), |d| {
                                        d.child(
                                            Button::new("det-cancel", "Cancel")
                                                .variant(ButtonVariant::Secondary)
                                                .size(ButtonSize::Md)
                                                .on_click(cx.listener(|v, _, _, cx| {
                                                    if let Some(job) = &v.active_job {
                                                        job.cancel.cancel();
                                                    }
                                                    cx.notify();
                                                })),
                                        )
                                    })
                                    .when(active_here.is_none() && queued_here, |d| {
                                        d.child(Badge::new("Queued", BadgeTone::Neutral))
                                    })
                                    .when(
                                        active_here.is_none() && !queued_here && pkg.installed,
                                        |d| {
                                            d.when_some(pkg.launch_cmd.clone(), |r, cmd| {
                                                r.child(
                                                    Button::new("det-launch", "Open")
                                                        .variant(ButtonVariant::Primary)
                                                        .size(ButtonSize::Md)
                                                        .on_click(cx.listener(
                                                            move |v, _, _, cx| {
                                                                let _ = launch_command(&cmd);
                                                                v.status_note = Some(
                                                                    "Application launched".into(),
                                                                );
                                                                v.status_ok = Some(true);
                                                                cx.notify();
                                                            },
                                                        )),
                                                )
                                            })
                                            .child(
                                                Button::new("det-rm", "Uninstall")
                                                    .variant(ButtonVariant::Ghost)
                                                    .size(ButtonSize::Md)
                                                    .on_click(cx.listener(move |v, _, _, cx| {
                                                        v.trigger_remove(&pkg_remove, cx);
                                                    })),
                                            )
                                        },
                                    )
                                    .when(
                                        active_here.is_none() && !queued_here && !pkg.installed,
                                        |d| {
                                            d.child(
                                                Button::new("det-in", "Install")
                                                    .variant(ButtonVariant::Primary)
                                                    .size(ButtonSize::Md)
                                                    .on_click(cx.listener(move |v, _, _, cx| {
                                                        v.trigger_install(&pkg_install, cx);
                                                    })),
                                            )
                                        },
                                    ),
                            ),
                    )
                    .when_some(active_here, |d, (stage, prog)| {
                        let pct = (prog * 100.0).round() as u32;
                        d.child(
                            div()
                                .w_full()
                                .flex()
                                .flex_col()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .w_full()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .child(
                                            div()
                                                .text_size(px(11.5))
                                                .text_color(hsla(t.text.secondary))
                                                .child(stage),
                                        )
                                        .child(
                                            div()
                                                .font_family(t.font_mono.clone())
                                                .text_size(px(11.0))
                                                .text_color(hsla(t.accent.default))
                                                .child(format!("{pct}%")),
                                        ),
                                )
                                .child(
                                    div()
                                        .w_full()
                                        .h(px(4.0))
                                        .rounded_full()
                                        .bg(hsla(pill_bg))
                                        .overflow_hidden()
                                        .child(
                                            div()
                                                .h_full()
                                                .w(gpui::relative(prog.clamp(0.05, 1.0)))
                                                .rounded_full()
                                                .bg(hsla(t.accent.default)),
                                        ),
                                ),
                        )
                    }),
            )
            // 4-Column Flat Metadata Strip
            .child(
                div()
                    .w_full()
                    .flex()
                    .gap(px(8.0))
                    .children([
                        ("Source", repo_val),
                        ("Version", version_val),
                        if size_val == "—" {
                            ("Package ID", pkg.id.clone())
                        } else {
                            ("Size", size_val)
                        },
                        ("License", lic_val),
                    ].into_iter().map(|(label, val)| {
                        div()
                            .flex_1()
                            .min_w_0()
                            .p(px(12.0))
                            .rounded(px(10.0))
                            .bg(hsla(card_bg))
                            .flex()
                            .flex_col()
                            .gap(px(3.0))
                            .child(
                                div()
                                    .text_size(px(10.5))
                                    .text_color(hsla(t.text.muted))
                                    .child(label),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .font_family(t.font_mono.clone())
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(hsla(t.text.primary))
                                    .child(val),
                            )
                    })),
            )
            // Real Upstream Screenshot Preview (Flathub AppStream)
            .when_some(screenshot_path, |d, shot| {
                d.child(
                    div()
                        .w_full()
                        .h(px(316.0))
                        .p(px(10.0))
                        .rounded(px(14.0))
                        .bg(hsla(card_bg))
                        .overflow_hidden()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            img(shot)
                                .size_full()
                                .rounded(px(10.0))
                                .object_fit(ObjectFit::Contain),
                        ),
                )
            })
            // Description & Upstream Info
            .child(
                div()
                    .w_full()
                    .p(px(16.0))
                    .rounded(px(12.0))
                    .bg(hsla(card_bg))
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Overview"),
                    )
                    .child(
                        div()
                            .text_size(px(13.0))
                            .text_color(hsla(t.text.secondary))
                            .child(desc_val),
                    )
                    .when(!homepage.is_empty(), |d| {
                        let url_copy = homepage.clone();
                        d.child(
                            div()
                                .pt(px(4.0))
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .font_family(t.font_mono.clone())
                                        .text_size(px(11.0))
                                        .text_color(hsla(t.accent.default))
                                        .truncate()
                                        .child(homepage),
                                )
                                .child(
                                    Button::new("det-copy-url", "Copy URL")
                                        .variant(ButtonVariant::Ghost)
                                        .size(ButtonSize::Sm)
                                        .on_click(cx.listener(move |v, _, _, cx| {
                                            let _ = copy_to_clipboard(&url_copy);
                                            v.status_note = Some("Homepage URL copied".into());
                                            cx.notify();
                                        })),
                                ),
                        )
                    }),
            )
            // Transparent Arch / Flatpak Command Preview
            .child(
                div()
                    .w_full()
                    .p(px(14.0))
                    .rounded(px(12.0))
                    .bg(hsla(card_bg))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .min_w_0()
                            .child(
                                div()
                                    .text_size(px(10.5))
                                    .text_color(hsla(t.text.muted))
                                    .child("Command"),
                            )
                            .child(
                                div()
                                    .font_family(t.font_mono.clone())
                                    .text_size(px(12.0))
                                    .text_color(hsla(t.text.primary))
                                    .truncate()
                                    .child(cmd_str),
                            ),
                    )
                    .child(
                        Button::new("det-copy-cmd", "Copy")
                            .variant(ButtonVariant::Secondary)
                            .size(ButtonSize::Sm)
                            .on_click(cx.listener(move |v, _, _, cx| {
                                let _ = copy_to_clipboard(&cmd_copy);
                                v.status_note = Some("Command copied to clipboard".into());
                                cx.notify();
                            })),
                    ),
            )
            // Dependencies (when reported by pacman/AUR)
            .when(!depends.is_empty(), |d| {
                d.child(
                    div()
                        .w_full()
                        .p(px(14.0))
                        .rounded(px(12.0))
                        .bg(hsla(card_bg))
                        .flex()
                        .flex_col()
                        .gap(px(8.0))
                        .child(
                            div()
                                .text_size(px(12.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child("Dependencies"),
                        )
                        .child(
                            div().flex().flex_wrap().gap(px(5.0)).children(
                                depends.into_iter().map(|dep| {
                                    div()
                                        .px(px(8.0))
                                        .py(px(3.0))
                                        .rounded(px(6.0))
                                        .bg(hsla(pill_bg))
                                        .font_family(t.font_mono.clone())
                                        .text_size(px(11.0))
                                        .text_color(hsla(t.text.secondary))
                                        .child(dep)
                                }),
                            ),
                        ),
                )
            })
            .into_any_element()
    }
}

impl Render for PkgView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.focus_handle.is_focused(window) {
            self.focus_handle.focus(window, cx);
        }

        let t = theme(cx);
        let is_dark = t.mode == ThemeMode::Dark;
        let vw = f32::from(window.viewport_size().width);
        let compact = vw < 680.0;
        let narrow_content = vw < 820.0;
        let grid_cols = if narrow_content { 1 } else { 2 };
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
        let inner_radius = (win_radius - win_border).max(0.0);
        let win_active = window.is_window_active()
            || (!self.saw_wayland_focus
                && self
                    .snapshot
                    .active_window
                    .as_ref()
                    .is_some_and(|w| w.pid as u32 == std::process::id()));

        let card_bg = if is_dark {
            ColorRgba::new(1.0, 1.0, 1.0, 0.036)
        } else {
            ColorRgba::new(0.0, 0.0, 0.0, 0.032)
        };
        let card_hover = if is_dark {
            ColorRgba::new(1.0, 1.0, 1.0, 0.068)
        } else {
            ColorRgba::new(0.0, 0.0, 0.0, 0.058)
        };
        let pill_bg = if is_dark {
            ColorRgba::new(1.0, 1.0, 1.0, 0.055)
        } else {
            ColorRgba::new(0.0, 0.0, 0.0, 0.05)
        };
        let active_pill_bg = if is_dark {
            ColorRgba::from_rgb8(236, 238, 244)
        } else {
            ColorRgba::from_rgb8(20, 22, 28)
        };
        let active_pill_fg = if is_dark {
            ColorRgba::from_rgb8(18, 20, 26)
        } else {
            ColorRgba::from_rgb8(248, 250, 254)
        };
        let hover = t.hover_bg();
        let updates_count = self.updates.len();
        let installed_count = self.installed.len();
        let filter = self.source_filter;
        let filter_match = |p: &PackageEntry| filter.is_none() || filter == Some(p.source);

        // Pre-build main canvas content before assembling outer layout (clean & borrow-safe)
        let main_body: gpui::AnyElement = if let Some(pkg) = self.selected_pkg.clone() {
            self.render_detail_view(pkg, is_dark, card_bg, pill_bg, &t, cx)
        } else {
            match self.section {
                NavSection::Explore => {
                    let featured: Vec<PackageEntry> = featured_packages(&self.installed_ids)
                        .into_iter()
                        .filter(filter_match)
                        .collect();
                    let featured_names: HashSet<String> = featured
                        .iter()
                        .map(|p| p.name.to_ascii_lowercase())
                        .collect();
                    let popular: Vec<PackageEntry> = self
                        .popular_flathub
                        .iter()
                        .filter(|p| {
                            filter_match(p)
                                && !featured_names.contains(&p.name.to_ascii_lowercase())
                        })
                        .take(4)
                        .cloned()
                        .collect();
                    let gaming: Vec<PackageEntry> =
                        curated_packages(CuratedCategory::Gaming, &self.installed_ids)
                            .into_iter()
                            .filter(filter_match)
                            .take(4)
                            .collect();
                    let essentials: Vec<PackageEntry> =
                        curated_packages(CuratedCategory::Essentials, &self.installed_ids)
                            .into_iter()
                            .filter(filter_match)
                            .take(4)
                            .collect();

                    let spot = self.render_spotlight_row(
                        spotlight_banners(),
                        narrow_content,
                        is_dark,
                        &t,
                        cx,
                    );
                    let feat_grid = self.render_fluid_card_grid(
                        "exp-feat",
                        featured,
                        grid_cols,
                        is_dark,
                        card_bg,
                        card_hover,
                        &t,
                        cx,
                    );
                    let pop_grid = if popular.is_empty() {
                        None
                    } else {
                        Some(self.render_fluid_card_grid(
                            "exp-pop",
                            popular,
                            grid_cols,
                            is_dark,
                            card_bg,
                            card_hover,
                            &t,
                            cx,
                        ))
                    };
                    let game_grid = self.render_fluid_card_grid(
                        "exp-gam",
                        gaming,
                        grid_cols,
                        is_dark,
                        card_bg,
                        card_hover,
                        &t,
                        cx,
                    );
                    let ess_grid = self.render_fluid_card_grid(
                        "exp-ess",
                        essentials,
                        grid_cols,
                        is_dark,
                        card_bg,
                        card_hover,
                        &t,
                        cx,
                    );

                    div()
                        .flex_shrink_0()
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap(px(20.0))
                        .child(spot)
                        .child(
                            div()
                                .flex_shrink_0()
                                .w_full()
                                .flex()
                                .flex_col()
                                .gap(px(10.0))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .child(
                                            div()
                                                .text_size(px(13.5))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .child("Featured Apps"),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(11.0))
                                                .text_color(hsla(t.text.muted))
                                                .child("Arch · AUR · Flathub"),
                                        ),
                                )
                                .child(feat_grid),
                        )
                        .when_some(pop_grid, |d, grid| {
                            d.child(
                                div()
                                    .flex_shrink_0()
                                    .w_full()
                                    .flex()
                                    .flex_col()
                                    .gap(px(10.0))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .child(
                                                div()
                                                    .text_size(px(13.5))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .child("Popular on Flathub"),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(11.0))
                                                    .text_color(hsla(t.text.muted))
                                                    .child("Live feed"),
                                            ),
                                    )
                                    .child(grid),
                            )
                        })
                        .child(
                            div()
                                .flex_shrink_0()
                                .w_full()
                                .flex()
                                .flex_col()
                                .gap(px(10.0))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .child(
                                            div()
                                                .text_size(px(13.5))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .child("Gaming & RTX"),
                                        )
                                        .child(
                                            div()
                                                .id("exp-all-gam")
                                                .text_size(px(11.5))
                                                .text_color(hsla(t.text.muted))
                                                .cursor_pointer()
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(|v, _, _, cx| {
                                                        v.section = NavSection::Category(
                                                            CuratedCategory::Gaming,
                                                        );
                                                        cx.notify();
                                                    }),
                                                )
                                                .child("See all"),
                                        ),
                                )
                                .child(game_grid),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .w_full()
                                .flex()
                                .flex_col()
                                .gap(px(10.0))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .child(
                                            div()
                                                .text_size(px(13.5))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .child("Essential System Tools"),
                                        )
                                        .child(
                                            div()
                                                .id("exp-all-ess")
                                                .text_size(px(11.5))
                                                .text_color(hsla(t.text.muted))
                                                .cursor_pointer()
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(|v, _, _, cx| {
                                                        v.section = NavSection::Category(
                                                            CuratedCategory::Essentials,
                                                        );
                                                        cx.notify();
                                                    }),
                                                )
                                                .child("See all"),
                                        ),
                                )
                                .child(ess_grid),
                        )
                        .into_any_element()
                }
                NavSection::Category(cat) => {
                    let list: Vec<PackageEntry> = curated_packages(cat, &self.installed_ids)
                        .into_iter()
                        .filter(filter_match)
                        .collect();
                    let grid = self.render_fluid_card_grid(
                        "cat-card",
                        list,
                        grid_cols,
                        is_dark,
                        card_bg,
                        card_hover,
                        &t,
                        cx,
                    );
                    div()
                        .flex_shrink_0()
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap(px(12.0))
                        .child(
                            div()
                                .text_size(px(16.0))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(cat.label()),
                        )
                        .child(grid)
                        .into_any_element()
                }
                NavSection::Search => {
                    if self.search_results.is_empty() {
                        div()
                            .flex_shrink_0()
                            .w_full()
                            .p(px(36.0))
                            .rounded(px(14.0))
                            .bg(hsla(card_bg))
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                Icon::new(IconName::Search)
                                    .size(20.0)
                                    .color(t.text.muted),
                            )
                            .child(
                                div()
                                    .text_size(px(13.0))
                                    .text_color(hsla(t.text.secondary))
                                    .child(if self.loading_search {
                                        "Searching Arch repos, AUR & Flathub…"
                                    } else {
                                        "No matching packages found"
                                    }),
                            )
                            .into_any_element()
                    } else {
                        let list: Vec<PackageEntry> = self
                            .search_results
                            .iter()
                            .filter(|p| filter_match(p))
                            .cloned()
                            .collect();
                        let grid = self.render_fluid_card_grid(
                            "sr-card",
                            list,
                            grid_cols,
                            is_dark,
                            card_bg,
                            card_hover,
                            &t,
                            cx,
                        );
                        div()
                            .flex_shrink_0()
                            .w_full()
                            .flex()
                            .flex_col()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .text_size(px(13.0))
                                    .text_color(hsla(t.text.secondary))
                                    .child(format!("Results for \"{}\"", self.query.trim())),
                            )
                            .child(grid)
                            .into_any_element()
                    }
                }
                NavSection::Installed => {
                    let q_low = self.query.trim().to_ascii_lowercase();
                    let list: Vec<PackageEntry> = self
                        .installed
                        .iter()
                        .filter(|p| {
                            filter_match(p)
                                && (q_low.is_empty()
                                    || p.name.to_ascii_lowercase().contains(&q_low)
                                    || p.id.to_ascii_lowercase().contains(&q_low))
                        })
                        .take(80)
                        .cloned()
                        .collect();
                    if list.is_empty() {
                        div()
                            .flex_shrink_0()
                            .w_full()
                            .p(px(32.0))
                            .rounded(px(14.0))
                            .bg(hsla(card_bg))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(12.5))
                            .text_color(hsla(t.text.muted))
                            .child(if self.loading_installed {
                                "Reading installed Arch & Flatpak packages…"
                            } else {
                                "No matching installed packages"
                            })
                            .into_any_element()
                    } else {
                        let grid = self.render_fluid_card_grid(
                            "inst-card",
                            list,
                            grid_cols,
                            is_dark,
                            card_bg,
                            card_hover,
                            &t,
                            cx,
                        );
                        div()
                            .flex_shrink_0()
                            .w_full()
                            .flex()
                            .flex_col()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .text_size(px(13.0))
                                    .text_color(hsla(t.text.secondary))
                                    .child(format!("{installed_count} explicitly installed packages")),
                            )
                            .child(grid)
                            .into_any_element()
                    }
                }
                NavSection::Updates => {
                    let list: Vec<PackageEntry> = self
                        .updates
                        .iter()
                        .filter(|p| filter_match(p))
                        .cloned()
                        .collect();
                    if list.is_empty() {
                        div()
                            .flex_shrink_0()
                            .w_full()
                            .p(px(40.0))
                            .rounded(px(14.0))
                            .bg(hsla(card_bg))
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                Icon::new(IconName::Check)
                                    .size(22.0)
                                    .color(t.status.success),
                            )
                            .child(
                                div()
                                    .text_size(px(14.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(if self.loading_updates {
                                        "Checking Arch, AUR & Flathub updates…"
                                    } else {
                                        "Everything is up to date"
                                    }),
                            )
                            .into_any_element()
                    } else {
                        div()
                            .flex_shrink_0()
                            .w_full()
                            .flex()
                            .flex_col()
                            .gap(px(6.0))
                            .children(list.into_iter().enumerate().map(|(i, pkg)| {
                                let p_open = pkg.clone();
                                let new_v = pkg
                                    .new_version
                                    .clone()
                                    .unwrap_or_else(|| "latest".into());
                                div()
                                    .id(("upd-row", i as u64))
                                    .w_full()
                                    .px(px(14.0))
                                    .py(px(11.0))
                                    .rounded(px(10.0))
                                    .bg(hsla(card_bg))
                                    .hover(move |s| s.bg(hsla(card_hover)))
                                    .cursor_pointer()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |v, _, _, cx| {
                                            v.open_detail(p_open.clone(), cx);
                                        }),
                                    )
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(10.0))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(8.0))
                                            .child(
                                                div()
                                                    .text_size(px(13.0))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .child(pkg.name),
                                            )
                                            .child(source_badge(pkg.source)),
                                    )
                                    .child(
                                        div()
                                            .font_family(t.font_mono.clone())
                                            .text_size(px(11.5))
                                            .text_color(hsla(t.text.secondary))
                                            .child(format!("{} → {new_v}", pkg.version)),
                                    )
                            }))
                            .into_any_element()
                    }
                }
            }
        };

        let primary_nav = [
            (NavSection::Explore, IconName::Sparkles, "Explore", None),
            (
                NavSection::Installed,
                IconName::Package,
                "Installed",
                (installed_count > 0).then_some(installed_count),
            ),
            (
                NavSection::Updates,
                IconName::Download,
                "Updates",
                (updates_count > 0).then_some(updates_count),
            ),
        ];

        div()
            .id("daly-pkg-root")
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::on_key_down))
            .size_full()
            .bg(hsla(flat_surface_bg_themed(&t)))
            .when(client_rounded, |d| {
                d.rounded(px(win_radius))
                    .overflow_hidden()
                    .when(win_border > 0.0, |d| {
                        d.border(px(win_border))
                            .border_color(hsla(app_window_border_color(win_active, &t)))
                    })
            })
            .font_family(t.font_ui.clone())
            .text_color(hsla(t.text.primary))
            .flex()
            // 1. COSMIC-style Left Sidebar (Primary views + Categories + Sources)
            .child(
                div()
                    .w(px(if compact { 56.0 } else { 212.0 }))
                    .h_full()
                    .flex_shrink_0()
                    .bg(hsla(flat_header_bg(is_dark)))
                    .when(client_rounded && inner_radius > 0.0, |d| {
                        d.rounded_l(px(inner_radius))
                    })
                    .p(px(if compact { 8.0 } else { 12.0 }))
                    .flex()
                    .flex_col()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .when(!compact, |d| {
                                d.child(
                                    div()
                                        .px(px(10.0))
                                        .pt(px(4.0))
                                        .pb(px(12.0))
                                        .flex()
                                        .items_center()
                                        .gap(px(8.0))
                                        .child(
                                            Icon::new(IconName::Package)
                                                .size(16.0)
                                                .color(t.accent.default),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(14.5))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .child("DalyPkg"),
                                        ),
                                )
                            })
                            .children(primary_nav.into_iter().map(|(sec, ico, lbl, count)| {
                                let active =
                                    self.selected_pkg.is_none() && self.section == sec;
                                div()
                                    .id(gpui::ElementId::Name(format!("pkg-nav-{lbl}").into()))
                                    .w_full()
                                    .h(px(33.0))
                                    .px(px(if compact { 0.0 } else { 10.0 }))
                                    .rounded(px(8.0))
                                    .bg(hsla(if active {
                                        pill_bg
                                    } else {
                                        ColorRgba::new(0.0, 0.0, 0.0, 0.0)
                                    }))
                                    .hover(move |s| s.bg(hsla(hover)))
                                    .cursor_pointer()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |v, _, _, cx| {
                                            v.section = sec;
                                            v.selected_pkg = None;
                                            v.search_focused = false;
                                            cx.notify();
                                        }),
                                    )
                                    .flex()
                                    .items_center()
                                    .when(compact, |d| d.justify_center())
                                    .when(!compact, |d| d.justify_between())
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(9.0))
                                            .child(Icon::new(ico).size(14.5).color(if active {
                                                t.text.primary
                                            } else {
                                                t.text.secondary
                                            }))
                                            .when(!compact, |d| {
                                                d.child(
                                                    div()
                                                        .text_size(px(12.5))
                                                        .font_weight(if active {
                                                            FontWeight::MEDIUM
                                                        } else {
                                                            FontWeight::NORMAL
                                                        })
                                                        .text_color(hsla(if active {
                                                            t.text.primary
                                                        } else {
                                                            t.text.secondary
                                                        }))
                                                        .child(lbl),
                                                )
                                            }),
                                    )
                                    .when(!compact && count.is_some(), |d| {
                                        let n = count.unwrap();
                                        d.child(if sec == NavSection::Updates {
                                            Badge::new(format!("{n}"), BadgeTone::Accent)
                                                .into_any_element()
                                        } else {
                                            div()
                                                .font_family(t.font_mono.clone())
                                                .text_size(px(10.5))
                                                .text_color(hsla(t.text.muted))
                                                .child(format!("{n}"))
                                                .into_any_element()
                                        })
                                    })
                            }))
                            // Quiet Categories Group (COSMIC Store / macOS App Store pattern)
                            .when(!compact, |d| {
                                d.child(
                                    div()
                                        .px(px(10.0))
                                        .pt(px(16.0))
                                        .pb(px(5.0))
                                        .text_size(px(10.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(hsla(t.text.muted))
                                        .child("CATEGORIES"),
                                )
                            })
                            .children(CuratedCategory::ALL.into_iter().map(|cat| {
                                let target = NavSection::Category(cat);
                                let active =
                                    self.selected_pkg.is_none() && self.section == target;
                                div()
                                    .id(gpui::ElementId::Name(
                                        format!("pkg-cat-{}", cat.label()).into(),
                                    ))
                                    .w_full()
                                    .h(px(31.0))
                                    .px(px(if compact { 0.0 } else { 10.0 }))
                                    .rounded(px(8.0))
                                    .bg(hsla(if active {
                                        pill_bg
                                    } else {
                                        ColorRgba::new(0.0, 0.0, 0.0, 0.0)
                                    }))
                                    .hover(move |s| s.bg(hsla(hover)))
                                    .cursor_pointer()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |v, _, _, cx| {
                                            v.section = target;
                                            v.selected_pkg = None;
                                            v.search_focused = false;
                                            cx.notify();
                                        }),
                                    )
                                    .flex()
                                    .items_center()
                                    .when(compact, |d| d.justify_center())
                                    .gap(px(9.0))
                                    .child(Icon::new(category_icon(cat)).size(13.5).color(
                                        if active {
                                            t.text.primary
                                        } else {
                                            t.text.muted
                                        },
                                    ))
                                    .when(!compact, |d| {
                                        d.child(
                                            div()
                                                .truncate()
                                                .text_size(px(12.5))
                                                .font_weight(if active {
                                                    FontWeight::MEDIUM
                                                } else {
                                                    FontWeight::NORMAL
                                                })
                                                .text_color(hsla(if active {
                                                    t.text.primary
                                                } else {
                                                    t.text.secondary
                                                }))
                                                .child(cat.label()),
                                        )
                                    })
                            })),
                    )
                    // Quiet Backends Health Strip
                    .when(!compact, |d| {
                        let aur_lbl = self
                            .backends
                            .aur_helper
                            .clone()
                            .unwrap_or_else(|| "AUR API".into());
                        let sources = [
                            ("Arch", self.backends.has_pacman),
                            (aur_lbl.as_str(), true),
                            ("Flatpak", self.backends.has_flatpak),
                        ];
                        d.child(
                            div()
                                .px(px(10.0))
                                .pt(px(8.0))
                                .flex()
                                .flex_wrap()
                                .gap(px(8.0))
                                .children(sources.into_iter().map(|(lbl, ok)| {
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(4.5))
                                        .child(
                                            div()
                                                .w(px(5.5))
                                                .h(px(5.5))
                                                .rounded_full()
                                                .bg(hsla(if ok {
                                                    t.status.success
                                                } else {
                                                    t.text.muted
                                                })),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(10.5))
                                                .text_color(hsla(if ok {
                                                    t.text.secondary
                                                } else {
                                                    t.text.muted
                                                }))
                                                .child(lbl.to_string()),
                                        )
                                })),
                        )
                    }),
            )
            // 2. Main Content Column (Persistent Top Search Bar + Fluid Scrollable Canvas + Status Footer)
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    // Persistent Global Header Bar
                    .child(
                        div()
                            .w_full()
                            .h(px(56.0))
                            .px(px(20.0))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(12.0))
                            .child(if self.selected_pkg.is_some() {
                                div()
                                    .id("pkg-back-btn")
                                    .h(px(30.0))
                                    .px(px(10.0))
                                    .rounded(px(8.0))
                                    .bg(hsla(pill_bg))
                                    .hover(move |s| s.bg(hsla(hover)))
                                    .cursor_pointer()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|v, _, _, cx| {
                                            v.selected_pkg = None;
                                            v.selected_details = None;
                                            cx.notify();
                                        }),
                                    )
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(
                                        Icon::new(IconName::ChevronLeft)
                                            .size(14.0)
                                            .color(t.text.primary),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.5))
                                            .font_weight(FontWeight::MEDIUM)
                                            .child(self.section.title()),
                                    )
                                    .into_any_element()
                            } else {
                                div()
                                    .id("pkg-global-search")
                                    .flex_1()
                                    .max_w(px(420.0))
                                    .cursor_text()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|v, _, _, cx| {
                                            v.search_focused = true;
                                            cx.notify();
                                        }),
                                    )
                                    .child(
                                        SearchField::new(
                                            "pkg-search-field",
                                            self.query.clone(),
                                            "Search Arch, AUR & Flathub…  (/)",
                                        )
                                        .focused(self.search_focused)
                                        .on_clear(cx.listener(|v, _, _, cx| {
                                            v.query.clear();
                                            v.search_results.clear();
                                            if v.section == NavSection::Search {
                                                v.section = v.prev_section;
                                            }
                                            cx.notify();
                                        })),
                                    )
                                    .into_any_element()
                            })
                            // Right: Compact Source Filter Pills + Action CTA
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .flex_shrink_0()
                                    .when(self.selected_pkg.is_none(), |d| {
                                        let filters: &[(&str, Option<PackageSource>)] = &[
                                            ("All", None),
                                            ("Arch", Some(PackageSource::ArchOfficial)),
                                            ("AUR", Some(PackageSource::Aur)),
                                            ("Flatpak", Some(PackageSource::Flatpak)),
                                        ];
                                        d.child(
                                            div()
                                                .p(px(2.5))
                                                .rounded(px(8.0))
                                                .bg(hsla(card_bg))
                                                .flex()
                                                .items_center()
                                                .gap(px(2.0))
                                                .children(filters.iter().map(|(lbl, src)| {
                                                    let on = self.source_filter == *src;
                                                    let s_val = *src;
                                                    div()
                                                        .id(gpui::ElementId::Name(
                                                            format!("pkg-src-{lbl}").into(),
                                                        ))
                                                        .h(px(24.0))
                                                        .px(px(9.0))
                                                        .rounded(px(6.0))
                                                        .bg(hsla(if on {
                                                            active_pill_bg
                                                        } else {
                                                            ColorRgba::new(0.0, 0.0, 0.0, 0.0)
                                                        }))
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
                                                                v.source_filter = s_val;
                                                                if v.section == NavSection::Search
                                                                    && !v.query.trim().is_empty()
                                                                {
                                                                    v.run_search(cx);
                                                                } else {
                                                                    cx.notify();
                                                                }
                                                            }),
                                                        )
                                                        .child(*lbl)
                                                })),
                                        )
                                    })
                                    .when(
                                        self.section == NavSection::Updates
                                            && self.selected_pkg.is_none(),
                                        |d| {
                                            d.child(
                                                Button::new("pkg-upd-all", "Update All")
                                                    .variant(ButtonVariant::Primary)
                                                    .size(ButtonSize::Sm)
                                                    .on_click(cx.listener(|v, _, _, cx| {
                                                        v.trigger_update_all(cx);
                                                    })),
                                            )
                                        },
                                    )
                                    .child(
                                        div()
                                            .id("pkg-ref-ico")
                                            .w(px(28.0))
                                            .h(px(28.0))
                                            .rounded(px(7.0))
                                            .hover(move |s| s.bg(hsla(hover)))
                                            .cursor_pointer()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|v, _, _, cx| {
                                                    v.refresh_installed(cx);
                                                    v.refresh_updates(cx);
                                                }),
                                            )
                                            .child(
                                                Icon::new(IconName::RotateCw)
                                                    .size(13.5)
                                                    .color(t.text.secondary),
                                            ),
                                    ),
                            ),
                    )
                    // Scrollable Main Body
                    .child(
                        div()
                            .id("pkg-main-scroll")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .px(px(20.0))
                            .pb(px(20.0))
                            .flex()
                            .flex_col()
                            .child(main_body),
                    )
                    // Collapsible In-App Live Output Drawer (zero external terminals)
                    .when(self.show_log_drawer, |d| {
                        let tail: Vec<String> = self
                            .job_logs
                            .iter()
                            .rev()
                            .take(40)
                            .rev()
                            .cloned()
                            .collect();
                        let full_log = self.job_logs.join("\n");
                        d.child(
                            div()
                                .w_full()
                                .h(px(154.0))
                                .flex_shrink_0()
                                .bg(hsla(flat_header_bg(is_dark)))
                                .px(px(20.0))
                                .py(px(10.0))
                                .flex()
                                .flex_col()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .w_full()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .child(
                                            div()
                                                .text_size(px(11.0))
                                                .font_weight(FontWeight::SEMIBOLD)
                                                .text_color(hsla(t.text.secondary))
                                                .child("Activity Output"),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(px(6.0))
                                                .child(
                                                    Button::new("pkg-log-copy", "Copy")
                                                        .variant(ButtonVariant::Ghost)
                                                        .size(ButtonSize::Sm)
                                                        .on_click(cx.listener(
                                                            move |v, _, _, cx| {
                                                                let _ =
                                                                    copy_to_clipboard(&full_log);
                                                                v.status_note = Some(
                                                                    "Log copied to clipboard"
                                                                        .into(),
                                                                );
                                                                v.status_ok = Some(true);
                                                                cx.notify();
                                                            },
                                                        )),
                                                )
                                                .child(
                                                    Button::new("pkg-log-close", "Hide")
                                                        .variant(ButtonVariant::Ghost)
                                                        .size(ButtonSize::Sm)
                                                        .on_click(cx.listener(|v, _, _, cx| {
                                                            v.show_log_drawer = false;
                                                            cx.notify();
                                                        })),
                                                ),
                                        ),
                                )
                                .child(
                                    div()
                                        .id("pkg-log-scroll")
                                        .flex_1()
                                        .min_h_0()
                                        .overflow_y_scroll()
                                        .flex()
                                        .flex_col()
                                        .gap(px(2.0))
                                        .children(tail.into_iter().map(|line| {
                                            div()
                                                .flex_shrink_0()
                                                .font_family(t.font_mono.clone())
                                                .text_size(px(10.5))
                                                .text_color(hsla(t.text.secondary))
                                                .child(line)
                                        })),
                                ),
                        )
                    })
                    // Quiet COSMIC-style In-App Activity Footer
                    .child(
                        div()
                            .w_full()
                            .h(px(36.0))
                            .px(px(20.0))
                            .bg(hsla(flat_footer_bg(is_dark)))
                            .when(client_rounded && inner_radius > 0.0, |d| {
                                d.rounded_br(px(inner_radius))
                            })
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(12.0))
                            .child(if let Some(ref job) = self.active_job {
                                let pct = (job.progress * 100.0).round() as u32;
                                let q_len = self.job_queue.len();
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .items_center()
                                    .gap(px(10.0))
                                    .child(
                                        div()
                                            .w(px(6.0))
                                            .h(px(6.0))
                                            .rounded_full()
                                            .flex_shrink_0()
                                            .bg(hsla(t.accent.default)),
                                    )
                                    .child(
                                        div()
                                            .truncate()
                                            .text_size(px(11.5))
                                            .text_color(hsla(t.text.primary))
                                            .child(format!(
                                                "{} · {}",
                                                job.pkg_name, job.stage
                                            )),
                                    )
                                    .child(
                                        div()
                                            .w(px(96.0))
                                            .h(px(4.0))
                                            .rounded_full()
                                            .flex_shrink_0()
                                            .bg(hsla(pill_bg))
                                            .overflow_hidden()
                                            .child(
                                                div()
                                                    .h_full()
                                                    .w(gpui::relative(
                                                        job.progress.clamp(0.05, 1.0),
                                                    ))
                                                    .rounded_full()
                                                    .bg(hsla(t.accent.default)),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .font_family(t.font_mono.clone())
                                            .text_size(px(10.5))
                                            .text_color(hsla(t.text.muted))
                                            .flex_shrink_0()
                                            .child(if q_len > 0 {
                                                format!("{pct}% · +{q_len} queued")
                                            } else {
                                                format!("{pct}%")
                                            }),
                                    )
                                    .into_any_element()
                            } else {
                                let note_col = match self.status_ok {
                                    Some(true) => t.status.success,
                                    Some(false) => t.status.danger,
                                    None if self.status_note.is_some() => t.accent.default,
                                    None => t.text.muted,
                                };
                                div()
                                    .truncate()
                                    .text_size(px(11.0))
                                    .text_color(hsla(note_col))
                                    .child(self.status_note.clone().unwrap_or_else(|| {
                                        if self.loading_search {
                                            "Searching repositories…".into()
                                        } else {
                                            "Click any package for details, dependencies & in-app install".into()
                                        }
                                    }))
                                    .into_any_element()
                            })
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .flex_shrink_0()
                                    .when(!self.job_logs.is_empty(), |d| {
                                        d.child(
                                            div()
                                                .id("pkg-toggle-log")
                                                .h(px(22.0))
                                                .px(px(8.0))
                                                .rounded(px(6.0))
                                                .bg(hsla(pill_bg))
                                                .hover(move |s| s.bg(hsla(hover)))
                                                .cursor_pointer()
                                                .flex()
                                                .items_center()
                                                .text_size(px(10.5))
                                                .text_color(hsla(t.text.secondary))
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(|v, _, _, cx| {
                                                        v.show_log_drawer = !v.show_log_drawer;
                                                        cx.notify();
                                                    }),
                                                )
                                                .child(if self.show_log_drawer {
                                                    "Hide Log"
                                                } else {
                                                    "Log"
                                                }),
                                        )
                                    })
                                    .when(self.active_job.is_some(), |d| {
                                        d.child(
                                            div()
                                                .id("pkg-cancel-footer")
                                                .h(px(22.0))
                                                .px(px(8.0))
                                                .rounded(px(6.0))
                                                .bg(hsla(t.status.danger.with_alpha(0.14)))
                                                .cursor_pointer()
                                                .flex()
                                                .items_center()
                                                .text_size(px(10.5))
                                                .text_color(hsla(t.status.danger))
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(|v, _, _, cx| {
                                                        if let Some(job) = &v.active_job {
                                                            job.cancel.cancel();
                                                        }
                                                        cx.notify();
                                                    }),
                                                )
                                                .child("Cancel"),
                                        )
                                    })
                                    .when(self.active_job.is_none() && self.selected_pkg.is_some(), |d| {
                                        d.child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(px(4.0))
                                                .child(Kbd::new("Esc"))
                                                .child(
                                                    div()
                                                        .text_size(px(10.5))
                                                        .text_color(hsla(t.text.muted))
                                                        .child("Back"),
                                                ),
                                        )
                                    })
                                    .when(self.active_job.is_none() && self.selected_pkg.is_none(), |d| {
                                        d.child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(px(4.0))
                                                .child(Kbd::new("/"))
                                                .child(
                                                    div()
                                                        .text_size(px(10.5))
                                                        .text_color(hsla(t.text.muted))
                                                        .child("Search"),
                                                ),
                                        )
                                    })
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(4.0))
                                            .child(Kbd::new("R"))
                                            .child(
                                                div()
                                                    .text_size(px(10.5))
                                                    .text_color(hsla(t.text.muted))
                                                    .child("Refresh"),
                                            ),
                                    ),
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

    let args: Vec<String> = std::env::args().collect();
    let initial_detail = args
        .iter()
        .position(|a| a == "--detail")
        .and_then(|i| args.get(i + 1).cloned());
    let initial_search = args
        .iter()
        .position(|a| a == "--search")
        .and_then(|i| args.get(i + 1).cloned());

    let cfg = ConfigStore::new()
        .and_then(|s| s.load_or_create())
        .unwrap_or_default();

    gpui_platform::application()
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(move |cx: &mut App| {
            set_theme(cx, ThemeTokens::from_config(&cfg.appearance, &cfg.effects));
            let spec = ShellSurfaceSpec::desktop_window(
                "dalyshell-pkg",
                "DalyPkg",
                1040.0,
                660.0,
            );
            let cfg_clone = cfg.clone();
            spawn_window(cx, spec, move |window, cx| {
                cx.new(|cx| PkgView::new(window, cx, cfg_clone, initial_detail, initial_search))
            });
            cx.activate(true);
        });
}
