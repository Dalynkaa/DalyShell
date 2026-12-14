use daly_config::{ConfigStore, DalyConfig, ThemeMode};
use daly_ipc::{IpcEvent, ShellSnapshot};
use daly_system::{CpuSample, SystemMetrics, sample_system_metrics, terminate_process};
use daly_theme::{ColorRgba, ThemeTokens};
use daly_wayland::{ShellSurfaceSpec, spawn_window};
use daly_widgets::icons::{Icon, IconName};
use daly_widgets::ipc_bridge::{BridgeMsg, CoreIpcBridge};
use daly_widgets::{
    Badge, BadgeTone, Button, ButtonSize, ButtonVariant, SearchField, SectionHeader,
    app_window_border_color, flat_footer_bg, flat_surface_bg, hsla, needs_client_window_rounding,
    overlay_top_inset, set_theme, theme,
};
use gpui::prelude::FluentBuilder;
use gpui::{
    App, AppContext, Context, FocusHandle, Focusable, FontWeight, InteractiveElement, IntoElement,
    KeyDownEvent, MouseButton, ParentElement, QuitMode, Render, StatefulInteractiveElement, Styled,
    Window, div, px,
};
use std::collections::VecDeque;
use std::time::Duration;
use tracing_subscriber::EnvFilter;

const HISTORY_LEN: usize = 32;

struct MonView {
    focus_handle: FocusHandle,
    snapshot: ShellSnapshot,
    metrics: SystemMetrics,
    cpu_history: VecDeque<f32>,
    mem_history: VecDeque<f32>,
    gpu_history: VecDeque<f32>,
    net_rx_kbps: f32,
    net_tx_kbps: f32,
    prev_net: Option<(u64, u64)>,
    filter: String,
    search_focused: bool,
    status_note: Option<String>,
    saw_wayland_focus: bool,
}

impl Focusable for MonView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl MonView {
    fn new(window: &mut Window, cx: &mut Context<Self>, cfg: DalyConfig) -> Self {
        cx.observe_window_activation(window, |view, _, cx| {
            view.saw_wayland_focus = true;
            cx.notify();
        })
        .detach();

        let (init_metrics, init_cpu) = sample_system_metrics(None);
        let init_net = (init_metrics.net_rx_bytes, init_metrics.net_tx_bytes);
        let snapshot = ShellSnapshot::with_config(cfg);
        let (_bridge, mut rx) = CoreIpcBridge::connect();

        // Keep theme & active-window focus in sync with daly-core
        cx.spawn(async move |this, cx| {
            while let Some(msg) = std::future::poll_fn(|w| rx.poll_recv(w)).await {
                let _ = this.update(cx, |view, cx| {
                    match msg {
                        BridgeMsg::Connected(snap)
                        | BridgeMsg::Event(IpcEvent::StateUpdated { snapshot: snap }) => {
                            view.snapshot = *snap;
                        }
                        BridgeMsg::Event(IpcEvent::ConfigUpdated { config }) => {
                            view.snapshot.config = *config;
                        }
                        _ => {}
                    }
                    set_theme(
                        cx,
                        ThemeTokens::from_config(
                            &view.snapshot.config.appearance,
                            &view.snapshot.config.effects,
                        ),
                    );
                    cx.notify();
                });
            }
        })
        .detach();

        // 1-second background telemetry sampler
        cx.spawn(async move |this, cx| {
            let mut prev_cpu: Option<CpuSample> = init_cpu;
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(1200))
                    .await;
                let prev = prev_cpu;
                let (next_metrics, next_cpu) = cx
                    .background_executor()
                    .spawn(async move { sample_system_metrics(prev) })
                    .await;
                prev_cpu = next_cpu;
                if this
                    .update(cx, |view, cx| {
                        if let Some((prx, ptx)) = view.prev_net {
                            view.net_rx_kbps = next_metrics.net_rx_bytes.saturating_sub(prx) as f32
                                / 1024.0
                                / 1.2;
                            view.net_tx_kbps = next_metrics.net_tx_bytes.saturating_sub(ptx) as f32
                                / 1024.0
                                / 1.2;
                        }
                        view.prev_net =
                            Some((next_metrics.net_rx_bytes, next_metrics.net_tx_bytes));

                        let mem_pct = if next_metrics.mem_total_gb > 0.01 {
                            (next_metrics.mem_used_gb / next_metrics.mem_total_gb * 100.0)
                                .clamp(0.0, 100.0)
                        } else {
                            0.0
                        };
                        push_history(&mut view.cpu_history, next_metrics.cpu_percent);
                        push_history(&mut view.mem_history, mem_pct);
                        push_history(
                            &mut view.gpu_history,
                            next_metrics.gpu_util_percent.unwrap_or(0.0),
                        );
                        view.metrics = next_metrics;
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();

        let mut cpu_history = VecDeque::from(vec![0.0; HISTORY_LEN]);
        let mem_pct = if init_metrics.mem_total_gb > 0.01 {
            (init_metrics.mem_used_gb / init_metrics.mem_total_gb * 100.0).clamp(0.0, 100.0)
        } else {
            0.0
        };
        let mut mem_history = VecDeque::from(vec![mem_pct; HISTORY_LEN]);
        let gpu_history = VecDeque::from(vec![
            init_metrics.gpu_util_percent.unwrap_or(0.0);
            HISTORY_LEN
        ]);
        push_history(&mut cpu_history, init_metrics.cpu_percent);
        push_history(&mut mem_history, mem_pct);

        Self {
            focus_handle: cx.focus_handle(),
            snapshot,
            metrics: init_metrics,
            cpu_history,
            mem_history,
            gpu_history,
            net_rx_kbps: 0.0,
            net_tx_kbps: 0.0,
            prev_net: Some(init_net),
            filter: String::new(),
            search_focused: false,
            status_note: None,
            saw_wayland_focus: false,
        }
    }

    fn on_key_down(&mut self, ev: &KeyDownEvent, _window: &mut Window, cx: &mut Context<Self>) {
        let key = ev.keystroke.key.as_str();
        if key == "escape" {
            self.filter.clear();
            self.search_focused = false;
            cx.notify();
            return;
        }
        if !self.search_focused && key == "/" {
            self.search_focused = true;
            cx.notify();
            return;
        }
        if self.search_focused {
            match key {
                "backspace" => {
                    self.filter.pop();
                    cx.notify();
                }
                "enter" => {
                    self.search_focused = false;
                    cx.notify();
                }
                _ => {
                    if !ev.keystroke.modifiers.control
                        && !ev.keystroke.modifiers.platform
                        && let Some(ch) = &ev.keystroke.key_char
                        && !ch.chars().any(char::is_control)
                    {
                        self.filter.push_str(ch);
                        cx.notify();
                    }
                }
            }
        }
    }
}

fn push_history(buf: &mut VecDeque<f32>, v: f32) {
    if buf.len() >= HISTORY_LEN {
        buf.pop_front();
    }
    buf.push_back(v.clamp(0.0, 100.0));
}

fn format_human_uptime(raw: &str) -> String {
    // Convert "336h 27m" -> "14d 0h" for human readability
    if let Some((h_str, rest)) = raw.split_once('h')
        && let Ok(hours) = h_str.trim().parse::<u64>()
        && hours >= 24
    {
        let days = hours / 24;
        let rem_h = hours % 24;
        let _ = rest;
        return format!("{days}d {rem_h}h");
    }
    raw.to_string()
}

fn render_sparkline(
    values: &VecDeque<f32>,
    bar_color: ColorRgba,
    track_bg: ColorRgba,
    is_dark: bool,
) -> impl IntoElement {
    let slot_bg = if is_dark {
        ColorRgba::new(1.0, 1.0, 1.0, 0.032)
    } else {
        ColorRgba::new(0.0, 0.0, 0.0, 0.038)
    };
    div()
        .w_full()
        .h(px(48.0))
        .px(px(7.0))
        .py(px(7.0))
        .rounded(px(7.0))
        .bg(hsla(track_bg))
        .flex()
        .items_end()
        .gap(px(2.5))
        .children(values.iter().map(|v| {
            let pct = (*v / 100.0).clamp(0.0, 1.0);
            let h = if pct > 0.005 {
                (3.0 + pct * 31.0).clamp(3.0, 34.0)
            } else {
                0.0
            };
            let alpha = (0.45 + pct * 0.55).clamp(0.45, 1.0);
            div()
                .flex_1()
                .h_full()
                .rounded(px(2.0))
                .bg(hsla(slot_bg))
                .flex()
                .items_end()
                .when(h > 0.0, |d| {
                    d.child(
                        div()
                            .w_full()
                            .h(px(h))
                            .rounded(px(2.0))
                            .bg(hsla(bar_color.with_alpha(alpha))),
                    )
                })
        }))
}

impl Render for MonView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.focus_handle.is_focused(window) {
            self.focus_handle.focus(window, cx);
        }

        let t = theme(cx);
        let is_dark = t.mode == ThemeMode::Dark;
        let top_inset = overlay_top_inset();
        let canvas_bg = flat_surface_bg(is_dark).with_alpha(1.0);
        let card_bg = if is_dark {
            ColorRgba::new(1.0, 1.0, 1.0, 0.04)
        } else {
            ColorRgba::new(0.0, 0.0, 0.0, 0.036)
        };
        let well_bg = flat_footer_bg(is_dark).with_alpha(1.0);
        let hover = t.hover_bg();
        let mono_bar = if is_dark {
            ColorRgba::from_rgb8(230, 232, 240)
        } else {
            ColorRgba::from_rgb8(22, 24, 30)
        };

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
        let win_active = window.is_window_active()
            || (!self.saw_wayland_focus
                && self
                    .snapshot
                    .active_window
                    .as_ref()
                    .is_some_and(|w| w.pid as u32 == std::process::id()));

        let m = &self.metrics;
        let mem_pct = if m.mem_total_gb > 0.01 {
            (m.mem_used_gb / m.mem_total_gb * 100.0).clamp(0.0, 100.0)
        } else {
            0.0
        };
        let q = self.filter.trim().to_ascii_lowercase();
        let procs: Vec<_> = m
            .processes
            .iter()
            .filter(|p| {
                q.is_empty()
                    || p.name.to_ascii_lowercase().contains(&q)
                    || p.pid.to_string().contains(&q)
            })
            .cloned()
            .collect();

        div()
            .id("daly-mon-root")
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::on_key_down))
            .size_full()
            .bg(hsla(canvas_bg))
            .when(client_rounded, |d| {
                d.rounded(px(win_radius))
                    .overflow_hidden()
                    .when(win_border > 0.0, |d| {
                        d.border(px(win_border))
                            .border_color(hsla(app_window_border_color(win_active, &t)))
                    })
            })
            .text_color(hsla(t.text.primary))
            .font_family(t.font_ui.clone())
            .flex()
            .flex_col()
            // Top Header
            .child(
                div()
                    .w_full()
                    .pt(px(top_inset + 16.0))
                    .pb(px(12.0))
                    .px(px(22.0))
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(10.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.0))
                            .child(Icon::new(IconName::Gauge).size(16.0).color(t.text.secondary))
                            .child(
                                div()
                                    .text_size(px(17.0))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child("DalyMon"),
                            )
                            .when(!m.uptime_label.is_empty(), |d| {
                                d.child(Badge::new(
                                    format!("Up {}", format_human_uptime(&m.uptime_label)),
                                    BadgeTone::Neutral,
                                ))
                            })
                            .when_some(self.status_note.clone(), |d, note| {
                                d.child(Badge::new(note, BadgeTone::Neutral))
                            }),
                    )
                    .child(
                        div()
                            .font_family(t.font_mono.clone())
                            .text_size(px(11.5))
                            .text_color(hsla(t.text.muted))
                            .child(if m.load_avg.is_empty() {
                                "System Monitor".into()
                            } else {
                                format!("Load {}", m.load_avg)
                            }),
                    ),
            )
            // Scrollable Body
            .child(
                div()
                    .id("mon-scroll-body")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(px(22.0))
                    .pb(px(24.0))
                    .flex()
                    .flex_col()
                    .gap(px(16.0))
                    // 2x2 Responsive Telemetry Cards
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .flex_wrap()
                            .gap(px(12.0))
                            // CPU Card
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(240.0))
                                    .p(px(14.0))
                                    .rounded(px(t.radii.md))
                                    .bg(hsla(card_bg))
                                    .flex()
                                    .flex_col()
                                    .gap(px(10.0))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .child(
                                                div()
                                                    .text_size(px(12.0))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(hsla(t.text.secondary))
                                                    .child("Processor"),
                                            )
                                            .child(
                                                div()
                                                    .font_family(t.font_mono.clone())
                                                    .text_size(px(18.0))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .child(format!("{:.0}%", m.cpu_percent)),
                                            ),
                                    )
                                    .child(render_sparkline(
                                        &self.cpu_history,
                                        mono_bar,
                                        well_bg,
                                        is_dark,
                                    ))
                                    .child(
                                        div()
                                            .truncate()
                                            .text_size(px(11.0))
                                            .text_color(hsla(t.text.muted))
                                            .child(match m.cpu_temp_c {
                                                Some(c) => format!("{c:.0}°C · {} threads", std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1)),
                                                None => format!(
                                                    "{} logical threads",
                                                    std::thread::available_parallelism()
                                                        .map(|n| n.get())
                                                        .unwrap_or(1)
                                                ),
                                            }),
                                    ),
                            )
                            // Memory Card
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(240.0))
                                    .p(px(14.0))
                                    .rounded(px(t.radii.md))
                                    .bg(hsla(card_bg))
                                    .flex()
                                    .flex_col()
                                    .gap(px(10.0))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .child(
                                                div()
                                                    .text_size(px(12.0))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(hsla(t.text.secondary))
                                                    .child("Memory"),
                                            )
                                            .child(
                                                div()
                                                    .font_family(t.font_mono.clone())
                                                    .text_size(px(18.0))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .child(format!("{mem_pct:.0}%")),
                                            ),
                                    )
                                    .child(render_sparkline(
                                        &self.mem_history,
                                        t.accent.default,
                                        well_bg,
                                        is_dark,
                                    ))
                                    .child(
                                        div()
                                            .font_family(t.font_mono.clone())
                                            .text_size(px(11.0))
                                            .text_color(hsla(t.text.muted))
                                            .child(format!(
                                                "{:.1} / {:.1} GiB · Swap {:.1} GiB",
                                                m.mem_used_gb, m.mem_total_gb, m.swap_used_gb
                                            )),
                                    ),
                            )
                            // GPU Card (NVIDIA RTX 3060 Ti ready!)
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(240.0))
                                    .p(px(14.0))
                                    .rounded(px(t.radii.md))
                                    .bg(hsla(card_bg))
                                    .flex()
                                    .flex_col()
                                    .gap(px(10.0))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .child(
                                                div()
                                                    .truncate()
                                                    .text_size(px(12.0))
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(hsla(t.text.secondary))
                                                    .child(
                                                        m.gpu_name
                                                            .clone()
                                                            .unwrap_or_else(|| "Graphics (GPU)".into()),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .font_family(t.font_mono.clone())
                                                    .text_size(px(18.0))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .child(match m.gpu_util_percent {
                                                        Some(u) => format!("{u:.0}%"),
                                                        None => "—".into(),
                                                    }),
                                            ),
                                    )
                                    .child(render_sparkline(
                                        &self.gpu_history,
                                        mono_bar,
                                        well_bg,
                                        is_dark,
                                    ))
                                    .child(
                                        div()
                                            .truncate()
                                            .font_family(t.font_mono.clone())
                                            .text_size(px(11.0))
                                            .text_color(hsla(t.text.muted))
                                            .child(match (m.gpu_vram_used_mb, m.gpu_vram_total_mb) {
                                                (Some(u), Some(tot)) => format!(
                                                    "VRAM {u} / {tot} MiB{}",
                                                    m.gpu_temp_c
                                                        .map(|c| format!(" · {c:.0}°C"))
                                                        .unwrap_or_default()
                                                ),
                                                _ => "No NVIDIA GPU detected".into(),
                                            }),
                                    ),
                            )
                            // Network I/O Card
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(240.0))
                                    .p(px(14.0))
                                    .rounded(px(t.radii.md))
                                    .bg(hsla(card_bg))
                                    .flex()
                                    .flex_col()
                                    .justify_between()
                                    .gap(px(10.0))
                                    .child(
                                        div()
                                            .text_size(px(12.0))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(hsla(t.text.secondary))
                                            .child("Network I/O"),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .px(px(10.0))
                                            .py(px(10.0))
                                            .rounded(px(6.0))
                                            .bg(hsla(well_bg))
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_col()
                                                    .gap(px(2.0))
                                                    .child(
                                                        div()
                                                            .text_size(px(10.5))
                                                            .text_color(hsla(t.text.muted))
                                                            .child("Download"),
                                                    )
                                                    .child(
                                                        div()
                                                            .font_family(t.font_mono.clone())
                                                            .text_size(px(13.0))
                                                            .font_weight(FontWeight::SEMIBOLD)
                                                            .child(format!(
                                                                "↓ {:.1} KB/s",
                                                                self.net_rx_kbps
                                                            )),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .flex_col()
                                                    .items_end()
                                                    .gap(px(2.0))
                                                    .child(
                                                        div()
                                                            .text_size(px(10.5))
                                                            .text_color(hsla(t.text.muted))
                                                            .child("Upload"),
                                                    )
                                                    .child(
                                                        div()
                                                            .font_family(t.font_mono.clone())
                                                            .text_size(px(13.0))
                                                            .font_weight(FontWeight::SEMIBOLD)
                                                            .child(format!(
                                                                "↑ {:.1} KB/s",
                                                                self.net_tx_kbps
                                                            )),
                                                    ),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .font_family(t.font_mono.clone())
                                            .text_size(px(11.0))
                                            .text_color(hsla(t.text.muted))
                                            .child(format!(
                                                "Total ↓ {:.1} MiB · ↑ {:.1} MiB",
                                                m.net_rx_bytes as f64 / (1024.0 * 1024.0),
                                                m.net_tx_bytes as f64 / (1024.0 * 1024.0)
                                            )),
                                    ),
                            ),
                    )
                    // Top Processes Section
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(10.0))
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(10.0))
                                    .child(SectionHeader::new("Top Processes by Memory"))
                                    .child(
                                        div()
                                            .id("mon-search-wrap")
                                            .w(px(240.0))
                                            .cursor_text()
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|v, _, _, cx| {
                                                    v.search_focused = true;
                                                    cx.notify();
                                                }),
                                            )
                                            .child(
                                                SearchField::new(
                                                    "mon-search",
                                                    self.filter.clone(),
                                                    "Filter processes… (/)",
                                                )
                                                .focused(self.search_focused)
                                                .on_clear(
                                                    cx.listener(|v, _, _, cx| {
                                                        v.filter.clear();
                                                        v.search_focused = false;
                                                        cx.notify();
                                                    }),
                                                ),
                                            ),
                                    ),
                            )
                            .child(
                                div()
                                    .w_full()
                                    .rounded(px(t.radii.md))
                                    .bg(hsla(card_bg))
                                    .p(px(6.0))
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.0))
                                    // Quiet column header row
                                    .child(
                                        div()
                                            .w_full()
                                            .h(px(24.0))
                                            .px(px(10.0))
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .text_size(px(10.0))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(hsla(t.text.muted))
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(10.0))
                                                    .child(div().w(px(54.0)).child("PID"))
                                                    .child("PROCESS"),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(12.0))
                                                    .child("MEMORY")
                                                    .child(div().w(px(42.0))),
                                            ),
                                    )
                                    .when(procs.is_empty(), |d| {
                                        d.child(
                                            div()
                                                .p(px(14.0))
                                                .text_size(px(12.0))
                                                .text_color(hsla(t.text.muted))
                                                .child("No matching processes."),
                                        )
                                    })
                                    .children(procs.into_iter().enumerate().map(|(idx, p)| {
                                        let pid = p.pid;
                                        let pname = p.name.clone();
                                        div()
                                            .id(("proc-row", idx as u64))
                                            .w_full()
                                            .h(px(34.0))
                                            .px(px(10.0))
                                            .rounded(px(t.radii.xs))
                                            .hover(move |s| s.bg(hsla(hover)))
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .gap(px(10.0))
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(10.0))
                                                    .min_w_0()
                                                    .flex_1()
                                                    .child(
                                                        div()
                                                            .w(px(54.0))
                                                            .font_family(t.font_mono.clone())
                                                            .text_size(px(11.0))
                                                            .text_color(hsla(t.text.muted))
                                                            .child(format!("{pid}")),
                                                    )
                                                    .child(
                                                        div()
                                                            .truncate()
                                                            .text_size(px(12.5))
                                                            .font_weight(FontWeight::MEDIUM)
                                                            .child(p.name),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(12.0))
                                                    .flex_shrink_0()
                                                    .child(
                                                        div()
                                                            .font_family(t.font_mono.clone())
                                                            .text_size(px(11.5))
                                                            .text_color(hsla(t.text.secondary))
                                                            .child(format!("{:.1} MiB", p.mem_mb)),
                                                    )
                                                    .child(
                                                        Button::new(("proc-kill", idx as u64), "End")
                                                            .variant(ButtonVariant::Ghost)
                                                            .size(ButtonSize::Sm)
                                                            .on_click(cx.listener(
                                                                move |v, _, _, cx| {
                                                                    match terminate_process(pid) {
                                                                        Ok(()) => {
                                                                            v.status_note = Some(
                                                                                format!(
                                                                                    "Ended {pname} ({pid})"
                                                                                ),
                                                                            );
                                                                        }
                                                                        Err(e) => {
                                                                            v.status_note = Some(e);
                                                                        }
                                                                    }
                                                                    cx.notify();
                                                                },
                                                            )),
                                                    ),
                                            )
                                    })),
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
            let opts =
                ShellSurfaceSpec::desktop_window("dalyshell-mon", "DalyMon", 900.0, 640.0);
            let cfg_clone = cfg.clone();
            spawn_window(cx, opts, move |win, cx| {
                cx.new(|cx| MonView::new(win, cx, cfg_clone))
            });
            cx.activate(true);
        });
}
