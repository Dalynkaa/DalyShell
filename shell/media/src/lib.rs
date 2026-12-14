use daly_animation::{FrameClock, SpringParams, SpringState};
use daly_config::{ConfigStore, ThemeMode};
use daly_extensions::PlaybackStatus;
use daly_ipc::{IpcEvent, IpcRequest, ShellSnapshot, ShellSurface};
use daly_theme::{ColorRgba, ThemeTokens};
use daly_wayland::ShellSurfaceSpec;
use daly_widgets::icons::{Icon, IconName};
use daly_widgets::ipc_bridge::{BridgeMsg, CoreIpcBridge};
use daly_widgets::{
    MiniBars, flat_ambient_shadow_themed, flat_header_bg, flat_overlay_hairline_themed,
    flat_surface_bg_themed, hsla, overlay_top_inset, set_theme, slider_ratio_from_x, theme,
};
use gpui::prelude::FluentBuilder;
use gpui::{
    App, AppContext, Context, DispatchPhase, FocusHandle, Focusable, FontWeight,
    InteractiveElement, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, ParentElement,
    QuitMode, Render, StatefulInteractiveElement, Styled, Window, WindowHandle, canvas, div, px,
};
use tracing_subscriber::EnvFilter;

fn format_mmss(secs: f64) -> String {
    let total = secs.max(0.0).floor() as u64;
    format!("{}:{:02}", total / 60, total % 60)
}

struct MediaView {
    focus_handle: FocusHandle,
    snapshot: ShellSnapshot,
    latest_fft: Vec<f32>,
    bridge: CoreIpcBridge,
    standby: bool,
    sheet_spring: SpringState,
    closing: bool,
    clock: FrameClock,
    optimistic_pos: Option<f64>,
}

impl Focusable for MediaView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl MediaView {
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
            latest_fft: vec![0.25, 0.55, 0.80, 0.42, 0.68, 0.34, 0.60, 0.48],
            bridge,
            standby,
            sheet_spring,
            closing: false,
            clock: FrameClock::new(),
            optimistic_pos: None,
        }
    }

    fn cycle_output_sink(&mut self, cx: &mut Context<Self>) {
        let outs = &self.snapshot.system.audio.outputs;
        if outs.len() < 2 {
            return;
        }
        let cur_idx = outs.iter().position(|o| o.is_default).unwrap_or(0);
        let next = &outs[(cur_idx + 1) % outs.len()];
        self.bridge.send(IpcRequest::SetDefaultAudioSink {
            node_id: next.id.clone(),
        });
        cx.notify();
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

    fn invoke_media(&self, action: &str) {
        if let Some(m) = &self.snapshot.primary_media {
            self.bridge.send(IpcRequest::InvokeExtensionAction {
                extension_id: m.source_id.clone(),
                action_id: action.into(),
                payload: None,
            });
        }
    }

    fn on_key_down(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        match ev.keystroke.key.as_str() {
            "escape" => self.begin_close(window, cx),
            "space" => self.invoke_media("play_pause"),
            "right" => self.invoke_media("next"),
            "left" => self.invoke_media("previous"),
            _ => {}
        }
    }
}

impl Render for MediaView {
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
        let hover = t.hover_bg();
        let play_bg = if is_dark {
            ColorRgba::from_rgb8(236, 238, 244)
        } else {
            ColorRgba::from_rgb8(20, 22, 28)
        };
        let play_fg = if is_dark {
            ColorRgba::from_rgb8(18, 20, 26)
        } else {
            ColorRgba::from_rgb8(248, 250, 254)
        };
        let track_bg = if is_dark {
            ColorRgba::new(1.0, 1.0, 1.0, 0.10)
        } else {
            ColorRgba::new(0.0, 0.0, 0.0, 0.09)
        };

        let media = self.snapshot.primary_media.clone();

        div()
            .id("daly-media-backdrop")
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
            .pt(px(overlay_top_inset() + 12.0 + dy))
            .pr(px(12.0))
            .pb(px(16.0))
            .flex()
            .justify_end()
            .items_start()
            .child(
                div()
                    .id("daly-media-root")
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                    .w(px(352.0))
                    .max_w_full()
                    .opacity(p.max(0.01))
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
                            .h(px(38.0))
                            .px(px(14.0))
                            .rounded_t(px(radius))
                            .bg(hsla(flat_header_bg(is_dark)))
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(7.0))
                                    .child(
                                        Icon::new(IconName::Music)
                                            .size(13.0)
                                            .color(t.text.secondary),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(12.0))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(hsla(t.text.secondary))
                                            .child(
                                                media
                                                    .as_ref()
                                                    .map(|m| m.source_name.clone())
                                                    .unwrap_or_else(|| "Now Playing".into()),
                                            ),
                                    ),
                            )
                            .child(MiniBars::new(self.latest_fft.clone())),
                    )
                    // Body
                    .child(match media {
                        Some(m) => {
                            let playing = m.status == PlaybackStatus::Playing;
                            let pos_secs = self.optimistic_pos.unwrap_or(m.position_secs);
                            let dur_secs = m.duration_secs.max(0.0);
                            let ratio = if dur_secs > 0.1 {
                                (pos_secs / dur_secs).clamp(0.0, 1.0) as f32
                            } else {
                                0.0
                            };
                            let cover_bg = m
                                .suggested_accent_hex
                                .as_deref()
                                .and_then(ColorRgba::from_hex)
                                .unwrap_or(t.accent.default);
                            let subtitle_line = m.lyric_line.clone().or(m.album.clone());
                            let up_next = m.queue_next.first().cloned();
                            let active_sink = self
                                .snapshot
                                .system
                                .audio
                                .outputs
                                .iter()
                                .find(|o| o.is_default)
                                .or_else(|| self.snapshot.system.audio.outputs.first())
                                .map(|o| o.name.clone());
                            let sink_count = self.snapshot.system.audio.outputs.len();
                            let ent_scrub = cx.entity().downgrade();
                            div()
                                .p(px(14.0))
                                .flex()
                                .flex_col()
                                .gap(px(12.0))
                                // Cover tile + Track & Artist + Transport
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(12.0))
                                        .child(
                                            div()
                                                .w(px(52.0))
                                                .h(px(52.0))
                                                .rounded(px(10.0))
                                                .bg(hsla(cover_bg.with_alpha(0.24)))
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .flex_shrink_0()
                                                .child(
                                                    Icon::new(IconName::Music)
                                                        .size(22.0)
                                                        .color(cover_bg),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .flex_col()
                                                .gap(px(2.0))
                                                .min_w_0()
                                                .flex_1()
                                                .child(
                                                    div()
                                                        .truncate()
                                                        .text_size(px(14.0))
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .child(m.title),
                                                )
                                                .child(
                                                    div()
                                                        .truncate()
                                                        .text_size(px(12.0))
                                                        .text_color(hsla(t.text.secondary))
                                                        .child(m.artist),
                                                )
                                                .when_some(subtitle_line, |d, line| {
                                                    d.child(
                                                        div()
                                                            .truncate()
                                                            .text_size(px(11.0))
                                                            .text_color(hsla(t.text.muted))
                                                            .child(line),
                                                    )
                                                }),
                                        ),
                                )
                                // Interactive Scrub Progress Bar + timestamps
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .gap(px(4.0))
                                        .child(
                                            div()
                                                .relative()
                                                .w_full()
                                                .h(px(14.0))
                                                .flex()
                                                .items_center()
                                                .cursor_pointer()
                                                .child(
                                                    div()
                                                        .w_full()
                                                        .h(px(4.0))
                                                        .rounded_full()
                                                        .bg(hsla(track_bg))
                                                        .overflow_hidden()
                                                        .child(
                                                            div()
                                                                .h_full()
                                                                .w(gpui::relative(ratio))
                                                                .rounded_full()
                                                                .bg(hsla(play_bg)),
                                                        ),
                                                )
                                                .child(
                                                    canvas(
                                                        |bounds, _, _| bounds,
                                                        move |bounds, _, window, _| {
                                                            let ent = ent_scrub.clone();
                                                            window.on_mouse_event(
                                                                move |ev: &MouseDownEvent,
                                                                      phase,
                                                                      _,
                                                                      cx| {
                                                                    if phase
                                                                        == DispatchPhase::Bubble
                                                                        && ev.button
                                                                            == MouseButton::Left
                                                                        && bounds
                                                                            .contains(&ev.position)
                                                                        && dur_secs > 0.5
                                                                    {
                                                                        let r = slider_ratio_from_x(
                                                                            ev.position.x,
                                                                            bounds,
                                                                        );
                                                                        let target =
                                                                            r as f64 * dur_secs;
                                                                        let _ = ent.update(
                                                                            cx,
                                                                            |v, cx| {
                                                                                v.optimistic_pos =
                                                                                    Some(target);
                                                                                v.bridge.send(
                                                                                    IpcRequest::SeekMedia {
                                                                                        position_secs: target,
                                                                                    },
                                                                                );
                                                                                cx.notify();
                                                                            },
                                                                        );
                                                                    }
                                                                },
                                                            );
                                                        },
                                                    )
                                                    .absolute()
                                                    .inset_0(),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .justify_between()
                                                .font_family(t.font_mono.clone())
                                                .text_size(px(10.5))
                                                .text_color(hsla(t.text.muted))
                                                .child(format_mmss(pos_secs))
                                                .child(format_mmss(dur_secs)),
                                        ),
                                )
                                // Centered flat transport controls
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .gap(px(14.0))
                                        .child(
                                            div()
                                                .id("med-prev")
                                                .w(px(30.0))
                                                .h(px(30.0))
                                                .rounded_full()
                                                .hover(move |s| s.bg(hsla(hover)))
                                                .cursor_pointer()
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(|v, _, _, _| {
                                                        v.invoke_media("previous");
                                                    }),
                                                )
                                                .child(
                                                    Icon::new(IconName::SkipBack)
                                                        .size(15.0)
                                                        .color(t.text.secondary),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .id("med-play")
                                                .w(px(36.0))
                                                .h(px(36.0))
                                                .rounded_full()
                                                .bg(hsla(play_bg))
                                                .cursor_pointer()
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(|v, _, _, _| {
                                                        v.invoke_media("play_pause");
                                                    }),
                                                )
                                                .child(
                                                    Icon::new(if playing {
                                                        IconName::Pause
                                                    } else {
                                                        IconName::Play
                                                    })
                                                    .size(15.5)
                                                    .color(play_fg),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .id("med-next")
                                                .w(px(30.0))
                                                .h(px(30.0))
                                                .rounded_full()
                                                .hover(move |s| s.bg(hsla(hover)))
                                                .cursor_pointer()
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(|v, _, _, _| {
                                                        v.invoke_media("next");
                                                    }),
                                                )
                                                .child(
                                                    Icon::new(IconName::SkipForward)
                                                        .size(15.0)
                                                        .color(t.text.secondary),
                                                ),
                                        ),
                                )
                                // Quiet Footer: Audio Output Switcher + Up Next Queue
                                .when(active_sink.is_some() || up_next.is_some(), |d| {
                                    d.child(
                                        div()
                                            .pt(px(4.0))
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .gap(px(8.0))
                                            .when_some(up_next, |row, next_track| {
                                                row.child(
                                                    div()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .truncate()
                                                        .text_size(px(11.0))
                                                        .text_color(hsla(t.text.muted))
                                                        .child(format!("Next · {next_track}")),
                                                )
                                            })
                                            .when_some(active_sink, |row, sink| {
                                                row.child(
                                                    div()
                                                        .id("med-output-switch")
                                                        .h(px(22.0))
                                                        .px(px(7.0))
                                                        .rounded(px(6.0))
                                                        .bg(hsla(if is_dark {
                                                            ColorRgba::new(1.0, 1.0, 1.0, 0.05)
                                                        } else {
                                                            ColorRgba::new(0.0, 0.0, 0.0, 0.05)
                                                        }))
                                                        .when(sink_count > 1, |b| {
                                                            b.cursor_pointer()
                                                                .hover(move |s| s.bg(hsla(hover)))
                                                                .on_click(cx.listener(
                                                                    |v, _, _, cx| {
                                                                        v.cycle_output_sink(cx);
                                                                    },
                                                                ))
                                                        })
                                                        .flex()
                                                        .items_center()
                                                        .gap(px(5.0))
                                                        .max_w(px(150.0))
                                                        .child(
                                                            Icon::new(IconName::Volume)
                                                                .size(11.5)
                                                                .color(t.text.secondary),
                                                        )
                                                        .child(
                                                            div()
                                                                .truncate()
                                                                .text_size(px(10.5))
                                                                .text_color(hsla(t.text.secondary))
                                                                .child(sink),
                                                        ),
                                                )
                                            }),
                                    )
                                })
                                .into_any_element()
                        }
                        None => div()
                            .p(px(24.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(12.5))
                            .text_color(hsla(t.text.muted))
                            .child("Nothing playing right now")
                            .into_any_element(),
                    }),
            )
    }
}

/// Unified daemon host for `DalyMedia` inside `daly-shell`.
#[derive(Default)]
pub struct MediaHost {
    active_handle: Option<WindowHandle<MediaView>>,
}

impl MediaHost {
    pub fn sync_snapshot(&self, snapshot: &ShellSnapshot, cx: &mut gpui::AsyncApp) {
        if let Some(h) = &self.active_handle {
            let s = snapshot.clone();
            cx.update(|cx| {
                let _ = h.update(cx, |v, _, cx| {
                    v.optimistic_pos = None;
                    v.snapshot = s;
                    cx.notify();
                });
            });
        }
    }

    pub fn push_fft(&self, bands: Vec<f32>, cx: &mut gpui::AsyncApp) {
        if let Some(h) = &self.active_handle {
            cx.update(|cx| {
                let _ = h.update(cx, |v, _, cx| {
                    v.latest_fft = bands;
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
                let opts = ShellSurfaceSpec::media_popover().into_window_options(cx);
                cx.open_window(opts, move |_, cx| {
                    cx.new(|cx| MediaView::new(cx, s, b, true))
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
                let opts = ShellSurfaceSpec::media_popover().into_window_options(cx);
                let s = snapshot.clone();
                let b = bridge.clone();
                Some(cx.open_window(opts, move |_, cx| {
                    cx.new(|cx| MediaView::new(cx, s, b, false))
                }))
            } else {
                None
            };

            cx.spawn(async move |cx| {
                let mut active_handle: Option<WindowHandle<MediaView>> = None;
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
                        BridgeMsg::Event(IpcEvent::FftUpdated { frame }) => {
                            if let Some(h) = &active_handle {
                                cx.update(|cx| {
                                    let _ = h.update(cx, |v, _, cx| {
                                        v.latest_fft = frame.bands;
                                        cx.notify();
                                    });
                                });
                            }
                        }
                        BridgeMsg::Event(IpcEvent::SurfaceToggled {
                            surface: ShellSurface::Media,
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
                                        ShellSurfaceSpec::media_popover().into_window_options(cx);
                                    cx.open_window(opts, move |_, cx| {
                                        cx.new(|cx| MediaView::new(cx, s, b, true))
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
