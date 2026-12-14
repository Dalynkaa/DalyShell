use daly_animation::{FrameClock, SpringParams, SpringState};
use daly_config::{ConfigStore, ThemeMode};
use daly_ipc::{ClipboardEntry, IpcEvent, IpcRequest, ShellSnapshot, ShellSurface};
use daly_system::{copy_to_clipboard, fuzzy_score};
use daly_theme::{ColorRgba, ThemeTokens};
use daly_wayland::ShellSurfaceSpec;
use daly_widgets::icons::{Icon, IconName};
use daly_widgets::ipc_bridge::{BridgeMsg, CoreIpcBridge};
use daly_widgets::{
    Badge, BadgeTone, Button, ButtonSize, ButtonVariant, Kbd, flat_ambient_shadow_themed,
    flat_footer_bg, flat_header_bg, flat_overlay_hairline_themed, flat_surface_bg_themed, hsla,
    overlay_top_inset, set_theme, theme,
};
use gpui::prelude::FluentBuilder;
use gpui::{
    App, AppContext, Context, FocusHandle, Focusable, FontWeight, InteractiveElement, IntoElement,
    KeyDownEvent, MouseButton, ParentElement, QuitMode, Render, StatefulInteractiveElement, Styled,
    Window, WindowHandle, div, px,
};
use tracing_subscriber::EnvFilter;

fn detect_hex_color(text: &str) -> Option<ColorRgba> {
    let trimmed = text.trim();
    if trimmed.len() == 7 && trimmed.starts_with('#') {
        ColorRgba::from_hex(trimmed)
    } else {
        None
    }
}

struct ClipView {
    focus_handle: FocusHandle,
    snapshot: ShellSnapshot,
    bridge: CoreIpcBridge,
    query: String,
    selected: usize,
    standby: bool,
    sheet_spring: SpringState,
    closing: bool,
    clock: FrameClock,
}

impl Focusable for ClipView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl ClipView {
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
            query: String::new(),
            selected: 0,
            standby,
            sheet_spring,
            closing: false,
            clock: FrameClock::new(),
        }
    }

    fn filtered(&self) -> Vec<ClipboardEntry> {
        let q = self.query.trim();
        self.snapshot
            .clipboard_history
            .iter()
            .filter(|e| q.is_empty() || fuzzy_score(q, &e.text).is_some())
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

    fn copy_and_close(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        let _ = copy_to_clipboard(&text);
        self.begin_close(window, cx);
    }

    fn on_key_down(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let items = self.filtered();
        match ev.keystroke.key.as_str() {
            "escape" => self.begin_close(window, cx),
            "down" | "tab" => {
                if !items.is_empty() {
                    self.selected = (self.selected + 1) % items.len();
                    cx.notify();
                }
            }
            "up" => {
                if !items.is_empty() {
                    self.selected = self.selected.checked_sub(1).unwrap_or(items.len() - 1);
                    cx.notify();
                }
            }
            "enter" => {
                if let Some(entry) = items.get(self.selected) {
                    self.copy_and_close(entry.text.clone(), window, cx);
                }
            }
            "backspace" => {
                self.query.pop();
                self.selected = 0;
                cx.notify();
            }
            "space" => {
                self.query.push(' ');
                self.selected = 0;
                cx.notify();
            }
            _ => {
                if !ev.keystroke.modifiers.control
                    && !ev.keystroke.modifiers.platform
                    && !ev.keystroke.modifiers.alt
                    && let Some(ch) = &ev.keystroke.key_char
                    && !ch.chars().any(char::is_control)
                {
                    self.query.push_str(ch);
                    self.selected = 0;
                    cx.notify();
                }
            }
        }
    }
}

impl Render for ClipView {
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
        let p = self.sheet_spring.value.clamp(0.0, 1.0);
        let dy = (1.0 - p) * 10.0;
        let radius = t.radii.lg.min(14.0);
        let hover = t.hover_bg();
        let sel_bg = if is_dark {
            ColorRgba::new(1.0, 1.0, 1.0, 0.085)
        } else {
            ColorRgba::new(0.0, 0.0, 0.0, 0.065)
        };
        let items = self.filtered();

        div()
            .id("daly-clip-wrap")
            .size_full()
            .px(px(14.0))
            .pt(px(overlay_top_inset() + 10.0 + dy))
            .pb(px(18.0))
            .opacity(p.max(0.01))
            .child(
                div()
                    .id("daly-clip-root")
                    .track_focus(&self.focus_handle)
                    .on_key_down(cx.listener(Self::on_key_down))
                    .size_full()
                    .rounded(px(radius))
                    .bg(hsla(flat_surface_bg_themed(&t)))
                    .border_1()
                    .border_color(hsla(flat_overlay_hairline_themed(&t)))
                    .shadow(flat_ambient_shadow_themed(&t))
                    .font_family(t.font_ui.clone())
                    .text_color(hsla(t.text.primary))
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    // Search header
                    .child(
                        div()
                            .w_full()
                            .h(px(48.0))
                            .px(px(16.0))
                            .rounded_t(px(radius))
                            .bg(hsla(flat_header_bg(is_dark)))
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(10.0))
                                    .flex_1()
                                    .min_w_0()
                                    .child(Icon::new(IconName::Search).size(15.0).color(t.text.muted))
                                    .child(
                                        div()
                                            .truncate()
                                            .text_size(px(14.0))
                                            .text_color(hsla(if self.query.is_empty() {
                                                t.text.muted
                                            } else {
                                                t.text.primary
                                            }))
                                            .child(if self.query.is_empty() {
                                                "Search clipboard history…".to_string()
                                            } else {
                                                format!("{}│", self.query)
                                            }),
                                    ),
                            )
                            .when(!self.snapshot.clipboard_history.is_empty(), |d| {
                                d.child(
                                    Button::new("clip-clear", "Clear")
                                        .variant(ButtonVariant::Ghost)
                                        .size(ButtonSize::Sm)
                                        .on_click(cx.listener(|v, _, _, _| {
                                            v.bridge.send(IpcRequest::ClearClipboardHistory);
                                        })),
                                )
                            }),
                    )
                    // Entries list
                    .child(
                        div()
                            .id("clip-list-scroll")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .p(px(8.0))
                            .flex()
                            .flex_col()
                            .gap(px(3.0))
                            .when(items.is_empty(), |d| {
                                d.child(
                                    div()
                                        .w_full()
                                        .flex_1()
                                        .py(px(64.0))
                                        .flex()
                                        .flex_col()
                                        .items_center()
                                        .justify_center()
                                        .gap(px(10.0))
                                        .child(
                                            div()
                                                .w(px(40.0))
                                                .h(px(40.0))
                                                .rounded(px(10.0))
                                                .bg(hsla(sel_bg))
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .child(
                                                    Icon::new(IconName::Clipboard)
                                                        .size(18.0)
                                                        .color(t.text.muted),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(13.0))
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_color(hsla(t.text.secondary))
                                                .child("Nothing copied yet"),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(11.5))
                                                .text_color(hsla(t.text.muted))
                                                .child("Text, links, and #HEX colors appear here automatically."),
                                        ),
                                )
                            })
                            .children(items.into_iter().enumerate().map(|(idx, entry)| {
                                let is_sel = idx == self.selected;
                                let swatch = detect_hex_color(&entry.text);
                                let preview = entry
                                    .text
                                    .lines()
                                    .next()
                                    .unwrap_or("")
                                    .trim()
                                    .to_string();
                                let line_count = entry.text.lines().count();
                                let text_copy = entry.text.clone();
                                let entry_id = entry.id;
                                let next_pin = !entry.pinned;

                                div()
                                    .id(("clip-row", idx as u64))
                                    .w_full()
                                    .px(px(10.0))
                                    .py(px(8.0))
                                    .rounded(px(t.radii.sm))
                                    .bg(hsla(if is_sel {
                                        sel_bg
                                    } else {
                                        ColorRgba::new(0.0, 0.0, 0.0, 0.0)
                                    }))
                                    .hover(move |s| s.bg(hsla(hover)))
                                    .cursor_pointer()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |v, _, win, cx| {
                                            v.copy_and_close(text_copy.clone(), win, cx);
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
                                            .gap(px(9.0))
                                            .flex_1()
                                            .min_w_0()
                                            .when_some(swatch, |d, col| {
                                                d.child(
                                                    div()
                                                        .w(px(16.0))
                                                        .h(px(16.0))
                                                        .rounded(px(4.0))
                                                        .flex_shrink_0()
                                                        .bg(hsla(col)),
                                                )
                                            })
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_col()
                                                    .gap(px(1.5))
                                                    .min_w_0()
                                                    .flex_1()
                                                    .child(
                                                        div()
                                                            .truncate()
                                                            .text_size(px(13.0))
                                                            .text_color(hsla(t.text.primary))
                                                            .child(preview),
                                                    )
                                                    .when(line_count > 1 || entry.pinned, |d| {
                                                        d.child(
                                                            div()
                                                                .flex()
                                                                .items_center()
                                                                .gap(px(6.0))
                                                                .when(entry.pinned, |d| {
                                                                    d.child(Badge::new(
                                                                        "Pinned",
                                                                        BadgeTone::Accent,
                                                                    ))
                                                                })
                                                                .when(line_count > 1, |d| {
                                                                    d.child(
                                                                        div()
                                                                            .text_size(px(10.5))
                                                                            .text_color(hsla(
                                                                                t.text.muted,
                                                                            ))
                                                                            .child(format!(
                                                                                "{line_count} lines · {} chars",
                                                                                entry.text.len()
                                                                            )),
                                                                    )
                                                                }),
                                                        )
                                                    }),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(4.0))
                                            .flex_shrink_0()
                                            .child(
                                                div()
                                                    .id(("clip-pin", idx as u64))
                                                    .w(px(24.0))
                                                    .h(px(24.0))
                                                    .rounded(px(5.0))
                                                    .cursor_pointer()
                                                    .hover(move |s| s.bg(hsla(hover)))
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(move |v, _, _, cx| {
                                                            cx.stop_propagation();
                                                            v.bridge.send(
                                                                IpcRequest::PinClipboardEntry {
                                                                    id: entry_id,
                                                                    pinned: next_pin,
                                                                },
                                                            );
                                                        }),
                                                    )
                                                    .child(
                                                        Icon::new(IconName::Pin)
                                                            .size(12.0)
                                                            .color(if entry.pinned {
                                                                t.accent.default
                                                            } else {
                                                                t.text.muted
                                                            }),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .id(("clip-del", idx as u64))
                                                    .w(px(22.0))
                                                    .h(px(22.0))
                                                    .rounded(px(4.0))
                                                    .cursor_pointer()
                                                    .hover(move |s| s.bg(hsla(hover)))
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(move |v, _, _, cx| {
                                                            cx.stop_propagation();
                                                            v.bridge.send(
                                                                IpcRequest::DeleteClipboardEntry {
                                                                    id: entry_id,
                                                                },
                                                            );
                                                        }),
                                                    )
                                                    .child(
                                                        Icon::new(IconName::X)
                                                            .size(11.5)
                                                            .color(t.text.muted),
                                                    ),
                                            ),
                                    )
                            })),
                    )
                    // Quiet footer
                    .child(
                        div()
                            .w_full()
                            .h(px(34.0))
                            .px(px(14.0))
                            .rounded_b(px(radius))
                            .bg(hsla(flat_footer_bg(is_dark)))
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(11.0))
                                    .text_color(hsla(t.text.muted))
                                    .child(format!(
                                        "DalyClip · {} saved",
                                        self.snapshot.clipboard_history.len()
                                    )),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(Kbd::new("↵"))
                                    .child(
                                        div()
                                            .text_size(px(11.0))
                                            .text_color(hsla(t.text.muted))
                                            .child("Copy"),
                                    )
                                    .child(Kbd::new("Esc")),
                            ),
                    ),
            )
    }
}

/// Unified daemon host for `DalyClip` inside `daly-shell`.
#[derive(Default)]
pub struct ClipHost {
    active_handle: Option<WindowHandle<ClipView>>,
}

impl ClipHost {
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
            let s = snapshot.clone();
            let b = bridge.clone();
            let task = cx.update(|cx| {
                let opts = ShellSurfaceSpec::clip_history().into_window_options(cx);
                cx.open_window(opts, move |_, cx| {
                    cx.new(|cx| ClipView::new(cx, s, b, true))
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
                let opts = ShellSurfaceSpec::clip_history().into_window_options(cx);
                let s = snapshot.clone();
                let b = bridge.clone();
                Some(cx.open_window(opts, move |_, cx| {
                    cx.new(|cx| ClipView::new(cx, s, b, false))
                }))
            } else {
                None
            };

            cx.spawn(async move |cx| {
                let mut active_handle: Option<WindowHandle<ClipView>> = None;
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
                            surface: ShellSurface::Clip,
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
                                let task = cx.update(|cx| {
                                    let opts =
                                        ShellSurfaceSpec::clip_history().into_window_options(cx);
                                    cx.open_window(opts, move |_, cx| {
                                        cx.new(|cx| ClipView::new(cx, s, b, true))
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
