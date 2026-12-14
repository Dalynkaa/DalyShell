//! Unified single-process GPUI Wayland Shell Daemon (`daly-shell`).
//!
//! Hosts `DalyBar` + all 11 transient Wayland Layer-Shell overlays (`DalyLauncher`,
//! `DalyControl`, `DalyNotify`, `DalyOSD`, `DalyOverview`, `DalyPower`, `DalyClip`,
//! `DalyShot`, `DalyColor`, `DalyMedia`, and `DalyPaper` dock) inside ONE GPUI process:
//! - Single shared Vulkan / wgpu GPU context & font atlas (~5-8× lower idle RAM).
//! - Single persistent IPC subscription to `dalyshell-core`.
//! - Sub-5ms overlay toggle latency with synchronized theme & config hot-reload.

use daly_bar::BarHost;
use daly_clip::ClipHost;
use daly_color::ColorHost;
use daly_config::ConfigStore;
use daly_control::ControlHost;
use daly_ipc::{IpcEvent, IpcRequest, ShellSnapshot, ShellSurface};
use daly_launcher::LauncherHost;
use daly_media::MediaHost;
use daly_notify::NotifyHost;
use daly_osd::OsdHost;
use daly_overview::OverviewHost;
use daly_paper::PaperDockHost;
use daly_power::PowerHost;
use daly_shot::ShotHost;
use daly_theme::ThemeTokens;
use daly_widgets::ipc_bridge::{BridgeMsg, CoreIpcBridge};
use daly_widgets::set_theme;
use gpui::{App, QuitMode};
use tracing_subscriber::EnvFilter;

fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let cfg = ConfigStore::new()
        .and_then(|s| s.load_or_create())
        .unwrap_or_default();

    tracing::info!("starting unified daly-shell daemon (single GPUI/wgpu context)");

    gpui_platform::application()
        .with_quit_mode(QuitMode::Explicit)
        .run(move |cx: &mut App| {
            set_theme(cx, ThemeTokens::from_config(&cfg.appearance, &cfg.effects));

            let (bridge, mut rx) = CoreIpcBridge::connect();
            let mut snapshot = ShellSnapshot::with_config(cfg.clone());
            let mut connected = false;

            let (mut bar, bar_init_tasks) = BarHost::open(cx, &snapshot, false, &bridge);
            let mut launcher = LauncherHost::new();
            let mut control = ControlHost::default();
            let mut notify = NotifyHost::default();
            let mut osd = OsdHost::default();
            let mut overview = OverviewHost::default();
            let mut power = PowerHost::default();
            let mut clip = ClipHost::default();
            let mut shot = ShotHost::default();
            let mut color = ColorHost::default();
            let mut media = MediaHost::default();
            let mut paper = PaperDockHost::default();

            cx.spawn(async move |cx| {
                let mut bar_handles = Vec::with_capacity(bar_init_tasks.len());
                for task in bar_init_tasks {
                    if let Ok(h) = task.await {
                        bar_handles.push(h);
                    }
                }
                bar.set_initial(bar_handles);

                while let Some(msg) = std::future::poll_fn(|w| rx.poll_recv(w)).await {
                    match msg {
                        BridgeMsg::Connected(snap) => {
                            connected = true;
                            snapshot = *snap;
                            bridge.send(IpcRequest::SetSurfaceVisible {
                                surface: ShellSurface::Bar,
                                visible: true,
                            });
                            let tokens = ThemeTokens::from_config(
                                &snapshot.config.appearance,
                                &snapshot.config.effects,
                            );
                            cx.update(|cx| set_theme(cx, tokens));
                            bar.sync(&snapshot, connected, &bridge, cx).await;
                            launcher.sync_snapshot(&snapshot, cx);
                            control.sync_snapshot(&snapshot, cx);
                            notify.sync_snapshot(&snapshot, cx);
                            overview.sync_snapshot(&snapshot, cx);
                            power.sync_snapshot(&snapshot, cx);
                            clip.sync_snapshot(&snapshot, cx);
                            shot.sync_snapshot(&snapshot, cx);
                            color.sync_snapshot(&snapshot, cx);
                            media.sync_snapshot(&snapshot, cx);
                            paper.sync_snapshot(&snapshot, connected, cx);
                        }
                        BridgeMsg::Disconnected => {
                            connected = false;
                            bar.sync(&snapshot, connected, &bridge, cx).await;
                            paper.sync_snapshot(&snapshot, connected, cx);
                        }
                        BridgeMsg::Event(IpcEvent::StateUpdated { snapshot: snap }) => {
                            snapshot = *snap;
                            let tokens = ThemeTokens::from_config(
                                &snapshot.config.appearance,
                                &snapshot.config.effects,
                            );
                            cx.update(|cx| set_theme(cx, tokens));
                            bar.sync(&snapshot, connected, &bridge, cx).await;
                            launcher.sync_snapshot(&snapshot, cx);
                            control.sync_snapshot(&snapshot, cx);
                            notify.sync_snapshot(&snapshot, cx);
                            overview.sync_snapshot(&snapshot, cx);
                            power.sync_snapshot(&snapshot, cx);
                            clip.sync_snapshot(&snapshot, cx);
                            shot.sync_snapshot(&snapshot, cx);
                            color.sync_snapshot(&snapshot, cx);
                            media.sync_snapshot(&snapshot, cx);
                            paper.sync_snapshot(&snapshot, connected, cx);
                        }
                        BridgeMsg::Event(IpcEvent::ConfigUpdated { config }) => {
                            snapshot.config = *config;
                            let tokens = ThemeTokens::from_config(
                                &snapshot.config.appearance,
                                &snapshot.config.effects,
                            );
                            cx.update(|cx| set_theme(cx, tokens));
                            bar.sync(&snapshot, connected, &bridge, cx).await;
                            launcher.sync_snapshot(&snapshot, cx);
                            control.sync_snapshot(&snapshot, cx);
                            notify.sync_snapshot(&snapshot, cx);
                            overview.sync_snapshot(&snapshot, cx);
                            power.sync_snapshot(&snapshot, cx);
                            clip.sync_snapshot(&snapshot, cx);
                            shot.sync_snapshot(&snapshot, cx);
                            color.sync_snapshot(&snapshot, cx);
                            media.sync_snapshot(&snapshot, cx);
                            paper.sync_snapshot(&snapshot, connected, cx);
                        }
                        BridgeMsg::Event(IpcEvent::FftUpdated { frame }) => {
                            control.push_fft(frame.bands.clone(), cx);
                            media.push_fft(frame.bands, cx);
                        }
                        BridgeMsg::Event(IpcEvent::NotificationReceived { notification }) => {
                            notify.on_notification(notification, &mut snapshot, cx).await;
                        }
                        BridgeMsg::Event(IpcEvent::OsdTriggered { osd: payload }) => {
                            osd.trigger(payload, snapshot.config.animations.clone(), cx)
                                .await;
                        }
                        BridgeMsg::Event(IpcEvent::SurfaceToggled { surface, visible }) => {
                            match surface {
                                ShellSurface::Bar => {
                                    bar.sync(&snapshot, connected, &bridge, cx).await;
                                }
                                ShellSurface::Launcher => {
                                    launcher.toggle(visible, &snapshot, &bridge, cx).await;
                                }
                                ShellSurface::Control => {
                                    control.toggle(visible, &snapshot, &bridge, cx).await;
                                }
                                ShellSurface::Notify => {
                                    notify.toggle_center(visible, &snapshot, &bridge, cx).await;
                                }
                                ShellSurface::Osd => {}
                                ShellSurface::Overview => {
                                    overview.toggle(visible, &snapshot, &bridge, cx).await;
                                }
                                ShellSurface::Power => {
                                    power.toggle(visible, &snapshot, cx).await;
                                }
                                ShellSurface::Clip => {
                                    clip.toggle(visible, &snapshot, &bridge, cx).await;
                                }
                                ShellSurface::Shot => {
                                    shot.toggle(visible, &snapshot, &bridge, cx).await;
                                }
                                ShellSurface::Color => {
                                    color.toggle(visible, &snapshot, &bridge, cx).await;
                                }
                                ShellSurface::Media => {
                                    media.toggle(visible, &snapshot, &bridge, cx).await;
                                }
                                ShellSurface::Paper => {
                                    paper
                                        .toggle(visible, &snapshot, &bridge, connected, cx)
                                        .await;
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
