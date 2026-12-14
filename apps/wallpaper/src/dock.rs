//! Bottom-anchored horizontal wallpaper carousel (`DalyPaper` quick dock mode).
//!
//! Anchors along the bottom edge via `wlr-layer-shell` (`ShellSurfaceSpec::paper_dock`),
//! displays 3 large side-by-side 16:9 wallpaper cards, lets the user switch desktop
//! wallpapers live with `←` / `→` arrow keys (or `H` / `L` / click), and expands cleanly
//! into the full `DalyPaper` gallery (`--full`) with one click or `E` / `F`.

use daly_animation::{FrameClock, SpringParams, SpringState};
use daly_config::{ConfigStore, ThemeMode};
use daly_hyprland::HyprlandConfigGenerator;
use daly_ipc::{IpcRequest, ShellSnapshot};
use daly_system::{apply_wallpaper, expand_tilde, scan_wallpaper_folders};
use daly_theme::{
    ColorRgba, ThemeTokens, WallpaperPalette, extract_wallpaper_palette,
    generate_bundled_wallpapers,
};
use daly_widgets::icons::{Icon, IconName};
use daly_widgets::ipc_bridge::CoreIpcBridge;
use daly_widgets::{
    Kbd, flat_ambient_shadow_themed, flat_overlay_hairline_themed, flat_surface_bg_themed,
    format_wallpaper_title, hsla, set_theme, theme,
};
use gpui::prelude::FluentBuilder;
use gpui::{
    App, Context, FocusHandle, Focusable, FontWeight, InteractiveElement, IntoElement, KeyDownEvent,
    MouseButton, ObjectFit, ParentElement, Render, Styled, StyledImage, Window, div, img, px,
};
use std::path::PathBuf;
use std::time::Duration;

pub struct PaperDockView {
    focus_handle: FocusHandle,
    pub snapshot: ShellSnapshot,
    pub connected_to_core: bool,
    bridge: CoreIpcBridge,
    standby: bool,
    wallpapers: Vec<PathBuf>,
    selected_idx: usize,
    selected_palette: Option<WallpaperPalette>,
    status_note: Option<String>,
    apply_gen: u64,
    last_local_edit: Option<std::time::Instant>,
    stage_entered: bool,
    sheet_spring: SpringState,
    nudge_spring: SpringState,
    closing: bool,
    clock: FrameClock,
}

impl Drop for PaperDockView {
    fn drop(&mut self) {
        if self.stage_entered {
            self.stage_entered = false;
            self.bridge
                .send(IpcRequest::SetWallpaperStage { active: false });
        }
    }
}

impl Focusable for PaperDockView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl PaperDockView {
    pub fn new(
        cx: &mut Context<Self>,
        snapshot: ShellSnapshot,
        bridge: CoreIpcBridge,
        connected_to_core: bool,
        standby: bool,
    ) -> Self {
        let mut sheet_spring = SpringState::new(0.0, SpringParams::macos_sheet());
        sheet_spring.set_target(1.0);
        let nudge_spring = SpringState::new(0.0, SpringParams::snappy());

        let default_dir = ConfigStore::new()
            .map(|s| s.default_wallpapers_dir())
            .unwrap_or_else(|_| expand_tilde("~/Pictures/Wallpapers"));
        let bundled_dir = default_dir.join("DalyShell");

        let mut folders = snapshot.config.wallpaper.folder_paths.clone();
        if folders.is_empty() {
            folders.push("~/Pictures/Wallpapers".into());
        }

        let wallpapers = scan_wallpaper_folders(&folders);
        let active_expanded = snapshot
            .config
            .wallpaper
            .current_path
            .as_deref()
            .map(expand_tilde);
        let selected_idx = active_expanded
            .as_ref()
            .and_then(|cur| wallpapers.iter().position(|p| p == cur))
            .unwrap_or(0);

        let initial_selected = wallpapers.get(selected_idx).cloned();

        // Ensure bundled minimalist wallpapers exist & extract palette off the UI thread.
        let folders_bg = folders.clone();
        let active_bg = active_expanded.clone();
        cx.spawn(async move |this, cx| {
            let (walls, idx, pal) = cx
                .background_executor()
                .spawn(async move {
                    let _ = generate_bundled_wallpapers(&bundled_dir);
                    let walls = scan_wallpaper_folders(&folders_bg);
                    let idx = active_bg
                        .as_ref()
                        .and_then(|cur| walls.iter().position(|p| p == cur))
                        .unwrap_or(0);
                    let pal = walls.get(idx).and_then(|p| extract_wallpaper_palette(p));
                    (walls, idx, pal)
                })
                .await;
            let _ = this.update(cx, |v, cx| {
                let had_none = v.wallpapers.is_empty();
                v.wallpapers = walls;
                if had_none || v.selected_idx >= v.wallpapers.len() {
                    v.selected_idx = idx.min(v.wallpapers.len().saturating_sub(1));
                }
                if v.selected_palette.is_none() {
                    v.selected_palette = pal;
                }
                cx.notify();
            });
        })
        .detach();

        // If wallpapers already existed synchronously, extract current palette immediately in bg.
        if let Some(sel_path) = initial_selected {
            cx.spawn(async move |this, cx| {
                let pal = cx
                    .background_executor()
                    .spawn(async move { extract_wallpaper_palette(&sel_path) })
                    .await;
                let _ = this.update(cx, |v, cx| {
                    if v.selected_palette.is_none() {
                        v.selected_palette = pal;
                        cx.notify();
                    }
                });
            })
            .detach();
        }

        let mut stage_entered = false;
        if connected_to_core {
            bridge.send(IpcRequest::SetWallpaperStage { active: true });
            stage_entered = true;
        }

        Self {
            focus_handle: cx.focus_handle(),
            snapshot,
            connected_to_core,
            bridge,
            standby,
            wallpapers,
            selected_idx,
            selected_palette: None,
            status_note: None,
            apply_gen: 0,
            last_local_edit: None,
            stage_entered,
            sheet_spring,
            nudge_spring,
            closing: false,
            clock: FrameClock::new(),
        }
    }

    pub fn ensure_stage_entered(&mut self) {
        if !self.stage_entered && !self.closing && self.connected_to_core {
            self.bridge
                .send(IpcRequest::SetWallpaperStage { active: true });
            self.stage_entered = true;
        }
    }

    fn leave_stage(&mut self) {
        if self.stage_entered {
            self.stage_entered = false;
            self.bridge
                .send(IpcRequest::SetWallpaperStage { active: false });
        }
    }

    pub fn update_snapshot(&mut self, snap: ShellSnapshot, cx: &mut Context<Self>) {
        let protect = self
            .last_local_edit
            .is_some_and(|t| t.elapsed() < Duration::from_millis(900));
        let saved_cfg = self.snapshot.config.clone();
        self.snapshot = snap;
        if protect {
            self.snapshot.config = saved_cfg;
        }
        cx.notify();
    }

    pub fn begin_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_stage();
        if !self.snapshot.config.animations.enabled {
            if self.standby {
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

    fn expand_to_full(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.leave_stage();
        let exe = std::env::current_exe()
            .ok()
            .map(|p| p.with_file_name("daly-paper"))
            .filter(|p| p.exists())
            .unwrap_or_else(|| PathBuf::from("daly-paper"));
        let mut cmd = std::process::Command::new(exe);
        cmd.arg("--full");
        if self.standby {
            cmd.arg("--from-standby");
        }
        let _ = cmd
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn();
        self.begin_close(window, cx);
    }

    fn commit_config(&mut self, cx: &mut Context<Self>) {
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
    }

    fn select_index(&mut self, next: usize, direction: f32, cx: &mut Context<Self>) {
        if self.wallpapers.is_empty() {
            return;
        }
        let clamped = next.min(self.wallpapers.len() - 1);
        self.selected_idx = clamped;
        if direction != 0.0 && self.snapshot.config.animations.enabled {
            self.nudge_spring.value = direction * 14.0;
            self.nudge_spring.velocity = 0.0;
            self.nudge_spring.set_target(0.0);
            self.clock.reset();
        }
        self.schedule_live_apply(110, cx);
    }

    fn step_selection(&mut self, delta: isize, cx: &mut Context<Self>) {
        if self.wallpapers.is_empty() {
            return;
        }
        let len = self.wallpapers.len();
        let next = ((self.selected_idx as isize + delta).rem_euclid(len as isize)) as usize;
        let dir = if delta > 0 { 1.0 } else { -1.0 };
        self.select_index(next, dir, cx);
    }

    fn schedule_live_apply(&mut self, debounce_ms: u64, cx: &mut Context<Self>) {
        let Some(path) = self.wallpapers.get(self.selected_idx).cloned() else {
            return;
        };
        self.apply_gen = self.apply_gen.wrapping_add(1);
        let seq = self.apply_gen;
        self.status_note = Some("Switching…".into());
        cx.notify();

        let fit = self.snapshot.config.wallpaper.fit_mode;
        let trans = self.snapshot.config.wallpaper.transition;
        let ms = self.snapshot.config.wallpaper.transition_ms;

        cx.spawn(async move |this, cx| {
            if debounce_ms > 0 {
                cx.background_executor()
                    .timer(Duration::from_millis(debounce_ms))
                    .await;
            }
            let is_stale = this
                .read_with(cx, |v, _| v.apply_gen != seq)
                .unwrap_or(true);
            if is_stale {
                return;
            }

            let path_bg = path.clone();
            let (pal, res) = cx
                .background_executor()
                .spawn(async move {
                    let pal = if daly_system::is_video_wallpaper(&path_bg) {
                        None
                    } else {
                        extract_wallpaper_palette(&path_bg)
                    };
                    let res = apply_wallpaper(&path_bg, fit, trans, ms);
                    (pal, res)
                })
                .await;

            let _ = this.update(cx, |v, cx| {
                if v.apply_gen != seq {
                    return;
                }
                v.selected_palette = pal.clone();
                v.snapshot.config.wallpaper.current_path = Some(path.to_string_lossy().to_string());
                v.snapshot.config.wallpaper.active_is_light = pal
                    .as_ref()
                    .map(|p| p.suggested_mode == ThemeMode::Light)
                    .unwrap_or(false);
                if let Some(p) = &pal {
                    v.snapshot.config.wallpaper.extracted_palette = p.swatches.clone();
                    if v.snapshot.config.wallpaper.dynamic_theme_sync {
                        let (accent, mode) = p.resolve_theme_update(
                            v.snapshot.config.wallpaper.palette_mode,
                            v.snapshot.config.appearance.theme_mode,
                        );
                        v.snapshot.config.appearance.accent = accent;
                        v.snapshot.config.appearance.theme_mode = mode;
                    }
                }
                v.commit_config(cx);
                v.status_note = Some(match res {
                    Ok(_) => "Applied".into(),
                    Err(err) => err,
                });
                cx.notify();
            });
        })
        .detach();
    }

    fn on_key_down(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        match ev.keystroke.key.as_str() {
            "escape" => self.begin_close(window, cx),
            "left" | "h" => self.step_selection(-1, cx),
            "right" | "l" => self.step_selection(1, cx),
            "home" => self.select_index(0, -1.0, cx),
            "end" => {
                let last = self.wallpapers.len().saturating_sub(1);
                self.select_index(last, 1.0, cx);
            }
            "e" | "f" | "up" => self.expand_to_full(window, cx),
            "enter" | "space" => {
                // Ensure current wallpaper is applied even if debounce hadn't fired yet, then close.
                if let Some(path) = self.wallpapers.get(self.selected_idx).cloned() {
                    let cur = self
                        .snapshot
                        .config
                        .wallpaper
                        .current_path
                        .as_deref()
                        .map(expand_tilde);
                    if cur.as_ref() != Some(&path) {
                        self.schedule_live_apply(0, cx);
                    }
                }
                self.begin_close(window, cx);
            }
            _ => {}
        }
    }
}

impl Render for PaperDockView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.focus_handle.is_focused(window) && !self.closing {
            self.focus_handle.focus(window, cx);
        }

        let dt = self.clock.tick();
        let mut animating = false;
        if !self.sheet_spring.is_settled()
            && self.sheet_spring.step(dt, &self.snapshot.config.animations)
        {
            animating = true;
        }
        if !self.nudge_spring.is_settled()
            && self.nudge_spring.step(dt, &self.snapshot.config.animations)
        {
            animating = true;
        }
        if animating {
            window.request_animation_frame();
        }
        if self.closing && self.sheet_spring.value <= 0.04 {
            if self.standby {
                window.remove_window();
            } else {
                cx.quit();
            }
        }

        let t = theme(cx);
        let is_dark = t.mode == ThemeMode::Dark;
        let p = self.sheet_spring.value.clamp(0.0, 1.0);
        let dy = (1.0 - p) * 18.0;
        let nudge_x = self.nudge_spring.value;

        let pill_bg = if is_dark {
            ColorRgba::new(1.0, 1.0, 1.0, 0.055)
        } else {
            ColorRgba::new(0.0, 0.0, 0.0, 0.05)
        };
        let hover = t.hover_bg();

        let total = self.wallpapers.len();
        let sel = self.selected_idx.min(total.saturating_sub(1));

        let selected_name = self
            .wallpapers
            .get(sel)
            .map(|p| format_wallpaper_title(p))
            .unwrap_or_else(|| "Wallpapers".into());

        let swatches: Vec<String> = self
            .selected_palette
            .as_ref()
            .map(|p| p.swatches.clone())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| self.snapshot.config.wallpaper.extracted_palette.clone());

        // Compute the 3-card sliding window centered around `sel`.
        let visible_range = if total <= 3 {
            0..total
        } else {
            let start = sel.saturating_sub(1).min(total - 3);
            start..(start + 3)
        };
        let visible_cards: Vec<(usize, PathBuf)> = visible_range
            .map(|i| (i, self.wallpapers[i].clone()))
            .collect();

        div()
            .id("daly-paper-dock-wrap")
            .size_full()
            .px(px(16.0))
            .pt(px(14.0 + dy))
            .pb(px((18.0 - dy).max(4.0)))
            .opacity(p.max(0.01))
            .flex()
            .flex_col()
            .items_center()
            .justify_end()
            .child(
                div()
                    .id("daly-paper-dock-root")
                    .track_focus(&self.focus_handle)
                    .on_key_down(cx.listener(Self::on_key_down))
                    .w_full()
                    .h_full()
                    .px(px(14.0))
                    .py(px(12.0))
                    .rounded(px(t.radii.lg.max(16.0)))
                    .bg(hsla(flat_surface_bg_themed(&t)))
                    .border_1()
                    .border_color(hsla(flat_overlay_hairline_themed(&t)))
                    .shadow(flat_ambient_shadow_themed(&t))
                    .font_family(t.font_ui.clone())
                    .text_color(hsla(t.text.primary))
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    // Quiet top micro-header: wallpaper title, counter, extracted palette dots, hints & Expand
                    .child(
                        div()
                            .h(px(28.0))
                            .flex_shrink_0()
                            .px(px(2.0))
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(12.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(10.0))
                                    .min_w_0()
                                    .child(
                                        div()
                                            .truncate()
                                            .text_size(px(13.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(hsla(t.text.primary))
                                            .child(selected_name),
                                    )
                                    .when(total > 0, |d| {
                                        d.child(
                                            div()
                                                .font_family(t.font_mono.clone())
                                                .text_size(px(11.0))
                                                .text_color(hsla(t.text.muted))
                                                .child(format!("{} / {}", sel + 1, total)),
                                        )
                                    })
                                    .when(!swatches.is_empty(), |d| {
                                        d.child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(px(4.0))
                                                .children(
                                                    swatches
                                                        .into_iter()
                                                        .take(5)
                                                        .enumerate()
                                                        .filter_map(|(si, hex)| {
                                                            let col = ColorRgba::from_hex(&hex)?;
                                                            let h_click = hex.clone();
                                                            Some(
                                                                div()
                                                                    .id(("dock-sw", si as u64))
                                                                    .w(px(9.5))
                                                                    .h(px(9.5))
                                                                    .rounded_full()
                                                                    .bg(hsla(col))
                                                                    .border_1()
                                                                    .border_color(hsla(
                                                                        ColorRgba::new(
                                                                            1.0, 1.0, 1.0, 0.12,
                                                                        ),
                                                                    ))
                                                                    .cursor_pointer()
                                                                    .on_mouse_down(
                                                                        MouseButton::Left,
                                                                        cx.listener(
                                                                            move |v, _, _, cx| {
                                                                                v.snapshot.config.appearance.accent =
                                                                                    h_click.clone();
                                                                                v.commit_config(cx);
                                                                                v.status_note = Some(format!(
                                                                                    "Accent {h_click}"
                                                                                ));
                                                                                cx.notify();
                                                                            },
                                                                        ),
                                                                    ),
                                                            )
                                                        }),
                                                ),
                                        )
                                    })
                                    .when_some(self.status_note.clone(), |d, note| {
                                        d.child(
                                            div()
                                                .text_size(px(11.0))
                                                .text_color(hsla(t.text.muted))
                                                .child(note),
                                        )
                                    }),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .flex_shrink_0()
                                    .child(
                                        div()
                                            .id("paper-dock-expand")
                                            .h(px(28.0))
                                            .px(px(10.0))
                                            .rounded(px(t.radii.sm))
                                            .bg(hsla(pill_bg))
                                            .hover(move |s| s.bg(hsla(hover)))
                                            .cursor_pointer()
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|v, _, win, cx| {
                                                    v.expand_to_full(win, cx);
                                                }),
                                            )
                                            .flex()
                                            .items_center()
                                            .gap(px(6.0))
                                            .child(
                                                Icon::new(IconName::Maximize)
                                                    .size(12.5)
                                                    .color(t.text.primary),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(11.5))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(hsla(t.text.primary))
                                                    .child("Expand"),
                                            )
                                            .child(Kbd::new("E")),
                                    ),
                            ),
                    )
                    // Main horizontal 3-card wallpaper strip with sleek left/right chevrons
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .w_full()
                            .flex()
                            .items_center()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .id("paper-dock-prev")
                                    .w(px(28.0))
                                    .h(px(76.0))
                                    .flex_shrink_0()
                                    .rounded(px(t.radii.sm))
                                    .bg(hsla(pill_bg))
                                    .hover(move |s| s.bg(hsla(hover)))
                                    .cursor_pointer()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|v, _, _, cx| v.step_selection(-1, cx)),
                                    )
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(
                                        Icon::new(IconName::ChevronLeft)
                                            .size(16.0)
                                            .color(if total > 1 {
                                                t.text.primary
                                            } else {
                                                t.text.muted
                                            }),
                                    ),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .h_full()
                                    .overflow_hidden()
                                    .child(
                                        div()
                                            .relative()
                                            .left(px(nudge_x))
                                            .w_full()
                                            .h_full()
                                            .flex()
                                            .items_center()
                                            .gap(px(12.0))
                                            .when(visible_cards.is_empty(), |d| {
                                                d.children((0..3).map(|i| {
                                                    div()
                                                        .id(("dock-skel", i as u64))
                                                        .flex_1()
                                                        .h_full()
                                                        .rounded(px(12.0))
                                                        .bg(hsla(pill_bg))
                                                }))
                                            })
                                            .children(visible_cards.into_iter().map(
                                                |(real_idx, path)| {
                                                    let is_sel = real_idx == sel;
                                                    let dir = if real_idx > sel {
                                                        1.0
                                                    } else if real_idx < sel {
                                                        -1.0
                                                    } else {
                                                        0.0
                                                    };

                                                    div()
                                                        .id(("dock-wp", real_idx as u64))
                                                        .flex_1()
                                                        .h_full()
                                                        .rounded(px(12.0))
                                                        .overflow_hidden()
                                                        .bg(hsla(pill_bg))
                                                        .when(is_sel, |d| {
                                                            d.border(px(2.0)).border_color(hsla(
                                                                t.accent.default,
                                                            ))
                                                        })
                                                        .when(!is_sel, |d| {
                                                            d.opacity(0.72)
                                                                .hover(|s| s.opacity(0.95))
                                                        })
                                                        .cursor_pointer()
                                                        .on_mouse_down(
                                                            MouseButton::Left,
                                                            cx.listener(move |v, _, _, cx| {
                                                                v.select_index(real_idx, dir, cx);
                                                            }),
                                                        )
                                                        .child(if daly_system::is_video_wallpaper(&path) {
                                                            div()
                                                                .w_full()
                                                                .h_full()
                                                                .flex()
                                                                .flex_col()
                                                                .items_center()
                                                                .justify_center()
                                                                .gap(px(6.0))
                                                                .bg(hsla(pill_bg))
                                                                .child(
                                                                    div()
                                                                        .w(px(30.0))
                                                                        .h(px(30.0))
                                                                        .rounded_full()
                                                                        .bg(hsla(
                                                                            t.accent
                                                                                .default
                                                                                .with_alpha(0.22),
                                                                        ))
                                                                        .flex()
                                                                        .items_center()
                                                                        .justify_center()
                                                                        .child(
                                                                            Icon::new(
                                                                                IconName::Play,
                                                                            )
                                                                            .size(14.0)
                                                                            .color(t.accent.default),
                                                                        ),
                                                                )
                                                                .child(
                                                                    div()
                                                                        .px(px(6.0))
                                                                        .py(px(1.5))
                                                                        .rounded(px(4.0))
                                                                        .bg(hsla(hover))
                                                                        .font_family(
                                                                            t.font_mono.clone(),
                                                                        )
                                                                        .text_size(px(9.5))
                                                                        .text_color(hsla(
                                                                            t.text.secondary,
                                                                        ))
                                                                        .child("LIVE VIDEO"),
                                                                )
                                                                .into_any_element()
                                                        } else {
                                                            img(path)
                                                                .w_full()
                                                                .h_full()
                                                                .rounded(px(if is_sel {
                                                                    10.0
                                                                } else {
                                                                    12.0
                                                                }))
                                                                .object_fit(ObjectFit::Cover)
                                                                .into_any_element()
                                                        })
                                                },
                                            )),
                                    ),
                            )
                            .child(
                                div()
                                    .id("paper-dock-next")
                                    .w(px(28.0))
                                    .h(px(76.0))
                                    .flex_shrink_0()
                                    .rounded(px(t.radii.sm))
                                    .bg(hsla(pill_bg))
                                    .hover(move |s| s.bg(hsla(hover)))
                                    .cursor_pointer()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|v, _, _, cx| v.step_selection(1, cx)),
                                    )
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(
                                        Icon::new(IconName::ChevronRight)
                                            .size(16.0)
                                            .color(if total > 1 {
                                                t.text.primary
                                            } else {
                                                t.text.muted
                                            }),
                                    ),
                            ),
                    ),
            )
    }
}
