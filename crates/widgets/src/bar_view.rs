//! Shared `DalyBar` top panel used by `daly-bar`, `daly-settings`, and `dalyshell-showcase`.
//!
//! Design principles (inspired by Noctalia, end-4, Caelestia, macOS):
//! - Borderless, flat tonal hierarchy — zero nested boxes or pipe clutter inside the bar.
//! - Unified UI typography (`Inter`) across date, time, workspaces, and media.
//! - Monochrome neutral chrome so the bar stays calm over any wallpaper.

use crate::icons::{Icon, IconName};
use crate::{hsla, theme};
use daly_config::{BarStyle, ThemeMode};
use daly_extensions::{BarSlot, BarWidgetContent, PlaybackStatus};
use daly_hyprland::CompositorStatus;
use daly_ipc::{IpcRequest, ShellSnapshot, ShellSurface, TrayItem};
use daly_system::ServiceAvailability;
use daly_theme::{ColorRgba, ThemeTokens};
use gpui::prelude::FluentBuilder;
use gpui::{
    App, FontWeight, InteractiveElement, IntoElement, MouseButton, ParentElement, RenderOnce,
    StatefulInteractiveElement, Styled, Window, div, img, px,
};
use std::path::PathBuf;
use std::rc::Rc;

type ActionHandler = Rc<dyn Fn(IpcRequest, &mut Window, &mut App)>;

/// Interpolated spring motion values driven by `DalyBarView` (zero-idle settling).
#[derive(Debug, Clone, Copy)]
pub struct BarMotion {
    /// Fractional active workspace slot index for the sliding capsule pill.
    pub ws_index: Option<f32>,
    /// `0.0..=1.0` crossfade/rise progress when the media track changes.
    pub media_reveal: f32,
    /// `0.0..=1.0` unread notification dot pop-in progress.
    pub notify_dot: f32,
}

impl Default for BarMotion {
    fn default() -> Self {
        Self {
            ws_index: None,
            media_reveal: 1.0,
            notify_dot: 1.0,
        }
    }
}

/// Minimal 32px full-width (or floating) DalyBar strip.
/// Left: Launcher icon + Workspaces (+ active window)
/// Center: Dead-center Date & Clock
/// Right: Flat Media readout + System Tray (SNI) + System Status / Quick Settings + Notifications
#[derive(IntoElement)]
pub struct DalyBarStrip {
    snapshot: ShellSnapshot,
    connected_to_core: bool,
    motion: BarMotion,
    top_radius: Option<f32>,
    on_action: Option<ActionHandler>,
}

impl DalyBarStrip {
    pub fn new(snapshot: ShellSnapshot, connected_to_core: bool) -> Self {
        Self {
            snapshot,
            connected_to_core,
            motion: BarMotion::default(),
            top_radius: None,
            on_action: None,
        }
    }

    pub fn motion(mut self, motion: BarMotion) -> Self {
        self.motion = motion;
        self
    }

    /// Round top corners when embedded inside a rounded desktop preview card.
    pub fn top_radius(mut self, radius: f32) -> Self {
        self.top_radius = Some(radius);
        self
    }

    pub fn on_action(
        mut self,
        handler: impl Fn(IpcRequest, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_action = Some(Rc::new(handler));
        self
    }
}

fn truncate_chars(text: &str, max: usize) -> String {
    if text.chars().count() > max {
        let cut: String = text.chars().take(max.saturating_sub(1)).collect();
        format!("{cut}…")
    } else {
        text.to_string()
    }
}

fn render_tray_icon(item: &TrayItem, t: &ThemeTokens) -> impl IntoElement {
    if let Some(path) = &item.icon_path {
        let lower = path.to_ascii_lowercase();
        if lower.ends_with(".png")
            || lower.ends_with(".jpg")
            || lower.ends_with(".jpeg")
            || lower.ends_with(".webp")
        {
            return img(PathBuf::from(path))
                .w(px(14.0))
                .h(px(14.0))
                .rounded(px(3.0))
                .into_any_element();
        }
        if lower.ends_with(".svg")
            && let Ok(bytes) = std::fs::read(path)
        {
            return gpui::svg()
                .data(&bytes)
                .w(px(14.0))
                .h(px(14.0))
                .text_color(hsla(t.text.primary))
                .into_any_element();
        }
    }

    let initial = item
        .title
        .chars()
        .find(|c| c.is_alphanumeric())
        .map(|c| c.to_ascii_uppercase().to_string())
        .unwrap_or_else(|| "•".to_string());

    div()
        .w(px(16.0))
        .h(px(16.0))
        .rounded(px(4.0))
        .bg(hsla(t.hover_bg()))
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(9.5))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(hsla(t.text.primary))
        .child(initial)
        .into_any_element()
}

impl RenderOnce for DalyBarStrip {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let _connected = self.connected_to_core;
        let t = theme(cx);
        let is_dark = t.mode == ThemeMode::Dark;
        let hover = t.hover_bg();

        let cfg = &self.snapshot.config;
        let bar_cfg = &cfg.bar;
        let floating = bar_cfg.style == BarStyle::Floating;
        let split_islands = bar_cfg.style == BarStyle::SplitIslands;
        let height = bar_cfg.height.max(28) as f32;

        // Flat matte bar surface respecting Surface Opacity & Adaptive Wallpaper Contrast
        let wp_is_light = cfg.wallpaper.active_is_light;
        let adaptive_boost = bar_cfg.adaptive_contrast && (is_dark == wp_is_light);
        let bar_alpha = if adaptive_boost {
            t.surface_opacity.max(0.95).clamp(0.55, 1.0)
        } else {
            t.surface_opacity.clamp(0.55, 1.0)
        };
        let bar_bg = if is_dark {
            ColorRgba::from_rgb8(13, 14, 18).with_alpha(bar_alpha)
        } else {
            ColorRgba::from_rgb8(244, 245, 248).with_alpha(bar_alpha.max(0.75))
        };
        let active_ws_bg = if is_dark {
            ColorRgba::new(1.0, 1.0, 1.0, 0.12)
        } else {
            ColorRgba::new(0.0, 0.0, 0.0, 0.085)
        };
        let island_hairline = crate::flat_overlay_hairline_themed(&t);

        let now = chrono::Local::now();
        let date_str = now.format("%a %d %b").to_string();
        let time_str = if bar_cfg.show_clock_seconds {
            now.format("%H:%M:%S").to_string()
        } else {
            now.format("%H:%M").to_string()
        };

        let on_action = self.on_action.clone();

        // ---------------------------------------------------------------------
        // LEFT ZONE: Launcher icon + borderless workspaces + optional active window
        // ---------------------------------------------------------------------
        let launcher_handler = on_action.clone();
        let launcher_btn = div()
            .id("bar-launcher-trigger")
            .h(px(22.0))
            .w(px(26.0))
            .rounded(px(6.0))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(move |s| s.bg(hsla(hover)))
            .when(launcher_handler.is_some(), move |d| {
                let h = launcher_handler.unwrap();
                d.on_mouse_down(MouseButton::Left, move |_, win, cx| {
                    h(
                        IpcRequest::ToggleSurface {
                            surface: ShellSurface::Launcher,
                        },
                        win,
                        cx,
                    );
                })
            })
            .child(Icon::new(IconName::Grid).size(13.0).color(t.text.secondary));

        let mut left_content = div()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(10.0))
            .child(launcher_btn);

        // Borderless workspaces row: smoothly sliding flat active capsule (24px slot + 2px gap = 26px stride)
        const WS_SLOT_W: f32 = 24.0;
        const WS_GAP: f32 = 2.0;
        const WS_STRIDE: f32 = WS_SLOT_W + WS_GAP;

        let ws_row = if self.snapshot.workspaces.is_empty() {
            let fallback: Vec<(i32, bool)> = if matches!(
                self.snapshot.compositor_status,
                CompositorStatus::Connected { .. }
            ) {
                vec![(1, true)]
            } else {
                vec![(1, true), (2, false), (3, false), (4, false), (5, false)]
            };
            let active_idx = fallback.iter().position(|(_, a)| *a).unwrap_or(0) as f32;
            let pill_x = self.motion.ws_index.unwrap_or(active_idx) * WS_STRIDE;
            div()
                .relative()
                .flex()
                .items_center()
                .gap(px(WS_GAP))
                .child(
                    div()
                        .absolute()
                        .left(px(pill_x))
                        .top(px(0.0))
                        .w(px(WS_SLOT_W))
                        .h(px(20.0))
                        .rounded_full()
                        .bg(hsla(active_ws_bg)),
                )
                .children(fallback.into_iter().map(|(id, active)| {
                    div()
                        .relative()
                        .h(px(20.0))
                        .w(px(WS_SLOT_W))
                        .rounded_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(11.5))
                        .font_weight(if active {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::NORMAL
                        })
                        .text_color(hsla(if active { t.text.primary } else { t.text.muted }))
                        .child(format!("{id}"))
                }))
        } else {
            let active_idx = self
                .snapshot
                .workspaces
                .iter()
                .position(|w| w.active)
                .unwrap_or(0) as f32;
            let pill_x = self.motion.ws_index.unwrap_or(active_idx) * WS_STRIDE;
            div()
                .relative()
                .flex()
                .items_center()
                .gap(px(WS_GAP))
                .child(
                    div()
                        .absolute()
                        .left(px(pill_x))
                        .top(px(0.0))
                        .w(px(WS_SLOT_W))
                        .h(px(20.0))
                        .rounded_full()
                        .bg(hsla(active_ws_bg)),
                )
                .children(self.snapshot.workspaces.iter().map(|ws| {
                    let ws_id = ws.id;
                    let active = ws.active;
                    let occupied = ws.windows > 0;
                    let handler = on_action.clone();
                    div()
                        .id(("bar-ws", ws_id as u64))
                        .relative()
                        .h(px(20.0))
                        .w(px(WS_SLOT_W))
                        .rounded_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .when(!active, move |d| d.hover(move |s| s.bg(hsla(hover))))
                        .when(handler.is_some(), move |d| {
                            let h = handler.unwrap();
                            d.on_mouse_down(MouseButton::Left, move |_, win, cx| {
                                h(IpcRequest::SwitchWorkspace { id: ws_id }, win, cx);
                            })
                        })
                        .text_size(px(11.5))
                        .font_weight(if active {
                            FontWeight::SEMIBOLD
                        } else if occupied {
                            FontWeight::MEDIUM
                        } else {
                            FontWeight::NORMAL
                        })
                        .text_color(hsla(if active {
                            t.text.primary
                        } else if occupied {
                            t.text.secondary
                        } else {
                            t.text.muted
                        }))
                        .child(ws.name.clone())
                }))
        };
        let layout_badge_el = if bar_cfg.show_layout_badge {
            let layout_label = self
                .snapshot
                .workspaces
                .iter()
                .find(|w| w.active)
                .map(|w| w.layout.display_name().to_string())
                .unwrap_or_else(|| {
                    cfg.window_management
                        .default_layout
                        .display_name()
                        .to_string()
                });
            Some(
                div()
                    .text_size(px(11.0))
                    .text_color(hsla(t.text.muted))
                    .child(layout_label),
            )
        } else {
            None
        };

        let active_win_el = if bar_cfg.show_active_window
            && let Some(win) = &self.snapshot.active_window
        {
            let label = if !win.title.is_empty() {
                truncate_chars(&win.title, 30)
            } else {
                truncate_chars(&win.class, 22)
            };
            Some(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(px(11.5))
                    .font_weight(FontWeight::NORMAL)
                    .text_color(hsla(t.text.secondary))
                    .child(label),
            )
        } else {
            None
        };

        // Respect configurable `bar.modules_left` ordering cleanly.
        let mut ws_slot = Some(ws_row);
        let mut layout_slot = layout_badge_el;
        let mut win_slot = active_win_el;
        let left_order = if bar_cfg.modules_left.is_empty() {
            vec![
                "workspaces".to_string(),
                "layout".to_string(),
                "active_window".to_string(),
            ]
        } else {
            bar_cfg.modules_left.clone()
        };
        for key in &left_order {
            match key.as_str() {
                "workspaces" => {
                    if let Some(el) = ws_slot.take() {
                        left_content = left_content.child(el);
                    }
                }
                "layout" => {
                    if let Some(el) = layout_slot.take() {
                        left_content = left_content.child(el);
                    }
                }
                "active_window" => {
                    if let Some(el) = win_slot.take() {
                        left_content = left_content.child(el);
                    }
                }
                _ => {}
            }
        }
        if let Some(el) = ws_slot.take() {
            left_content = left_content.child(el);
        }
        if let Some(el) = layout_slot.take() {
            left_content = left_content.child(el);
        }
        if let Some(el) = win_slot.take() {
            left_content = left_content.child(el);
        }

        let left = div()
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .justify_start()
            .child(
                left_content.when(split_islands, |d| {
                    d.h(px(height))
                        .px(px(10.0))
                        .rounded(px(10.0))
                        .bg(hsla(bar_bg))
                        .border_1()
                        .border_color(hsla(island_hairline))
                        .shadow(crate::flat_ambient_shadow(is_dark))
                }),
            );

        // ---------------------------------------------------------------------
        // CENTER ZONE: Dead-center unified UI typography (Date + Time)
        // ---------------------------------------------------------------------
        let clock_handler = on_action.clone();
        let center = div()
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .id("bar-clock-pill")
                    .h(px(22.0))
                    .px(px(10.0))
                    .rounded(px(6.0))
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .cursor_pointer()
                    .hover(move |s| s.bg(hsla(hover)))
                    .when(clock_handler.is_some(), move |d| {
                        let h = clock_handler.unwrap();
                        d.on_mouse_down(MouseButton::Left, move |_, win, cx| {
                            h(
                                IpcRequest::ToggleSurface {
                                    surface: ShellSurface::Notify,
                                },
                                win,
                                cx,
                            );
                        })
                    })
                    .child(
                        div()
                            .text_size(px(12.0))
                            .font_weight(FontWeight::NORMAL)
                            .text_color(hsla(t.text.secondary))
                            .child(date_str),
                    )
                    .child(
                        div()
                            .text_size(px(12.0))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(hsla(t.text.primary))
                            .child(time_str),
                    ),
            )
            .when(split_islands, |d| {
                d.h(px(height))
                    .px(px(6.0))
                    .rounded(px(10.0))
                    .bg(hsla(bar_bg))
                    .border_1()
                    .border_color(hsla(island_hairline))
                    .shadow(crate::flat_ambient_shadow(is_dark))
            });

        // ---------------------------------------------------------------------
        // RIGHT ZONE: Recording + Ordered modules (Media, Tray, Mic, EN/RU, System, Bell)
        // ---------------------------------------------------------------------
        let mut right_content = div().min_w_0().flex().items_center().gap(px(9.0));

        // 0. Inline Live Recording Indicator (integrated right inside DalyBar — no separate island)
        if self.snapshot.recording.active {
            let now_secs = chrono::Utc::now().timestamp().max(0) as u64;
            let elapsed = now_secs.saturating_sub(self.snapshot.recording.started_epoch_secs);
            let rec_label = format!("REC {:02}:{:02}", elapsed / 60, elapsed % 60);
            let rec_pid = self.snapshot.recording.pid;
            let handler = on_action.clone();
            right_content = right_content.child(
                div()
                    .id("bar-rec-pill")
                    .h(px(21.0))
                    .px(px(8.0))
                    .rounded_full()
                    .bg(hsla(t.status.danger.with_alpha(0.18)))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .gap(px(5.0))
                    .when(handler.is_some(), move |d| {
                        let h = handler.unwrap();
                        d.on_mouse_down(MouseButton::Left, move |_, win, cx| {
                            daly_system::stop_screen_recording(rec_pid);
                            h(
                                IpcRequest::SetRecordingState {
                                    active: false,
                                    output_path: None,
                                    pid: None,
                                },
                                win,
                                cx,
                            );
                        })
                    })
                    .child(
                        div()
                            .w(px(6.0))
                            .h(px(6.0))
                            .rounded_full()
                            .bg(hsla(t.status.danger)),
                    )
                    .child(
                        div()
                            .font_family(t.font_mono.clone())
                            .text_size(px(10.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(hsla(t.status.danger))
                            .child(rec_label),
                    ),
            );
        }

        // 1. Flat, borderless monochrome media readout (click opens compact DalyMedia popover)
        let primary_media_ext_id = self
            .snapshot
            .primary_media
            .as_ref()
            .map(|m| m.source_id.clone());

        let media_module = if bar_cfg.show_media
            && let Some(media) = &self.snapshot.primary_media
        {
            let handler = on_action.clone();
            let is_playing = media.status == PlaybackStatus::Playing;
            let media_t = self.motion.media_reveal.clamp(0.0, 1.0);
            let media_dy = (1.0 - media_t) * 4.0;
            Some(
                div()
                    .id("bar-media-pill")
                    .h(px(22.0))
                    .px(px(7.0))
                    .pt(px(media_dy))
                    .opacity(media_t.max(0.05))
                    .rounded(px(6.0))
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .cursor_pointer()
                    .hover(move |s| s.bg(hsla(hover)))
                    .when(handler.is_some(), move |d| {
                        let h = handler.unwrap();
                        d.on_mouse_down(MouseButton::Left, move |_, win, cx| {
                            h(
                                IpcRequest::ToggleSurface {
                                    surface: ShellSurface::Media,
                                },
                                win,
                                cx,
                            );
                        })
                    })
                    .child(Icon::new(IconName::Music).size(12.0).color(if is_playing {
                        t.text.primary
                    } else {
                        t.text.muted
                    }))
                    .child(
                        div()
                            .text_size(px(11.5))
                            .font_weight(FontWeight::NORMAL)
                            .text_color(hsla(if is_playing {
                                t.text.secondary
                            } else {
                                t.text.muted
                            }))
                            .child(truncate_chars(&media.title, 22)),
                    )
                    .when(is_playing, |d| {
                        d.child(
                            div()
                                .flex()
                                .items_end()
                                .gap(px(1.5))
                                .h(px(10.0))
                                .child(
                                    div()
                                        .w(px(1.5))
                                        .h(px(4.5))
                                        .rounded_full()
                                        .bg(hsla(t.text.secondary)),
                                )
                                .child(
                                    div()
                                        .w(px(1.5))
                                        .h(px(8.5))
                                        .rounded_full()
                                        .bg(hsla(t.text.primary)),
                                )
                                .child(
                                    div()
                                        .w(px(1.5))
                                        .h(px(6.0))
                                        .rounded_full()
                                        .bg(hsla(t.text.secondary)),
                                ),
                        )
                    }),
            )
        } else {
            None
        };

        // 2. Non-media extension widgets (flat, borderless)
        let ext_right_widgets: Vec<_> = self
            .snapshot
            .bar_widgets
            .iter()
            .filter(|w| {
                if w.slot != BarSlot::Right {
                    return false;
                }
                if matches!(w.content, BarWidgetContent::MediaPill { .. })
                    && bar_cfg.show_media
                    && primary_media_ext_id.as_deref() == Some(w.extension_id.as_str())
                {
                    return false;
                }
                true
            })
            .cloned()
            .collect();

        for (idx, widget) in ext_right_widgets.into_iter().enumerate() {
            let handler = on_action.clone();
            let ext_id = widget.extension_id.clone();
            let action_id = widget.click_action_id.clone();
            let rendered = match widget.content {
                BarWidgetContent::Text { text, .. } => div()
                    .text_size(px(11.5))
                    .text_color(hsla(t.text.secondary))
                    .child(truncate_chars(&text, 20)),
                BarWidgetContent::Metric { label, value, unit } => div()
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .text_size(px(11.5))
                    .child(div().text_color(hsla(t.text.muted)).child(label))
                    .child(
                        div()
                            .text_color(hsla(t.text.secondary))
                            .child(format!("{value}{}", unit.unwrap_or_default())),
                    ),
                BarWidgetContent::Progress { label, ratio, .. } => div()
                    .flex()
                    .items_center()
                    .gap(px(5.0))
                    .text_size(px(11.5))
                    .text_color(hsla(t.text.secondary))
                    .child(label)
                    .child(
                        div()
                            .w(px(28.0))
                            .h(px(3.0))
                            .rounded_full()
                            .bg(hsla(t.hover_bg()))
                            .child(
                                div()
                                    .h_full()
                                    .w(gpui::relative(ratio.clamp(0.0, 1.0)))
                                    .rounded_full()
                                    .bg(hsla(t.text.primary)),
                            ),
                    ),
                BarWidgetContent::MediaPill { title, .. } => div()
                    .text_size(px(11.5))
                    .text_color(hsla(t.text.secondary))
                    .child(truncate_chars(&title, 20)),
            };
            right_content = right_content.child(
                div()
                    .id(("ext-bar-mod", idx as u64))
                    .h(px(22.0))
                    .px(px(6.0))
                    .rounded(px(6.0))
                    .flex()
                    .items_center()
                    .cursor_pointer()
                    .hover(move |s| s.bg(hsla(hover)))
                    .when(handler.is_some() && action_id.is_some(), move |d| {
                        let h = handler.unwrap();
                        let aid = action_id.unwrap();
                        let eid = ext_id.clone();
                        d.on_click(move |_, win, cx| {
                            h(
                                IpcRequest::InvokeExtensionAction {
                                    extension_id: eid.clone(),
                                    action_id: aid.clone(),
                                    payload: None,
                                },
                                win,
                                cx,
                            );
                        })
                    })
                    .child(rendered),
            );
        }

        // 3. Real System Tray icons (StatusNotifierItem / SNI)
        let visible_tray: Vec<&TrayItem> = self
            .snapshot
            .tray_items
            .iter()
            .filter(|i| !i.status.eq_ignore_ascii_case("Passive"))
            .collect();

        let tray_module = if !visible_tray.is_empty() {
            Some(div().flex().items_center().gap(px(2.0)).children(
                visible_tray.into_iter().enumerate().map(|(idx, item)| {
                    let handler = on_action.clone();
                    let svc = item.service.clone();
                    let path = item.object_path.clone();
                    div()
                        .id(("bar-tray-item", idx as u64))
                        .w(px(22.0))
                        .h(px(22.0))
                        .rounded(px(5.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .hover(move |s| s.bg(hsla(hover)))
                        .when(handler.is_some(), move |d| {
                            let h = handler.unwrap();
                            let s = svc.clone();
                            let p = path.clone();
                            d.on_click(move |_, win, cx| {
                                h(
                                    IpcRequest::ActivateTrayItem {
                                        service: s.clone(),
                                        object_path: p.clone(),
                                    },
                                    win,
                                    cx,
                                );
                            })
                        })
                        .child(render_tray_icon(item, &t))
                }),
            ))
        } else {
            None
        };

        // 3b. Active Microphone privacy indicator (subtle coral dot + mic glyph only when capturing)
        let mic_module = if bar_cfg.show_mic_indicator && self.snapshot.system.mic_active {
            Some(
                div()
                    .id("bar-mic-privacy")
                    .h(px(20.0))
                    .px(px(6.0))
                    .rounded_full()
                    .bg(hsla(t.status.danger.with_alpha(0.16)))
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .child(
                        div()
                            .w(px(5.0))
                            .h(px(5.0))
                            .rounded_full()
                            .bg(hsla(t.status.danger)),
                    )
                    .child(Icon::new(IconName::Mic).size(11.5).color(t.status.danger)),
            )
        } else {
            None
        };

        // 3c. Keyboard layout badge (`EN` / `RU`) — click switches active compositor layout
        let kb_handler = on_action.clone();
        let kb_code = if self.snapshot.system.keyboard_layout.is_empty() {
            "EN".to_string()
        } else {
            self.snapshot.system.keyboard_layout.clone()
        };
        let kb_module = if bar_cfg.show_keyboard_layout {
            Some(
                div()
                    .id("bar-kb-layout")
                    .h(px(20.0))
                    .px(px(6.0))
                    .rounded(px(5.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(move |s| s.bg(hsla(hover)))
                    .when(kb_handler.is_some(), move |d| {
                        let h = kb_handler.unwrap();
                        d.on_mouse_down(MouseButton::Left, move |_, win, cx| {
                            h(IpcRequest::SwitchKeyboardLayout, win, cx);
                        })
                    })
                    .font_family(t.font_mono.clone())
                    .text_size(px(10.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(hsla(t.text.secondary))
                    .child(kb_code),
            )
        } else {
            None
        };

        // 4. Flat System Controls (Status cluster -> Quick Settings + Notification Bell)
        let ctrl_handler = on_action.clone();
        let mut sys_cluster = div()
            .id("bar-system-cluster")
            .h(px(22.0))
            .px(px(6.0))
            .rounded(px(6.0))
            .flex()
            .items_center()
            .gap(px(9.0))
            .cursor_pointer()
            .hover(move |s| s.bg(hsla(hover)))
            .when(ctrl_handler.is_some(), move |d| {
                let h = ctrl_handler.unwrap();
                d.on_mouse_down(MouseButton::Left, move |_, win, cx| {
                    h(
                        IpcRequest::ToggleSurface {
                            surface: ShellSurface::Control,
                        },
                        win,
                        cx,
                    );
                })
            });

        let mut has_hw_status = false;
        if matches!(
            self.snapshot.system.network.availability,
            ServiceAvailability::Available
        ) {
            has_hw_status = true;
            sys_cluster = sys_cluster.child(Icon::new(IconName::Wifi).size(13.5).color(
                if self.snapshot.system.network.wifi_enabled {
                    t.text.primary
                } else {
                    t.text.muted
                },
            ));
        }
        if matches!(
            self.snapshot.system.bluetooth.availability,
            ServiceAvailability::Available
        ) && self.snapshot.system.bluetooth.powered
        {
            has_hw_status = true;
            sys_cluster = sys_cluster.child(
                Icon::new(IconName::Bluetooth)
                    .size(13.5)
                    .color(t.text.secondary),
            );
        }
        if matches!(
            self.snapshot.system.audio.availability,
            ServiceAvailability::Available
        ) {
            has_hw_status = true;
            sys_cluster = sys_cluster.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .child(
                        Icon::new(IconName::Volume)
                            .size(13.5)
                            .color(t.text.secondary),
                    )
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(hsla(t.text.secondary))
                            .child(format!("{}%", self.snapshot.system.audio.volume_percent)),
                    ),
            );
        }
        if let Some(pct) = self.snapshot.system.battery.percent {
            has_hw_status = true;
            sys_cluster = sys_cluster.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .child(Icon::new(IconName::Battery).size(13.5).color(
                        if self.snapshot.system.battery.charging {
                            t.status.success
                        } else {
                            t.text.secondary
                        },
                    ))
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(hsla(t.text.secondary))
                            .child(format!("{pct}%")),
                    ),
            );
        }

        if !has_hw_status {
            sys_cluster = sys_cluster.child(
                Icon::new(IconName::Sliders)
                    .size(13.5)
                    .color(t.text.secondary),
            );
        }

        let notify_handler = on_action.clone();
        let unread_count = self.snapshot.notifications.len();
        let dnd = cfg.notifications.do_not_disturb;
        let bell_btn = div()
            .id("bar-notify-trigger")
            .relative()
            .h(px(22.0))
            .w(px(24.0))
            .rounded(px(6.0))
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .hover(move |s| s.bg(hsla(hover)))
            .when(notify_handler.is_some(), move |d| {
                let h = notify_handler.unwrap();
                d.on_mouse_down(MouseButton::Left, move |_, win, cx| {
                    h(
                        IpcRequest::ToggleSurface {
                            surface: ShellSurface::Notify,
                        },
                        win,
                        cx,
                    );
                })
            })
            .child(Icon::new(IconName::Bell).size(13.5).color(if dnd {
                t.text.muted
            } else if unread_count > 0 {
                t.text.primary
            } else {
                t.text.secondary
            }))
            .when(
                unread_count > 0 && !dnd && self.motion.notify_dot > 0.05,
                |d| {
                    let s = self.motion.notify_dot.clamp(0.0, 1.15);
                    let sz = 4.5 * s;
                    let inset = 4.0 + (4.5 - sz) * 0.5;
                    d.child(
                        div()
                            .absolute()
                            .top(px(inset))
                            .right(px(inset))
                            .w(px(sz))
                            .h(px(sz))
                            .opacity(s.min(1.0))
                            .rounded_full()
                            .bg(hsla(t.text.primary)),
                    )
                },
            );

        // Assemble right modules strictly in configured `bar.modules_right` order.
        let mut media_slot = media_module;
        let mut tray_slot = tray_module;
        let mut mic_slot = mic_module;
        let mut kb_slot = kb_module;
        let mut sys_slot = Some(sys_cluster);
        let mut bell_slot = Some(bell_btn);

        let right_order = if bar_cfg.modules_right.is_empty() {
            vec![
                "media".to_string(),
                "tray".to_string(),
                "mic".to_string(),
                "keyboard".to_string(),
                "system".to_string(),
                "notifications".to_string(),
            ]
        } else {
            bar_cfg.modules_right.clone()
        };
        for key in &right_order {
            match key.as_str() {
                "media" => {
                    if let Some(el) = media_slot.take() {
                        right_content = right_content.child(el);
                    }
                }
                "tray" => {
                    if let Some(el) = tray_slot.take() {
                        right_content = right_content.child(el);
                    }
                }
                "mic" => {
                    if let Some(el) = mic_slot.take() {
                        right_content = right_content.child(el);
                    }
                }
                "keyboard" => {
                    if let Some(el) = kb_slot.take() {
                        right_content = right_content.child(el);
                    }
                }
                "system" => {
                    if let Some(el) = sys_slot.take() {
                        right_content = right_content.child(el);
                    }
                }
                "notifications" => {
                    if let Some(el) = bell_slot.take() {
                        right_content = right_content.child(el);
                    }
                }
                _ => {}
            }
        }
        // Append any enabled modules not explicitly listed in legacy user configs
        if let Some(el) = media_slot.take() {
            right_content = right_content.child(el);
        }
        if let Some(el) = tray_slot.take() {
            right_content = right_content.child(el);
        }
        if let Some(el) = mic_slot.take() {
            right_content = right_content.child(el);
        }
        if let Some(el) = kb_slot.take() {
            right_content = right_content.child(el);
        }
        if let Some(el) = sys_slot.take() {
            right_content = right_content.child(el);
        }
        if let Some(el) = bell_slot.take() {
            right_content = right_content.child(el);
        }

        let right = div()
            .flex_1()
            .min_w_0()
            .flex()
            .items_center()
            .justify_end()
            .child(
                right_content.when(split_islands, |d| {
                    d.h(px(height))
                        .px(px(10.0))
                        .rounded(px(10.0))
                        .bg(hsla(bar_bg))
                        .border_1()
                        .border_color(hsla(island_hairline))
                        .shadow(crate::flat_ambient_shadow(is_dark))
                }),
            );

        div()
            .w_full()
            .h(px(height))
            .when(!split_islands, |d| {
                d.px(px(12.0))
                    .bg(hsla(bar_bg))
                    .when(adaptive_boost && !floating, |d| {
                        d.border_b_1().border_color(hsla(island_hairline))
                    })
                    .when(floating, |d| {
                        d.rounded(px(10.0))
                            .border_1()
                            .border_color(hsla(island_hairline))
                            .shadow(crate::flat_ambient_shadow(is_dark))
                    })
                    .when(!floating, |d| {
                        d.when_some(self.top_radius, |d, r| d.rounded_t(px(r)))
                    })
            })
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .font_family(t.font_ui.clone())
            .child(left)
            .child(center)
            .child(right)
    }
}
