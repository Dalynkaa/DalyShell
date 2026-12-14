use daly_animation::{FrameClock, SpringParams, SpringState};
use daly_config::{ConfigStore, ThemeMode};
use daly_ipc::{IpcEvent, ShellSnapshot, ShellSurface};
use daly_system::{PowerAction, run_power_action};
use daly_theme::{ColorRgba, ThemeTokens};
use daly_wayland::ShellSurfaceSpec;
use daly_widgets::icons::{Icon, IconName};
use daly_widgets::ipc_bridge::{BridgeMsg, CoreIpcBridge};
use daly_widgets::{
    Kbd, flat_ambient_shadow_themed, flat_overlay_hairline_themed, flat_surface_bg_themed, hsla,
    set_theme, theme,
};
use gpui::prelude::FluentBuilder;
use gpui::{
    App, AppContext, Context, FocusHandle, Focusable, FontWeight, InteractiveElement, IntoElement,
    KeyDownEvent, MouseButton, ParentElement, QuitMode, Render, Styled, Window, WindowHandle, div,
    px,
};
use tracing_subscriber::EnvFilter;

#[derive(Clone, Copy)]
struct PowerItem {
    action: PowerAction,
    label: &'static str,
    shortcut: &'static str,
    icon: IconName,
    danger: bool,
}

const ITEMS: &[PowerItem] = &[
    PowerItem {
        action: PowerAction::Lock,
        label: "Lock",
        shortcut: "L",
        icon: IconName::Lock,
        danger: false,
    },
    PowerItem {
        action: PowerAction::Sleep,
        label: "Sleep",
        shortcut: "S",
        icon: IconName::Moon,
        danger: false,
    },
    PowerItem {
        action: PowerAction::Logout,
        label: "Logout",
        shortcut: "E",
        icon: IconName::LogOut,
        danger: false,
    },
    PowerItem {
        action: PowerAction::Reboot,
        label: "Reboot",
        shortcut: "R",
        icon: IconName::RotateCw,
        danger: true,
    },
    PowerItem {
        action: PowerAction::Shutdown,
        label: "Shutdown",
        shortcut: "P",
        icon: IconName::Power,
        danger: true,
    },
];

struct PowerView {
    focus_handle: FocusHandle,
    snapshot: ShellSnapshot,
    selected: usize,
    pending_confirm: Option<PowerAction>,
    standby: bool,
    status: Option<String>,
    sheet_spring: SpringState,
    closing: bool,
    clock: FrameClock,
}

impl Focusable for PowerView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl PowerView {
    fn new(cx: &mut Context<Self>, snapshot: ShellSnapshot, standby: bool) -> Self {
        let mut sheet_spring = SpringState::new(0.0, SpringParams::macos_sheet());
        sheet_spring.set_target(1.0);
        Self {
            focus_handle: cx.focus_handle(),
            snapshot,
            selected: 0,
            pending_confirm: None,
            standby,
            status: None,
            sheet_spring,
            closing: false,
            clock: FrameClock::new(),
        }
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

    fn execute(&mut self, action: PowerAction, window: &mut Window, cx: &mut Context<Self>) {
        let destructive = matches!(action, PowerAction::Reboot | PowerAction::Shutdown);
        if destructive && self.pending_confirm != Some(action) {
            self.pending_confirm = Some(action);
            if let Some(idx) = ITEMS.iter().position(|it| it.action == action) {
                self.selected = idx;
            }
            let item = ITEMS.iter().find(|it| it.action == action);
            if let Some(it) = item {
                self.status = Some(format!(
                    "Press {} or Enter again to {}",
                    it.shortcut, it.label
                ));
            }
            cx.notify();
            return;
        }
        self.pending_confirm = None;
        match run_power_action(action) {
            Ok(_) => self.begin_close(window, cx),
            Err(e) => {
                self.status = Some(e);
                cx.notify();
            }
        }
    }

    fn on_key_down(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        match ev.keystroke.key.as_str() {
            "escape" => self.begin_close(window, cx),
            "right" | "tab" | "l" if ev.keystroke.key.as_str() != "l" => {
                self.selected = (self.selected + 1) % ITEMS.len();
                self.pending_confirm = None;
                self.status = None;
                cx.notify();
            }
            "left" => {
                self.selected = self.selected.checked_sub(1).unwrap_or(ITEMS.len() - 1);
                self.pending_confirm = None;
                self.status = None;
                cx.notify();
            }
            "enter" => self.execute(ITEMS[self.selected].action, window, cx),
            "l" => self.execute(PowerAction::Lock, window, cx),
            "s" => self.execute(PowerAction::Sleep, window, cx),
            "e" => self.execute(PowerAction::Logout, window, cx),
            "r" => self.execute(PowerAction::Reboot, window, cx),
            "p" => self.execute(PowerAction::Shutdown, window, cx),
            _ => {}
        }
    }
}

impl Render for PowerView {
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
        let dy = (1.0 - p) * 12.0;

        let backdrop = if is_dark {
            ColorRgba::from_rgb8(9, 10, 14).with_alpha(0.76 * p)
        } else {
            ColorRgba::from_rgb8(236, 239, 246).with_alpha(0.78 * p)
        };
        let tile_bg = if is_dark {
            ColorRgba::new(1.0, 1.0, 1.0, 0.048)
        } else {
            ColorRgba::new(0.0, 0.0, 0.0, 0.045)
        };
        let tile_sel = if is_dark {
            ColorRgba::new(1.0, 1.0, 1.0, 0.12)
        } else {
            ColorRgba::new(0.0, 0.0, 0.0, 0.10)
        };
        let hover = t.hover_bg();

        div()
            .id("daly-power-root")
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::on_key_down))
            .size_full()
            .bg(hsla(backdrop))
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|v, _, win, cx| v.begin_close(win, cx)),
            )
            .child(
                div()
                    .id("daly-power-card")
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .mt(px(dy))
                    .opacity(p.max(0.01))
                    .p(px(14.0))
                    .rounded(px(t.radii.lg.max(16.0)))
                    .bg(hsla(flat_surface_bg_themed(&t)))
                    .border_1()
                    .border_color(hsla(flat_overlay_hairline_themed(&t)))
                    .shadow(flat_ambient_shadow_themed(&t))
                    .font_family(t.font_ui.clone())
                    .text_color(hsla(t.text.primary))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(10.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .children(ITEMS.iter().enumerate().map(|(idx, item)| {
                                let sel = idx == self.selected;
                                let confirming = self.pending_confirm == Some(item.action);
                                let danger_tint = t.status.danger.with_alpha(0.18);
                                let icon_color = if confirming || (item.danger && sel) {
                                    t.status.danger
                                } else if sel {
                                    t.text.primary
                                } else {
                                    t.text.secondary
                                };
                                div()
                                    .id(("pwr-item", idx as u64))
                                    .w(px(104.0))
                                    .h(px(100.0))
                                    .rounded(px(12.0))
                                    .bg(hsla(if confirming {
                                        danger_tint
                                    } else if sel {
                                        tile_sel
                                    } else {
                                        tile_bg
                                    }))
                                    .when(confirming, |d| {
                                        d.border_1().border_color(hsla(t.status.danger))
                                    })
                                    .hover(move |s| {
                                        s.bg(hsla(if item.danger { danger_tint } else { hover }))
                                    })
                                    .cursor_pointer()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |v, _, win, cx| {
                                            v.selected = idx;
                                            v.execute(item.action, win, cx);
                                        }),
                                    )
                                    .flex()
                                    .flex_col()
                                    .items_center()
                                    .justify_center()
                                    .gap(px(8.0))
                                    .child(Icon::new(item.icon).size(21.0).color(icon_color))
                                    .child(
                                        div()
                                            .text_size(px(12.5))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(hsla(if confirming {
                                                t.status.danger
                                            } else if sel {
                                                t.text.primary
                                            } else {
                                                t.text.secondary
                                            }))
                                            .child(item.label),
                                    )
                                    .child(Kbd::new(item.shortcut))
                            })),
                    )
                    .when_some(self.status.clone(), |d, note| {
                        d.child(
                            div()
                                .text_size(px(11.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(hsla(if self.pending_confirm.is_some() {
                                    t.status.danger
                                } else {
                                    t.text.muted
                                }))
                                .child(note),
                        )
                    }),
            )
    }
}

/// Unified daemon host for `DalyPower` inside `daly-shell`.
#[derive(Default)]
pub struct PowerHost {
    active_handle: Option<WindowHandle<PowerView>>,
}

impl PowerHost {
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
            let task = cx.update(|cx| {
                let opts = ShellSurfaceSpec::power_menu().into_window_options(cx);
                cx.open_window(opts, move |_, cx| {
                    cx.new(|cx| PowerView::new(cx, s, true))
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
            let (_bridge, mut rx) = CoreIpcBridge::connect();
            let mut snapshot = ShellSnapshot::with_config(cfg.clone());

            let initial_task = if !standby {
                let opts = ShellSurfaceSpec::power_menu().into_window_options(cx);
                let s = snapshot.clone();
                Some(cx.open_window(opts, move |_, cx| {
                    cx.new(|cx| PowerView::new(cx, s, false))
                }))
            } else {
                None
            };

            cx.spawn(async move |cx| {
                let mut active_handle: Option<WindowHandle<PowerView>> = None;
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
                            surface: ShellSurface::Power,
                            visible,
                        }) if standby => {
                            let is_open = active_handle
                                .as_ref()
                                .map(|h| cx.update(|cx| h.update(cx, |_, _, _| {}).is_ok()))
                                .unwrap_or(false);
                            let should_open = visible.unwrap_or(!is_open);
                            if should_open && !is_open {
                                let s = snapshot.clone();
                                let task = cx.update(|cx| {
                                    let opts =
                                        ShellSurfaceSpec::power_menu().into_window_options(cx);
                                    cx.open_window(opts, move |_, cx| {
                                        cx.new(|cx| PowerView::new(cx, s, true))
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
