mod annotate;

use daly_animation::{FrameClock, SpringParams, SpringState};
use daly_config::{ConfigStore, ThemeMode};
use daly_ipc::{IpcEvent, IpcRequest, ShellSnapshot, ShellSurface};
use daly_system::{
    ShotTarget, capture_screenshot, power_tools::capture_ocr_to_clipboard, start_screen_recording,
    stop_screen_recording,
};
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

struct ShotView {
    focus_handle: FocusHandle,
    snapshot: ShellSnapshot,
    bridge: CoreIpcBridge,
    delay_secs: u64,
    annotate_after: bool,
    standby: bool,
    status: Option<String>,
    sheet_spring: SpringState,
    closing: bool,
    clock: FrameClock,
}

impl Focusable for ShotView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl ShotView {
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
            delay_secs: 0,
            annotate_after: false,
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

    fn trigger_shot(&mut self, target: ShotTarget, window: &mut Window, cx: &mut Context<Self>) {
        let delay = self.delay_secs;
        let open_editor = self.annotate_after;
        // Hide HUD immediately before grim captures screen so HUD isn't in the screenshot
        self.begin_close(window, cx);
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(160));
            if let Ok(saved_path) = capture_screenshot(target, delay)
                && open_editor
            {
                let exe = std::env::current_exe()
                    .ok()
                    .map(|p| p.with_file_name("daly-shot"))
                    .filter(|p| p.exists())
                    .unwrap_or_else(|| std::path::PathBuf::from("daly-shot"));
                let _ = std::process::Command::new(exe)
                    .arg("--annotate")
                    .arg(&saved_path)
                    .stdin(std::process::Stdio::null())
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .spawn();
            }
        });
    }

    fn trigger_ocr(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.begin_close(window, cx);
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(160));
            let _ = capture_ocr_to_clipboard();
        });
    }

    fn toggle_recording(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.snapshot.recording.active {
            stop_screen_recording(self.snapshot.recording.pid);
            self.bridge.send(IpcRequest::SetRecordingState {
                active: false,
                output_path: None,
                pid: None,
            });
            self.begin_close(window, cx);
        } else {
            match start_screen_recording() {
                Ok((pid, path)) => {
                    self.bridge.send(IpcRequest::SetRecordingState {
                        active: true,
                        output_path: Some(path.to_string_lossy().to_string()),
                        pid: Some(pid),
                    });
                    self.begin_close(window, cx);
                }
                Err(e) => {
                    self.status = Some(e);
                    cx.notify();
                }
            }
        }
    }

    fn on_key_down(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        match ev.keystroke.key.as_str() {
            "escape" => self.begin_close(window, cx),
            "a" => self.trigger_shot(ShotTarget::Area, window, cx),
            "w" => self.trigger_shot(ShotTarget::ActiveWindow, window, cx),
            "f" => self.trigger_shot(ShotTarget::FullScreen, window, cx),
            "t" => self.trigger_ocr(window, cx),
            "e" => {
                self.annotate_after = !self.annotate_after;
                cx.notify();
            }
            "r" => self.toggle_recording(window, cx),
            "d" => {
                self.delay_secs = match self.delay_secs {
                    0 => 3,
                    3 => 5,
                    _ => 0,
                };
                cx.notify();
            }
            _ => {}
        }
    }
}

impl Render for ShotView {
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
        let pill_bg = if is_dark {
            ColorRgba::new(1.0, 1.0, 1.0, 0.055)
        } else {
            ColorRgba::new(0.0, 0.0, 0.0, 0.05)
        };
        let hover = t.hover_bg();
        let rec = self.snapshot.recording.active;

        div()
            .id("daly-shot-wrap")
            .size_full()
            .px(px(14.0))
            .pt(px(10.0 + dy))
            .pb(px((18.0 - dy).max(4.0)))
            .opacity(p.max(0.01))
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .child(
                div()
                    .id("daly-shot-root")
                    .track_focus(&self.focus_handle)
                    .on_key_down(cx.listener(Self::on_key_down))
                    .w_full()
                    .px(px(10.0))
                    .py(px(9.0))
                    .rounded(px(t.radii.lg.max(14.0)))
                    .bg(hsla(flat_surface_bg_themed(&t)))
                    .border_1()
                    .border_color(hsla(flat_overlay_hairline_themed(&t)))
                    .shadow(flat_ambient_shadow_themed(&t))
                    .font_family(t.font_ui.clone())
                    .text_color(hsla(t.text.primary))
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .id("shot-area")
                                    .flex_1()
                                    .h(px(40.0))
                                    .px(px(8.0))
                                    .rounded(px(t.radii.md))
                                    .bg(hsla(pill_bg))
                                    .hover(move |s| s.bg(hsla(hover)))
                                    .cursor_pointer()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|v, _, win, cx| {
                                            v.trigger_shot(ShotTarget::Area, win, cx);
                                        }),
                                    )
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .gap(px(7.0))
                                    .child(Icon::new(IconName::Crop).size(14.5).color(t.text.primary))
                                    .child(
                                        div()
                                            .text_size(px(12.5))
                                            .font_weight(FontWeight::MEDIUM)
                                            .child("Area"),
                                    )
                                    .child(Kbd::new("A")),
                            )
                            .child(
                                div()
                                    .id("shot-win")
                                    .flex_1()
                                    .h(px(40.0))
                                    .px(px(8.0))
                                    .rounded(px(t.radii.md))
                                    .bg(hsla(pill_bg))
                                    .hover(move |s| s.bg(hsla(hover)))
                                    .cursor_pointer()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|v, _, win, cx| {
                                            v.trigger_shot(ShotTarget::ActiveWindow, win, cx);
                                        }),
                                    )
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .gap(px(7.0))
                                    .child(
                                        Icon::new(IconName::AppWindow)
                                            .size(14.5)
                                            .color(t.text.primary),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.5))
                                            .font_weight(FontWeight::MEDIUM)
                                            .child("Window"),
                                    )
                                    .child(Kbd::new("W")),
                            )
                            .child(
                                div()
                                    .id("shot-full")
                                    .flex_1()
                                    .h(px(40.0))
                                    .px(px(8.0))
                                    .rounded(px(t.radii.md))
                                    .bg(hsla(pill_bg))
                                    .hover(move |s| s.bg(hsla(hover)))
                                    .cursor_pointer()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|v, _, win, cx| {
                                            v.trigger_shot(ShotTarget::FullScreen, win, cx);
                                        }),
                                    )
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .gap(px(7.0))
                                    .child(
                                        Icon::new(IconName::Monitor)
                                            .size(14.5)
                                            .color(t.text.primary),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.5))
                                            .font_weight(FontWeight::MEDIUM)
                                            .child("Screen"),
                                    )
                                    .child(Kbd::new("F")),
                            )
                            .child(
                                div()
                                    .id("shot-ocr")
                                    .flex_1()
                                    .h(px(40.0))
                                    .px(px(8.0))
                                    .rounded(px(t.radii.md))
                                    .bg(hsla(pill_bg))
                                    .hover(move |s| s.bg(hsla(hover)))
                                    .cursor_pointer()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|v, _, win, cx| {
                                            v.trigger_ocr(win, cx);
                                        }),
                                    )
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .gap(px(7.0))
                                    .child(
                                        Icon::new(IconName::ScanText)
                                            .size(14.5)
                                            .color(t.text.primary),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.5))
                                            .font_weight(FontWeight::MEDIUM)
                                            .child("OCR"),
                                    )
                                    .child(Kbd::new("T")),
                            )
                            .child(
                                div()
                                    .id("shot-rec")
                                    .flex_1()
                                    .h(px(40.0))
                                    .px(px(8.0))
                                    .rounded(px(t.radii.md))
                                    .bg(hsla(if rec {
                                        t.status.danger.with_alpha(0.22)
                                    } else {
                                        pill_bg
                                    }))
                                    .hover(move |s| s.bg(hsla(hover)))
                                    .cursor_pointer()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|v, _, win, cx| {
                                            v.toggle_recording(win, cx);
                                        }),
                                    )
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .gap(px(7.0))
                                    .child(
                                        div()
                                            .w(px(8.0))
                                            .h(px(8.0))
                                            .rounded_full()
                                            .bg(hsla(t.status.danger)),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.5))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(hsla(if rec {
                                                t.status.danger
                                            } else {
                                                t.text.primary
                                            }))
                                            .child(if rec { "Stop" } else { "Record" }),
                                    )
                                    .child(Kbd::new("R")),
                            )
                            .child(
                                div()
                                    .id("shot-edit-toggle")
                                    .h(px(40.0))
                                    .px(px(9.0))
                                    .flex_shrink_0()
                                    .rounded(px(t.radii.md))
                                    .bg(hsla(if self.annotate_after {
                                        t.accent.default.with_alpha(0.22)
                                    } else {
                                        pill_bg
                                    }))
                                    .hover(move |s| s.bg(hsla(hover)))
                                    .cursor_pointer()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|v, _, _, cx| {
                                            v.annotate_after = !v.annotate_after;
                                            cx.notify();
                                        }),
                                    )
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .gap(px(5.0))
                                    .child(
                                        Icon::new(IconName::ArrowUpRight)
                                            .size(13.5)
                                            .color(if self.annotate_after {
                                                t.accent.default
                                            } else {
                                                t.text.secondary
                                            }),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.5))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(hsla(if self.annotate_after {
                                                t.text.primary
                                            } else {
                                                t.text.secondary
                                            }))
                                            .child("Edit"),
                                    ),
                            )
                            .child(
                                div()
                                    .id("shot-delay")
                                    .h(px(40.0))
                                    .px(px(9.0))
                                    .flex_shrink_0()
                                    .rounded(px(t.radii.md))
                                    .bg(hsla(pill_bg))
                                    .hover(move |s| s.bg(hsla(hover)))
                                    .cursor_pointer()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|v, _, _, cx| {
                                            v.delay_secs = match v.delay_secs {
                                                0 => 3,
                                                3 => 5,
                                                _ => 0,
                                            };
                                            cx.notify();
                                        }),
                                    )
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(
                                        div()
                                            .font_family(t.font_mono.clone())
                                            .text_size(px(11.5))
                                            .text_color(hsla(t.text.secondary))
                                            .child(format!("{}s", self.delay_secs)),
                                    ),
                            ),
                    )
                    .when_some(self.status.clone(), |d, note| {
                        d.child(
                            div()
                                .px(px(4.0))
                                .text_size(px(11.0))
                                .text_color(hsla(t.status.warning))
                                .child(note),
                        )
                    }),
            )
    }
}

/// Unified daemon host for `DalyShot` inside `daly-shell`.
#[derive(Default)]
pub struct ShotHost {
    active_handle: Option<WindowHandle<ShotView>>,
}

impl ShotHost {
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
                let opts = ShellSurfaceSpec::shot_hud().into_window_options(cx);
                cx.open_window(opts, move |_, cx| {
                    cx.new(|cx| ShotView::new(cx, s, b, true))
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

    let args: Vec<String> = std::env::args().collect();
    let cfg = ConfigStore::new()
        .and_then(|s| s.load_or_create())
        .unwrap_or_default();

    if let Some(pos) = args.iter().position(|a| a == "--annotate")
        && let Some(path_str) = args.get(pos + 1)
    {
        annotate::run_annotator_window(std::path::PathBuf::from(path_str), cfg);
        return;
    }

    let standby = args.iter().any(|a| a == "--standby");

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
                let opts = ShellSurfaceSpec::shot_hud().into_window_options(cx);
                let s = snapshot.clone();
                let b = bridge.clone();
                Some(cx.open_window(opts, move |_, cx| {
                    cx.new(|cx| ShotView::new(cx, s, b, false))
                }))
            } else {
                None
            };

            cx.spawn(async move |cx| {
                let mut active_handle: Option<WindowHandle<ShotView>> = None;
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
                            surface: ShellSurface::Shot,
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
                                        ShellSurfaceSpec::shot_hud().into_window_options(cx);
                                    cx.open_window(opts, move |_, cx| {
                                        cx.new(|cx| ShotView::new(cx, s, b, true))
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
