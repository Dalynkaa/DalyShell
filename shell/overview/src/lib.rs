use daly_animation::{FrameClock, SpringParams, SpringState};
use daly_config::{ConfigStore, ThemeMode};
use daly_hyprland::WindowInfo;
use daly_ipc::{IpcEvent, IpcRequest, ShellSnapshot, ShellSurface};
use daly_system::fuzzy_score;
use daly_theme::{ColorRgba, ThemeTokens};
use daly_wayland::ShellSurfaceSpec;
use daly_widgets::icons::{Icon, IconName};
use daly_widgets::ipc_bridge::{BridgeMsg, CoreIpcBridge};
use daly_widgets::{
    Kbd, SearchField, flat_footer_bg, flat_overlay_hairline_themed, flat_surface_bg, hsla,
    overlay_top_inset, set_theme, theme,
};
use gpui::prelude::FluentBuilder;
use gpui::{
    App, AppContext, Context, FocusHandle, Focusable, FontWeight, InteractiveElement, IntoElement,
    KeyDownEvent, MouseButton, ParentElement, QuitMode, Render, StatefulInteractiveElement, Styled,
    Window, WindowHandle, div, px,
};
use tracing_subscriber::EnvFilter;

struct OverviewView {
    focus_handle: FocusHandle,
    snapshot: ShellSnapshot,
    bridge: CoreIpcBridge,
    filter: String,
    selected_idx: usize,
    standby: bool,
    sheet_spring: SpringState,
    closing: bool,
    clock: FrameClock,
}

impl Focusable for OverviewView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl OverviewView {
    fn new(
        cx: &mut Context<Self>,
        snapshot: ShellSnapshot,
        bridge: CoreIpcBridge,
        standby: bool,
    ) -> Self {
        let mut sheet_spring = SpringState::new(0.0, SpringParams::macos_sheet());
        sheet_spring.set_target(1.0);
        Self {
            focus_handle: cx.focus_handle(),
            snapshot,
            bridge,
            filter: String::new(),
            selected_idx: 0,
            standby,
            sheet_spring,
            closing: false,
            clock: FrameClock::new(),
        }
    }

    fn filtered_windows(&self) -> Vec<WindowInfo> {
        let q = self.filter.trim();
        self.snapshot
            .windows
            .iter()
            .filter(|w| {
                q.is_empty() || fuzzy_score(q, &format!("{} {}", w.class, w.title)).is_some()
            })
            .cloned()
            .collect()
    }

    fn begin_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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

    fn on_key_down(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let wins = self.filtered_windows();
        match ev.keystroke.key.as_str() {
            "escape" => self.begin_close(window, cx),
            "right" | "down" | "tab" => {
                if !wins.is_empty() {
                    self.selected_idx = (self.selected_idx + 1) % wins.len();
                    cx.notify();
                }
            }
            "left" | "up" => {
                if !wins.is_empty() {
                    self.selected_idx = self.selected_idx.checked_sub(1).unwrap_or(wins.len() - 1);
                    cx.notify();
                }
            }
            "enter" => {
                if let Some(w) = wins.get(self.selected_idx) {
                    self.bridge.send(IpcRequest::FocusWindow {
                        address: w.address.clone(),
                    });
                    self.begin_close(window, cx);
                }
            }
            "delete" => {
                if let Some(w) = wins.get(self.selected_idx) {
                    self.bridge.send(IpcRequest::CloseWindow {
                        address: w.address.clone(),
                    });
                }
            }
            "backspace" => {
                self.filter.pop();
                self.selected_idx = 0;
                cx.notify();
            }
            d if self.filter.is_empty()
                && d.len() == 1
                && ('1'..='9').contains(&d.chars().next().unwrap_or('0')) =>
            {
                if let Ok(ws_id) = d.parse::<i32>() {
                    self.bridge.send(IpcRequest::SwitchWorkspace { id: ws_id });
                    self.begin_close(window, cx);
                }
            }
            _ => {
                if let Some(ch) = &ev.keystroke.key_char
                    && !ev.keystroke.modifiers.control
                    && !ev.keystroke.modifiers.platform
                    && !ev.keystroke.modifiers.alt
                    && !ch.chars().any(char::is_control)
                {
                    self.filter.push_str(ch);
                    self.selected_idx = 0;
                    cx.notify();
                }
            }
        }
    }
}

impl Render for OverviewView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.focus_handle.is_focused(window) && !self.closing {
            self.focus_handle.focus(window, cx);
        }

        let dt = self.clock.tick();
        if !self.sheet_spring.is_settled()
            && self.sheet_spring.step(dt, &self.snapshot.config.animations)
        {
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
        let top_inset = overlay_top_inset();
        let p = self.sheet_spring.value.clamp(0.0, 1.0);
        let dy = (1.0 - p) * 10.0;

        let backdrop = if is_dark {
            ColorRgba::from_rgb8(10, 11, 15).with_alpha(0.985 * p)
        } else {
            ColorRgba::from_rgb8(242, 244, 248).with_alpha(0.985 * p)
        };
        let card_bg = flat_surface_bg(is_dark);
        let card_sel = if is_dark {
            ColorRgba::from_rgb8(28, 31, 40).with_alpha(0.98)
        } else {
            ColorRgba::from_rgb8(255, 255, 255).with_alpha(0.99)
        };
        let ws_bg = if is_dark {
            ColorRgba::from_rgb8(20, 22, 28).with_alpha(0.95)
        } else {
            ColorRgba::from_rgb8(250, 251, 253).with_alpha(0.96)
        };
        let ws_active_bg = if is_dark {
            ColorRgba::from_rgb8(27, 30, 39).with_alpha(0.98)
        } else {
            ColorRgba::from_rgb8(255, 255, 255).with_alpha(0.99)
        };
        let pill_bg = if is_dark {
            ColorRgba::new(1.0, 1.0, 1.0, 0.06)
        } else {
            ColorRgba::new(0.0, 0.0, 0.0, 0.055)
        };
        let preview_well = flat_footer_bg(is_dark);
        let hairline = flat_overlay_hairline_themed(&t);
        let hover = t.hover_bg();
        let wins = self.filtered_windows();

        let (mon_w, mon_h) = self
            .snapshot
            .monitors
            .first()
            .map(|m| (m.width.max(640) as f32, m.height.max(400) as f32))
            .unwrap_or((1280.0, 800.0));

        div()
            .id("daly-overview-root")
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::on_key_down))
            .size_full()
            .bg(hsla(backdrop))
            .text_color(hsla(t.text.primary))
            .font_family(t.font_ui.clone())
            .px(px(36.0))
            .pb(px(36.0))
            .pt(px(32.0 + top_inset + dy))
            .opacity(p.max(0.01))
            .flex()
            .flex_col()
            .gap(px(26.0))
            // Minimal centered search bar (GNOME / Raycast spatial overview style)
            .child(
                div()
                    .w_full()
                    .max_w(px(1080.0))
                    .mx_auto()
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(10.0))
                    .child(
                        div().w(px(380.0)).child(
                            SearchField::new(
                                "ovr-filter",
                                self.filter.clone(),
                                "Search windows or press 1–5…",
                            )
                            .focused(true)
                            .on_clear(cx.listener(|v, _, _, cx| {
                                v.filter.clear();
                                v.selected_idx = 0;
                                cx.notify();
                            })),
                        ),
                    )
                    .child(Kbd::new("Esc")),
            )
            // Centered Spatial Workspace Strip with live proportional mini window maps
            .child(
                div()
                    .w_full()
                    .max_w(px(1080.0))
                    .mx_auto()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_center()
                    .gap(px(12.0))
                    .children(self.snapshot.workspaces.iter().map(|ws| {
                        let ws_id = ws.id;
                        let active = ws.active;
                        let ws_wins: Vec<&WindowInfo> = self
                            .snapshot
                            .windows
                            .iter()
                            .filter(|w| w.workspace_id == ws_id)
                            .collect();
                        let stage_w = 152.0_f32;
                        let stage_h = 74.0_f32;

                        div()
                            .id(("ovr-ws", ws_id as u64))
                            .w(px(174.0))
                            .p(px(10.0))
                            .rounded(px(12.0))
                            .bg(hsla(if active { ws_active_bg } else { ws_bg }))
                            .border(px(if active { 1.5 } else { 1.0 }))
                            .border_color(hsla(if active { t.accent.default } else { hairline }))
                            .when(!active, move |d| d.hover(move |s| s.bg(hsla(hover))))
                            .cursor_pointer()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |v, _, win, cx| {
                                    v.bridge.send(IpcRequest::SwitchWorkspace { id: ws_id });
                                    v.begin_close(win, cx);
                                }),
                            )
                            .flex()
                            .flex_col()
                            .gap(px(8.0))
                            // Mini proportional spatial preview of actual windows on this workspace
                            .child(
                                div()
                                    .relative()
                                    .w(px(stage_w))
                                    .h(px(stage_h))
                                    .rounded(px(7.0))
                                    .bg(hsla(preview_well))
                                    .overflow_hidden()
                                    .children(ws_wins.iter().enumerate().map(|(wi, w)| {
                                        let rx = ((w.at.0 as f32 / mon_w) * stage_w)
                                            .clamp(3.0, stage_w - 16.0);
                                        let ry = ((w.at.1 as f32 / mon_h) * stage_h)
                                            .clamp(3.0, stage_h - 12.0);
                                        let rw = ((w.size.0 as f32 / mon_w) * stage_w)
                                            .clamp(14.0, (stage_w - rx - 3.0).max(14.0));
                                        let rh = ((w.size.1 as f32 / mon_h) * stage_h)
                                            .clamp(10.0, (stage_h - ry - 3.0).max(10.0));
                                        div()
                                            .id(("ovr-mini", (ws_id as u64) * 32 + wi as u64))
                                            .absolute()
                                            .left(px(rx))
                                            .top(px(ry))
                                            .w(px(rw))
                                            .h(px(rh))
                                            .rounded(px(3.5))
                                            .bg(hsla(if w.focused {
                                                t.accent.default.with_alpha(0.32)
                                            } else if is_dark {
                                                ColorRgba::new(1.0, 1.0, 1.0, 0.12)
                                            } else {
                                                ColorRgba::new(0.0, 0.0, 0.0, 0.12)
                                            }))
                                            .border_1()
                                            .border_color(hsla(if w.focused {
                                                t.accent.default.with_alpha(0.75)
                                            } else {
                                                hairline
                                            }))
                                    })),
                            )
                            // Quiet workspace label + count
                            .child(
                                div()
                                    .px(px(2.0))
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(6.0))
                                            .when(active, |d| {
                                                d.child(
                                                    div()
                                                        .w(px(5.5))
                                                        .h(px(5.5))
                                                        .rounded_full()
                                                        .bg(hsla(t.accent.default)),
                                                )
                                            })
                                            .child(
                                                div()
                                                    .text_size(px(12.0))
                                                    .font_weight(if active {
                                                        FontWeight::SEMIBOLD
                                                    } else {
                                                        FontWeight::MEDIUM
                                                    })
                                                    .text_color(hsla(if active {
                                                        t.text.primary
                                                    } else {
                                                        t.text.secondary
                                                    }))
                                                    .child(format!("Workspace {}", ws.name)),
                                            ),
                                    )
                                    .when(ws.windows > 0, |d| {
                                        d.child(
                                            div()
                                                .font_family(t.font_mono.clone())
                                                .text_size(px(10.5))
                                                .text_color(hsla(t.text.muted))
                                                .child(format!("{}", ws.windows)),
                                        )
                                    }),
                            )
                    })),
            )
            // Clean Application Window Cards (zero debug pixel readouts, zero cryptic arrows)
            .child(
                div()
                    .w_full()
                    .max_w(px(1080.0))
                    .mx_auto()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .gap(px(12.0))
                    .child(
                        div()
                            .id("overview-windows-scroll")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .flex()
                            .flex_wrap()
                            .justify_center()
                            .content_start()
                            .gap(px(12.0))
                            .when(wins.is_empty(), |d| {
                                d.child(
                                    div()
                                        .w_full()
                                        .py(px(40.0))
                                        .flex()
                                        .justify_center()
                                        .text_size(px(13.0))
                                        .text_color(hsla(t.text.muted))
                                        .child("No open windows"),
                                )
                            })
                            .children(wins.into_iter().enumerate().map(|(idx, w)| {
                                let sel = idx == self.selected_idx;
                                let addr = w.address.clone();
                                let addr_close = w.address.clone();
                                let title = if w.title.is_empty() {
                                    clean_app_name(&w.class)
                                } else {
                                    w.title.clone()
                                };
                                let subtitle = clean_app_name(&w.class);
                                let icon_name = icon_for_window_class(&w.class);
                                let close_hover = t.status.danger.with_alpha(0.18);

                                div()
                                    .id(("ovr-win", idx as u64))
                                    .w(px(284.0))
                                    .p(px(14.0))
                                    .rounded(px(12.0))
                                    .bg(hsla(if sel { card_sel } else { card_bg }))
                                    .border(px(if sel { 1.5 } else { 1.0 }))
                                    .border_color(hsla(if sel {
                                        t.accent.default
                                    } else {
                                        hairline
                                    }))
                                    .when(!sel, move |d| d.hover(move |s| s.bg(hsla(hover))))
                                    .cursor_pointer()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |v, _, win, cx| {
                                            v.bridge.send(IpcRequest::FocusWindow {
                                                address: addr.clone(),
                                            });
                                            v.begin_close(win, cx);
                                        }),
                                    )
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(12.0))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(12.0))
                                            .flex_1()
                                            .min_w_0()
                                            .child(
                                                div()
                                                    .w(px(36.0))
                                                    .h(px(36.0))
                                                    .rounded(px(9.0))
                                                    .bg(hsla(if sel || w.focused {
                                                        t.accent.default.with_alpha(0.16)
                                                    } else {
                                                        pill_bg
                                                    }))
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .flex_shrink_0()
                                                    .child(Icon::new(icon_name).size(16.5).color(
                                                        if sel || w.focused {
                                                            t.accent.default
                                                        } else {
                                                            t.text.secondary
                                                        },
                                                    )),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_col()
                                                    .gap(px(2.0))
                                                    .flex_1()
                                                    .min_w_0()
                                                    .child(
                                                        div()
                                                            .truncate()
                                                            .text_size(px(13.5))
                                                            .font_weight(FontWeight::MEDIUM)
                                                            .text_color(hsla(t.text.primary))
                                                            .child(title.clone()),
                                                    )
                                                    .child(
                                                        div()
                                                            .truncate()
                                                            .text_size(px(11.5))
                                                            .text_color(hsla(t.text.muted))
                                                            .child(if title.eq_ignore_ascii_case(&subtitle) {
                                                                format!(
                                                                    "Workspace {}{}",
                                                                    w.workspace_name,
                                                                    if w.floating {
                                                                        " · Floating"
                                                                    } else {
                                                                        ""
                                                                    }
                                                                )
                                                            } else {
                                                                format!(
                                                                    "{} · Workspace {}{}",
                                                                    subtitle,
                                                                    w.workspace_name,
                                                                    if w.floating {
                                                                        " · Floating"
                                                                    } else {
                                                                        ""
                                                                    }
                                                                )
                                                            }),
                                                    ),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id(("ovr-close", idx as u64))
                                            .w(px(24.0))
                                            .h(px(24.0))
                                            .rounded(px(6.0))
                                            .flex_shrink_0()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .hover(move |s| s.bg(hsla(close_hover)))
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(move |v, _, _, cx| {
                                                    cx.stop_propagation();
                                                    v.bridge.send(IpcRequest::CloseWindow {
                                                        address: addr_close.clone(),
                                                    });
                                                }),
                                            )
                                            .child(
                                                Icon::new(IconName::X)
                                                    .size(12.5)
                                                    .color(t.text.muted),
                                            ),
                                    )
                            })),
                    ),
            )
    }
}

fn clean_app_name(class: &str) -> String {
    match class {
        "dalyshell-settings" => "DalySettings".into(),
        "dalyshell-keys" => "DalyKeys".into(),
        "dalyshell-paper" => "DalyPaper".into(),
        "dalyshell-mon" => "DalyMon".into(),
        other => {
            let trimmed = other.strip_prefix("dalyshell-").unwrap_or(other);
            let mut chars = trimmed.chars();
            match chars.next() {
                Some(c) => format!("{}{}", c.to_uppercase(), chars.as_str()),
                None => "Window".into(),
            }
        }
    }
}

fn icon_for_window_class(class: &str) -> IconName {
    let lower = class.to_ascii_lowercase();
    if lower.contains("settings") {
        IconName::Settings
    } else if lower.contains("keys") {
        IconName::Keyboard
    } else if lower.contains("paper") {
        IconName::Image
    } else if lower.contains("mon") {
        IconName::Gauge
    } else if lower.contains("alacritty") || lower.contains("kitty") || lower.contains("foot") {
        IconName::Terminal
    } else if lower.contains("nautilus") || lower.contains("files") || lower.contains("yazi") {
        IconName::Folder
    } else {
        IconName::AppWindow
    }
}

/// Unified daemon host for `DalyOverview` inside `daly-shell`.
#[derive(Default)]
pub struct OverviewHost {
    active_handle: Option<WindowHandle<OverviewView>>,
}

impl OverviewHost {
    pub fn sync_snapshot(&self, snapshot: &ShellSnapshot, cx: &mut gpui::AsyncApp) {
        if let Some(h) = &self.active_handle {
            let s = snapshot.clone();
            cx.update(|cx| {
                let _ = h.update(cx, |v, _, cx| {
                    v.snapshot = s;
                    cx.notify();
                });
            });
        }
    }

    pub async fn toggle(
        &mut self,
        visible: Option<bool>,
        snapshot: &ShellSnapshot,
        bridge: &CoreIpcBridge,
        cx: &mut gpui::AsyncApp,
    ) {
        let is_open = self
            .active_handle
            .as_ref()
            .map(|h| cx.update(|cx| h.update(cx, |_, _, _| {}).is_ok()))
            .unwrap_or(false);
        let should_open = visible.unwrap_or(!is_open);
        if should_open && !is_open {
            let b = bridge.clone();
            let s = snapshot.clone();
            let task = cx.update(|cx| {
                let opts = ShellSurfaceSpec::overview().into_window_options(cx);
                cx.open_window(opts, move |_, cx| {
                    cx.new(|cx| OverviewView::new(cx, s, b, true))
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

    let standby = std::env::args().any(|a| a == "--standby");
    let cfg = ConfigStore::new()
        .and_then(|s| s.load_or_create())
        .unwrap_or_default();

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
                let spec = ShellSurfaceSpec::overview();
                let opts = spec.into_window_options(cx);
                let b = bridge.clone();
                let s = snapshot.clone();
                Some(cx.open_window(opts, move |_, cx| {
                    cx.new(|cx| OverviewView::new(cx, s, b, false))
                }))
            } else {
                None
            };

            cx.spawn(async move |cx| {
                let mut active_handle: Option<WindowHandle<OverviewView>> = None;
                if let Some(task) = initial_task
                    && let Ok(h) = task.await
                {
                    active_handle = Some(h);
                    cx.update(|cx| cx.activate(true));
                }

                while let Some(msg) = std::future::poll_fn(|w| rx.poll_recv(w)).await {
                    match msg {
                        BridgeMsg::Connected(snap)
                        | BridgeMsg::Event(IpcEvent::StateUpdated { snapshot: snap }) => {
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
                                        v.snapshot = s;
                                        cx.notify();
                                    });
                                }
                            });
                        }
                        BridgeMsg::Event(IpcEvent::SurfaceToggled {
                            surface: ShellSurface::Overview,
                            visible,
                        }) if standby => {
                            let is_open = active_handle
                                .as_ref()
                                .map(|h| cx.update(|cx| h.update(cx, |_, _, _| {}).is_ok()))
                                .unwrap_or(false);
                            let should_open = visible.unwrap_or(!is_open);
                            if should_open && !is_open {
                                let b = bridge.clone();
                                let s = snapshot.clone();
                                let task = cx.update(|cx| {
                                    let opts = ShellSurfaceSpec::overview().into_window_options(cx);
                                    cx.open_window(opts, move |_, cx| {
                                        cx.new(|cx| OverviewView::new(cx, s, b, true))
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
