mod dock;

use daly_config::{
    ConfigStore, DalyConfig, PaletteSyncMode, ThemeMode, WallpaperFitMode, WallpaperTransition,
};
use daly_hyprland::HyprlandConfigGenerator;
use daly_ipc::{IpcEvent, IpcRequest, ShellSnapshot, ShellSurface};
use daly_system::{
    OnlineWallpaper, apply_wallpaper, download_wallpaper, expand_tilde, scan_wallpaper_folders,
    search_wallhaven,
};
use daly_theme::{
    ColorRgba, ThemeTokens, WallpaperPalette, extract_wallpaper_palette,
    generate_bundled_wallpapers,
};
use daly_wayland::{ShellSurfaceSpec, spawn_window};
use daly_widgets::icons::{Icon, IconName};
use daly_widgets::ipc_bridge::{BridgeMsg, CoreIpcBridge};
use daly_widgets::{
    Badge, BadgeTone, Button, ButtonSize, ButtonVariant, SearchField, SectionHeader,
    SegmentedControl, SettingRow, SettingsGroup, Slider, Toggle, app_window_border_color,
    flat_footer_bg, flat_surface_bg, format_wallpaper_title, hsla, is_slider_dragging,
    needs_client_window_rounding, overlay_top_inset, set_theme, theme,
};
use dock::PaperDockView;
use gpui::prelude::FluentBuilder;
use gpui::{
    App, AppContext, Context, FocusHandle, Focusable, FontWeight, InteractiveElement, IntoElement,
    KeyDownEvent, MouseButton, ObjectFit, ParentElement, QuitMode, Render,
    StatefulInteractiveElement, Styled, StyledImage, Window, WindowHandle, div, img, px,
};
use std::path::PathBuf;
use tracing_subscriber::EnvFilter;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GalleryTab {
    Local,
    Online,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActiveInput {
    None,
    OnlineQuery,
    FolderPath,
}

struct PaperView {
    focus_handle: FocusHandle,
    snapshot: ShellSnapshot,
    connected_to_core: bool,
    bridge: CoreIpcBridge,
    tab: GalleryTab,
    local_wallpapers: Vec<PathBuf>,
    selected_local: Option<PathBuf>,
    selected_palette: Option<WallpaperPalette>,
    // Online Wallhaven search state
    online_query: String,
    online_results: Vec<OnlineWallpaper>,
    online_loading: bool,
    online_error: Option<String>,
    downloading_id: Option<String>,
    // Custom folder input
    folder_input: String,
    adding_folder: bool,
    active_input: ActiveInput,
    status_note: Option<String>,
    last_local_edit: Option<std::time::Instant>,
    saw_wayland_focus: bool,
    from_standby: bool,
}

impl Focusable for PaperView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl PaperView {
    fn new(
        window: &mut Window,
        cx: &mut Context<Self>,
        cfg: DalyConfig,
        from_standby: bool,
    ) -> Self {
        cx.observe_window_activation(window, |view, _, cx| {
            view.saw_wayland_focus = true;
            cx.notify();
        })
        .detach();

        let default_dir = ConfigStore::new()
            .map(|s| s.default_wallpapers_dir())
            .unwrap_or_else(|_| expand_tilde("~/Pictures/Wallpapers"));
        let bundled_dir = default_dir.join("DalyShell");

        let mut folders = cfg.wallpaper.folder_paths.clone();
        if folders.is_empty() {
            folders.push("~/Pictures/Wallpapers".into());
        }
        let local_wallpapers = scan_wallpaper_folders(&folders);
        let selected_local = cfg
            .wallpaper
            .current_path
            .as_deref()
            .map(expand_tilde)
            .filter(|p| p.exists())
            .or_else(|| local_wallpapers.first().cloned());

        let selected_palette = selected_local
            .as_deref()
            .and_then(extract_wallpaper_palette);

        // Generate bundled minimalist wallpapers on a background thread so window opens instantaneously
        let folders_bg = folders.clone();
        cx.spawn(async move |this, cx| {
            let (walls, first_pal) = cx
                .background_executor()
                .spawn(async move {
                    let _ = generate_bundled_wallpapers(&bundled_dir);
                    let walls = scan_wallpaper_folders(&folders_bg);
                    let pal = walls.first().and_then(|p| extract_wallpaper_palette(p));
                    (walls, pal)
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                v.local_wallpapers = walls;
                if v.selected_local.is_none() {
                    v.selected_local = v.local_wallpapers.first().cloned();
                    v.selected_palette = first_pal;
                }
                cx.notify();
            });
        })
        .detach();

        let snapshot = ShellSnapshot::with_config(cfg);
        let (bridge, mut rx) = CoreIpcBridge::connect();

        cx.spawn(async move |this, cx| {
            while let Some(msg) = std::future::poll_fn(|w| rx.poll_recv(w)).await {
                let _ = this.update(cx, |view, cx| {
                    let protect = is_slider_dragging(cx)
                        || view
                            .last_local_edit
                            .is_some_and(|t| t.elapsed() < std::time::Duration::from_millis(800));
                    match msg {
                        BridgeMsg::Connected(snap) => {
                            view.connected_to_core = true;
                            let saved = view.snapshot.config.clone();
                            view.snapshot = *snap;
                            if protect {
                                view.snapshot.config = saved;
                            }
                        }
                        BridgeMsg::Disconnected => view.connected_to_core = false,
                        BridgeMsg::Event(IpcEvent::StateUpdated { snapshot }) => {
                            let saved = view.snapshot.config.clone();
                            view.snapshot = *snapshot;
                            if protect {
                                view.snapshot.config = saved;
                            }
                        }
                        BridgeMsg::Event(IpcEvent::ConfigUpdated { config }) if !protect => {
                            view.snapshot.config = *config;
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

        Self {
            focus_handle: cx.focus_handle(),
            snapshot,
            connected_to_core: false,
            bridge,
            tab: GalleryTab::Local,
            local_wallpapers,
            selected_local,
            selected_palette,
            online_query: "minimalism dark".into(),
            online_results: Vec::new(),
            online_loading: false,
            online_error: None,
            downloading_id: None,
            folder_input: String::new(),
            adding_folder: false,
            active_input: ActiveInput::None,
            status_note: None,
            last_local_edit: None,
            saw_wayland_focus: false,
            from_standby,
        }
    }

    fn collapse_to_dock(&mut self, cx: &mut Context<Self>) {
        if self.from_standby && self.connected_to_core {
            self.bridge.send(IpcRequest::ToggleSurface {
                surface: ShellSurface::Paper,
            });
        } else {
            let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("daly-paper"));
            let _ = std::process::Command::new(exe)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn();
        }
        cx.quit();
    }

    fn step_local_selection(&mut self, delta: isize, cx: &mut Context<Self>) {
        if self.local_wallpapers.is_empty() {
            return;
        }
        let len = self.local_wallpapers.len();
        let cur_idx = self
            .selected_local
            .as_ref()
            .and_then(|sel| self.local_wallpapers.iter().position(|p| p == sel))
            .unwrap_or(0);
        let next = ((cur_idx as isize + delta).rem_euclid(len as isize)) as usize;
        if let Some(path) = self.local_wallpapers.get(next).cloned() {
            self.select_wallpaper(path, cx);
        }
    }

    fn rescan_local(&mut self, cx: &mut Context<Self>) {
        let folders = &self.snapshot.config.wallpaper.folder_paths;
        self.local_wallpapers = scan_wallpaper_folders(folders);
        if self.selected_local.is_none() {
            self.selected_local = self.local_wallpapers.first().cloned();
            self.selected_palette = self
                .selected_local
                .as_deref()
                .and_then(extract_wallpaper_palette);
        }
        self.status_note = Some(format!("{} wallpapers", self.local_wallpapers.len()));
        cx.notify();
    }

    fn select_wallpaper(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.selected_local = Some(path.clone());
        cx.notify();
        cx.spawn(async move |this, cx| {
            let pal = cx
                .background_executor()
                .spawn(async move {
                    if daly_system::is_video_wallpaper(&path) {
                        None
                    } else {
                        extract_wallpaper_palette(&path)
                    }
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                v.selected_palette = pal;
                cx.notify();
            });
        })
        .detach();
    }

    fn commit_config(&mut self, note: impl Into<String>, cx: &mut Context<Self>) {
        self.last_local_edit = Some(std::time::Instant::now());
        set_theme(
            cx,
            ThemeTokens::from_config(
                &self.snapshot.config.appearance,
                &self.snapshot.config.effects,
            ),
        );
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
        self.status_note = Some(note.into());
        cx.notify();
    }

    fn apply_selected(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.selected_local.clone() else {
            return;
        };
        let pal = if daly_system::is_video_wallpaper(&path) {
            None
        } else {
            self.selected_palette
                .clone()
                .or_else(|| extract_wallpaper_palette(&path))
        };
        self.selected_palette = pal.clone();

        self.snapshot.config.wallpaper.current_path = Some(path.to_string_lossy().to_string());
        self.snapshot.config.wallpaper.active_is_light = pal
            .as_ref()
            .map(|p| p.suggested_mode == ThemeMode::Light)
            .unwrap_or(false);
        if let Some(p) = &pal {
            self.snapshot.config.wallpaper.extracted_palette = p.swatches.clone();
            if self.snapshot.config.wallpaper.dynamic_theme_sync {
                let (accent, mode) = p.resolve_theme_update(
                    self.snapshot.config.wallpaper.palette_mode,
                    self.snapshot.config.appearance.theme_mode,
                );
                self.snapshot.config.appearance.accent = accent;
                self.snapshot.config.appearance.theme_mode = mode;
            }
        }

        let fit = self.snapshot.config.wallpaper.fit_mode;
        let trans = self.snapshot.config.wallpaper.transition;
        let ms = self.snapshot.config.wallpaper.transition_ms;
        self.commit_config("Applying wallpaper…", cx);

        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { apply_wallpaper(&path, fit, trans, ms) })
                .await;
            let _ = this.update(cx, |v, cx| {
                v.status_note = Some(match res {
                    Ok(msg) => format!("{msg} · Theme synced"),
                    Err(err) => err,
                });
                cx.notify();
            });
        })
        .detach();
    }

    fn run_online_search(&mut self, query: String, cx: &mut Context<Self>) {
        self.online_query = query.clone();
        self.online_loading = true;
        self.online_error = None;
        self.active_input = ActiveInput::None;
        cx.notify();

        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { search_wallhaven(&query, 1) })
                .await;
            let _ = this.update(cx, |v, cx| {
                v.online_loading = false;
                match res {
                    Ok(items) => {
                        v.online_results = items;
                        v.status_note = Some(format!("{} online results", v.online_results.len()));
                    }
                    Err(e) => {
                        v.online_error = Some(e);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn download_and_apply_online(&mut self, item: OnlineWallpaper, cx: &mut Context<Self>) {
        if self.downloading_id.is_some() {
            return;
        }
        self.downloading_id = Some(item.id.clone());
        self.status_note = Some(format!("Downloading {}…", item.id));
        cx.notify();

        let dest_dir = self
            .snapshot
            .config
            .wallpaper
            .folder_paths
            .first()
            .map(|p| expand_tilde(p))
            .unwrap_or_else(|| expand_tilde("~/Pictures/Wallpapers"));

        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { download_wallpaper(&item.full_url, &item.id, &dest_dir) })
                .await;
            let _ = this.update(cx, |v, cx| {
                v.downloading_id = None;
                match res {
                    Ok(saved) => {
                        if !v.local_wallpapers.contains(&saved) {
                            v.local_wallpapers.insert(0, saved.clone());
                        }
                        v.selected_local = Some(saved.clone());
                        v.selected_palette = extract_wallpaper_palette(&saved);
                        v.apply_selected(cx);
                    }
                    Err(e) => {
                        v.status_note = Some(e);
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    fn on_key_down(&mut self, ev: &KeyDownEvent, _window: &mut Window, cx: &mut Context<Self>) {
        let key = ev.keystroke.key.as_str();
        if key == "escape" {
            self.active_input = ActiveInput::None;
            self.adding_folder = false;
            cx.notify();
            return;
        }
        if self.active_input == ActiveInput::None && key == "/" && self.tab == GalleryTab::Online {
            self.active_input = ActiveInput::OnlineQuery;
            cx.notify();
            return;
        }
        if self.active_input == ActiveInput::None && self.tab == GalleryTab::Local {
            match key {
                "left" | "h" => {
                    self.step_local_selection(-1, cx);
                    return;
                }
                "right" | "l" => {
                    self.step_local_selection(1, cx);
                    return;
                }
                "enter" => {
                    self.apply_selected(cx);
                    return;
                }
                _ => {}
            }
        }
        let target = match self.active_input {
            ActiveInput::OnlineQuery => Some(&mut self.online_query),
            ActiveInput::FolderPath => Some(&mut self.folder_input),
            ActiveInput::None => None,
        };
        if let Some(buf) = target {
            match key {
                "backspace" => {
                    buf.pop();
                    cx.notify();
                }
                "space" => {
                    buf.push(' ');
                    cx.notify();
                }
                "enter" => match self.active_input {
                    ActiveInput::OnlineQuery => {
                        let q = self.online_query.clone();
                        self.run_online_search(q, cx);
                    }
                    ActiveInput::FolderPath => {
                        let f = self.folder_input.trim().to_string();
                        if !f.is_empty()
                            && !self.snapshot.config.wallpaper.folder_paths.contains(&f)
                        {
                            self.snapshot.config.wallpaper.folder_paths.push(f);
                            self.folder_input.clear();
                            self.adding_folder = false;
                            self.active_input = ActiveInput::None;
                            self.rescan_local(cx);
                            self.commit_config("Folder added", cx);
                        }
                    }
                    ActiveInput::None => {}
                },
                _ => {
                    if !ev.keystroke.modifiers.control
                        && !ev.keystroke.modifiers.platform
                        && let Some(ch) = &ev.keystroke.key_char
                        && !ch.chars().any(char::is_control)
                    {
                        buf.push_str(ch);
                        cx.notify();
                    }
                }
            }
        }
    }
}

impl Render for PaperView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.focus_handle.is_focused(window) {
            self.focus_handle.focus(window, cx);
        }

        let t = theme(cx);
        let is_dark = t.mode == ThemeMode::Dark;
        let top_inset = overlay_top_inset();
        let vw = f32::from(window.viewport_size().width);
        let stacked = vw < 840.0;
        let canvas_bg = flat_surface_bg(is_dark).with_alpha(1.0);
        let panel_bg = flat_footer_bg(is_dark).with_alpha(1.0);
        let pill_bg = if is_dark {
            ColorRgba::new(1.0, 1.0, 1.0, 0.055)
        } else {
            ColorRgba::new(0.0, 0.0, 0.0, 0.05)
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

        let wp_cfg = self.snapshot.config.wallpaper.clone();
        let selected_path = self.selected_local.clone();
        let active_path_str = wp_cfg.current_path.clone();

        let swatches: Vec<String> = self
            .selected_palette
            .as_ref()
            .map(|p| p.swatches.clone())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| wp_cfg.extracted_palette.clone());

        div()
            .id("daly-paper-root")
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
            // Top Header
            .child(
                div()
                    .w_full()
                    .pt(px(top_inset + 14.0))
                    .pb(px(12.0))
                    .px(px(22.0))
                    .bg(hsla(panel_bg))
                    .when(client_rounded && inner_radius > 0.0, |d| {
                        d.rounded_t(px(inner_radius))
                    })
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .text_size(px(16.5))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child("DalyPaper"),
                            )
                            .when_some(self.status_note.clone(), |d, note| {
                                d.child(Badge::new(note, BadgeTone::Neutral))
                            }),
                    )
                    .child(
                        SegmentedControl::new("paper-tab")
                            .option(
                                "Local Folder",
                                self.tab == GalleryTab::Local,
                                cx.listener(|v, _, _, cx| {
                                    v.tab = GalleryTab::Local;
                                    v.active_input = ActiveInput::None;
                                    cx.notify();
                                }),
                            )
                            .option(
                                "Online Search",
                                self.tab == GalleryTab::Online,
                                cx.listener(|v, _, _, cx| {
                                    v.tab = GalleryTab::Online;
                                    if v.online_results.is_empty() && !v.online_loading {
                                        let q = v.online_query.clone();
                                        v.run_online_search(q, cx);
                                    } else {
                                        cx.notify();
                                    }
                                }),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                Button::new("paper-dock-mode", "Dock")
                                    .icon(IconName::Minimize)
                                    .variant(ButtonVariant::Ghost)
                                    .size(ButtonSize::Sm)
                                    .on_click(cx.listener(|v, _, _, cx| v.collapse_to_dock(cx))),
                            )
                            .child(
                                Button::new("paper-rescan", "Rescan")
                                    .variant(ButtonVariant::Ghost)
                                    .size(ButtonSize::Sm)
                                    .on_click(cx.listener(|v, _, _, cx| v.rescan_local(cx))),
                            )
                            .child(
                                Button::new("paper-apply", "Apply & Sync Theme")
                                    .variant(ButtonVariant::Primary)
                                    .size(ButtonSize::Sm)
                                    .on_click(cx.listener(|v, _, _, cx| v.apply_selected(cx))),
                            ),
                    ),
            )
            // Main Body: Gallery + Live Palette/Ecosystem Inspector
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .when(stacked, |d| d.flex_col())
                    // Left: Gallery (Local or Online)
                    .child(
                        div()
                            .id("paper-gallery-scroll")
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .overflow_y_scroll()
                            .p(px(20.0))
                            .flex()
                            .flex_col()
                            .gap(px(14.0))
                            // Local mode toolbar + visual image grid
                            .when(self.tab == GalleryTab::Local, |d| {
                                d.child(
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
                                                .gap(px(6.0))
                                                .children(
                                                    wp_cfg
                                                        .folder_paths
                                                        .iter()
                                                        .enumerate()
                                                        .map(|(fi, folder)| {
                                                            let is_only =
                                                                wp_cfg.folder_paths.len() <= 1;
                                                            div()
                                                                .id(("wp-dir", fi as u64))
                                                                .h(px(26.0))
                                                                .px(px(10.0))
                                                                .rounded(px(t.radii.sm))
                                                                .bg(hsla(pill_bg))
                                                                .flex()
                                                                .items_center()
                                                                .gap(px(6.0))
                                                                .child(
                                                                    Icon::new(IconName::Folder)
                                                                        .size(12.0)
                                                                        .color(t.text.muted),
                                                                )
                                                                .child(
                                                                    div()
                                                                        .text_size(px(11.5))
                                                                        .text_color(hsla(
                                                                            t.text.secondary,
                                                                        ))
                                                                        .child(folder.clone()),
                                                                )
                                                                .when(!is_only, |d| {
                                                                    d.child(
                                                                        div()
                                                                            .id((
                                                                                "wp-dir-rm",
                                                                                fi as u64,
                                                                            ))
                                                                            .cursor_pointer()
                                                                            .on_mouse_down(
                                                                                MouseButton::Left,
                                                                                cx.listener(
                                                                                    move |v, _, _, cx| {
                                                                                        if fi < v.snapshot.config.wallpaper.folder_paths.len() {
                                                                                            v.snapshot.config.wallpaper.folder_paths.remove(fi);
                                                                                            v.rescan_local(cx);
                                                                                            v.commit_config("Folder removed", cx);
                                                                                        }
                                                                                    },
                                                                                ),
                                                                            )
                                                                            .child(
                                                                                Icon::new(IconName::X)
                                                                                    .size(11.0)
                                                                                    .color(t.text.muted),
                                                                            ),
                                                                    )
                                                                })
                                                        }),
                                                ),
                                        )
                                        .child(
                                            Button::new("wp-add-folder", "+ Add Folder")
                                                .variant(ButtonVariant::Ghost)
                                                .size(ButtonSize::Sm)
                                                .on_click(cx.listener(|v, _, _, cx| {
                                                    v.adding_folder = !v.adding_folder;
                                                    v.active_input = if v.adding_folder {
                                                        ActiveInput::FolderPath
                                                    } else {
                                                        ActiveInput::None
                                                    };
                                                    cx.notify();
                                                })),
                                        ),
                                )
                                .when(self.adding_folder, |d| {
                                    d.child(
                                        div()
                                            .w_full()
                                            .p(px(10.0))
                                            .rounded(px(t.radii.sm))
                                            .bg(hsla(panel_bg))
                                            .flex()
                                            .items_center()
                                            .gap(px(8.0))
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .text_size(px(12.5))
                                                    .text_color(hsla(if self.folder_input.is_empty()
                                                    {
                                                        t.text.muted
                                                    } else {
                                                        t.text.primary
                                                    }))
                                                    .child(if self.folder_input.is_empty() {
                                                        "Type path e.g. ~/Pictures/Custom & press Enter…".to_string()
                                                    } else {
                                                        format!("{}│", self.folder_input)
                                                    }),
                                            ),
                                    )
                                })
                                .child(
                                    div()
                                        .w_full()
                                        .flex()
                                        .flex_wrap()
                                        .gap(px(12.0))
                                        .children(
                                            self.local_wallpapers
                                                .clone()
                                                .into_iter()
                                                .enumerate()
                                                .map(|(idx, path)| {
                                                    let is_sel = selected_path.as_ref() == Some(&path);
                                                    let is_active = active_path_str.as_deref()
                                                        == Some(&path.to_string_lossy());
                                                    let name = format_wallpaper_title(&path);
                                                    let p_click = path.clone();

                                                    div()
                                                        .id(("wp-card", idx as u64))
                                                        .w(px(236.0))
                                                        .rounded(px(t.radii.md))
                                                        .bg(hsla(panel_bg))
                                                        .overflow_hidden()
                                                        .when(is_sel, |d| {
                                                            d.border(px(2.0))
                                                                .border_color(hsla(t.accent.default))
                                                        })
                                                        .cursor_pointer()
                                                        .on_mouse_down(
                                                            MouseButton::Left,
                                                            cx.listener(move |v, _, _, cx| {
                                                                v.select_wallpaper(
                                                                    p_click.clone(),
                                                                    cx,
                                                                );
                                                            }),
                                                        )
                                                        .flex()
                                                        .flex_col()
                                                        .child(
                                                            div()
                                                                .w_full()
                                                                .h(px(134.0))
                                                                .overflow_hidden()
                                                                .bg(hsla(pill_bg))
                                                                .child(if daly_system::is_video_wallpaper(&path) {
                                                                    div()
                                                                        .w_full()
                                                                        .h_full()
                                                                        .flex()
                                                                        .flex_col()
                                                                        .items_center()
                                                                        .justify_center()
                                                                        .gap(px(6.0))
                                                                        .child(
                                                                            div()
                                                                                .w(px(34.0))
                                                                                .h(px(34.0))
                                                                                .rounded_full()
                                                                                .bg(hsla(
                                                                                    t.accent
                                                                                        .default
                                                                                        .with_alpha(
                                                                                            0.22,
                                                                                        ),
                                                                                ))
                                                                                .flex()
                                                                                .items_center()
                                                                                .justify_center()
                                                                                .child(
                                                                                    Icon::new(
                                                                                        IconName::Play,
                                                                                    )
                                                                                    .size(16.0)
                                                                                    .color(
                                                                                        t.accent
                                                                                            .default,
                                                                                    ),
                                                                                ),
                                                                        )
                                                                        .child(
                                                                            div()
                                                                                .font_family(
                                                                                    t.font_mono
                                                                                        .clone(),
                                                                                )
                                                                                .text_size(px(10.0))
                                                                                .text_color(hsla(
                                                                                    t.text.secondary,
                                                                                ))
                                                                                .child("LIVE · MPVPAPER"),
                                                                        )
                                                                        .into_any_element()
                                                                } else {
                                                                    img(path)
                                                                        .w_full()
                                                                        .h_full()
                                                                        .rounded_t(px(if is_sel {
                                                                            (t.radii.md - 2.0)
                                                                                .max(0.0)
                                                                        } else {
                                                                            t.radii.md
                                                                        }))
                                                                        .object_fit(
                                                                            ObjectFit::Cover,
                                                                        )
                                                                        .into_any_element()
                                                                }),
                                                        )
                                                        .child(
                                                            div()
                                                                .px(px(10.0))
                                                                .py(px(8.0))
                                                                .flex()
                                                                .items_center()
                                                                .justify_between()
                                                                .gap(px(6.0))
                                                                .child(
                                                                    div()
                                                                        .truncate()
                                                                        .text_size(px(12.0))
                                                                        .font_weight(
                                                                            FontWeight::MEDIUM,
                                                                        )
                                                                        .text_color(hsla(
                                                                            t.text.primary,
                                                                        ))
                                                                        .child(name),
                                                                )
                                                                .when(is_active, |d| {
                                                                    d.child(Badge::new(
                                                                        "Active",
                                                                        BadgeTone::Accent,
                                                                    ))
                                                                }),
                                                        )
                                                }),
                                        ),
                                )
                            })
                            // Online Wallhaven Search mode
                            .when(self.tab == GalleryTab::Online, |d| {
                                let presets = [
                                    ("Minimal Dark", "minimalism dark"),
                                    ("Architecture", "dark architecture minimal"),
                                    ("Nordic", "nordic mountains fog"),
                                    ("Abstract", "abstract dark geometric"),
                                    ("Night Nature", "night forest fog"),
                                    ("Space", "deep space minimal"),
                                ];
                                d.child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(8.0))
                                        .child(
                                            div()
                                                .id("online-q-wrap")
                                                .flex_1()
                                                .cursor_text()
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(|v, _, _, cx| {
                                                        v.active_input = ActiveInput::OnlineQuery;
                                                        cx.notify();
                                                    }),
                                                )
                                                .child(
                                                    SearchField::new(
                                                        "online-q",
                                                        self.online_query.clone(),
                                                        "Search Wallhaven wallpapers… (Enter)",
                                                    )
                                                    .focused(
                                                        self.active_input
                                                            == ActiveInput::OnlineQuery,
                                                    )
                                                    .on_clear(
                                                        cx.listener(|v, _, _, cx| {
                                                            v.online_query.clear();
                                                            cx.notify();
                                                        }),
                                                    ),
                                                ),
                                        )
                                        .child(
                                            Button::new(
                                                "online-go",
                                                if self.online_loading {
                                                    "Searching…"
                                                } else {
                                                    "Search"
                                                },
                                            )
                                            .variant(ButtonVariant::Primary)
                                            .size(ButtonSize::Sm)
                                            .on_click(cx.listener(|v, _, _, cx| {
                                                let q = v.online_query.clone();
                                                v.run_online_search(q, cx);
                                            })),
                                        ),
                                )
                                .child(
                                    div().flex().flex_wrap().gap(px(6.0)).children(
                                        presets.into_iter().map(|(lbl, q)| {
                                            let active =
                                                self.online_query.eq_ignore_ascii_case(q);
                                            div()
                                                .id(gpui::ElementId::Name(
                                                    format!("on-cat-{lbl}").into(),
                                                ))
                                                .h(px(26.0))
                                                .px(px(10.0))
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
                                                .text_size(px(11.5))
                                                .font_weight(FontWeight::MEDIUM)
                                                .cursor_pointer()
                                                .flex()
                                                .items_center()
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(move |v, _, _, cx| {
                                                        v.run_online_search(q.into(), cx);
                                                    }),
                                                )
                                                .child(lbl)
                                        }),
                                    ),
                                )
                                .when_some(self.online_error.clone(), |d, err| {
                                    d.child(
                                        div()
                                            .p(px(12.0))
                                            .rounded(px(t.radii.sm))
                                            .bg(hsla(panel_bg))
                                            .text_size(px(12.0))
                                            .text_color(hsla(t.text.secondary))
                                            .child(err),
                                    )
                                })
                                .child(
                                    div()
                                        .w_full()
                                        .flex()
                                        .flex_wrap()
                                        .gap(px(12.0))
                                        .children(
                                            self.online_results
                                                .clone()
                                                .into_iter()
                                                .enumerate()
                                                .map(|(idx, item)| {
                                                    let is_dl = self.downloading_id.as_deref()
                                                        == Some(&item.id);
                                                    let item_dl = item.clone();
                                                    div()
                                                        .id(("on-card", idx as u64))
                                                        .w(px(236.0))
                                                        .rounded(px(t.radii.md))
                                                        .bg(hsla(panel_bg))
                                                        .overflow_hidden()
                                                        .flex()
                                                        .flex_col()
                                                        .child(
                                                            div()
                                                                .w_full()
                                                                .h(px(134.0))
                                                                .bg(hsla(pill_bg))
                                                                .overflow_hidden()
                                                                .when_some(
                                                                    item.local_thumb.clone(),
                                                                    |d, tp| {
                                                                        d.child(
                                                                            img(tp)
                                                                                .w_full()
                                                                                .h_full()
                                                                                .rounded_t(px(
                                                                                    t.radii.md,
                                                                                ))
                                                                                .object_fit(
                                                                                    ObjectFit::Cover,
                                                                                ),
                                                                        )
                                                                    },
                                                                ),
                                                        )
                                                        .child(
                                                            div()
                                                                .px(px(10.0))
                                                                .py(px(8.0))
                                                                .flex()
                                                                .items_center()
                                                                .justify_between()
                                                                .gap(px(6.0))
                                                                .child(
                                                                    div()
                                                                        .flex()
                                                                        .flex_col()
                                                                        .gap(px(3.0))
                                                                        .child(
                                                                            div()
                                                                                .font_family(
                                                                                    t.font_mono
                                                                                        .clone(),
                                                                                )
                                                                                .text_size(px(11.0))
                                                                                .text_color(hsla(
                                                                                    t.text.secondary,
                                                                                ))
                                                                                .child(
                                                                                    item.resolution,
                                                                                ),
                                                                        )
                                                                        .child(
                                                                            div()
                                                                                .flex()
                                                                                .gap(px(3.0))
                                                                                .children(
                                                                                    item.colors
                                                                                        .iter()
                                                                                        .take(5)
                                                                                        .filter_map(
                                                                                            |hex| {
                                                                                                ColorRgba::from_hex(hex).map(|c| {
                                                                                                    div()
                                                                                                        .w(px(10.0))
                                                                                                        .h(px(10.0))
                                                                                                        .rounded_full()
                                                                                                        .bg(hsla(c))
                                                                                                })
                                                                                            },
                                                                                        ),
                                                                                ),
                                                                        ),
                                                                )
                                                                .child(
                                                                    Button::new(
                                                                        ("on-dl", idx as u64),
                                                                        if is_dl {
                                                                            "Saving…"
                                                                        } else {
                                                                            "Apply"
                                                                        },
                                                                    )
                                                                    .variant(
                                                                        ButtonVariant::Secondary,
                                                                    )
                                                                    .size(ButtonSize::Sm)
                                                                    .on_click(cx.listener(
                                                                        move |v, _, _, cx| {
                                                                            v.download_and_apply_online(
                                                                                item_dl.clone(),
                                                                                cx,
                                                                            );
                                                                        },
                                                                    )),
                                                                ),
                                                        )
                                                }),
                                        ),
                                )
                            }),
                    )
                    // Right: Palette + Dynamic Ecosystem Sync Inspector
                    .child(
                        div()
                            .id("paper-inspector-scroll")
                            .when(!stacked, |d| d.w(px(344.0)).flex_shrink_0().h_full())
                            .when(stacked, |d| d.w_full())
                            .overflow_y_scroll()
                            .bg(hsla(panel_bg))
                            .when(client_rounded && inner_radius > 0.0 && !stacked, |d| {
                                d.rounded_br(px(inner_radius))
                            })
                            .p(px(14.0))
                            .flex()
                            .flex_col()
                            .gap(px(10.0))
                            // Selected hero thumbnail + extracted palette swatches
                            .when_some(selected_path, |d, sp| {
                                let fname = format_wallpaper_title(&sp);
                                d.child(
                                    div()
                                        .w_full()
                                        .flex_shrink_0()
                                        .rounded(px(t.radii.md))
                                        .overflow_hidden()
                                        .bg(hsla(canvas_bg))
                                        .flex()
                                        .flex_col()
                                        .child(
                                            div().w_full().h(px(88.0)).overflow_hidden().child(
                                                img(sp)
                                                    .w_full()
                                                    .h_full()
                                                    .rounded_t(px(t.radii.md))
                                                    .object_fit(ObjectFit::Cover),
                                            ),
                                        )
                                        .child(
                                            div()
                                                .p(px(9.0))
                                                .flex()
                                                .flex_col()
                                                .gap(px(7.0))
                                                .child(
                                                    div()
                                                        .flex()
                                                        .items_center()
                                                        .justify_between()
                                                        .child(
                                                            div()
                                                                .truncate()
                                                                .text_size(px(12.0))
                                                                .font_weight(FontWeight::MEDIUM)
                                                                .child(fname),
                                                        )
                                                        .child(
                                                            div()
                                                                .text_size(px(10.5))
                                                                .text_color(hsla(t.text.muted))
                                                                .child("Extracted Palette"),
                                                        ),
                                                )
                                                .when(!swatches.is_empty(), |d| {
                                                    d.child(
                                                        div()
                                                            .flex()
                                                            .items_center()
                                                            .gap(px(5.0))
                                                            .children(
                                                                swatches
                                                                    .into_iter()
                                                                    .enumerate()
                                                                    .filter_map(|(si, hex)| {
                                                                        let col = ColorRgba::from_hex(&hex)?;
                                                                        let h_click = hex.clone();
                                                                        Some(
                                                                            div()
                                                                                .id(("wp-sw", si as u64))
                                                                                .flex_1()
                                                                                .h(px(20.0))
                                                                                .rounded(px(t.radii.xs))
                                                                                .bg(hsla(col))
                                                                                .cursor_pointer()
                                                                                .on_mouse_down(
                                                                                    MouseButton::Left,
                                                                                    cx.listener(move |v, _, _, cx| {
                                                                                        v.snapshot.config.appearance.accent = h_click.clone();
                                                                                        v.commit_config(format!("Accent {h_click}"), cx);
                                                                                    }),
                                                                                ),
                                                                        )
                                                                    }),
                                                            ),
                                                    )
                                                }),
                                        ),
                                )
                            })
                            // Dynamic Theme Sync controls
                            .child(
                                SettingsGroup::titled("Dynamic Theme")
                                    .row(SettingRow::with_desc(
                                        "Auto-Adapt Theme",
                                        "Extract accent & tone when applying wallpaper",
                                        Toggle::new("wp-dyn", wp_cfg.dynamic_theme_sync)
                                            .on_toggle(cx.listener(|v, on, _, cx| {
                                                v.snapshot.config.wallpaper.dynamic_theme_sync =
                                                    *on;
                                                v.commit_config("Updated", cx);
                                            })),
                                    ))
                                    .row(SettingRow::plain(
                                        "Style",
                                        {
                                            let mut seg = SegmentedControl::new("wp-pal-mode");
                                            for m in [
                                                PaletteSyncMode::MutedTonal,
                                                PaletteSyncMode::AccentOnly,
                                                PaletteSyncMode::AutoPolarity,
                                            ] {
                                                seg = seg.option(
                                                    m.display_name(),
                                                    wp_cfg.palette_mode == m,
                                                    cx.listener(move |v, _, _, cx| {
                                                        v.snapshot.config.wallpaper.palette_mode =
                                                            m;
                                                        v.commit_config("Updated", cx);
                                                    }),
                                                );
                                            }
                                            seg
                                        },
                                    )),
                            )
                            // Fit, Transition, Lockscreen Dim & Blur
                            .child(
                                SettingsGroup::titled("Wallpaper & Lockscreen")
                                    .row(SettingRow::plain(
                                        "Scaling",
                                        {
                                            let mut seg = SegmentedControl::new("wp-fit");
                                            for m in [
                                                WallpaperFitMode::Fill,
                                                WallpaperFitMode::Fit,
                                                WallpaperFitMode::Center,
                                            ] {
                                                seg = seg.option(
                                                    m.display_name(),
                                                    wp_cfg.fit_mode == m,
                                                    cx.listener(move |v, _, _, cx| {
                                                        v.snapshot.config.wallpaper.fit_mode = m;
                                                        v.commit_config("Updated", cx);
                                                    }),
                                                );
                                            }
                                            seg
                                        },
                                    ))
                                    .row(SettingRow::plain(
                                        "Transition",
                                        {
                                            let mut seg = SegmentedControl::new("wp-trans");
                                            for m in [
                                                WallpaperTransition::Fade,
                                                WallpaperTransition::Wipe,
                                                WallpaperTransition::Grow,
                                            ] {
                                                seg = seg.option(
                                                    m.display_name(),
                                                    wp_cfg.transition == m,
                                                    cx.listener(move |v, _, _, cx| {
                                                        v.snapshot.config.wallpaper.transition = m;
                                                        v.commit_config("Updated", cx);
                                                    }),
                                                );
                                            }
                                            seg
                                        },
                                    ))
                                    .row(SettingRow::plain(
                                        "Lock Dim",
                                        Slider::new(
                                            "wp-dim",
                                            wp_cfg.dim_percent as f32,
                                            0.0,
                                            60.0,
                                            format!("{}%", wp_cfg.dim_percent),
                                        )
                                        .width(106.0)
                                        .steps(12)
                                        .on_change(cx.listener(|v, val: &f32, _, cx| {
                                            v.snapshot.config.wallpaper.dim_percent =
                                                val.round() as u8;
                                            v.commit_config("Updated", cx);
                                        })),
                                    ))
                                    .row(SettingRow::plain(
                                        "Lock Blur",
                                        Slider::new(
                                            "wp-blur",
                                            wp_cfg.blur_strength as f32,
                                            0.0,
                                            10.0,
                                            format!("{}px", wp_cfg.blur_strength),
                                        )
                                        .width(106.0)
                                        .steps(10)
                                        .on_change(cx.listener(|v, val: &f32, _, cx| {
                                            v.snapshot.config.wallpaper.blur_strength =
                                                val.round() as u8;
                                            v.commit_config("Updated", cx);
                                        })),
                                    )),
                            )
                            // Ecosystem Auto-Export Targets
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .pb(px(12.0))
                                    .flex()
                                    .flex_col()
                                    .gap(px(8.0))
                                    .child(SectionHeader::new("Ecosystem Theme Sync"))
                                    .child(
                                        div().flex().flex_wrap().gap(px(6.0)).children(
                                            [
                                                ("hyprlock", wp_cfg.sync_hyprlock, 0usize),
                                                ("Alacritty", wp_cfg.sync_alacritty, 1),
                                                ("Kitty", wp_cfg.sync_kitty, 2),
                                                ("Yazi", wp_cfg.sync_yazi, 3),
                                                ("GTK", wp_cfg.sync_gtk, 4),
                                            ]
                                            .into_iter()
                                            .map(|(lbl, on, idx)| {
                                                div()
                                                    .id(("wp-eco", idx as u64))
                                                    .h(px(26.0))
                                                    .px(px(10.0))
                                                    .rounded(px(t.radii.sm))
                                                    .bg(hsla(if on {
                                                        active_pill_bg
                                                    } else {
                                                        pill_bg
                                                    }))
                                                    .hover(move |s| {
                                                        s.bg(hsla(if on {
                                                            active_pill_bg
                                                        } else {
                                                            hover
                                                        }))
                                                    })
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
                                                            let w = &mut v.snapshot.config.wallpaper;
                                                            match idx {
                                                                0 => w.sync_hyprlock = !w.sync_hyprlock,
                                                                1 => w.sync_alacritty = !w.sync_alacritty,
                                                                2 => w.sync_kitty = !w.sync_kitty,
                                                                3 => w.sync_yazi = !w.sync_yazi,
                                                                _ => w.sync_gtk = !w.sync_gtk,
                                                            }
                                                            v.commit_config("Sync targets updated", cx);
                                                        }),
                                                    )
                                                    .child(lbl)
                                            }),
                                        ),
                                    )
                                    // Schedule & Live Video automation
                                    .child(
                                        div()
                                            .rounded(px(t.radii.md))
                                            .bg(hsla(panel_bg))
                                            .p(px(12.0))
                                            .flex()
                                            .flex_col()
                                            .gap(px(10.0))
                                            .child(
                                                div()
                                                    .text_size(px(12.0))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(hsla(t.text.primary))
                                                    .child("Schedule & Live Video"),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .justify_between()
                                                    .child(
                                                        div()
                                                            .text_size(px(12.0))
                                                            .text_color(hsla(t.text.secondary))
                                                            .child("Auto-Rotate"),
                                                    )
                                                    .child(
                                                        Toggle::new(
                                                            "wp-auto-rotate",
                                                            wp_cfg.auto_rotate_enabled,
                                                        )
                                                        .on_toggle(cx.listener(|v, on, _, cx| {
                                                            v.snapshot
                                                                .config
                                                                .wallpaper
                                                                .auto_rotate_enabled = *on;
                                                            v.commit_config(
                                                                "Auto-rotate updated",
                                                                cx,
                                                            );
                                                        })),
                                                    ),
                                            )
                                            .when(wp_cfg.auto_rotate_enabled, |d| {
                                                d.child(
                                                    div()
                                                        .flex()
                                                        .items_center()
                                                        .gap(px(6.0))
                                                        .children([15u32, 30, 60].into_iter().map(
                                                            |mins| {
                                                                let active =
                                                                    wp_cfg.auto_rotate_mins == mins;
                                                                div()
                                                                    .id(("wp-rot-m", mins as u64))
                                                                    .h(px(24.0))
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
                                                                    .text_size(px(11.0))
                                                                    .font_weight(FontWeight::MEDIUM)
                                                                    .cursor_pointer()
                                                                    .flex()
                                                                    .items_center()
                                                                    .on_mouse_down(
                                                                        MouseButton::Left,
                                                                        cx.listener(
                                                                            move |v, _, _, cx| {
                                                                                v.snapshot
                                                                                    .config
                                                                                    .wallpaper
                                                                                    .auto_rotate_mins =
                                                                                    mins;
                                                                                v.commit_config(
                                                                                    format!(
                                                                                        "Rotate every {mins}m"
                                                                                    ),
                                                                                    cx,
                                                                                );
                                                                            },
                                                                        ),
                                                                    )
                                                                    .child(format!("{mins}m"))
                                                            },
                                                        )),
                                                )
                                            })
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .justify_between()
                                                    .child(
                                                        div()
                                                            .text_size(px(12.0))
                                                            .text_color(hsla(t.text.secondary))
                                                            .child("Day / Night Schedule"),
                                                    )
                                                    .child(
                                                        Toggle::new(
                                                            "wp-day-night",
                                                            wp_cfg.day_night_enabled,
                                                        )
                                                        .on_toggle(cx.listener(|v, on, _, cx| {
                                                            v.snapshot
                                                                .config
                                                                .wallpaper
                                                                .day_night_enabled = *on;
                                                            v.commit_config(
                                                                "Day/Night schedule updated",
                                                                cx,
                                                            );
                                                        })),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(6.0))
                                                    .child(
                                                        Button::new("wp-set-day", "Set Day")
                                                            .variant(ButtonVariant::Ghost)
                                                            .size(ButtonSize::Sm)
                                                            .on_click(cx.listener(|v, _, _, cx| {
                                                                if let Some(p) =
                                                                    &v.selected_local
                                                                {
                                                                    v.snapshot
                                                                        .config
                                                                        .wallpaper
                                                                        .day_wallpaper = Some(
                                                                        p.to_string_lossy()
                                                                            .into_owned(),
                                                                    );
                                                                    v.commit_config(
                                                                        "Saved as Day wallpaper",
                                                                        cx,
                                                                    );
                                                                }
                                                            })),
                                                    )
                                                    .child(
                                                        Button::new("wp-set-night", "Set Night")
                                                            .variant(ButtonVariant::Ghost)
                                                            .size(ButtonSize::Sm)
                                                            .on_click(cx.listener(|v, _, _, cx| {
                                                                if let Some(p) =
                                                                    &v.selected_local
                                                                {
                                                                    v.snapshot
                                                                        .config
                                                                        .wallpaper
                                                                        .night_wallpaper = Some(
                                                                        p.to_string_lossy()
                                                                            .into_owned(),
                                                                    );
                                                                    v.commit_config(
                                                                        "Saved as Night wallpaper",
                                                                        cx,
                                                                    );
                                                                }
                                                            })),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .justify_between()
                                                    .child(
                                                        div()
                                                            .text_size(px(12.0))
                                                            .text_color(hsla(t.text.secondary))
                                                            .child("Pause Video in Games"),
                                                    )
                                                    .child(
                                                        Toggle::new(
                                                            "wp-pause-fs",
                                                            wp_cfg.pause_video_in_fullscreen,
                                                        )
                                                        .on_toggle(cx.listener(|v, on, _, cx| {
                                                            v.snapshot
                                                                .config
                                                                .wallpaper
                                                                .pause_video_in_fullscreen = *on;
                                                            v.commit_config(
                                                                "Video pause preference saved",
                                                                cx,
                                                            );
                                                        })),
                                                    ),
                                            ),
                                    ),
                            ),
                    ),
            )
    }
}

/// Unified daemon host for `DalyPaper` bottom wallpaper dock inside `daly-shell`.
#[derive(Default)]
pub struct PaperDockHost {
    active_handle: Option<WindowHandle<PaperDockView>>,
}

impl PaperDockHost {
    pub fn sync_snapshot(
        &self,
        snapshot: &ShellSnapshot,
        connected: bool,
        cx: &mut gpui::AsyncApp,
    ) {
        if let Some(h) = &self.active_handle {
            let s = snapshot.clone();
            cx.update(|cx| {
                let _ = h.update(cx, |v, _, cx| {
                    v.connected_to_core = connected;
                    if connected {
                        v.ensure_stage_entered();
                    }
                    v.update_snapshot(s, cx);
                });
            });
        }
    }

    pub async fn toggle(
        &mut self,
        visible: Option<bool>,
        snapshot: &ShellSnapshot,
        bridge: &CoreIpcBridge,
        connected: bool,
        cx: &mut gpui::AsyncApp,
    ) {
        let is_open = self
            .active_handle
            .as_ref()
            .map(|h| cx.update(|cx| h.update(cx, |_, _, _| {}).is_ok()))
            .unwrap_or(false);
        let should_open = visible.unwrap_or(!is_open);
        if should_open && !is_open {
            let s = snapshot.clone();
            let b = bridge.clone();
            let task = cx.update(|cx| {
                let opts = ShellSurfaceSpec::paper_dock().into_window_options(cx);
                cx.open_window(opts, move |_, cx| {
                    cx.new(|cx| PaperDockView::new(cx, s, b, connected, true))
                })
            });
            if let Ok(h) = task.await {
                self.active_handle = Some(h);
                cx.update(|cx| cx.activate(true));
            }
        } else if !should_open
            && is_open
            && let Some(h) = self.active_handle.take()
        {
            cx.update(|cx| {
                let _ = h.update(cx, |v, win, cx| v.begin_close(win, cx));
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

    let full_mode = std::env::args().any(|a| a == "--full");
    let standby = !full_mode && std::env::args().any(|a| a == "--standby");
    let from_standby = std::env::args().any(|a| a == "--from-standby");

    let cfg = ConfigStore::new()
        .and_then(|s| s.load_or_create())
        .unwrap_or_default();

    if full_mode {
        gpui_platform::application()
            .with_quit_mode(QuitMode::LastWindowClosed)
            .run(move |cx: &mut App| {
                set_theme(cx, ThemeTokens::from_config(&cfg.appearance, &cfg.effects));
                let opts = ShellSurfaceSpec::desktop_window(
                    "dalyshell-paper",
                    "DalyPaper",
                    1060.0,
                    680.0,
                );
                let cfg_clone = cfg.clone();
                spawn_window(cx, opts, move |win, cx| {
                    cx.new(|cx| PaperView::new(win, cx, cfg_clone, from_standby))
                });
                cx.activate(true);
            });
        return;
    }

    // Bottom horizontal carousel dock (default quick mode + `--standby` LayerShell daemon)
    gpui_platform::application()
        .with_quit_mode(if standby {
            QuitMode::Explicit
        } else {
            QuitMode::LastWindowClosed
        })
        .run(move |cx: &mut App| {
            set_theme(cx, ThemeTokens::from_config(&cfg.appearance, &cfg.effects));
            let (bridge, mut rx) = CoreIpcBridge::connect();
            let mut snapshot = ShellSnapshot::with_config(cfg.clone());

            let initial_task = if !standby {
                let opts = ShellSurfaceSpec::paper_dock().into_window_options(cx);
                let s = snapshot.clone();
                let b = bridge.clone();
                Some(cx.open_window(opts, move |_, cx| {
                    cx.new(|cx| PaperDockView::new(cx, s, b, false, false))
                }))
            } else {
                None
            };

            cx.spawn(async move |cx| {
                let mut connected_to_core = false;
                let mut active_handle: Option<WindowHandle<PaperDockView>> = None;
                if let Some(task) = initial_task
                    && let Ok(h) = task.await
                {
                    active_handle = Some(h);
                    cx.update(|cx| cx.activate(true));
                }

                while let Some(msg) = std::future::poll_fn(|w| rx.poll_recv(w)).await {
                    match msg {
                        BridgeMsg::Connected(snap) => {
                            connected_to_core = true;
                            snapshot = *snap;
                            cx.update(|cx| {
                                set_theme(
                                    cx,
                                    ThemeTokens::from_config(
                                        &snapshot.config.appearance,
                                        &snapshot.config.effects,
                                    ),
                                );
                                if let Some(h) = &active_handle {
                                    let s = snapshot.clone();
                                    let _ = h.update(cx, |v, _, cx| {
                                        v.connected_to_core = true;
                                        v.ensure_stage_entered();
                                        v.update_snapshot(s, cx);
                                    });
                                }
                            });
                        }
                        BridgeMsg::Disconnected => {
                            connected_to_core = false;
                            cx.update(|cx| {
                                if let Some(h) = &active_handle {
                                    let _ = h.update(cx, |v, _, cx| {
                                        v.connected_to_core = false;
                                        cx.notify();
                                    });
                                }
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
                                if let Some(h) = &active_handle {
                                    let s = snapshot.clone();
                                    let _ = h.update(cx, |v, _, cx| v.update_snapshot(s, cx));
                                }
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
                                if let Some(h) = &active_handle {
                                    let s = snapshot.clone();
                                    let _ = h.update(cx, |v, _, cx| v.update_snapshot(s, cx));
                                }
                            });
                        }
                        BridgeMsg::Event(IpcEvent::SurfaceToggled {
                            surface: ShellSurface::Paper,
                            visible,
                        }) if standby => {
                            let is_open = active_handle
                                .as_ref()
                                .map(|h| cx.update(|cx| h.update(cx, |_, _, _| {}).is_ok()))
                                .unwrap_or(false);
                            let should_open = visible.unwrap_or(!is_open);
                            if should_open && !is_open {
                                let s = snapshot.clone();
                                let b = bridge.clone();
                                let conn = connected_to_core;
                                let task = cx.update(|cx| {
                                    let opts =
                                        ShellSurfaceSpec::paper_dock().into_window_options(cx);
                                    cx.open_window(opts, move |_, cx| {
                                        cx.new(|cx| PaperDockView::new(cx, s, b, conn, true))
                                    })
                                });
                                if let Ok(h) = task.await {
                                    active_handle = Some(h);
                                    cx.update(|cx| cx.activate(true));
                                }
                            } else if !should_open
                                && is_open
                                && let Some(h) = active_handle.take()
                            {
                                cx.update(|cx| {
                                    let _ = h.update(cx, |v, win, cx| v.begin_close(win, cx));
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
