//! Cross-platform Wayland `wlr-layer-shell` surface abstraction for GPUI 0.3.0.
//!
//! On Linux + Wayland, `ShellSurfaceSpec` translates directly to `WindowKind::LayerShell`.
//! On macOS dev-preview, it creates cleanly sized borderless/preview GPUI windows so all
//! shell UIs can be built and iterated natively.

use daly_config::{BarPosition, BarStyle};
use gpui::{
    App, Bounds, DisplayId, Entity, Render, TitlebarOptions, Window, WindowBackgroundAppearance,
    WindowBounds, WindowKind, WindowOptions, point, px, size,
};
#[cfg(not(all(target_os = "linux", feature = "wayland")))]
use gpui::{Pixels, Size};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SurfaceLayer {
    Background,
    Bottom,
    Top,
    Overlay,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SurfaceAnchor {
    pub top: bool,
    pub bottom: bool,
    pub left: bool,
    pub right: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum KeyboardMode {
    None,
    Exclusive,
    #[default]
    OnDemand,
}

/// Platform-agnostic specification of a DalyShell panel or overlay surface.
#[derive(Debug, Clone)]
pub struct ShellSurfaceSpec {
    pub namespace: String,
    pub title: String,
    pub layer: SurfaceLayer,
    pub anchor: SurfaceAnchor,
    pub exclusive_zone: Option<f32>,
    pub margin: Option<(f32, f32, f32, f32)>,
    pub keyboard: KeyboardMode,
    pub width: f32,
    pub height: f32,
    pub focus_on_open: bool,
    pub transparent: bool,
}

impl ShellSurfaceSpec {
    pub fn top_bar(position: BarPosition, style: BarStyle, height: u32) -> Self {
        let (top, bottom) = match position {
            BarPosition::Top => (true, false),
            BarPosition::Bottom => (false, true),
        };
        let margin = match (style, position) {
            (BarStyle::EdgeToEdge, _) => None,
            (BarStyle::Floating | BarStyle::SplitIslands, BarPosition::Top) => {
                Some((6.0, 8.0, 0.0, 8.0))
            }
            (BarStyle::Floating | BarStyle::SplitIslands, BarPosition::Bottom) => {
                Some((0.0, 8.0, 6.0, 8.0))
            }
        };
        let exclusive = match style {
            BarStyle::EdgeToEdge => height as f32,
            BarStyle::Floating | BarStyle::SplitIslands => height as f32 + 6.0,
        };
        Self {
            namespace: "dalyshell-bar".into(),
            title: "DalyBar".into(),
            layer: SurfaceLayer::Top,
            anchor: SurfaceAnchor {
                top,
                bottom,
                left: true,
                right: true,
            },
            exclusive_zone: Some(exclusive),
            margin,
            keyboard: KeyboardMode::None,
            width: 1280.0,
            height: height as f32,
            focus_on_open: false,
            transparent: true,
        }
    }

    pub fn launcher(width: u32, height: f32) -> Self {
        Self {
            namespace: "dalyshell-launcher".into(),
            title: "DalyLauncher".into(),
            layer: SurfaceLayer::Overlay,
            anchor: SurfaceAnchor {
                top: true,
                bottom: false,
                left: false,
                right: false,
            },
            exclusive_zone: None,
            margin: Some((140.0, 0.0, 0.0, 0.0)),
            keyboard: KeyboardMode::Exclusive,
            width: width as f32,
            height,
            focus_on_open: true,
            transparent: true,
        }
    }

    pub fn control_center(_bar_height: u32) -> Self {
        Self {
            namespace: "dalyshell-control".into(),
            title: "DalyControl".into(),
            layer: SurfaceLayer::Overlay,
            anchor: SurfaceAnchor {
                top: true,
                bottom: true,
                left: true,
                right: true,
            },
            exclusive_zone: None,
            // Full-screen transparent click-outside catcher below DalyBar's exclusive zone
            margin: Some((0.0, 0.0, 0.0, 0.0)),
            keyboard: KeyboardMode::Exclusive,
            width: 392.0,
            height: 564.0,
            focus_on_open: true,
            transparent: true,
        }
    }

    pub fn notifications(bar_height: u32) -> Self {
        Self::notification_center(bar_height)
    }

    /// Ephemeral floating toast stack anchored top-right (transparent canvas, room for drop shadows).
    pub fn notification_toasts(_bar_height: u32, height: f32) -> Self {
        Self {
            namespace: "dalyshell-notify".into(),
            title: "DalyNotify Toasts".into(),
            layer: SurfaceLayer::Overlay,
            anchor: SurfaceAnchor {
                top: true,
                bottom: false,
                left: false,
                right: true,
            },
            exclusive_zone: None,
            margin: Some((0.0, 0.0, 0.0, 0.0)),
            keyboard: KeyboardMode::None,
            width: 396.0,
            height: height.max(120.0),
            focus_on_open: false,
            transparent: true,
        }
    }

    /// Borderless floating Notification Center stream anchored top-right with click-outside dismiss.
    pub fn notification_center(_bar_height: u32) -> Self {
        Self {
            namespace: "dalyshell-notify".into(),
            title: "Notifications".into(),
            layer: SurfaceLayer::Overlay,
            anchor: SurfaceAnchor {
                top: true,
                bottom: true,
                left: true,
                right: true,
            },
            exclusive_zone: None,
            margin: Some((0.0, 0.0, 0.0, 0.0)),
            keyboard: KeyboardMode::Exclusive,
            width: 400.0,
            height: 520.0,
            focus_on_open: true,
            transparent: true,
        }
    }

    pub fn osd() -> Self {
        Self {
            namespace: "dalyshell-osd".into(),
            title: "DalyOSD".into(),
            layer: SurfaceLayer::Overlay,
            anchor: SurfaceAnchor {
                top: false,
                bottom: true,
                left: false,
                right: false,
            },
            exclusive_zone: None,
            margin: Some((0.0, 0.0, 34.0, 0.0)),
            keyboard: KeyboardMode::None,
            width: 284.0,
            height: 76.0,
            focus_on_open: false,
            transparent: true,
        }
    }

    pub fn overview() -> Self {
        Self {
            namespace: "dalyshell-overview".into(),
            title: "DalyOverview".into(),
            layer: SurfaceLayer::Overlay,
            anchor: SurfaceAnchor {
                top: true,
                bottom: true,
                left: true,
                right: true,
            },
            exclusive_zone: Some(-1.0),
            margin: None,
            keyboard: KeyboardMode::Exclusive,
            width: 1280.0,
            height: 760.0,
            focus_on_open: true,
            transparent: true,
        }
    }

    pub fn power_menu() -> Self {
        Self {
            namespace: "dalyshell-power".into(),
            title: "DalyPower".into(),
            layer: SurfaceLayer::Overlay,
            anchor: SurfaceAnchor {
                top: true,
                bottom: true,
                left: true,
                right: true,
            },
            exclusive_zone: Some(-1.0),
            margin: None,
            keyboard: KeyboardMode::Exclusive,
            width: 1280.0,
            height: 760.0,
            focus_on_open: true,
            transparent: true,
        }
    }

    pub fn clip_history() -> Self {
        Self {
            namespace: "dalyshell-clip".into(),
            title: "DalyClip".into(),
            layer: SurfaceLayer::Overlay,
            anchor: SurfaceAnchor {
                top: true,
                bottom: false,
                left: false,
                right: false,
            },
            exclusive_zone: None,
            margin: Some((110.0, 0.0, 0.0, 0.0)),
            keyboard: KeyboardMode::Exclusive,
            width: 580.0,
            height: 490.0,
            focus_on_open: true,
            transparent: true,
        }
    }

    pub fn shot_hud() -> Self {
        Self {
            namespace: "dalyshell-shot".into(),
            title: "DalyShot".into(),
            layer: SurfaceLayer::Overlay,
            anchor: SurfaceAnchor {
                top: false,
                bottom: true,
                left: false,
                right: false,
            },
            exclusive_zone: None,
            margin: Some((0.0, 0.0, 42.0, 0.0)),
            keyboard: KeyboardMode::Exclusive,
            width: 760.0,
            height: 112.0,
            focus_on_open: true,
            transparent: true,
        }
    }

    pub fn color_picker() -> Self {
        Self {
            namespace: "dalyshell-color".into(),
            title: "DalyColor".into(),
            layer: SurfaceLayer::Overlay,
            anchor: SurfaceAnchor {
                top: true,
                bottom: false,
                left: false,
                right: true,
            },
            exclusive_zone: None,
            margin: Some((0.0, 0.0, 0.0, 0.0)),
            keyboard: KeyboardMode::OnDemand,
            width: 376.0,
            height: 444.0,
            focus_on_open: true,
            transparent: true,
        }
    }

    pub fn media_popover() -> Self {
        Self {
            namespace: "dalyshell-media".into(),
            title: "DalyMedia".into(),
            layer: SurfaceLayer::Overlay,
            anchor: SurfaceAnchor {
                top: true,
                bottom: true,
                left: true,
                right: true,
            },
            exclusive_zone: None,
            margin: Some((0.0, 0.0, 0.0, 0.0)),
            keyboard: KeyboardMode::Exclusive,
            width: 376.0,
            height: 318.0,
            focus_on_open: true,
            transparent: true,
        }
    }

    /// Wide bottom-anchored floating wallpaper switcher strip (`DalyPaper` dock mode).
    pub fn paper_dock() -> Self {
        Self {
            namespace: "dalyshell-paper-dock".into(),
            title: "DalyPaper".into(),
            layer: SurfaceLayer::Overlay,
            anchor: SurfaceAnchor {
                top: false,
                bottom: true,
                left: false,
                right: false,
            },
            exclusive_zone: None,
            margin: Some((0.0, 0.0, 4.0, 0.0)),
            keyboard: KeyboardMode::Exclusive,
            width: 1188.0,
            height: 296.0,
            focus_on_open: true,
            transparent: true,
        }
    }

    /// Standard desktop application window (e.g. DalySettings, DalyKeys, DalyPaper).
    ///
    /// On Linux compositors without native window corner rounding (e.g., standard Sway in
    /// headless Docker preview), requests a transparent Wayland surface so DalyShell renders
    /// crisp GPU-rounded corners and rounded focus borders directly. On Hyprland (which rounds
    /// all client surfaces natively) and macOS, stays opaque.
    pub fn desktop_window(app_id: &str, title: &str, width: f32, height: f32) -> WindowOptions {
        let client_rounded =
            cfg!(target_os = "linux") && std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_none();
        WindowOptions {
            app_id: Some(app_id.to_string()),
            titlebar: Some(TitlebarOptions {
                title: Some(title.to_string().into()),
                appears_transparent: true,
                traffic_light_position: None,
            }),
            window_bounds: Some(WindowBounds::Windowed(Bounds {
                origin: point(px(120.0), px(80.0)),
                size: size(px(width), px(height)),
            })),
            focus: true,
            show: true,
            kind: WindowKind::Normal,
            is_resizable: true,
            is_minimizable: true,
            window_background: if client_rounded {
                WindowBackgroundAppearance::Transparent
            } else {
                WindowBackgroundAppearance::Opaque
            },
            ..Default::default()
        }
    }

    /// Convert this spec into GPUI `WindowOptions` for the active platform.
    pub fn into_window_options(&self, cx: &App) -> WindowOptions {
        self.into_window_options_for_display(None, cx)
    }

    /// Convert this spec into GPUI `WindowOptions` targeting a specific Wayland output (`DisplayId`).
    ///
    /// Per `wlr-layer-shell`, surfaces anchored to opposite edges (`LEFT | RIGHT` or `TOP | BOTTOM`)
    /// request `0` along that axis so the compositor stretches them cleanly to the exact logical size
    /// of any monitor (1080p, 1440p, 4K HiDPI, ultrawide, etc.).
    pub fn into_window_options_for_display(
        &self,
        display_id: Option<DisplayId>,
        cx: &App,
    ) -> WindowOptions {
        #[cfg(all(target_os = "linux", feature = "wayland"))]
        {
            use gpui::WindowDecorations;
            use gpui::layer_shell::{Anchor, KeyboardInteractivity, Layer, LayerShellOptions};
            let mut anchor = Anchor::empty();
            if self.anchor.top {
                anchor |= Anchor::TOP;
            }
            if self.anchor.bottom {
                anchor |= Anchor::BOTTOM;
            }
            if self.anchor.left {
                anchor |= Anchor::LEFT;
            }
            if self.anchor.right {
                anchor |= Anchor::RIGHT;
            }
            let layer = match self.layer {
                SurfaceLayer::Background => Layer::Background,
                SurfaceLayer::Bottom => Layer::Bottom,
                SurfaceLayer::Top => Layer::Top,
                SurfaceLayer::Overlay => Layer::Overlay,
            };
            let keyboard_interactivity = match self.keyboard {
                KeyboardMode::None => KeyboardInteractivity::None,
                KeyboardMode::Exclusive => KeyboardInteractivity::Exclusive,
                KeyboardMode::OnDemand => KeyboardInteractivity::OnDemand,
            };
            let margin = self.margin.map(|(t, r, b, l)| (px(t), px(r), px(b), px(l)));

            // wlr-layer-shell requires 0 on an axis anchored to both opposite edges so the
            // compositor stretches the surface across the full monitor width/height (e.g. 4K).
            let req_w = if self.anchor.left && self.anchor.right {
                0.0
            } else {
                self.width
            };
            let req_h = if self.anchor.top && self.anchor.bottom {
                0.0
            } else {
                self.height
            };
            let exclusive_edge = if self.exclusive_zone.is_some_and(|z| z > 0.0) {
                if self.anchor.top && !self.anchor.bottom {
                    Some(Anchor::TOP)
                } else if self.anchor.bottom && !self.anchor.top {
                    Some(Anchor::BOTTOM)
                } else if self.anchor.left && !self.anchor.right {
                    Some(Anchor::LEFT)
                } else if self.anchor.right && !self.anchor.left {
                    Some(Anchor::RIGHT)
                } else {
                    None
                }
            } else {
                None
            };

            let bounds = Bounds {
                origin: point(px(0.0), px(0.0)),
                size: size(px(req_w), px(req_h)),
            };

            let _ = cx;
            WindowOptions {
                app_id: Some(self.namespace.clone()),
                titlebar: None,
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                focus: self.focus_on_open,
                show: true,
                kind: WindowKind::LayerShell(LayerShellOptions {
                    namespace: self.namespace.clone(),
                    layer,
                    anchor,
                    exclusive_zone: self.exclusive_zone.map(px),
                    exclusive_edge,
                    margin,
                    keyboard_interactivity,
                }),
                display_id,
                is_movable: false,
                is_resizable: false,
                is_minimizable: false,
                window_background: if self.transparent {
                    WindowBackgroundAppearance::Transparent
                } else {
                    WindowBackgroundAppearance::Opaque
                },
                window_decorations: Some(WindowDecorations::Client),
                ..Default::default()
            }
        }

        #[cfg(not(all(target_os = "linux", feature = "wayland")))]
        {
            let win_size: Size<Pixels> = size(px(self.width), px(self.height));
            let bounds = Bounds::centered(display_id, win_size, cx);
            WindowOptions {
                app_id: Some(self.namespace.clone()),
                titlebar: Some(TitlebarOptions {
                    title: Some(format!("{} (Preview)", self.title).into()),
                    appears_transparent: true,
                    traffic_light_position: None,
                }),
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                focus: self.focus_on_open,
                show: true,
                kind: WindowKind::Normal,
                display_id,
                is_resizable: true,
                window_background: if self.transparent {
                    WindowBackgroundAppearance::Transparent
                } else {
                    WindowBackgroundAppearance::Opaque
                },
                ..Default::default()
            }
        }
    }
}

/// Reports whether native Wayland `wlr-layer-shell` is compiled in for this target.
pub const fn is_layer_shell_target() -> bool {
    cfg!(all(target_os = "linux", feature = "wayland"))
}

/// Open a GPUI window properly without dropping the returned `Task`.
pub fn spawn_window<V: 'static + Render>(
    cx: &mut App,
    options: WindowOptions,
    build_root_view: impl FnOnce(&mut Window, &mut App) -> Entity<V> + 'static,
) {
    let task = cx.open_window(options, build_root_view);
    cx.spawn(async move |_| {
        if let Err(err) = task.await {
            tracing::error!(?err, "failed to open GPUI window");
        }
    })
    .detach();
}
