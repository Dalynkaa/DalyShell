use daly_animation::{FrameClock, SpringParams, SpringState};
use daly_config::{AnimationConfig, ConfigStore, ThemeMode};
use daly_ipc::{IpcEvent, OsdPayload};
use daly_theme::{ColorRgba, ThemeTokens};
use daly_wayland::{ShellSurfaceSpec, spawn_window};
use daly_widgets::icons::{Icon, IconName};
use daly_widgets::ipc_bridge::{BridgeMsg, CoreIpcBridge};
use daly_widgets::{
    flat_ambient_shadow_themed, flat_overlay_hairline_themed, flat_surface_bg_themed, hsla,
    set_theme, theme,
};
use gpui::prelude::FluentBuilder;
use gpui::{
    App, AppContext, Context, FontWeight, IntoElement, ParentElement, QuitMode, Render, Styled,
    Window, WindowHandle, div, px,
};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use tracing_subscriber::EnvFilter;

struct OsdView {
    payload: OsdPayload,
    val_spring: SpringState,
    sheet_spring: SpringState,
    closing: bool,
    anim_cfg: AnimationConfig,
    clock: FrameClock,
}

impl OsdView {
    fn new(payload: OsdPayload, anim_cfg: AnimationConfig) -> Self {
        let target = payload.value_percent.unwrap_or(100) as f32 / 100.0;
        let mut val_spring = SpringState::new(target, SpringParams::snappy());
        val_spring.set_target(target);
        let mut sheet_spring = SpringState::new(0.0, SpringParams::macos_sheet());
        sheet_spring.set_target(1.0);
        Self {
            payload,
            val_spring,
            sheet_spring,
            closing: false,
            anim_cfg,
            clock: FrameClock::new(),
        }
    }

    fn update_payload(&mut self, payload: OsdPayload) {
        self.closing = false;
        self.sheet_spring.params = SpringParams::macos_sheet();
        self.sheet_spring.set_target(1.0);
        self.val_spring
            .set_target(payload.value_percent.unwrap_or(100) as f32 / 100.0);
        self.clock.reset();
        self.payload = payload;
    }

    fn begin_close(&mut self, window: &mut Window) {
        if !self.anim_cfg.enabled {
            window.remove_window();
            return;
        }
        if !self.closing {
            self.closing = true;
            self.sheet_spring.params = SpringParams::dismiss();
            self.sheet_spring.set_target(0.0);
            self.clock.reset();
        }
    }
}

fn osd_icon(kind: &str) -> IconName {
    let k = kind.to_ascii_lowercase();
    if k.contains("vol") || k.contains("audio") || k.contains("mute") {
        IconName::Volume
    } else if k.contains("bri") || k.contains("light") {
        IconName::Brightness
    } else if k.contains("med") || k.contains("wave") || k.contains("music") {
        IconName::Music
    } else if k.contains("night") || k.contains("theme") {
        IconName::Moon
    } else {
        IconName::Sliders
    }
}

impl Render for OsdView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let dt = self.clock.tick();
        let mut needs_frame = false;
        if !self.sheet_spring.is_settled() && self.sheet_spring.step(dt, &self.anim_cfg) {
            needs_frame = true;
        }
        if !self.val_spring.is_settled() && self.val_spring.step(dt, &self.anim_cfg) {
            needs_frame = true;
        }
        if self.closing && self.sheet_spring.value <= 0.03 {
            window.remove_window();
        } else if needs_frame {
            window.request_animation_frame();
        }

        let t = theme(cx);
        let is_dark = t.mode == ThemeMode::Dark;
        let p = self.sheet_spring.value.clamp(0.0, 1.0);
        let dy = (1.0 - p) * 10.0;

        let track_bg = if is_dark {
            ColorRgba::new(1.0, 1.0, 1.0, 0.10)
        } else {
            ColorRgba::new(0.0, 0.0, 0.0, 0.09)
        };
        let fill_bg = if is_dark {
            ColorRgba::from_rgb8(236, 238, 244)
        } else {
            ColorRgba::from_rgb8(20, 22, 28)
        };

        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .px(px(14.0))
            .pt(px(12.0 + dy))
            .pb(px((18.0 - dy).max(4.0)))
            .opacity(p)
            .child(
                div()
                    .w_full()
                    .h(px(44.0))
                    .rounded_full()
                    .bg(hsla(flat_surface_bg_themed(&t)))
                    .border_1()
                    .border_color(hsla(flat_overlay_hairline_themed(&t)))
                    .shadow(flat_ambient_shadow_themed(&t))
                    .px(px(16.0))
                    .flex()
                    .items_center()
                    .gap(px(11.0))
                    .font_family(t.font_ui.clone())
                    .text_color(hsla(t.text.primary))
                    .child(
                        Icon::new(osd_icon(&self.payload.kind))
                            .size(15.0)
                            .color(t.text.primary),
                    )
                    .child(
                        div()
                            .text_size(px(12.5))
                            .font_weight(FontWeight::MEDIUM)
                            .flex_shrink_0()
                            .child(self.payload.label.clone()),
                    )
                    .when_some(self.payload.value_percent, |d, pct| {
                        let ratio = self.val_spring.value.clamp(0.0, 1.0);
                        d.child(
                            div()
                                .flex_1()
                                .h(px(5.0))
                                .rounded_full()
                                .bg(hsla(track_bg))
                                .overflow_hidden()
                                .child(
                                    div()
                                        .h_full()
                                        .w(gpui::relative(ratio))
                                        .rounded_full()
                                        .bg(hsla(fill_bg)),
                                ),
                        )
                        .child(
                            div()
                                .min_w(px(30.0))
                                .flex()
                                .justify_end()
                                .font_family(t.font_mono.clone())
                                .text_size(px(11.5))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(hsla(t.text.secondary))
                                .child(format!("{pct}%")),
                        )
                    }),
            )
    }
}

/// Unified daemon host for `DalyOSD` inside `daly-shell`.
#[derive(Default)]
pub struct OsdHost {
    active_handle: Option<WindowHandle<OsdView>>,
    hide_seq: Arc<AtomicU64>,
}

impl OsdHost {
    pub async fn trigger(
        &mut self,
        osd: OsdPayload,
        anim_cfg: daly_config::AnimationConfig,
        cx: &mut gpui::AsyncApp,
    ) {
        let my_seq = self.hide_seq.fetch_add(1, Ordering::SeqCst) + 1;
        let is_open = self
            .active_handle
            .as_ref()
            .map(|h| cx.update(|cx| h.update(cx, |_, _, _| {}).is_ok()))
            .unwrap_or(false);

        if is_open {
            if let Some(h) = &self.active_handle {
                let p = osd.clone();
                cx.update(|cx| {
                    let _ = h.update(cx, |v, _, cx| {
                        v.update_payload(p);
                        cx.notify();
                    });
                });
            }
        } else {
            let spec = ShellSurfaceSpec::osd();
            let task = cx.update(|cx| {
                let opts = spec.into_window_options(cx);
                cx.open_window(opts, move |_, cx| {
                    cx.new(|_| OsdView::new(osd, anim_cfg))
                })
            });
            if let Ok(h) = task.await {
                self.active_handle = Some(h);
            }
        }

        let h_opt = self.active_handle;
        let seq_ref = self.hide_seq.clone();
        cx.spawn(async move |cx| {
            cx.background_executor()
                .timer(Duration::from_millis(1800))
                .await;
            if seq_ref.load(Ordering::SeqCst) != my_seq {
                return;
            }
            if let Some(h) = h_opt {
                cx.update(|cx| {
                    let _ = h.update(cx, |v, win, cx| {
                        v.begin_close(win);
                        cx.notify();
                    });
                });
            }
        })
        .detach();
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
            let mut anim_cfg = cfg.animations.clone();
            let mut active_handle: Option<WindowHandle<OsdView>> = None;
            let hide_seq = Arc::new(AtomicU64::new(0));

            if !standby {
                let spec = ShellSurfaceSpec::osd();
                let opts = spec.into_window_options(cx);
                let sample = OsdPayload {
                    kind: "volume".into(),
                    label: "Volume".into(),
                    value_percent: Some(68),
                    detail: None,
                };
                let ac = anim_cfg.clone();
                spawn_window(cx, opts, move |_, cx| cx.new(|_| OsdView::new(sample, ac)));
                cx.activate(true);
            }

            cx.spawn(async move |cx| {
                while let Some(msg) = std::future::poll_fn(|w| rx.poll_recv(w)).await {
                    match msg {
                        BridgeMsg::Connected(snap) => {
                            anim_cfg = snap.config.animations.clone();
                            cx.update(|cx| {
                                set_theme(
                                    cx,
                                    ThemeTokens::from_config(
                                        &snap.config.appearance,
                                        &snap.config.effects,
                                    ),
                                );
                            });
                        }
                        BridgeMsg::Event(IpcEvent::ConfigUpdated { config }) => {
                            anim_cfg = config.animations.clone();
                            cx.update(|cx| {
                                set_theme(
                                    cx,
                                    ThemeTokens::from_config(&config.appearance, &config.effects),
                                );
                            });
                        }
                        BridgeMsg::Event(IpcEvent::OsdTriggered { osd }) => {
                            let my_seq = hide_seq.fetch_add(1, Ordering::SeqCst) + 1;
                            let is_open = active_handle
                                .as_ref()
                                .map(|h| cx.update(|cx| h.update(cx, |_, _, _| {}).is_ok()))
                                .unwrap_or(false);

                            if is_open {
                                if let Some(h) = &active_handle {
                                    let p = osd.clone();
                                    cx.update(|cx| {
                                        let _ = h.update(cx, |v, _, cx| {
                                            v.update_payload(p);
                                            cx.notify();
                                        });
                                    });
                                }
                            } else {
                                let spec = ShellSurfaceSpec::osd();
                                let ac = anim_cfg.clone();
                                let task = cx.update(|cx| {
                                    let opts = spec.into_window_options(cx);
                                    cx.open_window(opts, move |_, cx| {
                                        cx.new(|_| OsdView::new(osd, ac))
                                    })
                                });
                                if let Ok(h) = task.await {
                                    active_handle = Some(h);
                                }
                            }

                            if standby {
                                let h_opt = active_handle;
                                let seq_ref = hide_seq.clone();
                                cx.spawn(async move |cx| {
                                    cx.background_executor()
                                        .timer(Duration::from_millis(1800))
                                        .await;
                                    if seq_ref.load(Ordering::SeqCst) != my_seq {
                                        return;
                                    }
                                    if let Some(h) = h_opt {
                                        cx.update(|cx| {
                                            let _ = h.update(cx, |v, win, cx| {
                                                v.begin_close(win);
                                                cx.notify();
                                            });
                                        });
                                    }
                                })
                                .detach();
                            }
                        }
                        _ => {}
                    }
                }
            })
            .detach();
        });
}
