use daly_animation::{FrameClock, SpringParams, SpringState};
use daly_config::{BarPosition, BarStyle, ConfigStore, DalyConfig};
use daly_ipc::{IpcEvent, IpcRequest, ShellSnapshot, ShellSurface};
use daly_theme::ThemeTokens;
use daly_wayland::ShellSurfaceSpec;
use daly_widgets::bar_view::{BarMotion, DalyBarStrip};
use daly_widgets::ipc_bridge::{BridgeMsg, CoreIpcBridge};
use daly_widgets::set_theme;
use gpui::{
    App, AppContext, Context, IntoElement, ParentElement, QuitMode, Render, Styled, Window,
    WindowHandle, div,
};
use std::time::Duration;
use tracing_subscriber::EnvFilter;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct BarGeometry {
    position: BarPosition,
    style: BarStyle,
    height: u32,
}

impl BarGeometry {
    fn from_cfg(cfg: &DalyConfig) -> Self {
        Self {
            position: cfg.bar.position,
            style: cfg.bar.style,
            height: cfg.bar.height,
        }
    }
}

pub struct DalyBarView {
    snapshot: ShellSnapshot,
    connected_to_core: bool,
    bridge: CoreIpcBridge,
    ws_spring: SpringState,
    ws_initialized: bool,
    media_spring: SpringState,
    last_media_title: Option<String>,
    notify_dot_spring: SpringState,
    last_clock_key: String,
    clock: FrameClock,
}

impl DalyBarView {
    fn new(
        cx: &mut Context<Self>,
        snapshot: ShellSnapshot,
        connected_to_core: bool,
        bridge: CoreIpcBridge,
    ) -> Self {
        let initial_clock = Self::clock_key(snapshot.config.bar.show_clock_seconds);
        let active_idx = snapshot
            .workspaces
            .iter()
            .position(|w| w.active)
            .unwrap_or(0) as f32;
        let dot_init = if !snapshot.notifications.is_empty()
            && !snapshot.config.notifications.do_not_disturb
        {
            1.0
        } else {
            0.0
        };
        let mut ws_spring = SpringState::new(active_idx, SpringParams::snappy());
        ws_spring.snap_to_target();

        // Only notify when the rendered clock string actually changes (60× fewer idle redraws)
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let alive = this.update(cx, |v, cx| {
                    let key = Self::clock_key(v.snapshot.config.bar.show_clock_seconds);
                    if key != v.last_clock_key {
                        v.last_clock_key = key;
                        cx.notify();
                    }
                });
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();

        Self {
            last_media_title: snapshot.primary_media.as_ref().map(|m| m.title.clone()),
            snapshot,
            connected_to_core,
            bridge,
            ws_spring,
            ws_initialized: true,
            media_spring: SpringState::new(1.0, SpringParams::macos_sheet()),
            notify_dot_spring: SpringState::new(dot_init, SpringParams::snappy()),
            last_clock_key: initial_clock,
            clock: FrameClock::new(),
        }
    }

    fn clock_key(show_seconds: bool) -> String {
        let now = chrono::Local::now();
        if show_seconds {
            now.format("%Y%m%d%H%M%S").to_string()
        } else {
            now.format("%Y%m%d%H%M").to_string()
        }
    }

    fn apply_snapshot(&mut self, snap: ShellSnapshot) {
        let active_idx = snap.workspaces.iter().position(|w| w.active).unwrap_or(0) as f32;
        if !self.ws_initialized {
            self.ws_spring.set_target(active_idx);
            self.ws_spring.snap_to_target();
            self.ws_initialized = true;
        } else if (self.ws_spring.target - active_idx).abs() > 0.01 {
            self.ws_spring.set_target(active_idx);
            self.clock.reset();
        }

        let next_title = snap.primary_media.as_ref().map(|m| m.title.clone());
        if next_title != self.last_media_title {
            if self.last_media_title.is_some() && next_title.is_some() {
                self.media_spring = SpringState::new(0.0, SpringParams::macos_sheet());
                self.media_spring.set_target(1.0);
                self.clock.reset();
            } else {
                self.media_spring.set_target(1.0);
                self.media_spring.snap_to_target();
            }
            self.last_media_title = next_title;
        }

        let want_dot =
            if !snap.notifications.is_empty() && !snap.config.notifications.do_not_disturb {
                1.0
            } else {
                0.0
            };
        if (self.notify_dot_spring.target - want_dot).abs() > 0.01 {
            self.notify_dot_spring.set_target(want_dot);
            self.clock.reset();
        }

        self.snapshot = snap;
    }
}

impl Render for DalyBarView {
    fn render(&mut self, window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let anim_cfg = &self.snapshot.config.animations;
        let dt = self.clock.tick();
        let mut animating = false;
        if !self.ws_spring.is_settled() {
            animating |= self.ws_spring.step(dt, anim_cfg);
        }
        if !self.media_spring.is_settled() {
            animating |= self.media_spring.step(dt, anim_cfg);
        }
        if !self.notify_dot_spring.is_settled() {
            animating |= self.notify_dot_spring.step(dt, anim_cfg);
        }
        if animating {
            window.request_animation_frame();
        }

        let motion = BarMotion {
            ws_index: Some(self.ws_spring.value),
            media_reveal: self.media_spring.value,
            notify_dot: self.notify_dot_spring.value,
        };

        let bridge = self.bridge.clone();
        div().w_full().child(
            DalyBarStrip::new(self.snapshot.clone(), self.connected_to_core)
                .motion(motion)
                .on_action(move |req, _win, _cx| {
                    bridge.send(req);
                }),
        )
    }
}

fn open_bar_window(
    cx: &mut App,
    snapshot: ShellSnapshot,
    connected: bool,
    bridge: CoreIpcBridge,
) -> gpui::Task<anyhow::Result<WindowHandle<DalyBarView>>> {
    let spec = ShellSurfaceSpec::top_bar(
        snapshot.config.bar.position,
        snapshot.config.bar.style,
        snapshot.config.bar.height,
    );
    let opts = spec.into_window_options(cx);
    cx.open_window(opts, move |_, cx| {
        cx.new(|cx| DalyBarView::new(cx, snapshot, connected, bridge))
    })
}

/// Unified daemon host for `DalyBar` inside `daly-shell`.
pub struct BarHost {
    handle: Option<WindowHandle<DalyBarView>>,
    current_geo: BarGeometry,
}

impl BarHost {
    pub fn open(
        cx: &mut App,
        snapshot: &ShellSnapshot,
        connected: bool,
        bridge: &CoreIpcBridge,
    ) -> (Self, gpui::Task<anyhow::Result<WindowHandle<DalyBarView>>>) {
        let current_geo = BarGeometry::from_cfg(&snapshot.config);
        let task = open_bar_window(cx, snapshot.clone(), connected, bridge.clone());
        (
            Self {
                handle: None,
                current_geo,
            },
            task,
        )
    }

    pub fn set_initial(&mut self, handle: Option<WindowHandle<DalyBarView>>) {
        self.handle = handle;
    }

    pub async fn sync(
        &mut self,
        snapshot: &ShellSnapshot,
        connected: bool,
        bridge: &CoreIpcBridge,
        cx: &mut gpui::AsyncApp,
    ) {
        let next_geo = BarGeometry::from_cfg(&snapshot.config);
        let should_reopen = next_geo != self.current_geo;
        self.current_geo = next_geo;
        if should_reopen {
            let old = self.handle.take();
            let s = snapshot.clone();
            let b = bridge.clone();
            let task = cx.update(|cx| open_bar_window(cx, s, connected, b));
            if let Ok(next_h) = task.await {
                self.handle = Some(next_h);
                if let Some(old_h) = old {
                    cx.update(|cx| {
                        let _ = old_h.update(cx, |_, win, _| win.remove_window());
                    });
                }
            } else {
                self.handle = old;
            }
        } else if let Some(h) = &self.handle {
            let s = snapshot.clone();
            cx.update(|cx| {
                let _ = h.update(cx, |v, _, cx| {
                    v.connected_to_core = connected;
                    v.apply_snapshot(s);
                    cx.notify();
                });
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

    let cfg = ConfigStore::new()
        .and_then(|s| s.load_or_create())
        .unwrap_or_default();

    gpui_platform::application()
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx: &mut App| {
            set_theme(cx, ThemeTokens::from_config(&cfg.appearance, &cfg.effects));

            let (bridge, mut rx) = CoreIpcBridge::connect();
            let mut snapshot = ShellSnapshot::with_config(cfg.clone());
            let mut connected = false;
            let mut current_geo = BarGeometry::from_cfg(&cfg);
            let initial_task = open_bar_window(cx, snapshot.clone(), false, bridge.clone());

            cx.spawn(async move |cx| {
                let mut bar_handle: Option<WindowHandle<DalyBarView>> = initial_task.await.ok();

                while let Some(msg) = std::future::poll_fn(|w| rx.poll_recv(w)).await {
                    let mut should_reopen = false;
                    match msg {
                        BridgeMsg::Connected(snap) => {
                            connected = true;
                            let next_geo = BarGeometry::from_cfg(&snap.config);
                            should_reopen = next_geo != current_geo;
                            current_geo = next_geo;
                            snapshot = *snap;
                            bridge.send(IpcRequest::SetSurfaceVisible {
                                surface: ShellSurface::Bar,
                                visible: true,
                            });
                        }
                        BridgeMsg::Disconnected => {
                            connected = false;
                        }
                        BridgeMsg::Event(IpcEvent::StateUpdated { snapshot: snap }) => {
                            let next_geo = BarGeometry::from_cfg(&snap.config);
                            should_reopen = next_geo != current_geo;
                            current_geo = next_geo;
                            snapshot = *snap;
                        }
                        BridgeMsg::Event(IpcEvent::ConfigUpdated { config }) => {
                            let next_geo = BarGeometry::from_cfg(&config);
                            should_reopen = next_geo != current_geo;
                            current_geo = next_geo;
                            snapshot.config = *config;
                        }
                        _ => continue,
                    }

                    let tokens = ThemeTokens::from_config(
                        &snapshot.config.appearance,
                        &snapshot.config.effects,
                    );
                    cx.update(|cx| set_theme(cx, tokens));

                    if should_reopen {
                        // Recreate Wayland LayerShell surface for live Top/Bottom/Height/Floating changes
                        let old = bar_handle.take();
                        let s = snapshot.clone();
                        let b = bridge.clone();
                        let task = cx.update(|cx| open_bar_window(cx, s, connected, b));
                        if let Ok(next_h) = task.await {
                            bar_handle = Some(next_h);
                            if let Some(old_h) = old {
                                cx.update(|cx| {
                                    let _ = old_h.update(cx, |_, win, _| win.remove_window());
                                });
                            }
                        } else {
                            bar_handle = old;
                        }
                    } else if let Some(h) = &bar_handle {
                        let s = snapshot.clone();
                        let c = connected;
                        cx.update(|cx| {
                            let _ = h.update(cx, |v, _, cx| {
                                v.connected_to_core = c;
                                v.apply_snapshot(s);
                                cx.notify();
                            });
                        });
                    }
                }
            })
            .detach();
        });
}
