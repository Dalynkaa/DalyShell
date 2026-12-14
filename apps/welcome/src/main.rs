//! `DalyWelcome` — Minimalist 3-step First-Run Setup Wizard for DalyShell.

use daly_config::{BarStyle, ConfigStore, DalyConfig, ThemeMode};
use daly_hyprland::HyprlandConfigGenerator;
use daly_ipc::{IpcEvent, IpcRequest, ShellSnapshot};
use daly_system::{
    ServiceAvailability, apply_wallpaper, command_exists, probe_host_info, sample_system_metrics,
    scan_wallpaper_folders,
};
use daly_theme::{ColorRgba, ThemeTokens, wallpaper::generate_bundled_wallpapers};
use daly_wayland::{ShellSurfaceSpec, spawn_window};
use daly_widgets::ipc_bridge::{BridgeMsg, CoreIpcBridge};
use daly_widgets::{
    Badge, BadgeTone, Button, ButtonSize, ButtonVariant, Kbd, SegmentedControl,
    app_window_border_color, flat_header_bg, flat_surface_bg_themed, hsla,
    needs_client_window_rounding, set_theme, theme,
};
use gpui::prelude::FluentBuilder;
use gpui::{
    App, AppContext, Context, FocusHandle, Focusable, FontWeight, InteractiveElement, IntoElement,
    KeyDownEvent, MouseButton, ObjectFit, ParentElement, QuitMode, Render, Styled, StyledImage,
    Window, div, img, px,
};
use std::path::PathBuf;
use tracing_subscriber::EnvFilter;

const ACCENT_PRESETS: &[(&str, &str)] = &[
    ("Slate", "#A78BFA"),
    ("Ice", "#60A5FA"),
    ("Mint", "#34D399"),
    ("Amber", "#FBBF24"),
    ("Coral", "#F87171"),
    ("Mono", "#E4E6EC"),
];

struct WelcomeView {
    focus_handle: FocusHandle,
    snapshot: ShellSnapshot,
    bridge: CoreIpcBridge,
    connected_to_core: bool,
    step: usize,
    wallpapers: Vec<PathBuf>,
    gpu_name: Option<String>,
    host_os: String,
    host_cpu: String,
    host_ram: String,
    tool_checks: Vec<(&'static str, bool)>,
    status_note: Option<String>,
    saw_wayland_focus: bool,
}

impl Focusable for WelcomeView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl WelcomeView {
    fn new(window: &mut Window, cx: &mut Context<Self>, cfg: DalyConfig) -> Self {
        cx.observe_window_activation(window, |view, _, cx| {
            view.saw_wayland_focus = true;
            cx.notify();
        })
        .detach();

        let (bridge, mut rx) = CoreIpcBridge::connect();
        let snapshot = ShellSnapshot::with_config(cfg.clone());

        cx.spawn(async move |this, cx| {
            while let Some(msg) = std::future::poll_fn(|w| rx.poll_recv(w)).await {
                let _ = this.update(cx, |v, cx| {
                    match msg {
                        BridgeMsg::Connected(snap) => {
                            v.connected_to_core = true;
                            v.snapshot = *snap;
                        }
                        BridgeMsg::Event(IpcEvent::StateUpdated { snapshot }) => {
                            v.snapshot = *snapshot;
                        }
                        BridgeMsg::Event(IpcEvent::ConfigUpdated { config }) => {
                            v.snapshot.config = *config;
                        }
                        _ => {}
                    }
                    set_theme(
                        cx,
                        ThemeTokens::from_config(
                            &v.snapshot.config.appearance,
                            &v.snapshot.config.effects,
                        ),
                    );
                    cx.notify();
                });
            }
        })
        .detach();

        let wallpapers: Vec<PathBuf> = scan_wallpaper_folders(&cfg.wallpaper.folder_paths)
            .into_iter()
            .filter(|p| !daly_system::is_video_wallpaper(p))
            .take(4)
            .collect();
        if wallpapers.is_empty()
            && let Some(first_dir) = cfg.wallpaper.folder_paths.first().cloned()
        {
            let folders = cfg.wallpaper.folder_paths.clone();
            cx.spawn(async move |this, cx| {
                let generated = cx
                    .background_executor()
                    .spawn(async move {
                        let expanded = if let Some(rest) = first_dir.strip_prefix("~/")
                            && let Ok(home) = std::env::var("HOME")
                        {
                            PathBuf::from(home).join(rest)
                        } else {
                            PathBuf::from(first_dir)
                        };
                        let _ = generate_bundled_wallpapers(&expanded);
                        scan_wallpaper_folders(&folders)
                            .into_iter()
                            .filter(|p| !daly_system::is_video_wallpaper(p))
                            .take(4)
                            .collect::<Vec<_>>()
                    })
                    .await;
                let _ = this.update(cx, |v, cx| {
                    v.wallpapers = generated;
                    cx.notify();
                });
            })
            .detach();
        }

        let host = probe_host_info();
        let (metrics, _) = sample_system_metrics(None);
        let tool_checks = vec![
            ("swww (Wallpapers)", command_exists("swww")),
            ("mpvpaper (Live Video)", command_exists("mpvpaper")),
            ("tesseract (Shot OCR)", command_exists("tesseract")),
            ("flatpak (Flathub)", command_exists("flatpak")),
            (
                "AUR (paru / yay)",
                command_exists("paru") || command_exists("yay"),
            ),
            ("hyprlock (DalyLock)", command_exists("hyprlock")),
        ];

        Self {
            focus_handle: cx.focus_handle(),
            snapshot,
            bridge,
            connected_to_core: false,
            step: 0,
            wallpapers,
            gpu_name: metrics.gpu_name,
            host_os: host.os_name,
            host_cpu: host.cpu_model,
            host_ram: host.memory_total_gb,
            tool_checks,
            status_note: None,
            saw_wayland_focus: false,
        }
    }

    fn commit_config(&mut self, cx: &mut Context<Self>) {
        set_theme(
            cx,
            ThemeTokens::from_config(
                &self.snapshot.config.appearance,
                &self.snapshot.config.effects,
            ),
        );
        if self.connected_to_core {
            self.bridge.send(IpcRequest::UpdateConfig {
                config: Box::new(self.snapshot.config.clone()),
            });
        } else if let Ok(store) = ConfigStore::new() {
            let _ = store.save(&self.snapshot.config);
            let _ = HyprlandConfigGenerator::write_all(
                &store.generated_hypr_dir(),
                &self.snapshot.config,
            );
        }
        cx.notify();
    }

    fn finish(&mut self, cx: &mut Context<Self>) {
        self.snapshot.config.performance.welcome_completed = true;
        self.commit_config(cx);
        cx.quit();
    }

    fn on_key_down(&mut self, ev: &KeyDownEvent, _window: &mut Window, cx: &mut Context<Self>) {
        match ev.keystroke.key.as_str() {
            "escape" => cx.quit(),
            "right" | "enter" => {
                if self.step < 2 {
                    self.step += 1;
                    cx.notify();
                } else {
                    self.finish(cx);
                }
            }
            "left" if self.step > 0 => {
                self.step -= 1;
                cx.notify();
            }
            _ => {}
        }
    }
}

impl Render for WelcomeView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.focus_handle.is_focused(window) {
            self.focus_handle.focus(window, cx);
        }

        let t = theme(cx);
        let is_dark = t.mode == ThemeMode::Dark;
        let client_rounded = needs_client_window_rounding();
        let win_radius = if client_rounded {
            self.snapshot.config.window_management.rounding as f32
        } else {
            0.0
        };
        let win_border = if client_rounded {
            self.snapshot.config.window_management.border_size as f32
        } else {
            0.0
        };
        let inner_radius = (win_radius - win_border).max(0.0);
        let win_active = window.is_window_active()
            || (!self.saw_wayland_focus
                && self
                    .snapshot
                    .active_window
                    .as_ref()
                    .is_some_and(|w| w.pid as u32 == std::process::id()));
        let cfg = &self.snapshot.config;

        let card_bg = if is_dark {
            ColorRgba::new(1.0, 1.0, 1.0, 0.038)
        } else {
            ColorRgba::new(0.0, 0.0, 0.0, 0.035)
        };
        let pill_bg = if is_dark {
            ColorRgba::new(1.0, 1.0, 1.0, 0.06)
        } else {
            ColorRgba::new(0.0, 0.0, 0.0, 0.055)
        };

        let steps = ["1 · Look & Bar", "2 · Hardware", "3 · Shortcuts"];

        div()
            .id("daly-welcome-root")
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::on_key_down))
            .size_full()
            .bg(hsla(flat_surface_bg_themed(&t)))
            .when(client_rounded, |d| {
                d.rounded(px(win_radius))
                    .overflow_hidden()
                    .when(win_border > 0.0, |d| {
                        d.border(px(win_border))
                            .border_color(hsla(app_window_border_color(win_active, &t)))
                    })
            })
            .font_family(t.font_ui.clone())
            .text_color(hsla(t.text.primary))
            .flex()
            .flex_col()
            // Top Minimal Stepper Header
            .child(
                div()
                    .w_full()
                    .h(px(58.0))
                    .px(px(24.0))
                    .bg(hsla(flat_header_bg(is_dark)))
                    .when(client_rounded && inner_radius > 0.0, |d| {
                        d.rounded_t(px(inner_radius))
                    })
                    .flex()
                    .items_center()
                    .justify_between()
                    .flex_shrink_0()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(1.0))
                            .child(
                                div()
                                    .text_size(px(15.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child("Welcome to DalyShell"),
                            )
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(hsla(t.text.muted))
                                    .child("Flat Wayland desktop for Arch Linux & Hyprland"),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .children(steps.into_iter().enumerate().map(|(idx, lbl)| {
                                let active = self.step == idx;
                                let done = idx < self.step;
                                div()
                                    .id(("wel-step", idx as u64))
                                    .h(px(26.0))
                                    .px(px(10.0))
                                    .rounded(px(7.0))
                                    .bg(hsla(if active {
                                        t.accent.default.with_alpha(0.20)
                                    } else {
                                        pill_bg
                                    }))
                                    .cursor_pointer()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |v, _, _, cx| {
                                            v.step = idx;
                                            cx.notify();
                                        }),
                                    )
                                    .flex()
                                    .items_center()
                                    .text_size(px(11.5))
                                    .font_weight(if active {
                                        FontWeight::MEDIUM
                                    } else {
                                        FontWeight::NORMAL
                                    })
                                    .text_color(hsla(if active {
                                        t.text.primary
                                    } else if done {
                                        t.accent.default
                                    } else {
                                        t.text.muted
                                    }))
                                    .child(lbl)
                            })),
                    ),
            )
            // Main Step Body
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .p(px(24.0))
                    .flex()
                    .flex_col()
                    .gap(px(16.0))
                    // STEP 1: Appearance, Bar Style, Starter Wallpaper
                    .when(self.step == 0, |d| {
                        let cur_wp = cfg.wallpaper.current_path.as_deref();
                        d.child(
                            div()
                                .rounded(px(12.0))
                                .bg(hsla(card_bg))
                                .p(px(16.0))
                                .flex()
                                .flex_col()
                                .gap(px(14.0))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .child(
                                            div()
                                                .text_size(px(13.0))
                                                .font_weight(FontWeight::MEDIUM)
                                                .child("Theme Mode"),
                                        )
                                        .child(
                                            SegmentedControl::new("wel-mode")
                                                .option(
                                                    "Dark",
                                                    cfg.appearance.theme_mode == ThemeMode::Dark,
                                                    cx.listener(|v, _, _, cx| {
                                                        v.snapshot.config.appearance.theme_mode =
                                                            ThemeMode::Dark;
                                                        v.commit_config(cx);
                                                    }),
                                                )
                                                .option(
                                                    "Light",
                                                    cfg.appearance.theme_mode == ThemeMode::Light,
                                                    cx.listener(|v, _, _, cx| {
                                                        v.snapshot.config.appearance.theme_mode =
                                                            ThemeMode::Light;
                                                        v.commit_config(cx);
                                                    }),
                                                ),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .child(
                                            div()
                                                .text_size(px(13.0))
                                                .font_weight(FontWeight::MEDIUM)
                                                .child("DalyBar Style"),
                                        )
                                        .child(
                                            SegmentedControl::new("wel-bar")
                                                .option(
                                                    "Edge-to-Edge",
                                                    cfg.bar.style == BarStyle::EdgeToEdge,
                                                    cx.listener(|v, _, _, cx| {
                                                        v.snapshot.config.bar.style =
                                                            BarStyle::EdgeToEdge;
                                                        v.commit_config(cx);
                                                    }),
                                                )
                                                .option(
                                                    "Floating",
                                                    cfg.bar.style == BarStyle::Floating,
                                                    cx.listener(|v, _, _, cx| {
                                                        v.snapshot.config.bar.style =
                                                            BarStyle::Floating;
                                                        v.commit_config(cx);
                                                    }),
                                                )
                                                .option(
                                                    "Split Islands",
                                                    cfg.bar.style == BarStyle::SplitIslands,
                                                    cx.listener(|v, _, _, cx| {
                                                        v.snapshot.config.bar.style =
                                                            BarStyle::SplitIslands;
                                                        v.commit_config(cx);
                                                    }),
                                                ),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .child(
                                            div()
                                                .text_size(px(13.0))
                                                .font_weight(FontWeight::MEDIUM)
                                                .child("Accent Color"),
                                        )
                                        .child(
                                            div().flex().items_center().gap(px(8.0)).children(
                                                ACCENT_PRESETS.iter().map(|(name, hex)| {
                                                    let active = cfg
                                                        .appearance
                                                        .accent
                                                        .eq_ignore_ascii_case(hex);
                                                    let col = ColorRgba::from_hex(hex)
                                                        .unwrap_or(t.accent.default);
                                                    let h = (*hex).to_string();
                                                    div()
                                                        .id(gpui::ElementId::Name(
                                                            format!("wel-acc-{name}").into(),
                                                        ))
                                                        .w(px(20.0))
                                                        .h(px(20.0))
                                                        .rounded_full()
                                                        .bg(hsla(col))
                                                        .when(active, |d| {
                                                            d.border_2()
                                                                .border_color(hsla(t.text.primary))
                                                        })
                                                        .cursor_pointer()
                                                        .on_mouse_down(
                                                            MouseButton::Left,
                                                            cx.listener(move |v, _, _, cx| {
                                                                v.snapshot
                                                                    .config
                                                                    .appearance
                                                                    .accent = h.clone();
                                                                v.commit_config(cx);
                                                            }),
                                                        )
                                                }),
                                            ),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .text_size(px(12.5))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(hsla(t.text.secondary))
                                        .child("Pick a Starter Wallpaper"),
                                )
                                .child(
                                    div().flex().gap(px(10.0)).children(
                                        self.wallpapers.clone().into_iter().enumerate().map(
                                            |(idx, p)| {
                                                let p_str = p.to_string_lossy().to_string();
                                                let selected = cur_wp == Some(p_str.as_str());
                                                let p_click = p.clone();
                                                let wp_label = p
                                                    .file_stem()
                                                    .and_then(|s| s.to_str())
                                                    .unwrap_or("Wallpaper")
                                                    .trim_start_matches(|c: char| c.is_ascii_digit() || c == '-' || c == '_')
                                                    .replace(['-', '_'], " ");
                                                div()
                                                    .id(("wel-wp", idx as u64))
                                                    .flex_1()
                                                    .rounded(px(10.0))
                                                    .overflow_hidden()
                                                    .bg(hsla(card_bg))
                                                    .when(selected, |d| {
                                                        d.border_2()
                                                            .border_color(hsla(t.accent.default))
                                                    })
                                                    .cursor_pointer()
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(move |v, _, _, cx| {
                                                            let fit = v.snapshot.config.wallpaper.fit_mode;
                                                            let tr = v.snapshot.config.wallpaper.transition;
                                                            let ms = v.snapshot.config.wallpaper.transition_ms;
                                                            let _ = apply_wallpaper(&p_click, fit, tr, ms);
                                                            v.snapshot.config.wallpaper.current_path =
                                                                Some(p_click.to_string_lossy().to_string());
                                                            v.status_note = Some("Wallpaper applied".into());
                                                            v.commit_config(cx);
                                                        }),
                                                    )
                                                    .flex()
                                                    .flex_col()
                                                    .child(
                                                        div()
                                                            .w_full()
                                                            .h(px(152.0))
                                                            .overflow_hidden()
                                                            .child(
                                                                img(p)
                                                                    .size_full()
                                                                    .rounded_t(px(if selected { 8.0 } else { 10.0 }))
                                                                    .object_fit(ObjectFit::Cover),
                                                            ),
                                                    )
                                                    .child(
                                                        div()
                                                            .px(px(10.0))
                                                            .py(px(8.0))
                                                            .truncate()
                                                            .text_size(px(11.5))
                                                            .font_weight(FontWeight::MEDIUM)
                                                            .text_color(hsla(t.text.secondary))
                                                            .child(wp_label),
                                                    )
                                            },
                                        ),
                                    ),
                                ),
                        )
                    })
                    // STEP 2: Hardware & Ecosystem Verification
                    .when(self.step == 1, |d| {
                        let sys = &self.snapshot.system;
                        let gpu_label = self
                            .gpu_name
                            .clone()
                            .unwrap_or_else(|| "System GPU / Wayland".into());
                        let audio_ok =
                            matches!(sys.audio.availability, ServiceAvailability::Available);
                        let net_ok =
                            matches!(sys.network.availability, ServiceAvailability::Available);
                        let mon_label = self
                            .snapshot
                            .monitors
                            .first()
                            .map(|m| {
                                format!(
                                    "{} · {}×{} @ {:.0}Hz",
                                    m.name, m.width, m.height, m.refresh_rate
                                )
                            })
                            .unwrap_or_else(|| "Wayland Display".into());

                        d.child(
                            div()
                                .rounded(px(12.0))
                                .bg(hsla(card_bg))
                                .p(px(16.0))
                                .flex()
                                .flex_col()
                                .gap(px(9.0))
                                .child(
                                    div()
                                        .text_size(px(12.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child("Detected Hardware"),
                                )
                                .children([
                                    ("OS", self.host_os.clone()),
                                    ("GPU", gpu_label),
                                    ("Display", mon_label),
                                    ("Processor", self.host_cpu.clone()),
                                    ("Memory", self.host_ram.clone()),
                                ].into_iter().map(|(k, val)| {
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .child(
                                            div()
                                                .text_size(px(12.0))
                                                .text_color(hsla(t.text.muted))
                                                .child(k),
                                        )
                                        .child(
                                            div()
                                                .font_family(t.font_mono.clone())
                                                .text_size(px(11.5))
                                                .text_color(hsla(t.text.primary))
                                                .child(val),
                                        )
                                })),
                        )
                        .child(
                            div()
                                .rounded(px(12.0))
                                .bg(hsla(card_bg))
                                .p(px(16.0))
                                .flex()
                                .flex_col()
                                .gap(px(10.0))
                                .child(
                                    div()
                                        .text_size(px(12.5))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child("Services & Companion Tools"),
                                )
                                .child(
                                    div().flex().flex_wrap().gap(px(8.0)).children(
                                        [("PipeWire Audio", audio_ok), ("NetworkManager", net_ok)]
                                            .into_iter()
                                            .chain(self.tool_checks.iter().copied())
                                            .map(|(lbl, ok)| {
                                                div()
                                                    .h(px(28.0))
                                                    .px(px(10.0))
                                                    .rounded(px(7.0))
                                                    .bg(hsla(pill_bg))
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(6.0))
                                                    .child(
                                                        div()
                                                            .w(px(6.0))
                                                            .h(px(6.0))
                                                            .rounded_full()
                                                            .bg(hsla(if ok {
                                                                t.status.success
                                                            } else {
                                                                t.text.muted
                                                            })),
                                                    )
                                                    .child(
                                                        div()
                                                            .text_size(px(11.5))
                                                            .text_color(hsla(if ok {
                                                                t.text.primary
                                                            } else {
                                                                t.text.muted
                                                            }))
                                                            .child(lbl),
                                                    )
                                            }),
                                    ),
                                ),
                        )
                    })
                    // STEP 3: Essential Shortcuts & Finish
                    .when(self.step == 2, |d| {
                        let shortcuts = [
                            ("DalyLauncher", "Apps, emoji, math & shell", &["Super", "Space"][..]),
                            ("DalyPaper", "Wallpapers & dynamic theme", &["Super", "W"]),
                            ("Control Center", "Audio mixer, Wi-Fi, VPN & Game Mode", &["Super", "C"]),
                            ("DalyShot", "Screenshots, OCR & Annotator", &["Super", "Shift", "S"]),
                            ("DalyPkg", "Arch, AUR & Flatpak packages", &["Super", "Shift", "P"]),
                            ("Scratchpad", "Toggle floating quick workspace", &["Super", "`"]),
                        ];
                        d.child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap(px(10.0))
                                .children(shortcuts.into_iter().map(|(title, desc, keys)| {
                                    div()
                                        .w(px(356.0))
                                        .p(px(14.0))
                                        .rounded(px(12.0))
                                        .bg(hsla(card_bg))
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap(px(10.0))
                                        .child(
                                            div()
                                                .flex()
                                                .flex_col()
                                                .gap(px(2.0))
                                                .child(
                                                    div()
                                                        .text_size(px(13.0))
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .child(title),
                                                )
                                                .child(
                                                    div()
                                                        .text_size(px(11.0))
                                                        .text_color(hsla(t.text.muted))
                                                        .child(desc),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(px(3.0))
                                                .children(keys.iter().map(|k| Kbd::new(*k))),
                                        )
                                })),
                        )
                        .child(
                            div()
                                .rounded(px(12.0))
                                .bg(hsla(card_bg))
                                .p(px(14.0))
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .text_color(hsla(t.text.secondary))
                                        .child("Everything is saved to ~/.config/dalyshell/config.toml and synced to Hyprland."),
                                )
                                .child(Badge::new("Ready", BadgeTone::Success)),
                        )
                    }),
            )
            // Bottom Navigation Footer
            .child(
                div()
                    .w_full()
                    .h(px(58.0))
                    .px(px(24.0))
                    .bg(hsla(flat_header_bg(is_dark)))
                    .when(client_rounded && inner_radius > 0.0, |d| {
                        d.rounded_b(px(inner_radius))
                    })
                    .flex()
                    .items_center()
                    .justify_between()
                    .flex_shrink_0()
                    .child(
                        div()
                            .text_size(px(11.5))
                            .text_color(hsla(t.text.muted))
                            .child(
                                self.status_note
                                    .clone()
                                    .unwrap_or_else(|| format!("Step {} of 3", self.step + 1)),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .when(self.step > 0, |d| {
                                d.child(
                                    Button::new("wel-back", "Back")
                                        .variant(ButtonVariant::Ghost)
                                        .size(ButtonSize::Md)
                                        .on_click(cx.listener(|v, _, _, cx| {
                                            v.step = v.step.saturating_sub(1);
                                            cx.notify();
                                        })),
                                )
                            })
                            .child(if self.step < 2 {
                                Button::new("wel-next", "Continue")
                                    .variant(ButtonVariant::Primary)
                                    .size(ButtonSize::Md)
                                    .on_click(cx.listener(|v, _, _, cx| {
                                        v.step = (v.step + 1).min(2);
                                        cx.notify();
                                    }))
                            } else {
                                Button::new("wel-finish", "Start DalyShell")
                                    .variant(ButtonVariant::Primary)
                                    .size(ButtonSize::Md)
                                    .on_click(cx.listener(|v, _, _, cx| {
                                        v.finish(cx);
                                    }))
                            }),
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
            let spec = ShellSurfaceSpec::desktop_window(
                "dalyshell-welcome",
                "Welcome to DalyShell",
                780.0,
                560.0,
            );
            let cfg_clone = cfg.clone();
            spawn_window(cx, spec, move |window, cx| {
                cx.new(|cx| WelcomeView::new(window, cx, cfg_clone))
            });
            cx.activate(true);
        });
}
