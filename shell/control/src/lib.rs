use daly_animation::{FrameClock, SpringParams, SpringState};
use daly_config::{ConfigStore, ThemeMode};
use daly_extensions::{ControlElement, PlaybackStatus};
use daly_ipc::{IpcEvent, IpcRequest, ShellSnapshot, ShellSurface};
use daly_system::{
    BluetoothDevice, ServiceAvailability, WifiNetwork, connect_wifi_ssid, launch_command,
    list_bluetooth_devices, scan_wifi_networks, set_audio_volume, set_bluetooth_device_connected,
    set_bluetooth_enabled, set_brightness_percent, set_wifi_enabled,
};
use daly_theme::{ColorRgba, ThemeTokens};
use daly_wayland::ShellSurfaceSpec;
use daly_widgets::icons::{Icon, IconName};
use daly_widgets::ipc_bridge::{BridgeMsg, CoreIpcBridge};
use daly_widgets::{
    MiniBars, SliderDragSession, active_slider_session, clear_slider_drag_session,
    flat_ambient_shadow_themed, flat_header_bg, flat_overlay_hairline_themed,
    flat_surface_bg_themed, hsla, is_slider_dragging, overlay_top_inset, set_slider_drag_session,
    set_theme, slider_ratio_from_x, theme,
};
use gpui::prelude::FluentBuilder;
use gpui::{
    App, AppContext, Bounds, Context, DispatchPhase, FocusHandle, Focusable, FontWeight,
    InteractiveElement, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, ParentElement, Pixels, QuitMode, Render, SharedString,
    StatefulInteractiveElement, Styled, Window, WindowHandle, canvas, div, px,
};
use tracing_subscriber::EnvFilter;

fn format_mmss(secs: f64) -> String {
    let total = secs.max(0.0).floor() as u64;
    let m = total / 60;
    let s = total % 60;
    format!("{m}:{s:02}")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ControlDrawer {
    Wifi,
    Bluetooth,
    AudioMixer,
}

struct ControlView {
    focus_handle: FocusHandle,
    snapshot: ShellSnapshot,
    latest_fft: Vec<f32>,
    bridge: CoreIpcBridge,
    status_note: Option<String>,
    standby: bool,
    active_drawer: Option<ControlDrawer>,
    wifi_networks: Vec<WifiNetwork>,
    bt_devices: Vec<BluetoothDevice>,
    drawer_loading: bool,
    // macOS-grade fluid springs (zero-idle settling)
    sheet_spring: SpringState,
    closing: bool,
    vol_spring: SpringState,
    bri_spring: SpringState,
    clock: FrameClock,
    last_slider_edit: Option<std::time::Instant>,
}

impl Focusable for ControlView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl ControlView {
    fn new(
        cx: &mut Context<Self>,
        snapshot: ShellSnapshot,
        bridge: CoreIpcBridge,
        standby: bool,
    ) -> Self {
        let mut sheet_spring = SpringState::new(0.0, SpringParams::macos_sheet());
        sheet_spring.set_target(1.0);
        let init_vol = if matches!(
            snapshot.system.audio.availability,
            ServiceAvailability::Available
        ) {
            snapshot.system.audio.volume_percent as f32 / 100.0
        } else {
            0.0
        };
        let init_bri = snapshot
            .system
            .brightness
            .percent
            .map(|p| p as f32 / 100.0)
            .unwrap_or(0.0);

        Self {
            focus_handle: cx.focus_handle(),
            snapshot,
            latest_fft: Vec::new(),
            bridge,
            status_note: None,
            standby,
            active_drawer: None,
            wifi_networks: Vec::new(),
            bt_devices: Vec::new(),
            drawer_loading: false,
            sheet_spring,
            closing: false,
            vol_spring: SpringState::new(init_vol, SpringParams::snappy()),
            bri_spring: SpringState::new(init_bri, SpringParams::snappy()),
            clock: FrameClock::new(),
            last_slider_edit: None,
        }
    }

    fn apply_snapshot(&mut self, snap: ShellSnapshot, cx: &App) {
        let protect = is_slider_dragging(cx)
            || self
                .last_slider_edit
                .is_some_and(|t| t.elapsed() < std::time::Duration::from_millis(750));
        if !protect {
            let next_vol = if matches!(
                snap.system.audio.availability,
                ServiceAvailability::Available
            ) {
                snap.system.audio.volume_percent as f32 / 100.0
            } else {
                0.0
            };
            let next_bri = snap
                .system
                .brightness
                .percent
                .map(|p| p as f32 / 100.0)
                .unwrap_or(0.0);
            if (self.vol_spring.target - next_vol).abs() > 0.005 {
                self.vol_spring.set_target(next_vol);
                self.clock.reset();
            }
            if (self.bri_spring.target - next_bri).abs() > 0.005 {
                self.bri_spring.set_target(next_bri);
                self.clock.reset();
            }
        }
        self.snapshot = snap;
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

    fn toggle_drawer(&mut self, drawer: ControlDrawer, cx: &mut Context<Self>) {
        if self.active_drawer == Some(drawer) {
            self.active_drawer = None;
            self.drawer_loading = false;
            cx.notify();
            return;
        }
        self.active_drawer = Some(drawer);
        match drawer {
            ControlDrawer::Wifi => {
                self.drawer_loading = true;
                cx.notify();
                cx.spawn(async move |this, cx| {
                    let nets = cx
                        .background_executor()
                        .spawn(async move { scan_wifi_networks() })
                        .await;
                    let _ = this.update(cx, |v, cx| {
                        v.wifi_networks = nets.unwrap_or_default();
                        v.drawer_loading = false;
                        cx.notify();
                    });
                })
                .detach();
            }
            ControlDrawer::Bluetooth => {
                self.drawer_loading = true;
                cx.notify();
                cx.spawn(async move |this, cx| {
                    let devs = cx
                        .background_executor()
                        .spawn(async move { list_bluetooth_devices() })
                        .await;
                    let _ = this.update(cx, |v, cx| {
                        v.bt_devices = devs.unwrap_or_default();
                        v.drawer_loading = false;
                        cx.notify();
                    });
                })
                .detach();
            }
            ControlDrawer::AudioMixer => {
                self.drawer_loading = false;
                cx.notify();
            }
        }
    }

    fn on_key_down(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if ev.keystroke.key.as_str() == "escape" {
            if self.active_drawer.is_some() {
                self.active_drawer = None;
                cx.notify();
            } else {
                self.begin_close(window, cx);
            }
        }
    }

    /// Strictly flat minimalist toggle tile with optional inline expandable drawer chevron.
    #[allow(clippy::too_many_arguments)]
    fn flat_toggle_tile(
        &self,
        id: &'static str,
        icon: IconName,
        title: &'static str,
        subtitle: String,
        active: bool,
        available: bool,
        drawer: Option<ControlDrawer>,
        is_dark: bool,
        t: &ThemeTokens,
        on_click: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let tile_bg = if active {
            if is_dark {
                ColorRgba::new(1.0, 1.0, 1.0, 0.105)
            } else {
                ColorRgba::new(0.0, 0.0, 0.0, 0.085)
            }
        } else if is_dark {
            ColorRgba::new(1.0, 1.0, 1.0, 0.042)
        } else {
            ColorRgba::new(0.0, 0.0, 0.0, 0.038)
        };
        let tile_hover = if active {
            if is_dark {
                ColorRgba::new(1.0, 1.0, 1.0, 0.135)
            } else {
                ColorRgba::new(0.0, 0.0, 0.0, 0.11)
            }
        } else if is_dark {
            ColorRgba::new(1.0, 1.0, 1.0, 0.072)
        } else {
            ColorRgba::new(0.0, 0.0, 0.0, 0.065)
        };
        let icon_bg = if active {
            if is_dark {
                ColorRgba::from_rgb8(236, 238, 244)
            } else {
                ColorRgba::from_rgb8(20, 22, 28)
            }
        } else if is_dark {
            ColorRgba::new(1.0, 1.0, 1.0, 0.065)
        } else {
            ColorRgba::new(0.0, 0.0, 0.0, 0.055)
        };
        let icon_fg = if active {
            if is_dark {
                ColorRgba::from_rgb8(18, 20, 26)
            } else {
                ColorRgba::from_rgb8(248, 250, 254)
            }
        } else if available {
            t.text.secondary
        } else {
            t.text.muted
        };
        let drawer_open = drawer.is_some() && self.active_drawer == drawer;
        let chevron_hover = t.hover_bg();

        div()
            .id(id)
            .flex_1()
            .min_w_0()
            .h(px(52.0))
            .pl(px(10.0))
            .pr(px(if drawer.is_some() { 6.0 } else { 10.0 }))
            .rounded(px(10.0))
            .bg(hsla(tile_bg))
            .hover(move |s| s.bg(hsla(tile_hover)))
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(
                div()
                    .id((id, 1u64))
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .cursor_pointer()
                    .on_click(cx.listener(move |v, _, win, cx| on_click(v, win, cx)))
                    .flex()
                    .items_center()
                    .gap(px(9.0))
                    .child(
                        div()
                            .w(px(28.0))
                            .h(px(28.0))
                            .rounded(px(8.0))
                            .bg(hsla(icon_bg))
                            .flex()
                            .items_center()
                            .justify_center()
                            .flex_shrink_0()
                            .child(Icon::new(icon).size(14.0).color(icon_fg)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .justify_center()
                            .gap(px(1.5))
                            .min_w_0()
                            .flex_1()
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(12.5))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(hsla(if active || available {
                                        t.text.primary
                                    } else {
                                        t.text.secondary
                                    }))
                                    .child(title),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(11.0))
                                    .text_color(hsla(if active {
                                        t.text.secondary
                                    } else {
                                        t.text.muted
                                    }))
                                    .child(subtitle),
                            ),
                    ),
            )
            .when_some(drawer, |d, dr| {
                d.child(
                    div()
                        .id((id, 2u64))
                        .w(px(22.0))
                        .h(px(30.0))
                        .rounded(px(6.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .flex_shrink_0()
                        .cursor_pointer()
                        .when(drawer_open, |s| s.bg(hsla(chevron_hover)))
                        .hover(move |s| s.bg(hsla(chevron_hover)))
                        .on_click(cx.listener(move |v, _, _, cx| {
                            v.toggle_drawer(dr, cx);
                        }))
                        .child(
                            Icon::new(if drawer_open {
                                IconName::X
                            } else {
                                IconName::ChevronRight
                            })
                            .size(12.0)
                            .color(if drawer_open {
                                t.text.primary
                            } else {
                                t.text.muted
                            }),
                        ),
                )
            })
    }

    /// Tactile full-width macOS/Noctalia capsule slider with spring-animated fill inside the pill.
    #[allow(clippy::too_many_arguments)]
    fn flat_slider_row(
        &self,
        id_prefix: &'static str,
        icon: IconName,
        label: &'static str,
        fill_ratio: f32,
        readout: String,
        available: bool,
        min_pct: u8,
        is_dark: bool,
        t: &ThemeTokens,
        on_select_pct: impl Fn(&mut Self, u8, &mut Context<Self>) + Clone + 'static,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let track_bg = if is_dark {
            ColorRgba::new(1.0, 1.0, 1.0, 0.055)
        } else {
            ColorRgba::new(0.0, 0.0, 0.0, 0.055)
        };
        let fill_bg = if available {
            if is_dark {
                ColorRgba::from_rgb8(232, 234, 240)
            } else {
                ColorRgba::from_rgb8(22, 24, 30)
            }
        } else if is_dark {
            ColorRgba::new(1.0, 1.0, 1.0, 0.12)
        } else {
            ColorRgba::new(0.0, 0.0, 0.0, 0.10)
        };
        let on_fill_fg = if is_dark {
            ColorRgba::from_rgb8(18, 20, 26)
        } else {
            ColorRgba::from_rgb8(248, 250, 254)
        };
        let clamped = if available {
            fill_ratio.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let left_over_fill = available && clamped >= 0.12;
        let label_over_fill = available && clamped >= 0.28;
        let right_over_fill = available && clamped >= 0.86;
        let entity = cx.entity().downgrade();
        let prefix = SharedString::from(id_prefix);
        let snap_pct = move |x: Pixels, bounds: Bounds<Pixels>| -> u8 {
            let ratio = slider_ratio_from_x(x, bounds);
            let span = (100 - min_pct) as f32;
            (min_pct as f32 + ratio * span)
                .round()
                .clamp(min_pct as f32, 100.0) as u8
        };

        div()
            .relative()
            .w_full()
            .h(px(32.0))
            .rounded(px(9.0))
            .bg(hsla(track_bg))
            .overflow_hidden()
            .cursor_pointer()
            // Continuous spring-animated capsule fill
            .child(
                div()
                    .absolute()
                    .left_0()
                    .top_0()
                    .bottom_0()
                    .w(gpui::relative(clamped))
                    .rounded(px(9.0))
                    .bg(hsla(fill_bg)),
            )
            // Overlaid crisp icon, quiet label, and tabular readout
            .child(
                div()
                    .relative()
                    .size_full()
                    .px(px(11.0))
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(Icon::new(icon).size(14.0).color(if left_over_fill {
                                on_fill_fg
                            } else if available {
                                t.text.primary
                            } else {
                                t.text.muted
                            }))
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(hsla(if label_over_fill {
                                        on_fill_fg
                                    } else if available {
                                        t.text.secondary
                                    } else {
                                        t.text.muted
                                    }))
                                    .child(label),
                            ),
                    )
                    .child(
                        div()
                            .font_family(t.font_mono.clone())
                            .text_size(px(11.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(hsla(if right_over_fill {
                                on_fill_fg
                            } else if available {
                                t.text.secondary
                            } else {
                                t.text.muted
                            }))
                            .child(readout),
                    ),
            )
            // Full-capsule continuous mouse drag surface
            .child(
                canvas(
                    |bounds, _, _| bounds,
                    move |bounds, _, window, _| {
                        let id_down = prefix.clone();
                        let cb_down = on_select_pct.clone();
                        let ent_down = entity.clone();
                        window.on_mouse_event(move |ev: &MouseDownEvent, phase, _, cx| {
                            if phase == DispatchPhase::Bubble
                                && ev.button == MouseButton::Left
                                && bounds.contains(&ev.position)
                            {
                                let pct = snap_pct(ev.position.x, bounds);
                                set_slider_drag_session(
                                    cx,
                                    SliderDragSession {
                                        id: id_down.clone(),
                                        bounds,
                                        last_value: pct as f32,
                                    },
                                );
                                let _ = ent_down.update(cx, |v, cx| {
                                    v.last_slider_edit = Some(std::time::Instant::now());
                                    cb_down(v, pct, cx);
                                });
                            }
                        });

                        let id_move = prefix.clone();
                        let cb_move = on_select_pct.clone();
                        let ent_move = entity.clone();
                        window.on_mouse_event(move |ev: &MouseMoveEvent, phase, _, cx| {
                            if phase != DispatchPhase::Capture {
                                return;
                            }
                            if let Some(mut session) = active_slider_session(cx, id_move.as_ref()) {
                                if ev.pressed_button == Some(MouseButton::Left) {
                                    let pct = snap_pct(ev.position.x, session.bounds);
                                    if (pct as f32 - session.last_value).abs() >= 1.0 {
                                        session.last_value = pct as f32;
                                        set_slider_drag_session(cx, session);
                                        let _ = ent_move.update(cx, |v, cx| {
                                            v.last_slider_edit = Some(std::time::Instant::now());
                                            cb_move(v, pct, cx);
                                        });
                                    }
                                } else {
                                    clear_slider_drag_session(cx, id_move.as_ref());
                                }
                            }
                        });

                        let id_up = prefix.clone();
                        window.on_mouse_event(move |ev: &MouseUpEvent, phase, _, cx| {
                            if phase == DispatchPhase::Capture && ev.button == MouseButton::Left {
                                clear_slider_drag_session(cx, id_up.as_ref());
                            }
                        });
                    },
                )
                .absolute()
                .inset_0(),
            )
    }
}

impl Render for ControlView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.focus_handle.is_focused(window) && !self.closing {
            self.focus_handle.focus(window, cx);
        }

        // Advance macOS-grade fluid springs (zero-idle settling -> 0% CPU when resting)
        let dt = self.clock.tick();
        let anim_cfg = &self.snapshot.config.animations;
        let mut animating = false;
        if !self.sheet_spring.is_settled() {
            animating |= self.sheet_spring.step(dt, anim_cfg);
        }
        if !self.vol_spring.is_settled() {
            animating |= self.vol_spring.step(dt, anim_cfg);
        }
        if !self.bri_spring.is_settled() {
            animating |= self.bri_spring.step(dt, anim_cfg);
        }
        if self.closing && self.sheet_spring.value <= 0.03 {
            if self.standby {
                window.remove_window();
            } else {
                cx.quit();
            }
        } else if animating {
            window.request_animation_frame();
        }

        let sheet_p = self.sheet_spring.value.clamp(0.0, 1.0);
        let sheet_slide_y = (1.0 - sheet_p) * 10.0;

        let t = theme(cx);
        let is_dark = t.mode == ThemeMode::Dark;
        let top_inset = overlay_top_inset();
        let sys = &self.snapshot.system;
        let cfg = &self.snapshot.config;

        let header_bg = flat_header_bg(is_dark).with_alpha(t.surface_opacity.clamp(0.6, 1.0));
        let panel_bg = flat_surface_bg_themed(&t);
        let group_bg = if is_dark {
            ColorRgba::new(1.0, 1.0, 1.0, 0.036)
        } else {
            ColorRgba::new(0.0, 0.0, 0.0, 0.032)
        };
        let hover_bg = if is_dark {
            ColorRgba::new(1.0, 1.0, 1.0, 0.07)
        } else {
            ColorRgba::new(0.0, 0.0, 0.0, 0.06)
        };
        let play_btn_bg = if is_dark {
            ColorRgba::from_rgb8(236, 238, 244)
        } else {
            ColorRgba::from_rgb8(20, 22, 28)
        };
        let play_btn_fg = if is_dark {
            ColorRgba::from_rgb8(18, 20, 26)
        } else {
            ColorRgba::from_rgb8(248, 250, 254)
        };
        let progress_track_bg = if is_dark {
            ColorRgba::new(1.0, 1.0, 1.0, 0.09)
        } else {
            ColorRgba::new(0.0, 0.0, 0.0, 0.08)
        };

        let wifi_avail = matches!(sys.network.availability, ServiceAvailability::Available);
        let wifi_sub = match &sys.network.availability {
            ServiceAvailability::Available => {
                sys.network.connected_ssid.clone().unwrap_or_else(|| {
                    if sys.network.wifi_enabled {
                        "On"
                    } else {
                        "Off"
                    }
                    .into()
                })
            }
            ServiceAvailability::Unavailable { .. } => "Unavailable".into(),
            ServiceAvailability::UnsupportedPlatform => "Linux Only".into(),
        };
        let bt_avail = matches!(sys.bluetooth.availability, ServiceAvailability::Available);
        let bt_sub = match &sys.bluetooth.availability {
            ServiceAvailability::Available => {
                if sys.bluetooth.powered { "On" } else { "Off" }.into()
            }
            ServiceAvailability::Unavailable { .. } => "Unavailable".into(),
            ServiceAvailability::UnsupportedPlatform => "Linux Only".into(),
        };
        let dnd_active = cfg.notifications.do_not_disturb;
        let nl_active = cfg.display.night_light_enabled;

        let vol_avail = matches!(sys.audio.availability, ServiceAvailability::Available);
        let vol_readout = if vol_avail {
            format!("{}%", sys.audio.volume_percent)
        } else {
            "—".into()
        };
        let bri_avail = sys.brightness.percent.is_some();
        let bri_readout = sys
            .brightness
            .percent
            .map(|p| format!("{p}%"))
            .unwrap_or_else(|| "—".into());

        // Deduplicate extension cards belonging to the active primary media player
        let primary_media_ext_id = self
            .snapshot
            .primary_media
            .as_ref()
            .map(|m| m.source_id.as_str());
        let extra_cards: Vec<_> = self
            .snapshot
            .control_cards
            .iter()
            .filter(|c| primary_media_ext_id != Some(c.extension_id.as_str()))
            .cloned()
            .collect();

        div()
            .id("daly-control-outer")
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::on_key_down))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|v, _, win, cx| {
                    if !is_slider_dragging(cx) {
                        v.begin_close(win, cx);
                    }
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|v, _, win, cx| v.begin_close(win, cx)),
            )
            .size_full()
            .pr(px(12.0))
            .pt(px(2.0 + top_inset + (10.0 - sheet_slide_y)))
            .pb(px(26.0))
            .flex()
            .justify_end()
            .items_start()
            .child(
                div()
                    .id("daly-control-root")
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
                    .w(px(364.0))
                    .max_w_full()
                    .opacity(sheet_p.max(0.01))
                    .rounded(px(t.radii.lg.min(14.0)))
                    .bg(hsla(panel_bg))
                    .border_1()
                    .border_color(hsla(flat_overlay_hairline_themed(&t)))
                    .shadow(flat_ambient_shadow_themed(&t))
                    .font_family(t.font_ui.clone())
                    .text_color(hsla(t.text.primary))
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    // 1. Compact Quiet Flat Tonal Header
                    .child(
                        div()
                            .w_full()
                            .h(px(40.0))
                            .px(px(14.0))
                            .rounded_t(px(t.radii.lg.min(14.0)))
                            .bg(hsla(header_bg))
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(10.0))
                                    .child(
                                        div()
                                            .text_size(px(12.5))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(hsla(t.text.primary))
                                            .child("Control Center"),
                                    )
                                    .when_some(sys.battery.percent, |d, pct| {
                                        d.child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(px(4.0))
                                                .child(Icon::new(IconName::Battery).size(12.5).color(
                                                    if sys.battery.charging {
                                                        t.status.success
                                                    } else {
                                                        t.text.muted
                                                    },
                                                ))
                                                .child(
                                                    div()
                                                        .font_family(t.font_mono.clone())
                                                        .text_size(px(11.0))
                                                        .text_color(hsla(t.text.secondary))
                                                        .child(format!("{pct}%")),
                                                ),
                                        )
                                    }),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(4.0))
                                    .child(
                                        div()
                                            .id("ctrl-open-settings")
                                            .w(px(26.0))
                                            .h(px(26.0))
                                            .rounded(px(6.0))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .cursor_pointer()
                                            .hover(move |s| s.bg(hsla(hover_bg)))
                                            .on_click(cx.listener(|v, _, win, cx| {
                                                let _ = launch_command("daly-settings");
                                                v.begin_close(win, cx);
                                            }))
                                            .child(
                                                Icon::new(IconName::Settings)
                                                    .size(13.5)
                                                    .color(t.text.secondary),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id("ctrl-open-power")
                                            .w(px(26.0))
                                            .h(px(26.0))
                                            .rounded(px(6.0))
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .cursor_pointer()
                                            .hover(move |s| s.bg(hsla(hover_bg)))
                                            .on_click(cx.listener(|v, _, win, cx| {
                                                v.bridge.send(IpcRequest::ToggleSurface {
                                                    surface: ShellSurface::Power,
                                                });
                                                v.begin_close(win, cx);
                                            }))
                                            .child(
                                                Icon::new(IconName::Power)
                                                    .size(13.5)
                                                    .color(t.text.secondary),
                                            ),
                                    ),
                            ),
                    )
                    // 2. Main Flat Content Stack (negative space only — scrollable for expanded drawers)
                    .child(
                        div()
                            .id("control-scroll-body")
                            .w_full()
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .p(px(14.0))
                            .flex()
                            .flex_col()
                            .gap(px(10.0))
                            // 2×2 Flat Quick Toggles
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .flex()
                                    .flex_col()
                                    .gap(px(8.0))
                                    .child(
                                        div()
                                            .flex()
                                            .gap(px(8.0))
                                            .child(self.flat_toggle_tile(
                                                "tile-wifi",
                                                IconName::Wifi,
                                                "Wi-Fi",
                                                wifi_sub,
                                                sys.network.wifi_enabled,
                                                wifi_avail,
                                                Some(ControlDrawer::Wifi),
                                                is_dark,
                                                &t,
                                                |v, _, cx| {
                                                    if let Err(e) = set_wifi_enabled(
                                                        !v.snapshot.system.network.wifi_enabled,
                                                    ) {
                                                        v.status_note = Some(e);
                                                        cx.notify();
                                                    }
                                                },
                                                cx,
                                            ))
                                            .child(self.flat_toggle_tile(
                                                "tile-bt",
                                                IconName::Bluetooth,
                                                "Bluetooth",
                                                bt_sub,
                                                sys.bluetooth.powered,
                                                bt_avail,
                                                Some(ControlDrawer::Bluetooth),
                                                is_dark,
                                                &t,
                                                |v, _, cx| {
                                                    if let Err(e) = set_bluetooth_enabled(
                                                        !v.snapshot.system.bluetooth.powered,
                                                    ) {
                                                        v.status_note = Some(e);
                                                        cx.notify();
                                                    }
                                                },
                                                cx,
                                            )),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .gap(px(8.0))
                                            .child(self.flat_toggle_tile(
                                                "tile-dnd",
                                                IconName::Bell,
                                                "Do Not Disturb",
                                                if dnd_active {
                                                    "Silenced".into()
                                                } else {
                                                    "Off".into()
                                                },
                                                dnd_active,
                                                true,
                                                None,
                                                is_dark,
                                                &t,
                                                |v, _, cx| {
                                                    let mut next = v.snapshot.config.clone();
                                                    next.notifications.do_not_disturb =
                                                        !next.notifications.do_not_disturb;
                                                    v.snapshot.config = next.clone();
                                                    v.bridge.send(IpcRequest::UpdateConfig {
                                                        config: Box::new(next),
                                                    });
                                                    cx.notify();
                                                },
                                                cx,
                                            ))
                                            .child(self.flat_toggle_tile(
                                                "tile-nl",
                                                IconName::Moon,
                                                "Night Light",
                                                if nl_active {
                                                    format!(
                                                        "{}K",
                                                        cfg.display.night_light_temp_kelvin
                                                    )
                                                } else {
                                                    "Off".into()
                                                },
                                                nl_active,
                                                true,
                                                None,
                                                is_dark,
                                                &t,
                                                |v, _, cx| {
                                                    let mut next = v.snapshot.config.clone();
                                                    next.display.night_light_enabled =
                                                        !next.display.night_light_enabled;
                                                    v.snapshot.config = next.clone();
                                                    v.bridge.send(IpcRequest::UpdateConfig {
                                                        config: Box::new(next),
                                                    });
                                                    cx.notify();
                                                },
                                                cx,
                                            )),
                                    ),
                            )
                            // Compact 4-pill Pro Mode Strip: Game · Awake · VPN · Power Profile
                            .child({
                                let game_on = cfg.performance.game_mode;
                                let awake_on = cfg.performance.caffeine_enabled;
                                let vpn_on = sys.vpn.active;
                                let vpn_target = sys
                                    .vpn
                                    .active_name
                                    .clone()
                                    .or_else(|| sys.vpn.available_connections.first().cloned());
                                let prof_raw = sys
                                    .power_profile
                                    .as_deref()
                                    .filter(|s| !s.is_empty())
                                    .unwrap_or(cfg.performance.power_profile.as_str());
                                let (prof_label, prof_next, prof_active) = match prof_raw {
                                    "performance" => ("Perf", "power-saver", true),
                                    "power-saver" => ("Quiet", "balanced", true),
                                    _ => ("Bal", "performance", false),
                                };
                                let pill_bg = |on: bool| {
                                    if on {
                                        t.accent.default.with_alpha(if is_dark { 0.22 } else { 0.18 })
                                    } else if is_dark {
                                        ColorRgba::new(1.0, 1.0, 1.0, 0.042)
                                    } else {
                                        ColorRgba::new(0.0, 0.0, 0.0, 0.038)
                                    }
                                };
                                let pill_fg = |on: bool| {
                                    if on { t.text.primary } else { t.text.secondary }
                                };
                                let pill_ico = |on: bool| {
                                    if on { t.accent.default } else { t.text.muted }
                                };

                                div()
                                    .flex_shrink_0()
                                    .w_full()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .id("ctrl-pill-game")
                                            .flex_1()
                                            .h(px(30.0))
                                            .rounded(px(8.0))
                                            .bg(hsla(pill_bg(game_on)))
                                            .hover(move |s| s.bg(hsla(hover_bg)))
                                            .cursor_pointer()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .gap(px(5.0))
                                            .on_click(cx.listener(move |v, _, _, cx| {
                                                let next = !v.snapshot.config.performance.game_mode;
                                                v.snapshot.config.performance.game_mode = next;
                                                v.bridge.send(IpcRequest::SetGameMode {
                                                    enabled: next,
                                                });
                                                cx.notify();
                                            }))
                                            .child(
                                                Icon::new(IconName::Gamepad)
                                                    .size(12.5)
                                                    .color(pill_ico(game_on)),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(11.0))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(hsla(pill_fg(game_on)))
                                                    .child("Game"),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id("ctrl-pill-awake")
                                            .flex_1()
                                            .h(px(30.0))
                                            .rounded(px(8.0))
                                            .bg(hsla(pill_bg(awake_on)))
                                            .hover(move |s| s.bg(hsla(hover_bg)))
                                            .cursor_pointer()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .gap(px(5.0))
                                            .on_click(cx.listener(move |v, _, _, cx| {
                                                let next =
                                                    !v.snapshot.config.performance.caffeine_enabled;
                                                v.snapshot.config.performance.caffeine_enabled =
                                                    next;
                                                v.bridge.send(IpcRequest::SetCaffeine {
                                                    enabled: next,
                                                });
                                                cx.notify();
                                            }))
                                            .child(
                                                Icon::new(IconName::Coffee)
                                                    .size(12.5)
                                                    .color(pill_ico(awake_on)),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(11.0))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(hsla(pill_fg(awake_on)))
                                                    .child("Awake"),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id("ctrl-pill-vpn")
                                            .flex_1()
                                            .h(px(30.0))
                                            .rounded(px(8.0))
                                            .bg(hsla(pill_bg(vpn_on)))
                                            .hover(move |s| s.bg(hsla(hover_bg)))
                                            .cursor_pointer()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .gap(px(5.0))
                                            .on_click(cx.listener(move |v, _, _, cx| {
                                                v.bridge.send(IpcRequest::ToggleVpn {
                                                    name: vpn_target.clone(),
                                                    enable: !vpn_on,
                                                });
                                                cx.notify();
                                            }))
                                            .child(
                                                Icon::new(IconName::Shield)
                                                    .size(12.5)
                                                    .color(pill_ico(vpn_on)),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(11.0))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(hsla(pill_fg(vpn_on)))
                                                    .child("VPN"),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id("ctrl-pill-profile")
                                            .flex_1()
                                            .h(px(30.0))
                                            .rounded(px(8.0))
                                            .bg(hsla(pill_bg(prof_active)))
                                            .hover(move |s| s.bg(hsla(hover_bg)))
                                            .cursor_pointer()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .gap(px(5.0))
                                            .on_click(cx.listener(move |v, _, _, cx| {
                                                v.snapshot.config.performance.power_profile =
                                                    prof_next.into();
                                                v.bridge.send(IpcRequest::SetPowerProfile {
                                                    profile: prof_next.into(),
                                                });
                                                cx.notify();
                                            }))
                                            .child(
                                                Icon::new(IconName::Gauge)
                                                    .size(12.5)
                                                    .color(pill_ico(prof_active)),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(11.0))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(hsla(pill_fg(prof_active)))
                                                    .child(prof_label),
                                            ),
                                    )
                            })
                            // Inline Expandable Wi-Fi or Bluetooth Drawer
                            .when_some(
                                match self.active_drawer {
                                    Some(ControlDrawer::Wifi) => Some(ControlDrawer::Wifi),
                                    Some(ControlDrawer::Bluetooth) => Some(ControlDrawer::Bluetooth),
                                    _ => None,
                                },
                                |d, drawer| {
                                    let is_wifi = drawer == ControlDrawer::Wifi;
                                    let mut box_el = div()
                                        .flex_shrink_0()
                                        .w_full()
                                        .rounded(px(10.0))
                                        .bg(hsla(group_bg))
                                        .p(px(10.0))
                                        .flex()
                                        .flex_col()
                                        .gap(px(4.0))
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .justify_between()
                                                .pb(px(3.0))
                                                .child(
                                                    div()
                                                        .text_size(px(11.0))
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .text_color(hsla(t.text.secondary))
                                                        .child(if is_wifi {
                                                            "Wi-Fi Networks"
                                                        } else {
                                                            "Bluetooth Devices"
                                                        }),
                                                )
                                                .child(
                                                    div()
                                                        .text_size(px(10.5))
                                                        .text_color(hsla(t.text.muted))
                                                        .child(if self.drawer_loading {
                                                            "Scanning…"
                                                        } else {
                                                            "Click to connect"
                                                        }),
                                                ),
                                        );

                                    if is_wifi {
                                        if self.wifi_networks.is_empty() && !self.drawer_loading {
                                            box_el = box_el.child(
                                                div()
                                                    .py(px(6.0))
                                                    .text_size(px(11.5))
                                                    .text_color(hsla(t.text.muted))
                                                    .child("No nearby Wi-Fi networks detected"),
                                            );
                                        } else {
                                            for (idx, net) in
                                                self.wifi_networks.iter().take(5).enumerate()
                                            {
                                                let ssid = net.ssid.clone();
                                                let active = net.in_use;
                                                let sig = net.signal;
                                                box_el = box_el.child(
                                                    div()
                                                        .id(("ctrl-wifi-net", idx as u64))
                                                        .w_full()
                                                        .h(px(28.0))
                                                        .px(px(8.0))
                                                        .rounded(px(6.0))
                                                        .flex()
                                                        .items_center()
                                                        .justify_between()
                                                        .cursor_pointer()
                                                        .hover(move |s| s.bg(hsla(hover_bg)))
                                                        .on_click(cx.listener(
                                                            move |v, _, _, cx| {
                                                                let s = ssid.clone();
                                                                let _ = connect_wifi_ssid(&s);
                                                                v.active_drawer = None;
                                                                cx.notify();
                                                            },
                                                        ))
                                                        .child(
                                                            div()
                                                                .flex()
                                                                .items_center()
                                                                .gap(px(6.0))
                                                                .min_w_0()
                                                                .child(
                                                                    Icon::new(if active {
                                                                        IconName::Check
                                                                    } else {
                                                                        IconName::Wifi
                                                                    })
                                                                    .size(12.0)
                                                                    .color(if active {
                                                                        t.accent.default
                                                                    } else {
                                                                        t.text.muted
                                                                    }),
                                                                )
                                                                .child(
                                                                    div()
                                                                        .truncate()
                                                                        .text_size(px(11.5))
                                                                        .text_color(hsla(
                                                                            if active {
                                                                                t.text.primary
                                                                            } else {
                                                                                t.text.secondary
                                                                            },
                                                                        ))
                                                                        .child(net.ssid.clone()),
                                                                ),
                                                        )
                                                        .child(
                                                            div()
                                                                .font_family(t.font_mono.clone())
                                                                .text_size(px(10.5))
                                                                .text_color(hsla(t.text.muted))
                                                                .child(format!("{sig}%")),
                                                        ),
                                                );
                                            }
                                        }
                                    } else if self.bt_devices.is_empty() && !self.drawer_loading {
                                        box_el = box_el.child(
                                            div()
                                                .py(px(6.0))
                                                .text_size(px(11.5))
                                                .text_color(hsla(t.text.muted))
                                                .child("No paired Bluetooth devices"),
                                        );
                                    } else {
                                        for (idx, dev) in self.bt_devices.iter().take(5).enumerate()
                                        {
                                            let mac = dev.mac.clone();
                                            let conn = dev.connected;
                                            box_el = box_el.child(
                                                div()
                                                    .id(("ctrl-bt-dev", idx as u64))
                                                    .w_full()
                                                    .h(px(28.0))
                                                    .px(px(8.0))
                                                    .rounded(px(6.0))
                                                    .flex()
                                                    .items_center()
                                                    .justify_between()
                                                    .cursor_pointer()
                                                    .hover(move |s| s.bg(hsla(hover_bg)))
                                                    .on_click(cx.listener(move |v, _, _, cx| {
                                                        let _ = set_bluetooth_device_connected(
                                                            &mac, !conn,
                                                        );
                                                        v.active_drawer = None;
                                                        cx.notify();
                                                    }))
                                                    .child(
                                                        div()
                                                            .flex()
                                                            .items_center()
                                                            .gap(px(6.0))
                                                            .min_w_0()
                                                            .child(
                                                                Icon::new(IconName::Bluetooth)
                                                                    .size(12.0)
                                                                    .color(if conn {
                                                                        t.accent.default
                                                                    } else {
                                                                        t.text.muted
                                                                    }),
                                                            )
                                                            .child(
                                                                div()
                                                                    .truncate()
                                                                    .text_size(px(11.5))
                                                                    .text_color(hsla(if conn {
                                                                        t.text.primary
                                                                    } else {
                                                                        t.text.secondary
                                                                    }))
                                                                    .child(dev.name.clone()),
                                                            ),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_size(px(10.5))
                                                            .text_color(hsla(if conn {
                                                                t.accent.default
                                                            } else {
                                                                t.text.muted
                                                            }))
                                                            .child(if conn {
                                                                "Connected"
                                                            } else {
                                                                "Connect"
                                                            }),
                                                    ),
                                            );
                                        }
                                    }
                                    d.child(box_el)
                                },
                            )
                            // Full-width Tactile Capsule Sliders (+ expandable PipeWire Audio Mixer)
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .w_full()
                                    .flex()
                                    .flex_col()
                                    .gap(px(7.0))
                                    .child(
                                        div()
                                            .w_full()
                                            .flex()
                                            .items_center()
                                            .gap(px(6.0))
                                            .child(
                                                div().flex_1().min_w_0().child(
                                                    self.flat_slider_row(
                                                        "ctrl-vol",
                                                        IconName::Volume,
                                                        "Sound",
                                                        self.vol_spring.value,
                                                        vol_readout,
                                                        vol_avail,
                                                        0,
                                                        is_dark,
                                                        &t,
                                                        |v, pct, cx| {
                                                            v.vol_spring
                                                                .set_target(pct as f32 / 100.0);
                                                            v.clock.reset();
                                                            if let Err(e) = set_audio_volume(pct) {
                                                                v.status_note = Some(e);
                                                            }
                                                            cx.notify();
                                                        },
                                                        cx,
                                                    ),
                                                ),
                                            )
                                            .child(
                                                div()
                                                    .id("ctrl-audio-mixer-btn")
                                                    .w(px(32.0))
                                                    .h(px(32.0))
                                                    .rounded(px(9.0))
                                                    .bg(hsla(
                                                        if self.active_drawer
                                                            == Some(ControlDrawer::AudioMixer)
                                                        {
                                                            t.accent.default.with_alpha(0.22)
                                                        } else if is_dark {
                                                            ColorRgba::new(1.0, 1.0, 1.0, 0.055)
                                                        } else {
                                                            ColorRgba::new(0.0, 0.0, 0.0, 0.055)
                                                        },
                                                    ))
                                                    .hover(move |s| s.bg(hsla(hover_bg)))
                                                    .cursor_pointer()
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .flex_shrink_0()
                                                    .on_click(cx.listener(|v, _, _, cx| {
                                                        v.toggle_drawer(
                                                            ControlDrawer::AudioMixer,
                                                            cx,
                                                        );
                                                    }))
                                                    .child(
                                                        Icon::new(IconName::Sliders)
                                                            .size(13.5)
                                                            .color(
                                                                if self.active_drawer
                                                                    == Some(
                                                                        ControlDrawer::AudioMixer,
                                                                    )
                                                                {
                                                                    t.accent.default
                                                                } else {
                                                                    t.text.secondary
                                                                },
                                                            ),
                                                    ),
                                            ),
                                    )
                                    .when(
                                        self.active_drawer == Some(ControlDrawer::AudioMixer),
                                        |d| {
                                            let mut mixer = div()
                                                .w_full()
                                                .rounded(px(10.0))
                                                .bg(hsla(group_bg))
                                                .p(px(10.0))
                                                .flex()
                                                .flex_col()
                                                .gap(px(8.0));

                                            // Output devices list
                                            if !sys.audio.outputs.is_empty() {
                                                let mut dev_col =
                                                    div().flex().flex_col().gap(px(3.0)).child(
                                                        div()
                                                            .text_size(px(10.5))
                                                            .font_weight(FontWeight::MEDIUM)
                                                            .text_color(hsla(t.text.muted))
                                                            .child("Output Device"),
                                                    );
                                                for (idx, out) in
                                                    sys.audio.outputs.iter().take(4).enumerate()
                                                {
                                                    let nid = out.id.clone();
                                                    let is_def = out.is_default;
                                                    dev_col = dev_col.child(
                                                        div()
                                                            .id(("mixer-sink", idx as u64))
                                                            .w_full()
                                                            .h(px(26.0))
                                                            .px(px(8.0))
                                                            .rounded(px(6.0))
                                                            .flex()
                                                            .items_center()
                                                            .justify_between()
                                                            .cursor_pointer()
                                                            .hover(move |s| s.bg(hsla(hover_bg)))
                                                            .on_click(cx.listener(
                                                                move |v, _, _, cx| {
                                                                    v.bridge.send(
                                                                        IpcRequest::SetDefaultAudioSink {
                                                                            node_id: nid.clone(),
                                                                        },
                                                                    );
                                                                    cx.notify();
                                                                },
                                                            ))
                                                            .child(
                                                                div()
                                                                    .truncate()
                                                                    .text_size(px(11.5))
                                                                    .text_color(hsla(if is_def {
                                                                        t.text.primary
                                                                    } else {
                                                                        t.text.secondary
                                                                    }))
                                                                    .child(out.name.clone()),
                                                            )
                                                            .when(is_def, |r| {
                                                                r.child(
                                                                    Icon::new(IconName::Check)
                                                                        .size(12.0)
                                                                        .color(t.accent.default),
                                                                )
                                                            }),
                                                    );
                                                }
                                                mixer = mixer.child(dev_col);
                                            }

                                            // Per-app volume mixer streams
                                            let mut apps_col =
                                                div().flex().flex_col().gap(px(5.0)).child(
                                                    div()
                                                        .text_size(px(10.5))
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .text_color(hsla(t.text.muted))
                                                        .child("App Volumes"),
                                                );
                                            if sys.app_audio_streams.is_empty() {
                                                apps_col = apps_col.child(
                                                    div()
                                                        .text_size(px(11.0))
                                                        .text_color(hsla(t.text.muted))
                                                        .child("No active application streams"),
                                                );
                                            } else {
                                                for stream in sys.app_audio_streams.iter().take(4) {
                                                    let sid = stream.id;
                                                    let cur_pct = stream.volume_percent;
                                                    let down_pct = cur_pct.saturating_sub(10);
                                                    let up_pct = (cur_pct + 10).min(100);
                                                    apps_col = apps_col.child(
                                                        div()
                                                            .flex()
                                                            .items_center()
                                                            .justify_between()
                                                            .gap(px(8.0))
                                                            .child(
                                                                div()
                                                                    .flex_1()
                                                                    .min_w_0()
                                                                    .truncate()
                                                                    .text_size(px(11.5))
                                                                    .text_color(hsla(
                                                                        t.text.secondary,
                                                                    ))
                                                                    .child(stream.app_name.clone()),
                                                            )
                                                            .child(
                                                                div()
                                                                    .flex()
                                                                    .items_center()
                                                                    .gap(px(4.0))
                                                                    .child(
                                                                        div()
                                                                            .id((
                                                                                "app-vol-dn",
                                                                                sid as u64,
                                                                            ))
                                                                            .w(px(20.0))
                                                                            .h(px(20.0))
                                                                            .rounded(px(5.0))
                                                                            .bg(hsla(hover_bg))
                                                                            .cursor_pointer()
                                                                            .flex()
                                                                            .items_center()
                                                                            .justify_center()
                                                                            .text_size(px(11.5))
                                                                            .on_click(cx.listener(
                                                                                move |v, _, _, cx| {
                                                                                    v.bridge.send(
                                                                                        IpcRequest::SetAppStreamVolume {
                                                                                            stream_id: sid,
                                                                                            volume_percent: down_pct,
                                                                                        },
                                                                                    );
                                                                                    cx.notify();
                                                                                },
                                                                            ))
                                                                            .child("−"),
                                                                    )
                                                                    .child(
                                                                        div()
                                                                            .w(px(34.0))
                                                                            .text_center()
                                                                            .font_family(
                                                                                t.font_mono.clone(),
                                                                            )
                                                                            .text_size(px(10.5))
                                                                            .text_color(hsla(
                                                                                t.text.primary,
                                                                            ))
                                                                            .child(format!(
                                                                                "{cur_pct}%"
                                                                            )),
                                                                    )
                                                                    .child(
                                                                        div()
                                                                            .id((
                                                                                "app-vol-up",
                                                                                sid as u64,
                                                                            ))
                                                                            .w(px(20.0))
                                                                            .h(px(20.0))
                                                                            .rounded(px(5.0))
                                                                            .bg(hsla(hover_bg))
                                                                            .cursor_pointer()
                                                                            .flex()
                                                                            .items_center()
                                                                            .justify_center()
                                                                            .text_size(px(11.5))
                                                                            .on_click(cx.listener(
                                                                                move |v, _, _, cx| {
                                                                                    v.bridge.send(
                                                                                        IpcRequest::SetAppStreamVolume {
                                                                                            stream_id: sid,
                                                                                            volume_percent: up_pct,
                                                                                        },
                                                                                    );
                                                                                    cx.notify();
                                                                                },
                                                                            ))
                                                                            .child("+"),
                                                                    ),
                                                            ),
                                                    );
                                                }
                                            }
                                            mixer = mixer.child(apps_col);
                                            d.child(mixer)
                                        },
                                    )
                                    .child(self.flat_slider_row(
                                        "ctrl-bri",
                                        IconName::Brightness,
                                        "Display",
                                        self.bri_spring.value,
                                        bri_readout,
                                        bri_avail,
                                        5,
                                        is_dark,
                                        &t,
                                        |v, pct, cx| {
                                            v.bri_spring.set_target(pct as f32 / 100.0);
                                            v.clock.reset();
                                            if let Err(e) = set_brightness_percent(pct) {
                                                v.status_note = Some(e);
                                            }
                                            cx.notify();
                                        },
                                        cx,
                                    )),
                            )
                            // Unified Flat Media Card (DalyWave / MPRIS)
                            .when_some(self.snapshot.primary_media.clone(), |d, media| {
                                let ratio = if media.duration_secs > 0.0 {
                                    (media.position_secs / media.duration_secs).clamp(0.0, 1.0)
                                        as f32
                                } else {
                                    0.0
                                };
                                let is_playing = media.status == PlaybackStatus::Playing;
                                let sid = media.source_id.clone();
                                let sid_prev = sid.clone();
                                let sid_next = sid.clone();
                                let up_next = media.queue_next.first().cloned();
                                let meta_line = media
                                    .lyric_line
                                    .clone()
                                    .or_else(|| up_next.map(|n| format!("Up next · {n}")));

                                d.child(
                                    div()
                                        .w_full()
                                        .rounded(px(10.0))
                                        .bg(hsla(group_bg))
                                        .p(px(12.0))
                                        .flex()
                                        .flex_col()
                                        .gap(px(10.0))
                                        // Top row: flat icon tile + track/artist + inline transport
                                        .child(
                                            div()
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
                                                        .child(
                                                            div()
                                                                .w(px(36.0))
                                                                .h(px(36.0))
                                                                .rounded(px(8.0))
                                                                .bg(hsla(if is_dark {
                                                                    ColorRgba::new(
                                                                        1.0, 1.0, 1.0, 0.07,
                                                                    )
                                                                } else {
                                                                    ColorRgba::new(
                                                                        0.0, 0.0, 0.0, 0.06,
                                                                    )
                                                                }))
                                                                .flex()
                                                                .items_center()
                                                                .justify_center()
                                                                .flex_shrink_0()
                                                                .child(
                                                                    Icon::new(IconName::Music)
                                                                        .size(16.0)
                                                                        .color(t.text.primary),
                                                                ),
                                                        )
                                                        .child(
                                                            div()
                                                                .flex_1()
                                                                .min_w_0()
                                                                .flex()
                                                                .flex_col()
                                                                .gap(px(1.5))
                                                                .child(
                                                                    div()
                                                                        .truncate()
                                                                        .text_size(px(13.0))
                                                                        .font_weight(
                                                                            FontWeight::MEDIUM,
                                                                        )
                                                                        .text_color(hsla(
                                                                            t.text.primary,
                                                                        ))
                                                                        .child(media.title),
                                                                )
                                                                .child(
                                                                    div()
                                                                        .truncate()
                                                                        .text_size(px(11.5))
                                                                        .text_color(hsla(
                                                                            t.text.secondary,
                                                                        ))
                                                                        .child(media.artist),
                                                                ),
                                                        ),
                                                )
                                                .child(
                                                    div()
                                                        .flex()
                                                        .items_center()
                                                        .gap(px(2.0))
                                                        .flex_shrink_0()
                                                        .child(
                                                            div()
                                                                .id("med-prev")
                                                                .w(px(26.0))
                                                                .h(px(26.0))
                                                                .rounded(px(6.0))
                                                                .flex()
                                                                .items_center()
                                                                .justify_center()
                                                                .cursor_pointer()
                                                                .hover(move |s| {
                                                                    s.bg(hsla(hover_bg))
                                                                })
                                                                .on_click(cx.listener(
                                                                    move |v, _, _, _| {
                                                                        v.bridge.send(
                                                                            IpcRequest::InvokeExtensionAction {
                                                                                extension_id: sid_prev.clone(),
                                                                                action_id: "previous".into(),
                                                                                payload: None,
                                                                            },
                                                                        );
                                                                    },
                                                                ))
                                                                .child(
                                                                    Icon::new(IconName::SkipBack)
                                                                        .size(13.0)
                                                                        .color(t.text.secondary),
                                                                ),
                                                        )
                                                        .child(
                                                            div()
                                                                .id("med-pp")
                                                                .w(px(30.0))
                                                                .h(px(30.0))
                                                                .rounded_full()
                                                                .bg(hsla(play_btn_bg))
                                                                .flex()
                                                                .items_center()
                                                                .justify_center()
                                                                .cursor_pointer()
                                                                .on_click(cx.listener(
                                                                    move |v, _, _, _| {
                                                                        v.bridge.send(
                                                                            IpcRequest::InvokeExtensionAction {
                                                                                extension_id: sid.clone(),
                                                                                action_id: "play_pause".into(),
                                                                                payload: None,
                                                                            },
                                                                        );
                                                                    },
                                                                ))
                                                                .child(
                                                                    Icon::new(if is_playing {
                                                                        IconName::Pause
                                                                    } else {
                                                                        IconName::Play
                                                                    })
                                                                    .size(13.0)
                                                                    .color(play_btn_fg),
                                                                ),
                                                        )
                                                        .child(
                                                            div()
                                                                .id("med-next")
                                                                .w(px(26.0))
                                                                .h(px(26.0))
                                                                .rounded(px(6.0))
                                                                .flex()
                                                                .items_center()
                                                                .justify_center()
                                                                .cursor_pointer()
                                                                .hover(move |s| {
                                                                    s.bg(hsla(hover_bg))
                                                                })
                                                                .on_click(cx.listener(
                                                                    move |v, _, _, _| {
                                                                        v.bridge.send(
                                                                            IpcRequest::InvokeExtensionAction {
                                                                                extension_id: sid_next.clone(),
                                                                                action_id: "next".into(),
                                                                                payload: None,
                                                                            },
                                                                        );
                                                                    },
                                                                ))
                                                                .child(
                                                                    Icon::new(
                                                                        IconName::SkipForward,
                                                                    )
                                                                    .size(13.0)
                                                                    .color(t.text.secondary),
                                                                ),
                                                        ),
                                                ),
                                        )
                                        // Optional quiet subtitle/lyric + monochrome FFT mini bars
                                        .when(
                                            meta_line.is_some() || !self.latest_fft.is_empty(),
                                            |x| {
                                                x.child(
                                                    div()
                                                        .flex()
                                                        .items_center()
                                                        .justify_between()
                                                        .gap(px(8.0))
                                                        .child(
                                                            div()
                                                                .flex_1()
                                                                .min_w_0()
                                                                .truncate()
                                                                .text_size(px(11.0))
                                                                .text_color(hsla(t.text.muted))
                                                                .child(
                                                                    meta_line.unwrap_or_default(),
                                                                ),
                                                        )
                                                        .when(!self.latest_fft.is_empty(), |b| {
                                                            b.child(MiniBars::new(
                                                                self.latest_fft.clone(),
                                                            ))
                                                        }),
                                                )
                                            },
                                        )
                                        // Ultra-clean 3px flat progress track + timestamps
                                        .child(
                                            div()
                                                .flex()
                                                .flex_col()
                                                .gap(px(4.0))
                                                .child(
                                                    div()
                                                        .w_full()
                                                        .h(px(3.0))
                                                        .rounded_full()
                                                        .bg(hsla(progress_track_bg))
                                                        .overflow_hidden()
                                                        .child(
                                                            div()
                                                                .h_full()
                                                                .w(gpui::relative(ratio))
                                                                .rounded_full()
                                                                .bg(hsla(play_btn_bg)),
                                                        ),
                                                )
                                                .when(media.duration_secs > 0.0, |x| {
                                                    x.child(
                                                        div()
                                                            .flex()
                                                            .items_center()
                                                            .justify_between()
                                                            .text_size(px(10.5))
                                                            .text_color(hsla(t.text.muted))
                                                            .child(format_mmss(media.position_secs))
                                                            .child(format_mmss(
                                                                media.duration_secs,
                                                            )),
                                                    )
                                                }),
                                        ),
                                )
                            })
                            // Third-party Extension ControlCards (flat borderless tonal cards)
                            .children(extra_cards.into_iter().enumerate().map(|(ci, card)| {
                                div()
                                    .w_full()
                                    .rounded(px(10.0))
                                    .bg(hsla(group_bg))
                                    .p(px(12.0))
                                    .flex()
                                    .flex_col()
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .text_size(px(11.5))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(hsla(t.text.secondary))
                                            .child(card.title),
                                    )
                                    .children(card.elements.into_iter().enumerate().map(
                                        |(ei, el)| match el {
                                            ControlElement::KeyValue { label, value } => div()
                                                .flex()
                                                .justify_between()
                                                .text_size(px(11.5))
                                                .child(
                                                    div()
                                                        .text_color(hsla(t.text.muted))
                                                        .child(label),
                                                )
                                                .child(
                                                    div()
                                                        .text_color(hsla(t.text.primary))
                                                        .child(value),
                                                )
                                                .into_any_element(),
                                            ControlElement::ActionButton {
                                                action_id,
                                                label,
                                                active,
                                            } => {
                                                let ext_id = card.extension_id.clone();
                                                let aid = action_id;
                                                div()
                                                    .id(("cc-btn", (ci * 32 + ei) as u64))
                                                    .h(px(28.0))
                                                    .px(px(10.0))
                                                    .rounded(px(6.0))
                                                    .bg(hsla(if active {
                                                        play_btn_bg
                                                    } else {
                                                        hover_bg
                                                    }))
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .cursor_pointer()
                                                    .text_size(px(11.5))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(hsla(if active {
                                                        play_btn_fg
                                                    } else {
                                                        t.text.primary
                                                    }))
                                                    .on_click(cx.listener(move |v, _, _, _| {
                                                        v.bridge.send(
                                                            IpcRequest::InvokeExtensionAction {
                                                                extension_id: ext_id.clone(),
                                                                action_id: aid.clone(),
                                                                payload: None,
                                                            },
                                                        );
                                                    }))
                                                    .child(label)
                                                    .into_any_element()
                                            }
                                            ControlElement::ProgressBar { label, ratio } => div()
                                                .flex()
                                                .flex_col()
                                                .gap(px(4.0))
                                                .child(
                                                    div()
                                                        .text_size(px(11.0))
                                                        .text_color(hsla(t.text.muted))
                                                        .child(label),
                                                )
                                                .child(
                                                    div()
                                                        .w_full()
                                                        .h(px(3.0))
                                                        .rounded_full()
                                                        .bg(hsla(progress_track_bg))
                                                        .overflow_hidden()
                                                        .child(
                                                            div()
                                                                .h_full()
                                                                .w(gpui::relative(
                                                                    ratio.clamp(0.0, 1.0),
                                                                ))
                                                                .rounded_full()
                                                                .bg(hsla(play_btn_bg)),
                                                        ),
                                                )
                                                .into_any_element(),
                                        },
                                    ))
                            }))
                            .when_some(self.status_note.clone(), |d, note| {
                                d.child(
                                    div()
                                        .px(px(4.0))
                                        .text_size(px(11.0))
                                        .text_color(hsla(t.status.warning))
                                        .child(note),
                                )
                            }),
                    ),
            )
    }
}

fn open_control_window(
    cx: &mut App,
    snapshot: ShellSnapshot,
    bridge: CoreIpcBridge,
    standby: bool,
) -> gpui::Task<anyhow::Result<WindowHandle<ControlView>>> {
    let spec = ShellSurfaceSpec::control_center(snapshot.config.bar.height);
    let opts = spec.into_window_options(cx);
    cx.open_window(opts, move |_, cx| {
        cx.new(|cx| ControlView::new(cx, snapshot, bridge, standby))
    })
}

/// Unified daemon host for `DalyControl` inside `daly-shell`.
#[derive(Default)]
pub struct ControlHost {
    active_handle: Option<WindowHandle<ControlView>>,
}

impl ControlHost {
    pub fn sync_snapshot(&self, snapshot: &ShellSnapshot, cx: &mut gpui::AsyncApp) {
        if let Some(h) = &self.active_handle {
            let s = snapshot.clone();
            cx.update(|cx| {
                let _ = h.update(cx, |v, _, cx| {
                    v.apply_snapshot(s, cx);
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
            let b = bridge.clone();
            let s = snapshot.clone();
            let task = cx.update(|cx| open_control_window(cx, s, b, true));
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
                Some(open_control_window(
                    cx,
                    snapshot.clone(),
                    bridge.clone(),
                    false,
                ))
            } else {
                None
            };

            cx.spawn(async move |cx| {
                let mut active_handle: Option<WindowHandle<ControlView>> = None;
                if let Some(task) = initial_task
                    && let Ok(h) = task.await
                {
                    active_handle = Some(h);
                    cx.update(|cx| cx.activate(true));
                }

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
                                if let Some(h) = &active_handle {
                                    let s = snapshot.clone();
                                    let _ = h.update(cx, |v, _, cx| {
                                        v.apply_snapshot(s, cx);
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
                                if let Some(h) = &active_handle {
                                    let s = snapshot.clone();
                                    let _ = h.update(cx, |v, _, cx| {
                                        v.apply_snapshot(s, cx);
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
                                if let Some(h) = &active_handle {
                                    let c = snapshot.config.clone();
                                    let _ = h.update(cx, |v, _, cx| {
                                        v.snapshot.config = c;
                                        cx.notify();
                                    });
                                }
                            });
                        }
                        BridgeMsg::Event(IpcEvent::FftUpdated { frame }) => {
                            if let Some(h) = &active_handle {
                                let bands = frame.bands;
                                cx.update(|cx| {
                                    let _ = h.update(cx, |v, _, cx| {
                                        v.latest_fft = bands;
                                        cx.notify();
                                    });
                                });
                            }
                        }
                        BridgeMsg::Event(IpcEvent::SurfaceToggled {
                            surface: ShellSurface::Control,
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
                                let task = cx.update(|cx| open_control_window(cx, s, b, true));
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
