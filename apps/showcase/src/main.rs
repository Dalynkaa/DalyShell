use daly_animation::{SpringParams, SpringState};
use daly_config::{BarStyle, ConfigStore, DalyConfig, ThemeMode, VisualProfile};
use daly_ipc::{IpcEvent, IpcRequest, ShellSnapshot};
use daly_renderer::{RendererCapabilities, ShaderRegistry};
use daly_theme::{ACCENT_PRESETS, ColorRgba, ThemeTokens};
use daly_wayland::{ShellSurfaceSpec, is_layer_shell_target, spawn_window};
use daly_widgets::bar_view::DalyBarStrip;
use daly_widgets::icons::{Icon, IconName};
use daly_widgets::ipc_bridge::{BridgeMsg, CoreIpcBridge};
use daly_widgets::{
    Badge, BadgeTone, Button, ButtonSize, ButtonVariant, ColorSwatch, Kbd, MiniBars, ProgressBar,
    SectionHeader, SegmentedControl, SettingRow, SettingsGroup, Slider, StatusDot, Toggle,
    app_window_border_color, flat_footer_bg, flat_surface_bg, hsla, needs_client_window_rounding,
    set_theme, theme, window_top_inset,
};
use gpui::prelude::FluentBuilder;
use gpui::{
    App, AppContext, Context, FontWeight, InteractiveElement, IntoElement, ParentElement, QuitMode,
    Render, StatefulInteractiveElement, Styled, Window, div, px,
};
use std::time::{Duration, Instant};
use tracing_subscriber::EnvFilter;

struct ShowcaseView {
    snapshot: ShellSnapshot,
    connected_to_core: bool,
    bridge: CoreIpcBridge,
    shaders: ShaderRegistry,
    caps: RendererCapabilities,
    spring: SpringState,
    spring_target_on: bool,
    last_frame: Instant,
    sample_toggle: bool,
    seg_idx: usize,
}

impl ShowcaseView {
    fn new(cx: &mut Context<Self>, cfg: DalyConfig) -> Self {
        let snapshot = ShellSnapshot::with_config(cfg);
        let (bridge, mut rx) = CoreIpcBridge::connect();

        cx.spawn(async move |this, cx| {
            while let Some(msg) = std::future::poll_fn(|w| rx.poll_recv(w)).await {
                let _ = this.update(cx, |view, cx| {
                    match msg {
                        BridgeMsg::Connected(snap) => {
                            view.connected_to_core = true;
                            view.snapshot = *snap;
                        }
                        BridgeMsg::Disconnected => view.connected_to_core = false,
                        BridgeMsg::Event(evt) => match evt {
                            IpcEvent::StateUpdated { snapshot } => view.snapshot = *snapshot,
                            IpcEvent::ConfigUpdated { config } => view.snapshot.config = *config,
                            _ => {}
                        },
                    }
                    view.sync_theme(cx);
                    cx.notify();
                });
            }
        })
        .detach();

        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }
        })
        .detach();

        Self {
            snapshot,
            connected_to_core: false,
            bridge,
            shaders: ShaderRegistry::new(),
            caps: RendererCapabilities::current_platform(),
            spring: SpringState::new(0.2, SpringParams::snappy()),
            spring_target_on: false,
            last_frame: Instant::now(),
            sample_toggle: true,
            seg_idx: 0,
        }
    }

    fn sync_theme(&self, cx: &mut App) {
        set_theme(
            cx,
            ThemeTokens::from_config(
                &self.snapshot.config.appearance,
                &self.snapshot.config.effects,
            ),
        );
    }

    fn apply_config(&mut self, cx: &mut Context<Self>) {
        self.sync_theme(cx);
        if self.connected_to_core {
            self.bridge.send(IpcRequest::UpdateConfig {
                config: Box::new(self.snapshot.config.clone()),
            });
        } else if let Ok(store) = ConfigStore::new() {
            let _ = store.save(&self.snapshot.config);
        }
        cx.notify();
    }

    fn trigger_spring(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        self.spring_target_on = !self.spring_target_on;
        self.spring.params = SpringParams::from_preset(self.snapshot.config.animations.preset);
        self.spring
            .set_target(if self.spring_target_on { 1.0 } else { 0.15 });
        self.last_frame = Instant::now();
        cx.notify();
    }
}

impl Render for ShowcaseView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = Instant::now();
        let dt = (now - self.last_frame).as_secs_f32();
        self.last_frame = now;
        if !self.spring.is_settled() && self.spring.step(dt, &self.snapshot.config.animations) {
            window.request_animation_frame();
        }

        let t = theme(cx);
        let cfg = &self.snapshot.config;
        let is_dark = cfg.appearance.theme_mode == ThemeMode::Dark;
        let is_floating = cfg.bar.style == BarStyle::Floating;
        let active_effects =
            ShaderRegistry::active_effects(cfg.appearance.visual_profile, &cfg.effects);
        let bridge = self.bridge.clone();

        let client_rounded = needs_client_window_rounding();
        let win_radius = if client_rounded {
            cfg.window_management.rounding as f32
        } else {
            0.0
        };
        let win_border = if client_rounded {
            cfg.window_management.border_size as f32
        } else {
            0.0
        };

        div()
            .id("showcase-root")
            .size_full()
            .bg(hsla(flat_surface_bg(is_dark).with_alpha(1.0)))
            .when(client_rounded, |d| {
                d.rounded(px(win_radius))
                    .overflow_hidden()
                    .when(win_border > 0.0, |d| {
                        d.border(px(win_border))
                            .border_color(hsla(app_window_border_color(window.is_window_active(), &t)))
                    })
            })
            .text_color(hsla(t.text.primary))
            .font_family(t.font_ui.clone())
            .flex()
            .flex_col()
            // Top Header with safe traffic-light inset + live IPC indicator
            .child(
                div()
                    .w_full()
                    .pt(px(window_top_inset()))
                    .pb(px(14.0))
                    .px(px(28.0))
                    .bg(hsla(flat_footer_bg(is_dark).with_alpha(1.0)))
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .text_size(px(18.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child("DalyShell Design System"),
                            )
                            .child(
                                div()
                                    .text_size(px(t.typography.sm))
                                    .text_color(hsla(t.text.secondary))
                                    .child("Swiss Precision tokens, Lucide icons, spring physics & live DalyBar stage"),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(Badge::new(
                                if self.connected_to_core {
                                    "IPC Connected"
                                } else {
                                    "Standalone"
                                },
                                if self.connected_to_core {
                                    BadgeTone::Success
                                } else {
                                    BadgeTone::Neutral
                                },
                            ))
                            .child(StatusDot::new(if self.connected_to_core {
                                t.status.success
                            } else {
                                t.text.muted
                            })),
                    ),
            )
            // Scrollable Main Body
            .child(
                div()
                    .id("showcase-scroll")
                    .flex_1()
                    .w_full()
                    .overflow_y_scroll()
                    .px(px(28.0))
                    .py(px(24.0))
                    .child(
                        div()
                            .w_full()
                            .max_w(px(1060.0))
                            .mx_auto()
                            .flex()
                            .flex_col()
                            .gap(px(24.0))
                            // Live DalyBar Stage
                            .child(
                                div()
                                    .w_full()
                                    .rounded(px(12.0))
                                    .bg(hsla(t.bg.subtle))
                                    .border_1()
                                    .border_color(hsla(t.border.subtle))
                                    .shadow(t.shadow_sm())
                                    .overflow_hidden()
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div()
                                            .w_full()
                                            .when(is_floating, |d| d.px(px(12.0)).pt(px(10.0)))
                                            .child(
                                                DalyBarStrip::new(
                                                    self.snapshot.clone(),
                                                    self.connected_to_core,
                                                )
                                                .on_action(move |req, _, _| bridge.send(req)),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .px(px(16.0))
                                            .py(px(10.0))
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .child(SectionHeader::new("Live DalyBar Preview Stage"))
                                            .child(
                                                div()
                                                    .font_family(t.font_mono.clone())
                                                    .text_size(px(t.typography.xs))
                                                    .text_color(hsla(t.text.muted))
                                                    .child(format!(
                                                        "{} · {}px · {}",
                                                        if is_floating {
                                                            "Floating"
                                                        } else {
                                                            "Edge-to-Edge"
                                                        },
                                                        cfg.bar.height,
                                                        if is_layer_shell_target() {
                                                            "Wayland LayerShell"
                                                        } else {
                                                            "macOS Preview"
                                                        }
                                                    )),
                                            ),
                                    ),
                            )
                            // 2-Column Controls & Gallery
                            .child(
                                div()
                                    .w_full()
                                    .flex()
                                    .items_start()
                                    .gap(px(24.0))
                                    // Left Column: Live Theme Controls
                                    .child(
                                        div()
                                            .w(px(440.0))
                                            .flex()
                                            .flex_col()
                                            .gap(px(20.0))
                                            .child(
                                                SettingsGroup::titled("Live Surface Controls")
                                                    .row(SettingRow::with_desc(
                                                        "Polarity",
                                                        "Dark or Light token set",
                                                        SegmentedControl::new("sc-mode")
                                                            .option(
                                                                "Dark",
                                                                is_dark,
                                                                cx.listener(|v, _, _, cx| {
                                                                    v.snapshot.config.appearance.theme_mode =
                                                                        ThemeMode::Dark;
                                                                    v.apply_config(cx);
                                                                }),
                                                            )
                                                            .option(
                                                                "Light",
                                                                !is_dark,
                                                                cx.listener(|v, _, _, cx| {
                                                                    v.snapshot.config.appearance.theme_mode =
                                                                        ThemeMode::Light;
                                                                    v.apply_config(cx);
                                                                }),
                                                            ),
                                                    ))
                                                    .row(SettingRow::with_desc(
                                                        "Bar Style",
                                                        "Edge-to-Edge or Floating",
                                                        SegmentedControl::new("sc-bar")
                                                            .option(
                                                                "Edge",
                                                                !is_floating,
                                                                cx.listener(|v, _, _, cx| {
                                                                    v.snapshot.config.bar.style =
                                                                        BarStyle::EdgeToEdge;
                                                                    v.apply_config(cx);
                                                                }),
                                                            )
                                                            .option(
                                                                "Float",
                                                                is_floating,
                                                                cx.listener(|v, _, _, cx| {
                                                                    v.snapshot.config.bar.style =
                                                                        BarStyle::Floating;
                                                                    v.apply_config(cx);
                                                                }),
                                                            ),
                                                    ))
                                                    .row(SettingRow::with_desc(
                                                        "Visual Profile",
                                                        "Effect & motion intensity",
                                                        SegmentedControl::new("sc-prof")
                                                            .option(
                                                                "Min",
                                                                cfg.appearance.visual_profile
                                                                    == VisualProfile::Minimal,
                                                                cx.listener(|v, _, _, cx| {
                                                                    v.snapshot.config.apply_visual_profile(
                                                                        VisualProfile::Minimal,
                                                                    );
                                                                    v.apply_config(cx);
                                                                }),
                                                            )
                                                            .option(
                                                                "Bal",
                                                                cfg.appearance.visual_profile
                                                                    == VisualProfile::Balanced,
                                                                cx.listener(|v, _, _, cx| {
                                                                    v.snapshot.config.apply_visual_profile(
                                                                        VisualProfile::Balanced,
                                                                    );
                                                                    v.apply_config(cx);
                                                                }),
                                                            )
                                                            .option(
                                                                "Exp",
                                                                cfg.appearance.visual_profile
                                                                    == VisualProfile::Expressive,
                                                                cx.listener(|v, _, _, cx| {
                                                                    v.snapshot.config.apply_visual_profile(
                                                                        VisualProfile::Expressive,
                                                                    );
                                                                    v.apply_config(cx);
                                                                }),
                                                            ),
                                                    ))
                                                    .row(SettingRow::with_desc(
                                                        "Accent",
                                                        cfg.appearance.accent.clone(),
                                                        div().flex().items_center().gap(px(6.0)).children(
                                                            ACCENT_PRESETS.iter().enumerate().map(|(i, p)| {
                                                                let c = ColorRgba::from_hex(p.hex)
                                                                    .unwrap_or(t.accent.default);
                                                                let sel = cfg
                                                                    .appearance
                                                                    .accent
                                                                    .eq_ignore_ascii_case(p.hex);
                                                                let hex = p.hex.to_string();
                                                                ColorSwatch::new(("sc-sw", i as u64), c, sel)
                                                                    .on_select(cx.listener(move |v, _, _, cx| {
                                                                        v.snapshot.config.appearance.accent =
                                                                            hex.clone();
                                                                        v.apply_config(cx);
                                                                    }))
                                                            }),
                                                        ),
                                                    ))
                                                    .row(SettingRow::plain(
                                                        "Surface Opacity",
                                                        Slider::new(
                                                            "sc-opa",
                                                            cfg.effects.surface_opacity,
                                                            0.6,
                                                            1.0,
                                                            format!(
                                                                "{:.0}%",
                                                                cfg.effects.surface_opacity * 100.0
                                                            ),
                                                        )
                                                        .width(130.0)
                                                        .on_change(cx.listener(|v, val, _, cx| {
                                                            v.snapshot.config.effects.surface_opacity =
                                                                *val;
                                                            v.apply_config(cx);
                                                        })),
                                                    )),
                                            )
                                            .child(
                                                SettingsGroup::titled("Diagnostics")
                                                    .row(SettingRow::plain(
                                                        "Renderer Backend",
                                                        Badge::new(
                                                            self.caps.backend_name.clone(),
                                                            BadgeTone::Neutral,
                                                        ),
                                                    ))
                                                    .row(SettingRow::plain(
                                                        "Active Effects",
                                                        Badge::new(
                                                            if active_effects.is_empty() {
                                                                "Pure Minimal".into()
                                                            } else {
                                                                format!(
                                                                    "{} active",
                                                                    active_effects.len()
                                                                )
                                                            },
                                                            BadgeTone::Accent,
                                                        ),
                                                    ))
                                                    .row(SettingRow::plain(
                                                        "Connected Extensions",
                                                        Badge::new(
                                                            format!(
                                                                "{}",
                                                                self.snapshot.extensions.len()
                                                            ),
                                                            if self.snapshot.extensions.is_empty() {
                                                                BadgeTone::Neutral
                                                            } else {
                                                                BadgeTone::Success
                                                            },
                                                        ),
                                                    )),
                                            ),
                                    )
                                    // Right Column: Widget & Shader Gallery
                                    .child(
                                        div()
                                            .flex_1()
                                            .flex()
                                            .flex_col()
                                            .gap(px(20.0))
                                            .child(
                                                SettingsGroup::titled("Interactive Component Kit")
                                                    .row(SettingRow::with_desc(
                                                        "Buttons & Hierarchy",
                                                        "Primary CTA, Secondary, Ghost, and Danger",
                                                        div()
                                                            .flex()
                                                            .items_center()
                                                            .gap(px(6.0))
                                                            .child(
                                                                Button::new("b1", "Primary")
                                                                    .icon(IconName::Sparkles)
                                                                    .variant(ButtonVariant::Primary)
                                                                    .size(ButtonSize::Sm),
                                                            )
                                                            .child(
                                                                Button::new("b2", "Secondary")
                                                                    .size(ButtonSize::Sm),
                                                            )
                                                            .child(
                                                                Button::new("b3", "Ghost")
                                                                    .variant(ButtonVariant::Ghost)
                                                                    .size(ButtonSize::Sm),
                                                            )
                                                            .child(
                                                                Button::new("b4", "Danger")
                                                                    .variant(ButtonVariant::Danger)
                                                                    .size(ButtonSize::Sm),
                                                            ),
                                                    ))
                                                    .row(SettingRow::with_desc(
                                                        "Switch & Segmented",
                                                        "Tactile binary & multi-choice controls",
                                                        div()
                                                            .flex()
                                                            .items_center()
                                                            .gap(px(12.0))
                                                            .child(
                                                                SegmentedControl::new("demo-seg")
                                                                    .option(
                                                                        "One",
                                                                        self.seg_idx == 0,
                                                                        cx.listener(|v, _, _, cx| {
                                                                            v.seg_idx = 0;
                                                                            cx.notify();
                                                                        }),
                                                                    )
                                                                    .option(
                                                                        "Two",
                                                                        self.seg_idx == 1,
                                                                        cx.listener(|v, _, _, cx| {
                                                                            v.seg_idx = 1;
                                                                            cx.notify();
                                                                        }),
                                                                    ),
                                                            )
                                                            .child(
                                                                Toggle::new(
                                                                    "sample-tog",
                                                                    self.sample_toggle,
                                                                )
                                                                .on_toggle(cx.listener(
                                                                    |v, next, _, cx| {
                                                                        v.sample_toggle = *next;
                                                                        cx.notify();
                                                                    },
                                                                )),
                                                            ),
                                                    ))
                                                    .row(SettingRow::with_desc(
                                                        "Lucide Vector Iconography",
                                                        "1.5px stroke monochrome SVG icons",
                                                        div()
                                                            .flex()
                                                            .items_center()
                                                            .gap(px(10.0))
                                                            .child(Icon::new(IconName::Wifi).size(15.0))
                                                            .child(Icon::new(IconName::Bluetooth).size(15.0))
                                                            .child(Icon::new(IconName::Volume).size(15.0))
                                                            .child(Icon::new(IconName::Brightness).size(15.0))
                                                            .child(Icon::new(IconName::Music).size(15.0).color(t.accent.default))
                                                            .child(Icon::new(IconName::Layers).size(15.0))
                                                            .child(Icon::new(IconName::Keyboard).size(15.0))
                                                            .child(Kbd::new("Super"))
                                                            .child(Kbd::new("Space")),
                                                    )),
                                            )
                                            .child(
                                                SettingsGroup::titled("Spring Motion & Telemetry")
                                                    .row(
                                                        div()
                                                            .p(px(16.0))
                                                            .flex()
                                                            .items_center()
                                                            .gap(px(14.0))
                                                            .child(
                                                                Button::new("tr-spr", "Animate")
                                                                    .icon(IconName::Play)
                                                                    .size(ButtonSize::Sm)
                                                                    .on_click(cx.listener(
                                                                        |v, _, win, cx| {
                                                                            v.trigger_spring(win, cx);
                                                                        },
                                                                    )),
                                                            )
                                                            .child(
                                                                div().flex_1().child(
                                                                    ProgressBar::new(self.spring.value)
                                                                        .height(5.0),
                                                                ),
                                                            )
                                                            .child(MiniBars::new(vec![
                                                                0.25, 0.6, 0.9, 0.45, 0.85, 0.65,
                                                                0.35, 0.75,
                                                            ])),
                                                    ),
                                            )
                                            .child(
                                                SettingsGroup::titled("Validated WGSL Shaders (naga)")
                                                    .rows(self.shaders.list().into_iter().map(|sh| {
                                                        SettingRow::with_desc(
                                                            sh.label.clone(),
                                                            sh.description.clone(),
                                                            Badge::new("Valid", BadgeTone::Success),
                                                        )
                                                        .into_any_element()
                                                    })),
                                            ),
                                    ),
                            ),
                    ),
            )
    }
}

fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let cfg = ConfigStore::new()
        .and_then(|s| s.load_or_create())
        .unwrap_or_default();

    gpui_platform::application()
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(move |cx: &mut App| {
            set_theme(cx, ThemeTokens::from_config(&cfg.appearance, &cfg.effects));
            let opts = ShellSurfaceSpec::desktop_window(
                "dalyshell-showcase",
                "DalyShell Showcase",
                1120.0,
                740.0,
            );
            let cfg_clone = cfg.clone();
            spawn_window(cx, opts, move |_, cx| {
                cx.new(|cx| ShowcaseView::new(cx, cfg_clone))
            });
            cx.activate(true);
        });
}
