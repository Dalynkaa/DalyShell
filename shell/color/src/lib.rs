use daly_animation::{FrameClock, SpringParams, SpringState};
use daly_config::{ConfigStore, ThemeMode};
use daly_ipc::{IpcEvent, IpcRequest, ShellSnapshot, ShellSurface};
use daly_system::{copy_to_clipboard, pick_screen_color};
use daly_theme::{ACCENT_PRESETS, ColorRgba, ThemeTokens};
use daly_wayland::ShellSurfaceSpec;
use daly_widgets::icons::IconName;
use daly_widgets::ipc_bridge::{BridgeMsg, CoreIpcBridge};
use daly_widgets::{
    Button, ButtonSize, ButtonVariant, SectionHeader, flat_ambient_shadow_themed, flat_header_bg,
    flat_overlay_hairline_themed, flat_surface_bg_themed, hsla, overlay_top_inset, set_theme,
    theme,
};
use gpui::prelude::FluentBuilder;
use gpui::{
    App, AppContext, Context, FocusHandle, Focusable, FontWeight, InteractiveElement, IntoElement,
    KeyDownEvent, MouseButton, ParentElement, QuitMode, Render, Styled, Window, WindowHandle, div,
    px,
};
use tracing_subscriber::EnvFilter;

fn format_color_representations(hex: &str) -> (String, String, String, String) {
    let c = ColorRgba::from_hex(hex).unwrap_or_else(|| ColorRgba::from_rgb8(167, 139, 250));
    let r8 = (c.r * 255.0).round() as u8;
    let g8 = (c.g * 255.0).round() as u8;
    let b8 = (c.b * 255.0).round() as u8;
    let hex_str = format!("#{r8:02X}{g8:02X}{b8:02X}");
    let rgb_str = format!("rgb({r8}, {g8}, {b8})");

    // HSL
    let max = c.r.max(c.g).max(c.b);
    let min = c.r.min(c.g).min(c.b);
    let l = (max + min) * 0.5;
    let (h, s) = if (max - min).abs() < 1e-5 {
        (0.0, 0.0)
    } else {
        let d = max - min;
        let s = if l > 0.5 {
            d / (2.0 - max - min)
        } else {
            d / (max + min)
        };
        let mut h = if (max - c.r).abs() < 1e-5 {
            (c.g - c.b) / d + if c.g < c.b { 6.0 } else { 0.0 }
        } else if (max - c.g).abs() < 1e-5 {
            (c.b - c.r) / d + 2.0
        } else {
            (c.r - c.g) / d + 4.0
        };
        h *= 60.0;
        (h, s)
    };
    let hsl_str = format!("hsl({:.0}, {:.0}%, {:.0}%)", h, s * 100.0, l * 100.0);

    // Approximate OKLCH (sRGB -> linear -> LMS -> Oklab -> LCh)
    let to_lin = |v: f32| {
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    let (lr, lg, lb) = (to_lin(c.r), to_lin(c.g), to_lin(c.b));
    let l_ = (0.41222146 * lr + 0.53633255 * lg + 0.051445995 * lb).cbrt();
    let m_ = (0.2119035 * lr + 0.6806995 * lg + 0.10739696 * lb).cbrt();
    let s_ = (0.08830246 * lr + 0.28171885 * lg + 0.6299787 * lb).cbrt();
    let ok_l = 0.21045426 * l_ + 0.7936178 * m_ - 0.004072047 * s_;
    let ok_a = 1.9779985 * l_ - 2.4285922 * m_ + 0.4505937 * s_;
    let ok_b = 0.025904037 * l_ + 0.78277177 * m_ - 0.80867577 * s_;
    let ok_c = (ok_a * ok_a + ok_b * ok_b).sqrt();
    let mut ok_h = ok_b.atan2(ok_a).to_degrees();
    if ok_h < 0.0 {
        ok_h += 360.0;
    }
    let oklch_str = format!("oklch({:.2} {:.3} {:.0})", ok_l, ok_c, ok_h);
    (hex_str, rgb_str, hsl_str, oklch_str)
}

struct ColorView {
    focus_handle: FocusHandle,
    snapshot: ShellSnapshot,
    bridge: CoreIpcBridge,
    active_hex: String,
    history: Vec<String>,
    standby: bool,
    status: Option<String>,
    sheet_spring: SpringState,
    closing: bool,
    clock: FrameClock,
}

impl Focusable for ColorView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl ColorView {
    fn new(
        cx: &mut Context<Self>,
        snapshot: ShellSnapshot,
        bridge: CoreIpcBridge,
        standby: bool,
    ) -> Self {
        let mut sheet_spring = SpringState::new(0.0, SpringParams::macos_sheet());
        sheet_spring.set_target(1.0);
        let active_hex = snapshot.config.appearance.accent.clone();
        let mut history: Vec<String> = ACCENT_PRESETS.iter().map(|p| p.hex.to_string()).collect();
        if !history.iter().any(|h| h.eq_ignore_ascii_case(&active_hex)) {
            history.insert(0, active_hex.clone());
        }
        Self {
            focus_handle: cx.focus_handle(),
            snapshot,
            bridge,
            active_hex,
            history,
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

    fn run_picker(&mut self, cx: &mut Context<Self>) {
        self.status = Some("Click any pixel…".into());
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async { pick_screen_color() })
                .await;
            let _ = this.update(cx, |v, cx| {
                match res {
                    Ok(hex) => {
                        v.active_hex = hex.clone();
                        v.history.retain(|h| !h.eq_ignore_ascii_case(&hex));
                        v.history.insert(0, hex.clone());
                        v.history.truncate(12);
                        v.bridge
                            .send(IpcRequest::AddClipboardEntry { text: hex.clone() });
                        v.status = Some(format!("Picked & copied {hex}"));
                    }
                    Err(e) => v.status = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn on_key_down(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if ev.keystroke.key.as_str() == "escape" {
            self.begin_close(window, cx);
        }
    }
}

impl Render for ColorView {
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
        let dy = (1.0 - p) * -10.0;
        let radius = t.radii.lg.min(14.0);
        let pill_bg = if is_dark {
            ColorRgba::new(1.0, 1.0, 1.0, 0.048)
        } else {
            ColorRgba::new(0.0, 0.0, 0.0, 0.045)
        };
        let hover = t.hover_bg();
        let active_col =
            ColorRgba::from_hex(&self.active_hex).unwrap_or_else(|| ColorRgba::from_rgb8(167, 139, 250));
        let (hex_s, rgb_s, hsl_s, oklch_s) = format_color_representations(&self.active_hex);
        let formats = [
            ("HEX", hex_s.clone()),
            ("RGB", rgb_s),
            ("HSL", hsl_s),
            ("OKLCH", oklch_s),
        ];

        div()
            .w_full()
            .pt(px(overlay_top_inset() + 12.0 + dy))
            .pr(px(12.0))
            .pl(px(14.0))
            .pb(px(16.0))
            .opacity(p.max(0.01))
            .child(
                div()
                    .id("daly-color-root")
                    .track_focus(&self.focus_handle)
                    .on_key_down(cx.listener(Self::on_key_down))
                    .w_full()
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
                    // Header
                    .child(
                        div()
                            .w_full()
                            .h(px(44.0))
                            .px(px(14.0))
                            .rounded_t(px(radius))
                            .bg(hsla(flat_header_bg(is_dark)))
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_size(px(13.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .child("DalyColor"),
                            )
                            .child(
                                Button::new("col-pick", "Pick Pixel")
                                    .icon(IconName::Palette)
                                    .variant(ButtonVariant::Primary)
                                    .size(ButtonSize::Sm)
                                    .on_click(cx.listener(|v, _, _, cx| v.run_picker(cx))),
                            ),
                    )
                    // Body
                    .child(
                        div()
                            .p(px(14.0))
                            .flex()
                            .flex_col()
                            .gap(px(12.0))
                            // Active swatch banner
                            .child(
                                div()
                                    .w_full()
                                    .h(px(64.0))
                                    .rounded(px(t.radii.md))
                                    .bg(hsla(active_col))
                                    .px(px(12.0))
                                    .pb(px(10.0))
                                    .flex()
                                    .items_end()
                                    .justify_between()
                                    .child(
                                        div()
                                            .px(px(8.0))
                                            .py(px(3.0))
                                            .rounded(px(6.0))
                                            .bg(hsla(ColorRgba::new(0.0, 0.0, 0.0, 0.45)))
                                            .font_family(t.font_mono.clone())
                                            .text_size(px(12.0))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(hsla(ColorRgba::from_rgb8(248, 250, 254)))
                                            .child(hex_s.clone()),
                                    )
                                    .child(
                                        div()
                                            .id("col-set-accent")
                                            .h(px(26.0))
                                            .px(px(10.0))
                                            .rounded(px(6.0))
                                            .bg(hsla(ColorRgba::new(0.0, 0.0, 0.0, 0.52)))
                                            .hover(|s| {
                                                s.bg(hsla(ColorRgba::new(0.0, 0.0, 0.0, 0.70)))
                                            })
                                            .cursor_pointer()
                                            .flex()
                                            .items_center()
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(move |v, _, _, cx| {
                                                    let mut next = v.snapshot.config.clone();
                                                    next.appearance.accent = hex_s.clone();
                                                    v.snapshot.config = next.clone();
                                                    set_theme(
                                                        cx,
                                                        ThemeTokens::from_config(
                                                            &next.appearance,
                                                            &next.effects,
                                                        ),
                                                    );
                                                    v.bridge.send(IpcRequest::UpdateConfig {
                                                        config: Box::new(next),
                                                    });
                                                    v.status =
                                                        Some("Applied as DalyShell accent".into());
                                                    cx.notify();
                                                }),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(11.5))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(hsla(ColorRgba::from_rgb8(
                                                        248, 250, 254,
                                                    )))
                                                    .child("Set Shell Accent"),
                                            ),
                                    ),
                            )
                            // Click-to-copy format rows
                            .child(
                                div().flex().flex_col().gap(px(4.0)).children(
                                    formats.into_iter().enumerate().map(|(fi, (lbl, val))| {
                                        let v_copy = val.clone();
                                        div()
                                            .id(("col-fmt", fi as u64))
                                            .w_full()
                                            .h(px(32.0))
                                            .px(px(10.0))
                                            .rounded(px(t.radii.sm))
                                            .bg(hsla(pill_bg))
                                            .hover(move |s| s.bg(hsla(hover)))
                                            .cursor_pointer()
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(move |v, _, _, cx| {
                                                    let _ = copy_to_clipboard(&v_copy);
                                                    v.bridge.send(IpcRequest::AddClipboardEntry {
                                                        text: v_copy.clone(),
                                                    });
                                                    v.status = Some(format!("Copied {lbl}"));
                                                    cx.notify();
                                                }),
                                            )
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .child(
                                                div()
                                                    .text_size(px(11.0))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(hsla(t.text.muted))
                                                    .child(lbl),
                                            )
                                            .child(
                                                div()
                                                    .font_family(t.font_mono.clone())
                                                    .text_size(px(11.5))
                                                    .text_color(hsla(t.text.primary))
                                                    .child(val),
                                            )
                                    }),
                                ),
                            )
                            // Recent Swatch History
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(6.0))
                                    .child(SectionHeader::new("Recent Swatches"))
                                    .child(
                                        div().flex().flex_wrap().gap(px(7.0)).children(
                                            self.history.clone().into_iter().enumerate().filter_map(
                                                |(hi, hex)| {
                                                    let c = ColorRgba::from_hex(&hex)?;
                                                    let active =
                                                        hex.eq_ignore_ascii_case(&self.active_hex);
                                                    Some(
                                                        div()
                                                            .id(("col-hist", hi as u64))
                                                            .w(px(26.0))
                                                            .h(px(26.0))
                                                            .rounded(px(t.radii.xs))
                                                            .bg(hsla(c))
                                                            .when(active, |d| {
                                                                d.border(px(2.0)).border_color(hsla(
                                                                    t.text.primary,
                                                                ))
                                                            })
                                                            .cursor_pointer()
                                                            .on_mouse_down(
                                                                MouseButton::Left,
                                                                cx.listener(move |v, _, _, cx| {
                                                                    v.active_hex = hex.clone();
                                                                    cx.notify();
                                                                }),
                                                            ),
                                                    )
                                                },
                                            ),
                                        ),
                                    ),
                            )
                            .when_some(self.status.clone(), |d, note| {
                                d.child(
                                    div()
                                        .text_size(px(11.0))
                                        .text_color(hsla(t.text.secondary))
                                        .child(note),
                                )
                            }),
                    ),
            )
    }
}

/// Unified daemon host for `DalyColor` inside `daly-shell`.
#[derive(Default)]
pub struct ColorHost {
    active_handle: Option<WindowHandle<ColorView>>,
}

impl ColorHost {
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
                let opts = ShellSurfaceSpec::color_picker().into_window_options(cx);
                cx.open_window(opts, move |_, cx| {
                    cx.new(|cx| ColorView::new(cx, s, b, true))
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
                let opts = ShellSurfaceSpec::color_picker().into_window_options(cx);
                let s = snapshot.clone();
                let b = bridge.clone();
                Some(cx.open_window(opts, move |_, cx| {
                    cx.new(|cx| ColorView::new(cx, s, b, false))
                }))
            } else {
                None
            };

            cx.spawn(async move |cx| {
                let mut active_handle: Option<WindowHandle<ColorView>> = None;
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
                            surface: ShellSurface::Color,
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
                                        ShellSurfaceSpec::color_picker().into_window_options(cx);
                                    cx.open_window(opts, move |_, cx| {
                                        cx.new(|cx| ColorView::new(cx, s, b, true))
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
