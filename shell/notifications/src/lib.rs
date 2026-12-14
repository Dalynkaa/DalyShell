use daly_animation::{FrameClock, SpringParams, SpringState};
use daly_config::{AnimationConfig, ConfigStore, ThemeMode};
use daly_ipc::{IpcEvent, IpcRequest, ShellSnapshot, ShellSurface};
use daly_system::{NotificationItem, NotificationUrgency};
use daly_theme::{ColorRgba, ThemeTokens};
use daly_wayland::ShellSurfaceSpec;
use daly_widgets::icons::{Icon, IconName};
use daly_widgets::ipc_bridge::{BridgeMsg, CoreIpcBridge};
use daly_widgets::{
    flat_ambient_shadow_themed, flat_overlay_hairline_themed, flat_pill_bg, flat_pill_shadow,
    flat_surface_bg_themed, hsla, overlay_top_inset, set_theme, theme,
};
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, App, AppContext, Context, FocusHandle, Focusable, FontWeight, InteractiveElement,
    IntoElement, KeyDownEvent, MouseButton, ParentElement, QuitMode, Render,
    StatefulInteractiveElement, Styled, Window, WindowHandle, div, px,
};
use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tracing_subscriber::EnvFilter;

fn format_relative_time(ts_unix: i64) -> String {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(ts_unix);
    let diff = (now - ts_unix).max(0);
    if diff < 45 {
        "now".into()
    } else if diff < 3600 {
        format!("{}m", diff / 60)
    } else if diff < 86400 {
        format!("{}h", diff / 3600)
    } else {
        format!("{}d", diff / 86400)
    }
}

fn app_icon_glyph(app_name: &str) -> Option<IconName> {
    let lower = app_name.to_ascii_lowercase();
    if lower.contains("wave") || lower.contains("music") || lower.contains("spotify") {
        Some(IconName::Music)
    } else if lower.contains("term")
        || lower.contains("alacritty")
        || lower.contains("kitty")
        || lower.contains("shell")
    {
        Some(IconName::Terminal)
    } else if lower.contains("file") || lower.contains("dolphin") || lower.contains("nautilus") {
        Some(IconName::Folder)
    } else if lower.contains("wifi") || lower.contains("network") {
        Some(IconName::Wifi)
    } else if lower.contains("blue") {
        Some(IconName::Bluetooth)
    } else if lower.contains("battery") || lower.contains("power") {
        Some(IconName::Battery)
    } else if lower.contains("setting") || lower.contains("system") {
        Some(IconName::Settings)
    } else {
        None
    }
}

/// Strictly flat monochrome app tile (zero 3D gradients, zero bevels, zero borders — per docs/DESIGN_SYSTEM.md).
fn render_flat_app_icon(app_name: &str, is_dark: bool, t: &ThemeTokens) -> AnyElement {
    let tile_bg = if is_dark {
        ColorRgba::new(1.0, 1.0, 1.0, 0.065)
    } else {
        ColorRgba::new(0.0, 0.0, 0.0, 0.055)
    };
    let inner = if let Some(icon) = app_icon_glyph(app_name) {
        Icon::new(icon)
            .size(15.0)
            .color(t.text.primary)
            .into_any_element()
    } else {
        let ch = app_name
            .chars()
            .find(|c| c.is_alphanumeric())
            .map(|c| c.to_ascii_uppercase().to_string())
            .unwrap_or_else(|| "N".into());
        div()
            .text_size(px(12.5))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(hsla(t.text.primary))
            .child(ch)
            .into_any_element()
    };

    div()
        .w(px(30.0))
        .h(px(30.0))
        .rounded(px(6.0))
        .bg(hsla(tile_bg))
        .flex()
        .items_center()
        .justify_center()
        .flex_shrink_0()
        .child(inner)
        .into_any_element()
}

/// Strictly flat minimalist notification card (zero borders, zero gradients, zero 3D bevels).
fn render_flat_notification_card(
    id_prefix: &'static str,
    n: &NotificationItem,
    is_dark: bool,
    t: &ThemeTokens,
    on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let critical = n.urgency == NotificationUrgency::Critical;
    let card_bg = flat_surface_bg_themed(t);
    let hover_bg = if is_dark {
        ColorRgba::from_rgb8(26, 28, 35).with_alpha(0.96)
    } else {
        ColorRgba::from_rgb8(255, 255, 255).with_alpha(0.98)
    };

    let show_app_tag = !n.app_name.is_empty()
        && !n.app_name.eq_ignore_ascii_case(&n.summary)
        && !n
            .body
            .to_ascii_lowercase()
            .contains(&n.app_name.to_ascii_lowercase());

    div()
        .id((id_prefix, n.id as u64))
        .relative()
        .w_full()
        .rounded(px(t.radii.md))
        .bg(hsla(card_bg))
        .border_1()
        .border_color(hsla(flat_overlay_hairline_themed(t)))
        .shadow(flat_ambient_shadow_themed(t))
        .hover(move |s| s.bg(hsla(hover_bg)))
        .px(px(14.0))
        .py(px(12.0))
        .flex()
        .items_center()
        .gap(px(12.0))
        .cursor_pointer()
        .on_click(on_click)
        .when(critical, |d| {
            d.child(
                div()
                    .absolute()
                    .left(px(0.0))
                    .top(px(10.0))
                    .bottom(px(10.0))
                    .w(px(2.5))
                    .rounded_r(px(2.0))
                    .bg(hsla(t.status.danger)),
            )
        })
        .child(render_flat_app_icon(&n.app_name, is_dark, t))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(
                    div()
                        .flex()
                        .items_baseline()
                        .justify_between()
                        .gap(px(8.0))
                        .child(
                            div()
                                .flex()
                                .items_baseline()
                                .gap(px(6.0))
                                .min_w_0()
                                .flex_1()
                                .child(
                                    div()
                                        .truncate()
                                        .text_size(px(13.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(hsla(t.text.primary))
                                        .child(n.summary.clone()),
                                )
                                .when(show_app_tag, |d| {
                                    d.child(
                                        div()
                                            .flex_shrink_0()
                                            .text_size(px(11.0))
                                            .text_color(hsla(t.text.muted))
                                            .child(n.app_name.clone()),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_size(px(11.0))
                                .text_color(hsla(t.text.muted))
                                .child(format_relative_time(n.timestamp_unix)),
                        ),
                )
                .when(!n.body.is_empty(), |d| {
                    d.child(
                        div()
                            .text_size(px(12.0))
                            .text_color(hsla(t.text.secondary))
                            .child(n.body.clone()),
                    )
                }),
        )
        .into_any_element()
}

// =============================================================================
// 1. Ephemeral Flat Minimalist Toasts (per-toast spring entrance & smooth exit)
// =============================================================================

struct AnimatedToast {
    item: NotificationItem,
    spring: SpringState,
    closing: bool,
}

struct ToastStackView {
    toasts: Vec<AnimatedToast>,
    anim_cfg: AnimationConfig,
    clock: FrameClock,
}

impl ToastStackView {
    fn new(
        items: Vec<NotificationItem>,
        already_visible: &HashSet<u32>,
        anim_cfg: AnimationConfig,
    ) -> Self {
        let toasts = items
            .into_iter()
            .map(|item| {
                let start = if already_visible.contains(&item.id) {
                    1.0
                } else {
                    0.0
                };
                let mut spring = SpringState::new(start, SpringParams::snappy());
                spring.set_target(1.0);
                AnimatedToast {
                    item,
                    spring,
                    closing: false,
                }
            })
            .collect();
        Self {
            toasts,
            anim_cfg,
            clock: FrameClock::new(),
        }
    }

    fn visible_items(&self) -> Vec<NotificationItem> {
        self.toasts
            .iter()
            .filter(|t| !t.closing)
            .map(|t| t.item.clone())
            .collect()
    }

    fn dismiss_toast(&mut self, id: u32, window: &mut Window, cx: &mut Context<Self>) {
        if !self.anim_cfg.enabled {
            self.toasts.retain(|t| t.item.id != id);
            if self.toasts.is_empty() {
                window.remove_window();
            } else {
                cx.notify();
            }
            return;
        }
        let mut changed = false;
        for toast in &mut self.toasts {
            if toast.item.id == id && !toast.closing {
                toast.closing = true;
                toast.spring.params = SpringParams::dismiss();
                toast.spring.set_target(0.0);
                changed = true;
            }
        }
        if changed {
            self.clock.reset();
            cx.notify();
        }
    }
}

impl Render for ToastStackView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let dt = self.clock.tick();
        let mut animating = false;
        for toast in &mut self.toasts {
            if !toast.spring.is_settled() {
                animating |= toast.spring.step(dt, &self.anim_cfg);
            }
        }
        self.toasts
            .retain(|t| !(t.closing && t.spring.value <= 0.03));
        if self.toasts.is_empty() {
            window.remove_window();
        } else if animating {
            window.request_animation_frame();
        }

        let t = theme(cx);
        let is_dark = t.mode == ThemeMode::Dark;
        let top_inset = overlay_top_inset();

        div()
            .size_full()
            .when(top_inset > 0.0, |d| d.pt(px(top_inset)))
            .pt(px(12.0))
            .pb(px(28.0))
            .flex()
            .flex_col()
            .gap(px(8.0))
            .font_family(t.font_ui.clone())
            .text_color(hsla(t.text.primary))
            .children(self.toasts.iter().map(|toast| {
                let nid = toast.item.id;
                let p = toast.spring.value.clamp(0.0, 1.0);
                let slide_x = (1.0 - p) * 26.0;
                let handler = cx.listener(move |v, _, win, cx| {
                    v.dismiss_toast(nid, win, cx);
                });
                div()
                    .w_full()
                    .pl(px(18.0 + slide_x))
                    .pr(px((12.0 - slide_x * 0.45).max(0.0)))
                    .opacity(p.max(0.02))
                    .child(render_flat_notification_card(
                        "toast",
                        &toast.item,
                        is_dark,
                        &t,
                        handler,
                    ))
            }))
    }
}

// =============================================================================
// 2. Flat Minimalist Notification Stream (macOS drawer spring + staggered cards)
// =============================================================================

struct NotifyCenterView {
    focus_handle: FocusHandle,
    snapshot: ShellSnapshot,
    bridge: CoreIpcBridge,
    drawer_spring: SpringState,
    closing: bool,
    clock: FrameClock,
}

impl Focusable for NotifyCenterView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl NotifyCenterView {
    fn new(cx: &mut Context<Self>, snapshot: ShellSnapshot, bridge: CoreIpcBridge) -> Self {
        let mut drawer_spring = SpringState::new(0.0, SpringParams::macos_sheet());
        drawer_spring.set_target(1.0);
        Self {
            focus_handle: cx.focus_handle(),
            snapshot,
            bridge,
            drawer_spring,
            closing: false,
            clock: FrameClock::new(),
        }
    }

    fn begin_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.snapshot.config.animations.enabled {
            window.remove_window();
            return;
        }
        if !self.closing {
            self.closing = true;
            self.drawer_spring.params = SpringParams::dismiss();
            self.drawer_spring.set_target(0.0);
            self.clock.reset();
            cx.notify();
        }
    }

    fn on_key_down(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if ev.keystroke.key.as_str() == "escape" {
            self.begin_close(window, cx);
        }
    }
}

impl Render for NotifyCenterView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.focus_handle.is_focused(window) && !self.closing {
            self.focus_handle.focus(window, cx);
        }

        let dt = self.clock.tick();
        let anim_cfg = &self.snapshot.config.animations;
        let animating = if !self.drawer_spring.is_settled() {
            self.drawer_spring.step(dt, anim_cfg)
        } else {
            false
        };
        if self.closing && self.drawer_spring.value <= 0.03 {
            window.remove_window();
        } else if animating {
            window.request_animation_frame();
        }

        let drawer_p = self.drawer_spring.value.clamp(0.0, 1.0);
        let drawer_slide_x = (1.0 - drawer_p) * 28.0;

        let t = theme(cx);
        let is_dark = t.mode == ThemeMode::Dark;
        let top_inset = overlay_top_inset();
        let dnd = self.snapshot.config.notifications.do_not_disturb;
        let items: Vec<NotificationItem> = self
            .snapshot
            .notifications
            .iter()
            .filter(|n| {
                !self
                    .snapshot
                    .config
                    .notifications
                    .muted_apps
                    .contains(&n.app_name)
            })
            .cloned()
            .collect();

        let pill_hover = if is_dark {
            ColorRgba::from_rgb8(34, 37, 46).with_alpha(0.95)
        } else {
            ColorRgba::from_rgb8(226, 229, 238).with_alpha(0.95)
        };

        div()
            .id("daly-notify-center-root")
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::on_key_down))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|v, _, win, cx| v.begin_close(win, cx)),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|v, _, win, cx| v.begin_close(win, cx)),
            )
            .size_full()
            .when(top_inset > 0.0, |d| d.pt(px(top_inset)))
            .pt(px(12.0))
            .flex()
            .justify_end()
            .items_start()
            .child(
                div()
                    .id("daly-notify-center-panel")
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                    .w(px(392.0))
                    .max_w_full()
                    .max_h(px(520.0))
                    .opacity(drawer_p.max(0.01))
                    .font_family(t.font_ui.clone())
                    .text_color(hsla(t.text.primary))
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
            // Minimal flat floating header
            .child(
                div()
                    .w_full()
                    .pl(px(20.0 + drawer_slide_x))
                    .pr(px((14.0 - drawer_slide_x * 0.45).max(0.0)))
                    .pb(px(4.0))
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(13.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(hsla(t.text.primary))
                            .child("Notifications"),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .id("nc-dnd-pill")
                                    .h(px(24.0))
                                    .px(px(9.0))
                                    .rounded(px(6.0))
                                    .bg(hsla(flat_pill_bg(is_dark, dnd)))
                                    .border_1()
                                    .border_color(hsla(flat_overlay_hairline_themed(&t)))
                                    .shadow(flat_pill_shadow(is_dark))
                                    .when(!dnd, move |d| d.hover(move |s| s.bg(hsla(pill_hover))))
                                    .flex()
                                    .items_center()
                                    .gap(px(5.0))
                                    .cursor_pointer()
                                    .on_click(cx.listener(|v, _, _, cx| {
                                        let mut next = v.snapshot.config.clone();
                                        next.notifications.do_not_disturb =
                                            !next.notifications.do_not_disturb;
                                        v.snapshot.config = next.clone();
                                        v.bridge.send(IpcRequest::UpdateConfig {
                                            config: Box::new(next),
                                        });
                                        cx.notify();
                                    }))
                                    .child(Icon::new(IconName::Moon).size(11.5).color(if dnd {
                                        if is_dark {
                                            ColorRgba::from_rgb8(16, 18, 24)
                                        } else {
                                            ColorRgba::from_rgb8(248, 250, 254)
                                        }
                                    } else {
                                        t.text.secondary
                                    }))
                                    .child(
                                        div()
                                            .text_size(px(11.0))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(hsla(if dnd {
                                                if is_dark {
                                                    ColorRgba::from_rgb8(16, 18, 24)
                                                } else {
                                                    ColorRgba::from_rgb8(248, 250, 254)
                                                }
                                            } else {
                                                t.text.secondary
                                            }))
                                            .child("DND"),
                                    ),
                            )
                            .when(!items.is_empty(), |d| {
                                d.child(
                                    div()
                                        .id("nc-clear-pill")
                                        .h(px(24.0))
                                        .px(px(10.0))
                                        .rounded(px(6.0))
                                        .bg(hsla(flat_pill_bg(is_dark, false)))
                                        .border_1()
                                        .border_color(hsla(flat_overlay_hairline_themed(&t)))
                                        .shadow(flat_pill_shadow(is_dark))
                                        .hover(move |s| s.bg(hsla(pill_hover)))
                                        .flex()
                                        .items_center()
                                        .cursor_pointer()
                                        .on_click(cx.listener(|v, _, _, cx| {
                                            v.snapshot.notifications.clear();
                                            v.bridge.send(IpcRequest::ClearNotifications);
                                            cx.notify();
                                        }))
                                        .text_size(px(11.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(hsla(t.text.secondary))
                                        .child("Clear"),
                                )
                            }),
                    ),
            )
            .when(items.is_empty(), |d| {
                d.child(
                    div()
                        .w_full()
                        .pl(px(18.0))
                        .pr(px(12.0))
                        .pt(px(4.0))
                        .pb(px(28.0))
                        .child(
                            div()
                                .w_full()
                                .rounded(px(t.radii.md))
                                .bg(hsla(flat_surface_bg_themed(&t)))
                                .border_1()
                                .border_color(hsla(flat_overlay_hairline_themed(&t)))
                                .shadow(flat_ambient_shadow_themed(&t))
                                .px(px(16.0))
                                .py(px(22.0))
                                .flex()
                                .flex_col()
                                .items_center()
                                .gap(px(6.0))
                                .child(Icon::new(IconName::Bell).size(16.0).color(t.text.muted))
                                .child(
                                    div()
                                        .text_size(px(12.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(hsla(t.text.secondary))
                                        .child("No notifications"),
                                ),
                        ),
                )
            })
            .when(!items.is_empty(), |d| {
                d.child(
                    div()
                        .id("notify-center-scroll")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .pl(px(18.0))
                        .pr(px(12.0))
                        .pt(px(4.0))
                        .pb(px(36.0))
                        .flex()
                        .flex_col()
                        .gap(px(8.0))
                        .children(items.into_iter().enumerate().map(|(idx, n)| {
                            let nid = n.id;
                            let stagger_offset = (idx.min(5) as f32) * 0.08;
                            let card_p = ((drawer_p - stagger_offset)
                                / (1.0 - stagger_offset).max(0.2))
                            .clamp(0.0, 1.0);
                            let card_dx = (1.0 - card_p) * 20.0;
                            let handler = cx.listener(move |v, _, _, cx| {
                                v.snapshot.notifications.retain(|x| x.id != nid);
                                v.bridge.send(IpcRequest::DismissNotification { id: nid });
                                cx.notify();
                            });
                            div()
                                .w_full()
                                .pl(px(card_dx))
                                .opacity(card_p.max(0.05))
                                .child(render_flat_notification_card(
                                    "nc-card", &n, is_dark, &t, handler,
                                ))
                        })),
                )
            }),
            )
    }
}

fn toast_stack_height(count: usize) -> f32 {
    let n = count.clamp(1, 4) as f32;
    n * 76.0 + (n - 1.0).max(0.0) * 8.0 + 44.0
}

/// Unified daemon host for `DalyNotify` (Notification Center + Floating Toasts) inside `daly-shell`.
#[derive(Default)]
pub struct NotifyHost {
    center_handle: Option<WindowHandle<NotifyCenterView>>,
    toast_handle: Rc<RefCell<Option<WindowHandle<ToastStackView>>>>,
}

impl NotifyHost {
    pub fn sync_snapshot(&self, snapshot: &ShellSnapshot, cx: &mut gpui::AsyncApp) {
        if let Some(h) = &self.center_handle {
            let s = snapshot.clone();
            cx.update(|cx| {
                let _ = h.update(cx, |v, _, cx| {
                    v.snapshot = s;
                    cx.notify();
                });
            });
        }
    }

    pub async fn toggle_center(
        &mut self,
        visible: Option<bool>,
        snapshot: &ShellSnapshot,
        bridge: &CoreIpcBridge,
        cx: &mut gpui::AsyncApp,
    ) {
        let is_open = self
            .center_handle
            .as_ref()
            .map(|h| cx.update(|cx| h.update(cx, |_, _, _| {}).is_ok()))
            .unwrap_or(false);
        let should_open = visible.unwrap_or(!is_open);

        if should_open && !is_open {
            if let Some(th) = self.toast_handle.borrow_mut().take() {
                cx.update(|cx| {
                    let _ = th.update(cx, |_, win, _| win.remove_window());
                });
            }
            let spec = ShellSurfaceSpec::notification_center(snapshot.config.bar.height);
            let s = snapshot.clone();
            let b = bridge.clone();
            let task = cx.update(|cx| {
                let opts = spec.into_window_options(cx);
                cx.open_window(opts, move |_, cx| {
                    cx.new(|cx| NotifyCenterView::new(cx, s, b))
                })
            });
            if let Ok(h) = task.await {
                self.center_handle = Some(h);
                cx.update(|cx| cx.activate(true));
            }
        } else if !should_open
            && is_open
            && let Some(h) = self.center_handle.take()
        {
            cx.update(|cx| {
                let _ = h.update(cx, |v, win, cx| v.begin_close(win, cx));
            });
        }
    }

    pub async fn on_notification(
        &mut self,
        notification: NotificationItem,
        snapshot: &mut ShellSnapshot,
        cx: &mut gpui::AsyncApp,
    ) {
        snapshot.notifications.retain(|n| n.id != notification.id);
        snapshot.notifications.insert(0, notification.clone());

        let center_open = self
            .center_handle
            .as_ref()
            .map(|h| cx.update(|cx| h.update(cx, |_, _, _| {}).is_ok()))
            .unwrap_or(false);

        if center_open {
            self.sync_snapshot(snapshot, cx);
            return;
        }

        let ncfg = &snapshot.config.notifications;
        if ncfg.do_not_disturb
            || snapshot.config.performance.game_mode
            || ncfg.muted_apps.contains(&notification.app_name)
        {
            return;
        }

        let max_toasts = ncfg.max_visible_toasts.clamp(1, 4);
        let nid = notification.id;
        let is_critical = notification.urgency == NotificationUrgency::Critical;
        let timeout_ms = ncfg.default_timeout_ms.clamp(1500, 30_000);

        let existing_handle = *self.toast_handle.borrow();
        let mut active_toasts: Vec<NotificationItem> = existing_handle
            .and_then(|h| cx.update(|cx| h.read_with(cx, |v, _| v.visible_items()).ok()))
            .unwrap_or_default();
        let already_visible: HashSet<u32> = active_toasts.iter().map(|n| n.id).collect();

        active_toasts.retain(|n| n.id != nid);
        active_toasts.insert(0, notification);
        active_toasts.truncate(max_toasts);

        if let Some(old) = self.toast_handle.borrow_mut().take() {
            cx.update(|cx| {
                let _ = old.update(cx, |_, win, _| win.remove_window());
            });
        }
        let spec = ShellSurfaceSpec::notification_toasts(
            snapshot.config.bar.height,
            toast_stack_height(active_toasts.len()),
        );
        let ac = snapshot.config.animations.clone();
        let task = cx.update(|cx| {
            let opts = spec.into_window_options(cx);
            cx.open_window(opts, move |_, cx| {
                cx.new(|_| ToastStackView::new(active_toasts, &already_visible, ac))
            })
        });
        if let Ok(h) = task.await {
            *self.toast_handle.borrow_mut() = Some(h);
            if !is_critical {
                let handle_ref = self.toast_handle.clone();
                cx.spawn(async move |cx| {
                    cx.background_executor()
                        .timer(Duration::from_millis(timeout_ms))
                        .await;
                    let cur = *handle_ref.borrow();
                    if let Some(active_h) = cur {
                        cx.update(|cx| {
                            let _ = active_h.update(cx, |v, win, cx| {
                                v.dismiss_toast(nid, win, cx);
                            });
                        });
                    }
                })
                .detach();
            }
        }
    }
}

pub fn run_standalone() {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let show_center_on_start = std::env::args().any(|a| a == "--show-center");
    let cfg = ConfigStore::new()
        .and_then(|s| s.load_or_create())
        .unwrap_or_default();

    gpui_platform::application()
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx: &mut App| {
            set_theme(cx, ThemeTokens::from_config(&cfg.appearance, &cfg.effects));

            let (bridge, mut rx) = CoreIpcBridge::connect();
            let mut snapshot = ShellSnapshot::with_config(cfg.clone());
            let mut center_handle: Option<WindowHandle<NotifyCenterView>> = None;
            let toast_handle: Rc<RefCell<Option<WindowHandle<ToastStackView>>>> =
                Rc::new(RefCell::new(None));

            if show_center_on_start {
                let spec = ShellSurfaceSpec::notification_center(snapshot.config.bar.height);
                let opts = spec.into_window_options(cx);
                let s = snapshot.clone();
                let b = bridge.clone();
                let task = cx.open_window(opts, move |_, cx| {
                    cx.new(|cx| NotifyCenterView::new(cx, s, b))
                });
                cx.spawn(async move |_| {
                    let _ = task.await;
                })
                .detach();
            }

            cx.spawn(async move |cx| {
                while let Some(msg) = std::future::poll_fn(|w| rx.poll_recv(w)).await {
                    match msg {
                        BridgeMsg::Connected(snap) => {
                            snapshot = *snap;
                            cx.update(|cx| {
                                set_theme(
                                    cx,
                                    ThemeTokens::from_config(
                                        &snapshot.config.appearance,
                                        &snapshot.config.effects,
                                    ),
                                );
                                if let Some(h) = &center_handle {
                                    let s = snapshot.clone();
                                    let _ = h.update(cx, |v, _, cx| {
                                        v.snapshot = s;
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
                                if let Some(h) = &center_handle {
                                    let s = snapshot.clone();
                                    let _ = h.update(cx, |v, _, cx| {
                                        v.snapshot = s;
                                        cx.notify();
                                    });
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
                                if let Some(h) = &center_handle {
                                    let c = snapshot.config.clone();
                                    let _ = h.update(cx, |v, _, cx| {
                                        v.snapshot.config = c;
                                        cx.notify();
                                    });
                                }
                            });
                        }
                        BridgeMsg::Event(IpcEvent::SurfaceToggled {
                            surface: ShellSurface::Notify,
                            visible,
                        }) => {
                            let is_open = center_handle
                                .as_ref()
                                .map(|h| cx.update(|cx| h.update(cx, |_, _, _| {}).is_ok()))
                                .unwrap_or(false);
                            let should_open = visible.unwrap_or(!is_open);

                            if should_open && !is_open {
                                if let Some(th) = toast_handle.borrow_mut().take() {
                                    cx.update(|cx| {
                                        let _ = th.update(cx, |_, win, _| win.remove_window());
                                    });
                                }
                                let spec = ShellSurfaceSpec::notification_center(
                                    snapshot.config.bar.height,
                                );
                                let s = snapshot.clone();
                                let b = bridge.clone();
                                let task = cx.update(|cx| {
                                    let opts = spec.into_window_options(cx);
                                    cx.open_window(opts, move |_, cx| {
                                        cx.new(|cx| NotifyCenterView::new(cx, s, b))
                                    })
                                });
                                if let Ok(h) = task.await {
                                    center_handle = Some(h);
                                    cx.update(|cx| cx.activate(true));
                                }
                            } else if !should_open
                                && is_open
                                && let Some(h) = center_handle.take()
                            {
                                cx.update(|cx| {
                                    let _ = h.update(cx, |v, win, cx| v.begin_close(win, cx));
                                });
                            }
                        }
                        BridgeMsg::Event(IpcEvent::NotificationReceived { notification }) => {
                            snapshot.notifications.retain(|n| n.id != notification.id);
                            snapshot.notifications.insert(0, notification.clone());

                            let center_open = center_handle
                                .as_ref()
                                .map(|h| cx.update(|cx| h.update(cx, |_, _, _| {}).is_ok()))
                                .unwrap_or(false);

                            if center_open {
                                if let Some(h) = &center_handle {
                                    let s = snapshot.clone();
                                    cx.update(|cx| {
                                        let _ = h.update(cx, |v, _, cx| {
                                            v.snapshot = s;
                                            cx.notify();
                                        });
                                    });
                                }
                                continue;
                            }

                            let ncfg = &snapshot.config.notifications;
                            if ncfg.do_not_disturb
                                || ncfg.muted_apps.contains(&notification.app_name)
                            {
                                continue;
                            }

                            let max_toasts = ncfg.max_visible_toasts.clamp(1, 4);
                            let nid = notification.id;
                            let is_critical = notification.urgency == NotificationUrgency::Critical;
                            let timeout_ms = ncfg.default_timeout_ms.clamp(1500, 30_000);

                            let existing_handle = *toast_handle.borrow();
                            let mut active_toasts: Vec<NotificationItem> = existing_handle
                                .and_then(|h| {
                                    cx.update(|cx| h.read_with(cx, |v, _| v.visible_items()).ok())
                                })
                                .unwrap_or_default();
                            let already_visible: HashSet<u32> =
                                active_toasts.iter().map(|n| n.id).collect();

                            active_toasts.retain(|n| n.id != nid);
                            active_toasts.insert(0, notification);
                            active_toasts.truncate(max_toasts);

                            if let Some(old) = toast_handle.borrow_mut().take() {
                                cx.update(|cx| {
                                    let _ = old.update(cx, |_, win, _| win.remove_window());
                                });
                            }
                            let spec = ShellSurfaceSpec::notification_toasts(
                                snapshot.config.bar.height,
                                toast_stack_height(active_toasts.len()),
                            );
                            let ac = snapshot.config.animations.clone();
                            let task = cx.update(|cx| {
                                let opts = spec.into_window_options(cx);
                                cx.open_window(opts, move |_, cx| {
                                    cx.new(|_| {
                                        ToastStackView::new(active_toasts, &already_visible, ac)
                                    })
                                })
                            });
                            if let Ok(h) = task.await {
                                *toast_handle.borrow_mut() = Some(h);
                                if !is_critical {
                                    let handle_ref = toast_handle.clone();
                                    cx.spawn(async move |cx| {
                                        cx.background_executor()
                                            .timer(Duration::from_millis(timeout_ms))
                                            .await;
                                        let cur = *handle_ref.borrow();
                                        if let Some(active_h) = cur {
                                            cx.update(|cx| {
                                                let _ = active_h.update(cx, |v, win, cx| {
                                                    v.dismiss_toast(nid, win, cx);
                                                });
                                            });
                                        }
                                    })
                                    .detach();
                                }
                            }
                        }
                        _ => {}
                    }
                }
            })
            .detach();
        });
}
