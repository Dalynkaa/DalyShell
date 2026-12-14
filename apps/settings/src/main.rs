use daly_animation::{FrameClock, SpringParams, SpringState};
use daly_config::{
    BarPosition, BarStyle, ConfigStore, DalyConfig, LayoutKind, MonitorLayoutConfig, SpringPreset,
    StartupEntry, ThemeMode, VisualProfile, WindowRuleConfig,
};
use daly_hyprland::{CompositorStatus, HyprlandConfigGenerator};
use daly_ipc::{IpcEvent, IpcRequest, ShellSnapshot};
use daly_renderer::ShaderRegistry;
use daly_system::{
    BluetoothDevice, HostInfo, ServiceAvailability, WifiNetwork, apply_monitor_layout_atomic,
    apply_night_light, connect_wifi_ssid, identify_monitors, launch_command,
    list_bluetooth_devices, monitor_logical_size, parse_monitor_modes, play_test_sound,
    probe_host_info, resolve_monitor_layout, scan_wifi_networks, set_audio_muted, set_audio_volume,
    set_bluetooth_device_connected, set_bluetooth_enabled, set_brightness_percent,
    set_default_audio_node, set_mic_muted, set_mic_volume, set_wifi_enabled,
    snap_monitor_during_drag,
};
use daly_theme::{ACCENT_PRESETS, ColorRgba, ThemeTokens};
use daly_wayland::{ShellSurfaceSpec, spawn_window};
use daly_widgets::bar_view::DalyBarStrip;
use daly_widgets::icons::{Icon, IconName};
use daly_widgets::ipc_bridge::{BridgeMsg, CoreIpcBridge};
use daly_widgets::{
    Badge, BadgeTone, Button, ButtonSize, ButtonVariant, ColorSwatch, ProgressBar, SearchField,
    SectionHeader, SegmentedControl, SettingRow, SettingsGroup, Slider, Toggle,
    app_window_border_color, hsla, is_slider_dragging, needs_client_window_rounding, overlay_top_inset, set_theme, theme,
};
use gpui::prelude::FluentBuilder;
use gpui::{
    App, AppContext, Context, FocusHandle, Focusable, FontWeight, InteractiveElement, IntoElement,
    KeyDownEvent, ParentElement, QuitMode, Render, StatefulInteractiveElement, Styled, Window, div,
    px,
};
use tracing_subscriber::EnvFilter;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SettingsCategory {
    Appearance,
    WindowManagement,
    Animations,
    VisualEffects,
    Display,
    Workspaces,
    KeyboardShortcuts,
    Panels,
    Notifications,
    Audio,
    Network,
    Bluetooth,
    StartupApplications,
    Performance,
    Extensions,
    About,
}

impl SettingsCategory {
    const ALL: &'static [Self] = &[
        Self::Appearance,
        Self::WindowManagement,
        Self::Animations,
        Self::VisualEffects,
        Self::Display,
        Self::Workspaces,
        Self::KeyboardShortcuts,
        Self::Panels,
        Self::Notifications,
        Self::Audio,
        Self::Network,
        Self::Bluetooth,
        Self::StartupApplications,
        Self::Performance,
        Self::Extensions,
        Self::About,
    ];

    fn title(self) -> &'static str {
        match self {
            Self::Appearance => "Appearance",
            Self::WindowManagement => "Window Management",
            Self::Animations => "Animations",
            Self::VisualEffects => "Visual Effects",
            Self::Display => "Display",
            Self::Workspaces => "Workspaces",
            Self::KeyboardShortcuts => "Keyboard Shortcuts",
            Self::Panels => "Panels & Launcher",
            Self::Notifications => "Notifications",
            Self::Audio => "Sound",
            Self::Network => "Network",
            Self::Bluetooth => "Bluetooth",
            Self::StartupApplications => "Startup Apps",
            Self::Performance => "Performance",
            Self::Extensions => "Extensions",
            Self::About => "About",
        }
    }

    fn subtitle(self) -> &'static str {
        match self {
            Self::Appearance => "Theme polarity, accent colors, typography, and surface geometry.",
            Self::WindowManagement => {
                "Hyprland tiling layouts, gaps, rounding, borders, and rules."
            }
            Self::Animations => "macOS-grade spring curves and global transition speed.",
            Self::VisualEffects => {
                "Visual intensity profiles, compositor blur, shadows, and shaders."
            }
            Self::Display => "Brightness, Night Light warmth, and live monitor scaling.",
            Self::Workspaces => "Assign default tiling layouts independently per workspace.",
            Self::KeyboardShortcuts => "Centralized bindings synchronized live with Hyprland.",
            Self::Panels => "Configure DalyBar placement, modules, and DalyLauncher behavior.",
            Self::Notifications => "Do Not Disturb, toast timing, stacking, and muted apps.",
            Self::Audio => "PipeWire output/input volume, mute, device selection, and feedback.",
            Self::Network => "Wi-Fi radio, network discovery, IP diagnostics, and bar display.",
            Self::Bluetooth => "BlueZ controller power, paired devices, and battery status.",
            Self::StartupApplications => {
                "Programs launched automatically with your Wayland session."
            }
            Self::Performance => "Standby resident surfaces, FFT gating, and live resource usage.",
            Self::Extensions => "Open IPC extension protocol, DalyWave, and built-in MPRIS2.",
            Self::About => "System hardware diagnostics, compositor info, and config management.",
        }
    }

    fn icon(self) -> IconName {
        match self {
            Self::Appearance => IconName::Palette,
            Self::WindowManagement => IconName::LayoutDashboard,
            Self::Animations => IconName::Sparkles,
            Self::VisualEffects => IconName::Sliders,
            Self::Display => IconName::Monitor,
            Self::Workspaces => IconName::Grid,
            Self::KeyboardShortcuts => IconName::Keyboard,
            Self::Panels => IconName::PanelTop,
            Self::Notifications => IconName::Bell,
            Self::Audio => IconName::Volume,
            Self::Network => IconName::Wifi,
            Self::Bluetooth => IconName::Bluetooth,
            Self::StartupApplications => IconName::Rocket,
            Self::Performance => IconName::Gauge,
            Self::Extensions => IconName::Puzzle,
            Self::About => IconName::Info,
        }
    }

    fn group(self) -> &'static str {
        match self {
            Self::Appearance | Self::WindowManagement | Self::Animations | Self::VisualEffects => {
                "Look & Tiling"
            }
            Self::Display | Self::Workspaces | Self::KeyboardShortcuts | Self::Panels => {
                "Workspace"
            }
            Self::Notifications | Self::Audio | Self::Network | Self::Bluetooth => "System",
            Self::StartupApplications | Self::Performance | Self::Extensions | Self::About => {
                "Ecosystem"
            }
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct MonitorDragState {
    idx: usize,
    start_mouse_x: f32,
    start_mouse_y: f32,
    start_mon_x: i32,
    start_mon_y: i32,
    /// Locked viewport projection during drag so the canvas stays 100% rock-steady under the cursor.
    px_per_logical: f32,
    view_origin_x: f32,
    view_origin_y: f32,
}

struct SettingsView {
    focus_handle: FocusHandle,
    active: SettingsCategory,
    filter: String,
    search_focused: bool,
    snapshot: ShellSnapshot,
    connected_to_core: bool,
    bridge: CoreIpcBridge,
    shaders: ShaderRegistry,
    status_note: Option<String>,
    // Installed fonts so choosing a typeface can never crash GPUI
    ui_fonts: Vec<String>,
    mono_fonts: Vec<String>,
    // Live hardware/diagnostics state
    host_info: HostInfo,
    wifi_networks: Vec<WifiNetwork>,
    wifi_scanning: bool,
    bt_devices: Vec<BluetoothDevice>,
    bt_scanning: bool,
    // macOS-grade springs (category crossfade + live interactive spring sandbox)
    content_spring: SpringState,
    demo_spring: SpringState,
    demo_spring_right: bool,
    clock: FrameClock,
    // Coalesce disk/IPC/compositor syncs during rapid slider drags so UI stays 100% lag-free
    commit_seq: u64,
    last_local_edit: Option<std::time::Instant>,
    saw_wayland_focus: bool,
    selected_monitor_idx: usize,
    monitor_draft: Option<Vec<MonitorLayoutConfig>>,
    monitor_dirty: bool,
    monitor_drag: Option<MonitorDragState>,
    monitor_guides: (Option<i32>, Option<i32>),
}

impl Focusable for SettingsView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

fn filter_installed_fonts(
    candidates: &[&str],
    installed: &[String],
    fallback: &str,
) -> Vec<String> {
    let mut out = Vec::new();
    for cand in candidates {
        if let Some(exact) = installed.iter().find(|f| f.eq_ignore_ascii_case(cand))
            && !out.iter().any(|x: &String| x.eq_ignore_ascii_case(exact))
        {
            out.push(exact.clone());
        }
    }
    if out.is_empty() {
        out.push(
            installed
                .first()
                .cloned()
                .unwrap_or_else(|| fallback.to_string()),
        );
    }
    out
}

impl SettingsView {
    fn new(window: &mut Window, cx: &mut Context<Self>, cfg: DalyConfig) -> Self {
        cx.observe_window_activation(window, |view, _, cx| {
            view.saw_wayland_focus = true;
            cx.notify();
        })
        .detach();
        let installed = cx.text_system().all_font_names();
        let ui_fonts = filter_installed_fonts(
            &[
                "Inter",
                "Geist",
                "SF Pro Text",
                "Noto Sans",
                "Cantarell",
                "DejaVu Sans",
                "Liberation Sans",
            ],
            &installed,
            "Inter",
        );
        let mono_fonts = filter_installed_fonts(
            &[
                "JetBrains Mono",
                "Geist Mono",
                "SF Mono",
                "Fira Code",
                "DejaVu Sans Mono",
                "Liberation Mono",
            ],
            &installed,
            "JetBrains Mono",
        );

        let snapshot = ShellSnapshot::with_config(cfg);
        let (bridge, mut rx) = CoreIpcBridge::connect();

        cx.spawn(async move |this, cx| {
            while let Some(msg) = std::future::poll_fn(|w| rx.poll_recv(w)).await {
                let _ = this.update(cx, |view, cx| {
                    let protect_local_cfg = is_slider_dragging(cx)
                        || view
                            .last_local_edit
                            .is_some_and(|t| t.elapsed() < std::time::Duration::from_millis(800));
                    match msg {
                        BridgeMsg::Connected(snap) => {
                            view.connected_to_core = true;
                            let saved_cfg = view.snapshot.config.clone();
                            view.snapshot = *snap;
                            if protect_local_cfg {
                                view.snapshot.config = saved_cfg;
                            }
                        }
                        BridgeMsg::Disconnected => view.connected_to_core = false,
                        BridgeMsg::Event(evt) => match evt {
                            IpcEvent::StateUpdated { snapshot } => {
                                let saved_cfg = view.snapshot.config.clone();
                                view.snapshot = *snapshot;
                                if protect_local_cfg {
                                    view.snapshot.config = saved_cfg;
                                }
                            }
                            IpcEvent::ConfigUpdated { config } if !protect_local_cfg => {
                                view.snapshot.config = *config;
                            }
                            _ => {}
                        },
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

        Self {
            focus_handle: cx.focus_handle(),
            active: SettingsCategory::Appearance,
            filter: String::new(),
            search_focused: false,
            snapshot,
            connected_to_core: false,
            bridge,
            shaders: ShaderRegistry::new(),
            status_note: None,
            ui_fonts,
            mono_fonts,
            host_info: probe_host_info(),
            wifi_networks: Vec::new(),
            wifi_scanning: false,
            bt_devices: Vec::new(),
            bt_scanning: false,
            content_spring: SpringState::new(1.0, SpringParams::macos_sheet()),
            demo_spring: SpringState::new(0.0, SpringParams::smooth()),
            demo_spring_right: false,
            clock: FrameClock::new(),
            commit_seq: 0,
            last_local_edit: None,
            saw_wayland_focus: false,
            selected_monitor_idx: 0,
            monitor_draft: None,
            monitor_dirty: false,
            monitor_drag: None,
            monitor_guides: (None, None),
        }
    }

    /// Build the authoritative current display layout list (draft while editing/dragging,
    /// otherwise live Hyprland/Sway outputs with real logical coordinates & scales).
    fn active_monitor_layouts(&self) -> Vec<MonitorLayoutConfig> {
        if let Some(ref draft) = self.monitor_draft
            && !draft.is_empty()
        {
            return draft.clone();
        }
        if !self.snapshot.monitors.is_empty() {
            return self
                .snapshot
                .monitors
                .iter()
                .map(|m| {
                    let saved = self
                        .snapshot
                        .config
                        .display
                        .monitors
                        .iter()
                        .find(|sm| sm.name == m.name);
                    MonitorLayoutConfig {
                        name: m.name.clone(),
                        width: m.width,
                        height: m.height,
                        refresh_hz: m.refresh_rate,
                        scale: if m.scale > 0.1 {
                            m.scale
                        } else {
                            saved.map(|s| s.scale).unwrap_or(1.0)
                        },
                        x: m.x,
                        y: m.y,
                        transform: m.transform,
                    }
                })
                .collect();
        }
        if !self.snapshot.config.display.monitors.is_empty() {
            return self.snapshot.config.display.monitors.clone();
        }
        vec![MonitorLayoutConfig::default()]
    }

    /// Resolve all overlaps/gaps, apply atomically to Hyprland/Sway, and persist to `dalyshell.lua`.
    fn commit_monitor_layouts(
        &mut self,
        mut list: Vec<MonitorLayoutConfig>,
        anchor_idx: usize,
        cx: &mut Context<Self>,
    ) {
        resolve_monitor_layout(&mut list, anchor_idx);
        match apply_monitor_layout_atomic(&list) {
            Ok(()) => {
                self.status_note = Some("Display layout applied".into());
            }
            Err(err) => {
                self.status_note = Some(err);
            }
        }
        // Optimistically mirror into live snapshot so pills & canvas reflect immediately.
        for mon in &list {
            if let Some(live) = self
                .snapshot
                .monitors
                .iter_mut()
                .find(|lm| lm.name == mon.name)
            {
                live.width = mon.width;
                live.height = mon.height;
                live.refresh_rate = mon.refresh_hz;
                live.scale = mon.scale;
                live.x = mon.x;
                live.y = mon.y;
                live.transform = mon.transform;
            }
        }
        self.snapshot.config.display.monitors = list;
        self.monitor_draft = None;
        self.monitor_dirty = false;
        self.monitor_drag = None;
        self.monitor_guides = (None, None);
        self.commit_config(cx);
    }

    fn on_monitor_drag_move(
        &mut self,
        ev: &gpui::MouseMoveEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(drag) = self.monitor_drag else {
            return;
        };
        let Some(ref mut draft) = self.monitor_draft else {
            return;
        };
        if drag.idx >= draft.len() {
            return;
        }
        let dx_px = f32::from(ev.position.x) - drag.start_mouse_x;
        let dy_px = f32::from(ev.position.y) - drag.start_mouse_y;
        let dx_log = (dx_px / drag.px_per_logical.max(0.01)).round() as i32;
        let dy_log = (dy_px / drag.px_per_logical.max(0.01)).round() as i32;

        draft[drag.idx].x = drag.start_mon_x + dx_log;
        draft[drag.idx].y = drag.start_mon_y + dy_log;
        let snap_logical = (16.0 / drag.px_per_logical.max(0.01)).round() as i32;
        self.monitor_guides = snap_monitor_during_drag(draft, drag.idx, snap_logical);
        self.monitor_dirty = true;
        cx.notify();
    }

    fn on_monitor_drag_end(
        &mut self,
        _ev: &gpui::MouseUpEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(drag) = self.monitor_drag.take() else {
            return;
        };
        if let Some(ref mut draft) = self.monitor_draft {
            // Snap cleanly flush with zero overlaps and zero gaps upon drop (macOS/Windows invariant).
            resolve_monitor_layout(draft, drag.idx);
        }
        self.monitor_guides = (None, None);
        cx.notify();
    }

    fn select_category(&mut self, cat: SettingsCategory, cx: &mut Context<Self>) {
        self.search_focused = false;
        if self.active != cat {
            self.active = cat;
            self.content_spring = SpringState::new(0.0, SpringParams::macos_sheet());
            self.content_spring.set_target(1.0);
            self.clock.reset();

            if cat == SettingsCategory::Network && self.wifi_networks.is_empty() {
                self.refresh_wifi(cx);
            } else if cat == SettingsCategory::Bluetooth && self.bt_devices.is_empty() {
                self.refresh_bluetooth(cx);
            }
            cx.notify();
        }
    }

    fn trigger_demo_spring(&mut self, cx: &mut Context<Self>) {
        self.demo_spring_right = !self.demo_spring_right;
        self.demo_spring.params = SpringParams::from_preset(self.snapshot.config.animations.preset);
        self.demo_spring
            .set_target(if self.demo_spring_right { 1.0 } else { 0.0 });
        self.clock.reset();
        cx.notify();
    }

    fn refresh_wifi(&mut self, cx: &mut Context<Self>) {
        if self.wifi_scanning {
            return;
        }
        self.wifi_scanning = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async { scan_wifi_networks() })
                .await;
            let _ = this.update(cx, |v, cx| {
                v.wifi_scanning = false;
                match res {
                    Ok(list) => v.wifi_networks = list,
                    Err(e) => v.status_note = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn refresh_bluetooth(&mut self, cx: &mut Context<Self>) {
        if self.bt_scanning {
            return;
        }
        self.bt_scanning = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async { list_bluetooth_devices() })
                .await;
            let _ = this.update(cx, |v, cx| {
                v.bt_scanning = false;
                match res {
                    Ok(list) => v.bt_devices = list,
                    Err(e) => v.status_note = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn commit_config(&mut self, cx: &mut Context<Self>) {
        // Apply theme & local geometry immediately on frame 0 so sliders react at 60fps;
        // defer disk/IPC/compositor sync until pointer release (or 90ms idle on clicks) so
        // dragging never triggers mid-drag window-resize oscillation or IPC echo snap-back.
        set_theme(
            cx,
            ThemeTokens::from_config(
                &self.snapshot.config.appearance,
                &self.snapshot.config.effects,
            ),
        );
        self.commit_seq = self.commit_seq.wrapping_add(1);
        self.last_local_edit = Some(std::time::Instant::now());
        let seq = self.commit_seq;
        cx.notify();

        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(60))
                    .await;
                let mut done = false;
                let res = this.update(cx, |v, cx| {
                    if v.commit_seq != seq {
                        done = true;
                        return;
                    }
                    if is_slider_dragging(cx) {
                        v.last_local_edit = Some(std::time::Instant::now());
                        return;
                    }
                    v.last_local_edit = Some(std::time::Instant::now());
                    if v.connected_to_core {
                        v.bridge.send(IpcRequest::UpdateConfig {
                            config: Box::new(v.snapshot.config.clone()),
                        });
                        v.status_note = Some("Synced live".into());
                    } else if let Ok(store) = ConfigStore::new() {
                        let _ = store.save(&v.snapshot.config);
                        if v.snapshot.config.window_management.auto_sync_hyprland {
                            let _ = HyprlandConfigGenerator::write_all(
                                &store.generated_hypr_dir(),
                                &v.snapshot.config,
                            );
                        }
                        v.status_note = Some("Saved".into());
                    }
                    done = true;
                    cx.notify();
                });
                if res.is_err() || done {
                    break;
                }
            }
        })
        .detach();
    }

    fn sync_hyprland_now(&mut self, cx: &mut Context<Self>) {
        match ConfigStore::new() {
            Ok(store) => {
                match HyprlandConfigGenerator::write_all(
                    &store.generated_hypr_dir(),
                    &self.snapshot.config,
                ) {
                    Ok(()) => self.status_note = Some("Hyprland synced".into()),
                    Err(e) => self.status_note = Some(format!("Sync error: {e}")),
                }
            }
            Err(e) => self.status_note = Some(format!("Config error: {e}")),
        }
        cx.notify();
    }

    fn on_key_down(&mut self, ev: &KeyDownEvent, _window: &mut Window, cx: &mut Context<Self>) {
        let key = ev.keystroke.key.as_str();
        if (ev.keystroke.modifiers.control || ev.keystroke.modifiers.platform) && key == "f" {
            self.search_focused = true;
            cx.notify();
            return;
        }
        if !self.search_focused && key == "/" {
            self.search_focused = true;
            cx.notify();
            return;
        }
        if key == "escape" {
            self.filter.clear();
            self.search_focused = false;
            cx.notify();
            return;
        }
        if !self.search_focused {
            return;
        }
        if key == "backspace" {
            self.filter.pop();
            cx.notify();
        } else if let Some(ch) = &ev.keystroke.key_char
            && !ev.keystroke.modifiers.control
            && !ev.keystroke.modifiers.platform
            && !ev.keystroke.modifiers.alt
        {
            self.filter.push_str(ch);
            cx.notify();
        }
    }

    fn render_category(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let t = theme(cx);
        let is_dark = t.mode == ThemeMode::Dark;
        let cfg = &self.snapshot.config;

        match self.active {
            // =================================================================
            // 1. APPEARANCE
            // =================================================================
            SettingsCategory::Appearance => {
                let preview_wall = if is_dark {
                    ColorRgba::from_rgb8(26, 33, 48)
                } else {
                    ColorRgba::from_rgb8(219, 226, 238)
                };
                let preview_win_active = if is_dark {
                    ColorRgba::from_rgb8(19, 20, 25).with_alpha(0.95)
                } else {
                    ColorRgba::from_rgb8(255, 255, 255).with_alpha(0.96)
                };
                let preview_win_idle = if is_dark {
                    ColorRgba::from_rgb8(15, 16, 21).with_alpha(0.84)
                } else {
                    ColorRgba::from_rgb8(244, 246, 250).with_alpha(0.88)
                };
                let show_win_border = cfg.window_management.border_size > 0;

                let mut ui_font_seg = SegmentedControl::new("set-font-ui");
                for font_name in self.ui_fonts.iter().take(4) {
                    let fname = font_name.clone();
                    let active = cfg.appearance.font_ui.eq_ignore_ascii_case(font_name);
                    ui_font_seg = ui_font_seg.option(
                        font_name.clone(),
                        active,
                        cx.listener(move |v, _, _, cx| {
                            v.snapshot.config.appearance.font_ui = fname.clone();
                            v.commit_config(cx);
                        }),
                    );
                }

                let mut mono_font_seg = SegmentedControl::new("set-font-mono");
                for font_name in self.mono_fonts.iter().take(3) {
                    let fname = font_name.clone();
                    let active = cfg.appearance.font_mono.eq_ignore_ascii_case(font_name);
                    mono_font_seg = mono_font_seg.option(
                        font_name.clone(),
                        active,
                        cx.listener(move |v, _, _, cx| {
                            v.snapshot.config.appearance.font_mono = fname.clone();
                            v.commit_config(cx);
                        }),
                    );
                }

                div()
                    .flex()
                    .flex_col()
                    .gap(px(20.0))
                    .child(
                        // Miniature flat desktop preview (all 4 corners cleanly rounded)
                        div()
                            .w_full()
                            .rounded(px(12.0))
                            .bg(hsla(preview_wall))
                            .overflow_hidden()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .w_full()
                                    .when(cfg.bar.style == BarStyle::Floating, |d| {
                                        d.px(px(10.0)).pt(px(8.0))
                                    })
                                    .child(
                                        DalyBarStrip::new(
                                            self.snapshot.clone(),
                                            self.connected_to_core,
                                        )
                                        .top_radius(12.0),
                                    ),
                            )
                            .child(
                                div()
                                    .p(px(12.0))
                                    .flex()
                                    .gap(px(10.0))
                                    .child(
                                        div()
                                            .flex_1()
                                            .h(px(72.0))
                                            .rounded(px(cfg.window_management.rounding as f32))
                                            .bg(hsla(preview_win_active))
                                            .when(show_win_border, |d| {
                                                d.border_1().border_color(hsla(t.accent.default))
                                            })
                                            .p(px(12.0))
                                            .flex()
                                            .flex_col()
                                            .justify_between()
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .justify_between()
                                                    .child(
                                                        div()
                                                            .text_size(px(12.0))
                                                            .font_weight(FontWeight::MEDIUM)
                                                            .text_color(hsla(t.text.primary))
                                                            .child("Active Window"),
                                                    )
                                                    .child(
                                                        div()
                                                            .w(px(8.0))
                                                            .h(px(8.0))
                                                            .rounded_full()
                                                            .bg(hsla(t.accent.default)),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(11.0))
                                                    .text_color(hsla(t.text.muted))
                                                    .child(format!(
                                                        "{} · {} · {}px radius",
                                                        cfg.appearance.font_ui,
                                                        cfg.appearance.accent,
                                                        cfg.window_management.rounding
                                                    )),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .w(px(180.0))
                                            .h(px(72.0))
                                            .rounded(px(cfg.window_management.rounding as f32))
                                            .bg(hsla(preview_win_idle))
                                            .p(px(12.0))
                                            .flex()
                                            .flex_col()
                                            .justify_between()
                                            .child(
                                                div()
                                                    .text_size(px(12.0))
                                                    .text_color(hsla(t.text.secondary))
                                                    .child("Secondary Pane"),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(11.0))
                                                    .text_color(hsla(t.text.muted))
                                                    .child(
                                                        cfg.window_management
                                                            .default_layout
                                                            .display_name()
                                                            .to_string(),
                                                    ),
                                            ),
                                    ),
                            ),
                    )
                    .child(
                        SettingsGroup::titled("Theme & Accent")
                            .row(SettingRow::with_desc(
                                "Appearance Mode",
                                "Switch between dark and light interface surfaces",
                                SegmentedControl::new("set-mode")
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
                            ))
                            .row(SettingRow::with_desc(
                                "Accent Color",
                                format!("Active hex: {}", cfg.appearance.accent),
                                div().flex().items_center().gap(px(8.0)).children(
                                    ACCENT_PRESETS.iter().enumerate().map(|(i, p)| {
                                        let c =
                                            ColorRgba::from_hex(p.hex).unwrap_or(t.accent.default);
                                        let selected =
                                            cfg.appearance.accent.eq_ignore_ascii_case(p.hex);
                                        let hex = p.hex.to_string();
                                        ColorSwatch::new(("set-sw", i as u64), c, selected)
                                            .on_select(cx.listener(move |v, _, _, cx| {
                                                v.snapshot.config.appearance.accent = hex.clone();
                                                v.commit_config(cx);
                                            }))
                                    }),
                                ),
                            ))
                            .row(SettingRow::with_desc(
                                "Dynamic Accent from Media",
                                "Allow DalyWave cover art to suggest accent colors",
                                Toggle::new("dyn-acc", cfg.appearance.dynamic_accent_from_media)
                                    .on_toggle(cx.listener(|v, next, _, cx| {
                                        v.snapshot.config.appearance.dynamic_accent_from_media =
                                            *next;
                                        v.commit_config(cx);
                                    })),
                            )),
                    )
                    .child(
                        SettingsGroup::titled("Typography & Geometry")
                            .row(SettingRow::with_desc(
                                "UI Typeface",
                                "Installed sans-serif font across every shell surface",
                                ui_font_seg,
                            ))
                            .row(SettingRow::with_desc(
                                "Monospace Typeface",
                                "Used for technical values, paths, and keybind tables",
                                mono_font_seg,
                            ))
                            .row(SettingRow::with_desc(
                                "Corner Radius Scale",
                                "Drag or click to adjust sharpness of controls and cards",
                                Slider::new(
                                    "rad-scale",
                                    cfg.appearance.corner_radius_scale,
                                    0.0,
                                    1.6,
                                    format!("{:.2}×", cfg.appearance.corner_radius_scale),
                                )
                                .steps(16)
                                .on_change(cx.listener(|v, val, _, cx| {
                                    v.snapshot.config.appearance.corner_radius_scale = *val;
                                    v.commit_config(cx);
                                })),
                            )),
                    )
                    .child(
                        SettingsGroup::titled("Wallpaper & Reset")
                            .row(SettingRow::with_desc(
                                "Wallpapers & Dynamic Theme",
                                "Browse local folders or Wallhaven online, extract palettes, and sync hyprlock & terminals",
                                Button::new("open-paper", "Open DalyPaper")
                                    .icon(IconName::Palette)
                                    .variant(ButtonVariant::Secondary)
                                    .size(ButtonSize::Sm)
                                    .on_click(cx.listener(|v, _, _, cx| {
                                        if let Err(e) = launch_command("daly-paper --full") {
                                            v.status_note = Some(e);
                                            cx.notify();
                                        }
                                    })),
                            ))
                            .row(SettingRow::with_desc(
                                "Reset Appearance",
                                "Restore default theme colors, fonts, and spacing",
                                Button::new("reset-app", "Reset Defaults")
                                    .variant(ButtonVariant::Ghost)
                                    .size(ButtonSize::Sm)
                                    .on_click(cx.listener(|v, _, _, cx| {
                                        v.snapshot.config.appearance = Default::default();
                                        v.commit_config(cx);
                                    })),
                            )),
                    )
                    .into_any_element()
            }

            // =================================================================
            // 2. WINDOW MANAGEMENT
            // =================================================================
            SettingsCategory::WindowManagement => div()
                .flex()
                .flex_col()
                .gap(px(20.0))
                .child(
                    SettingsGroup::titled("Tiling & Geometry")
                        .row(SettingRow::with_desc(
                            "Default Layout",
                            "Applied globally via generated Hyprland config",
                            SegmentedControl::new("wm-lay")
                                .option(
                                    "Dwindle",
                                    cfg.window_management.default_layout == LayoutKind::Dwindle,
                                    cx.listener(|v, _, _, cx| {
                                        v.snapshot.config.window_management.default_layout =
                                            LayoutKind::Dwindle;
                                        v.commit_config(cx);
                                    }),
                                )
                                .option(
                                    "Master",
                                    cfg.window_management.default_layout == LayoutKind::Master,
                                    cx.listener(|v, _, _, cx| {
                                        v.snapshot.config.window_management.default_layout =
                                            LayoutKind::Master;
                                        v.commit_config(cx);
                                    }),
                                )
                                .option(
                                    "Columns",
                                    cfg.window_management.default_layout == LayoutKind::Scrolling,
                                    cx.listener(|v, _, _, cx| {
                                        v.snapshot.config.window_management.default_layout =
                                            LayoutKind::Scrolling;
                                        v.commit_config(cx);
                                    }),
                                )
                                .option(
                                    "Monocle",
                                    cfg.window_management.default_layout == LayoutKind::Monocle,
                                    cx.listener(|v, _, _, cx| {
                                        v.snapshot.config.window_management.default_layout =
                                            LayoutKind::Monocle;
                                        v.commit_config(cx);
                                    }),
                                )
                                .option(
                                    "Float",
                                    cfg.window_management.default_layout == LayoutKind::Floating,
                                    cx.listener(|v, _, _, cx| {
                                        v.snapshot.config.window_management.default_layout =
                                            LayoutKind::Floating;
                                        v.commit_config(cx);
                                    }),
                                ),
                        ))
                        .row(SettingRow::with_desc(
                            "Inner Gaps",
                            "Spacing between adjacent tiled windows",
                            Slider::new(
                                "wm-gaps-in",
                                cfg.window_management.gaps_in as f32,
                                0.0,
                                24.0,
                                format!("{}px", cfg.window_management.gaps_in),
                            )
                            .steps(24)
                            .on_change(cx.listener(|v, val: &f32, _, cx| {
                                v.snapshot.config.window_management.gaps_in = val.round() as u32;
                                v.commit_config(cx);
                            })),
                        ))
                        .row(SettingRow::with_desc(
                            "Outer Gaps",
                            "Margin between tiled windows and monitor edges",
                            Slider::new(
                                "wm-gaps-out",
                                cfg.window_management.gaps_out as f32,
                                0.0,
                                32.0,
                                format!("{}px", cfg.window_management.gaps_out),
                            )
                            .steps(16)
                            .on_change(cx.listener(|v, val: &f32, _, cx| {
                                v.snapshot.config.window_management.gaps_out = val.round() as u32;
                                v.commit_config(cx);
                            })),
                        ))
                        .row(SettingRow::with_desc(
                            "Window Corner Rounding",
                            "Corner radius for Hyprland application windows",
                            Slider::new(
                                "wm-round",
                                cfg.window_management.rounding as f32,
                                0.0,
                                20.0,
                                format!("{}px", cfg.window_management.rounding),
                            )
                            .steps(20)
                            .on_change(cx.listener(|v, val: &f32, _, cx| {
                                v.snapshot.config.window_management.rounding = val.round() as u32;
                                v.commit_config(cx);
                            })),
                        ))
                        .row(SettingRow::with_desc(
                            "Window Border Width",
                            "Active & inactive window outline thickness",
                            SegmentedControl::new("wm-bsz")
                                .option(
                                    "0px",
                                    cfg.window_management.border_size == 0,
                                    cx.listener(|v, _, _, cx| {
                                        v.snapshot.config.window_management.border_size = 0;
                                        v.commit_config(cx);
                                    }),
                                )
                                .option(
                                    "1px",
                                    cfg.window_management.border_size == 1,
                                    cx.listener(|v, _, _, cx| {
                                        v.snapshot.config.window_management.border_size = 1;
                                        v.commit_config(cx);
                                    }),
                                )
                                .option(
                                    "2px",
                                    cfg.window_management.border_size == 2,
                                    cx.listener(|v, _, _, cx| {
                                        v.snapshot.config.window_management.border_size = 2;
                                        v.commit_config(cx);
                                    }),
                                ),
                        ))
                        .row(SettingRow::with_desc(
                            "Auto-Sync Hyprland Drop-ins",
                            "Automatically updates ~/.config/dalyshell/generated/hypr/dalyshell.lua",
                            Toggle::new("sync-hypr", cfg.window_management.auto_sync_hyprland)
                                .on_toggle(cx.listener(|v, next, _, cx| {
                                    v.snapshot.config.window_management.auto_sync_hyprland = *next;
                                    v.commit_config(cx);
                                })),
                        ))
                        .row(SettingRow::with_desc(
                            "Regenerate Hyprland Config",
                            "Write Lua + legacy .conf drop-ins immediately",
                            Button::new("wm-sync-now", "Sync Now")
                                .size(ButtonSize::Sm)
                                .on_click(cx.listener(|v, _, _, cx| v.sync_hyprland_now(cx))),
                        )),
                )
                .child(
                    SettingsGroup::titled("Window Rules")
                        .rows(cfg.window_management.floating_rules.iter().enumerate().map(
                            |(idx, r)| {
                                let size_desc = r
                                    .size
                                    .map(|(w, h)| format!(" · {w}×{h}"))
                                    .unwrap_or_default();
                                SettingRow::with_desc(
                                    r.class_match.clone(),
                                    format!(
                                        "{}{}",
                                        if r.float { "Floating" } else { "Tiled" },
                                        size_desc
                                    ),
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(8.0))
                                        .child(Toggle::new(("rule-fl", idx as u64), r.float).on_toggle(
                                            cx.listener(move |v, next, _, cx| {
                                                if let Some(rule) = v
                                                    .snapshot
                                                    .config
                                                    .window_management
                                                    .floating_rules
                                                    .get_mut(idx)
                                                {
                                                    rule.float = *next;
                                                    v.commit_config(cx);
                                                }
                                            }),
                                        ))
                                        .child(
                                            Button::new(("del-rule", idx as u64), "Remove")
                                                .size(ButtonSize::Sm)
                                                .variant(ButtonVariant::Ghost)
                                                .on_click(cx.listener(move |v, _, _, cx| {
                                                    if idx
                                                        < v.snapshot
                                                            .config
                                                            .window_management
                                                            .floating_rules
                                                            .len()
                                                    {
                                                        v.snapshot
                                                            .config
                                                            .window_management
                                                            .floating_rules
                                                            .remove(idx);
                                                        v.commit_config(cx);
                                                    }
                                                })),
                                        ),
                                )
                                .into_any_element()
                            },
                        ))
                        .row(SettingRow::with_desc(
                            "Quick Rule Templates",
                            "Add common floating window presets",
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .child(
                                    Button::new("add-rule-pip", "PiP")
                                        .size(ButtonSize::Sm)
                                        .on_click(cx.listener(|v, _, _, cx| {
                                            v.snapshot.config.window_management.floating_rules.push(
                                                WindowRuleConfig {
                                                    class_match: "Picture-in-Picture".into(),
                                                    title_match: Some("Picture-in-Picture".into()),
                                                    float: true,
                                                    size: Some((520, 300)),
                                                    workspace: None,
                                                },
                                            );
                                            v.commit_config(cx);
                                        })),
                                )
                                .child(
                                    Button::new("add-rule-term", "Terminal")
                                        .size(ButtonSize::Sm)
                                        .on_click(cx.listener(|v, _, _, cx| {
                                            v.snapshot.config.window_management.floating_rules.push(
                                                WindowRuleConfig {
                                                    class_match: "alacritty-float".into(),
                                                    title_match: None,
                                                    float: true,
                                                    size: Some((820, 520)),
                                                    workspace: None,
                                                },
                                            );
                                            v.commit_config(cx);
                                        })),
                                )
                                .child(
                                    Button::new("add-rule-picker", "File Picker")
                                        .size(ButtonSize::Sm)
                                        .on_click(cx.listener(|v, _, _, cx| {
                                            v.snapshot.config.window_management.floating_rules.push(
                                                WindowRuleConfig {
                                                    class_match: "xdg-desktop-portal-gtk".into(),
                                                    title_match: None,
                                                    float: true,
                                                    size: Some((900, 600)),
                                                    workspace: None,
                                                },
                                            );
                                            v.commit_config(cx);
                                        })),
                                ),
                        )),
                )
                .child(
                    SettingsGroup::titled("Inspect Open Windows (1-Click Rule)")
                        .when(self.snapshot.windows.is_empty(), |g| {
                            g.row(SettingRow::with_desc(
                                "No open compositor windows reported yet",
                                "Open any application and it will appear here for 1-click floating or workspace pinning",
                                Badge::new("Live", BadgeTone::Neutral),
                            ))
                        })
                        .rows(self.snapshot.windows.iter().enumerate().map(|(idx, w)| {
                            let class_f = w.class.clone();
                            let class_ws = w.class.clone();
                            let ws_id = w.workspace_id.max(1);
                            let sz = (
                                (w.size.0 as u32).clamp(360, 1400),
                                (w.size.1 as u32).clamp(240, 900),
                            );
                            let title = if w.title.is_empty() {
                                w.class.clone()
                            } else {
                                w.title.clone()
                            };
                            SettingRow::with_desc(
                                title,
                                format!(
                                    "class: {} · WS {} · {}×{}",
                                    w.class, w.workspace_name, w.size.0, w.size.1
                                ),
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(
                                        Button::new(("insp-float", idx as u64), "Always Float")
                                            .size(ButtonSize::Sm)
                                            .variant(ButtonVariant::Secondary)
                                            .on_click(cx.listener(move |v, _, _, cx| {
                                                let rules = &mut v
                                                    .snapshot
                                                    .config
                                                    .window_management
                                                    .floating_rules;
                                                if !rules
                                                    .iter()
                                                    .any(|r| r.class_match == class_f)
                                                {
                                                    rules.push(WindowRuleConfig {
                                                        class_match: class_f.clone(),
                                                        title_match: None,
                                                        float: true,
                                                        size: Some(sz),
                                                        workspace: None,
                                                    });
                                                    v.status_note = Some(format!(
                                                        "Added float rule for {class_f}"
                                                    ));
                                                    v.commit_config(cx);
                                                }
                                            })),
                                    )
                                    .child(
                                        Button::new(
                                            ("insp-ws", idx as u64),
                                            format!("Pin WS {ws_id}"),
                                        )
                                        .size(ButtonSize::Sm)
                                        .variant(ButtonVariant::Ghost)
                                        .on_click(cx.listener(move |v, _, _, cx| {
                                            v.snapshot
                                                .config
                                                .window_management
                                                .floating_rules
                                                .push(WindowRuleConfig {
                                                    class_match: class_ws.clone(),
                                                    title_match: None,
                                                    float: false,
                                                    size: None,
                                                    workspace: Some(ws_id),
                                                });
                                            v.status_note = Some(format!(
                                                "Pinned {class_ws} to WS {ws_id}"
                                            ));
                                            v.commit_config(cx);
                                        })),
                                    ),
                            )
                            .into_any_element()
                        })),
                )
                .into_any_element(),

            // =================================================================
            // 3. ANIMATIONS (with live interactive macOS Spring Sandbox)
            // =================================================================
            SettingsCategory::Animations => {
                let p = self.demo_spring.value.clamp(0.0, 1.0);
                let pill_x = p * 210.0;
                let track_bg = if is_dark {
                    ColorRgba::new(1.0, 1.0, 1.0, 0.055)
                } else {
                    ColorRgba::new(0.0, 0.0, 0.0, 0.055)
                };
                let pill_bg = if is_dark {
                    ColorRgba::from_rgb8(236, 238, 244)
                } else {
                    ColorRgba::from_rgb8(20, 22, 28)
                };
                div()
                    .flex()
                    .flex_col()
                    .gap(px(20.0))
                    .child(
                        SettingsGroup::titled("Live Spring Preview").row(
                            div()
                                .w_full()
                                .px(px(16.0))
                                .py(px(12.0))
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(16.0))
                                .child(
                                    div()
                                        .relative()
                                        .w(px(274.0))
                                        .h(px(32.0))
                                        .p(px(4.0))
                                        .rounded(px(8.0))
                                        .bg(hsla(track_bg))
                                        .child(
                                            div()
                                                .absolute()
                                                .top(px(4.0))
                                                .left(px(4.0 + pill_x))
                                                .w(px(56.0))
                                                .h(px(24.0))
                                                .rounded(px(6.0))
                                                .bg(hsla(pill_bg)),
                                        ),
                                )
                                .child(
                                    Button::new("anim-test-btn", "Test Spring")
                                        .variant(ButtonVariant::Primary)
                                        .size(ButtonSize::Sm)
                                        .on_click(cx.listener(|v, _, _, cx| {
                                            v.trigger_demo_spring(cx);
                                        })),
                                ),
                        ),
                    )
                    .child(
                        SettingsGroup::titled("Motion & Spring Physics")
                            .row(SettingRow::with_desc(
                                "Enable Animations",
                                "Interruptible harmonic springs synced to display refresh rate",
                                Toggle::new("anim-en", cfg.animations.enabled).on_toggle(
                                    cx.listener(|v, next, _, cx| {
                                        v.snapshot.config.animations.enabled = *next;
                                        v.commit_config(cx);
                                    }),
                                ),
                            ))
                            .row(SettingRow::with_desc(
                                "Spring Curve Preset",
                                "Applied across GPUI surfaces and Hyprland native springs",
                                SegmentedControl::new("anim-spr")
                                    .option(
                                        "Snappy",
                                        cfg.animations.preset == SpringPreset::Snappy,
                                        cx.listener(|v, _, _, cx| {
                                            v.snapshot.config.animations.preset =
                                                SpringPreset::Snappy;
                                            v.commit_config(cx);
                                            v.trigger_demo_spring(cx);
                                        }),
                                    )
                                    .option(
                                        "Smooth",
                                        cfg.animations.preset == SpringPreset::Smooth,
                                        cx.listener(|v, _, _, cx| {
                                            v.snapshot.config.animations.preset =
                                                SpringPreset::Smooth;
                                            v.commit_config(cx);
                                            v.trigger_demo_spring(cx);
                                        }),
                                    )
                                    .option(
                                        "Gentle",
                                        cfg.animations.preset == SpringPreset::Gentle,
                                        cx.listener(|v, _, _, cx| {
                                            v.snapshot.config.animations.preset =
                                                SpringPreset::Gentle;
                                            v.commit_config(cx);
                                            v.trigger_demo_spring(cx);
                                        }),
                                    ),
                            ))
                            .row(SettingRow::with_desc(
                                "Speed Multiplier",
                                "Scale animation tempo globally across overlays and Hyprland",
                                Slider::new(
                                    "anim-spd",
                                    cfg.animations.speed_multiplier,
                                    0.4,
                                    2.0,
                                    format!("{:.2}×", cfg.animations.speed_multiplier),
                                )
                                .steps(16)
                                .on_change(cx.listener(|v, val, _, cx| {
                                    v.snapshot.config.animations.speed_multiplier = *val;
                                    v.commit_config(cx);
                                })),
                            ))
                            .row(SettingRow::with_desc(
                                "Respect Reduced Motion",
                                "Snap transitions immediately if system reduced-motion is set",
                                Toggle::new("anim-red", cfg.animations.respect_reduced_motion)
                                    .on_toggle(cx.listener(|v, next, _, cx| {
                                        v.snapshot.config.animations.respect_reduced_motion = *next;
                                        v.commit_config(cx);
                                    })),
                            )),
                    )
                    .into_any_element()
            }

            // =================================================================
            // 4. VISUAL EFFECTS
            // =================================================================
            SettingsCategory::VisualEffects => div()
                .flex()
                .flex_col()
                .gap(px(20.0))
                .child(
                    SettingsGroup::titled("Visual Profile & Compositor")
                        .row(SettingRow::with_desc(
                            "Visual Profile",
                            "Minimal (zero blur), Balanced (default), Expressive (WGSL)",
                            SegmentedControl::new("fx-prof")
                                .option(
                                    "Minimal",
                                    cfg.appearance.visual_profile == VisualProfile::Minimal,
                                    cx.listener(|v, _, _, cx| {
                                        v.snapshot
                                            .config
                                            .apply_visual_profile(VisualProfile::Minimal);
                                        v.commit_config(cx);
                                    }),
                                )
                                .option(
                                    "Balanced",
                                    cfg.appearance.visual_profile == VisualProfile::Balanced,
                                    cx.listener(|v, _, _, cx| {
                                        v.snapshot
                                            .config
                                            .apply_visual_profile(VisualProfile::Balanced);
                                        v.commit_config(cx);
                                    }),
                                )
                                .option(
                                    "Expressive",
                                    cfg.appearance.visual_profile == VisualProfile::Expressive,
                                    cx.listener(|v, _, _, cx| {
                                        v.snapshot
                                            .config
                                            .apply_visual_profile(VisualProfile::Expressive);
                                        v.commit_config(cx);
                                    }),
                                ),
                        ))
                        .row(SettingRow::with_desc(
                            "Surface Opacity",
                            "Translucency level for floating shell panels",
                            Slider::new(
                                "fx-opa",
                                cfg.effects.surface_opacity,
                                0.55,
                                1.0,
                                format!("{:.0}%", cfg.effects.surface_opacity * 100.0),
                            )
                            .steps(18)
                            .on_change(cx.listener(|v, val, _, cx| {
                                v.snapshot.config.effects.surface_opacity = *val;
                                v.commit_config(cx);
                            })),
                        ))
                        .row(SettingRow::with_desc(
                            "Hyprland Layer Blur",
                            "Dual-Kawase compositor backdrop blur behind shell overlays",
                            Toggle::new("fx-blur", cfg.effects.blur_enabled).on_toggle(
                                cx.listener(|v, next, _, cx| {
                                    v.snapshot.config.effects.blur_enabled = *next;
                                    v.commit_config(cx);
                                }),
                            ),
                        ))
                        .row(SettingRow::with_desc(
                            "Blur Radius",
                            "Kernel radius for Hyprland backdrop blur",
                            Slider::new(
                                "fx-blur-r",
                                cfg.effects.blur_radius as f32,
                                1.0,
                                14.0,
                                format!("{}px", cfg.effects.blur_radius),
                            )
                            .steps(13)
                            .on_change(cx.listener(|v, val: &f32, _, cx| {
                                v.snapshot.config.effects.blur_radius = val.round() as u32;
                                v.commit_config(cx);
                            })),
                        ))
                        .row(SettingRow::with_desc(
                            "Blur Passes",
                            "Multi-pass quality (higher = smoother, more GPU work)",
                            SegmentedControl::new("fx-blur-p")
                                .option(
                                    "1",
                                    cfg.effects.blur_passes == 1,
                                    cx.listener(|v, _, _, cx| {
                                        v.snapshot.config.effects.blur_passes = 1;
                                        v.commit_config(cx);
                                    }),
                                )
                                .option(
                                    "2",
                                    cfg.effects.blur_passes == 2,
                                    cx.listener(|v, _, _, cx| {
                                        v.snapshot.config.effects.blur_passes = 2;
                                        v.commit_config(cx);
                                    }),
                                )
                                .option(
                                    "3",
                                    cfg.effects.blur_passes == 3,
                                    cx.listener(|v, _, _, cx| {
                                        v.snapshot.config.effects.blur_passes = 3;
                                        v.commit_config(cx);
                                    }),
                                )
                                .option(
                                    "4",
                                    cfg.effects.blur_passes == 4,
                                    cx.listener(|v, _, _, cx| {
                                        v.snapshot.config.effects.blur_passes = 4;
                                        v.commit_config(cx);
                                    }),
                                ),
                        ))
                        .row(SettingRow::with_desc(
                            "Ambient Shadows",
                            "Subtle matte drop shadows behind windows and overlays",
                            Toggle::new("fx-shd", cfg.effects.shadows_enabled).on_toggle(
                                cx.listener(|v, next, _, cx| {
                                    v.snapshot.config.effects.shadows_enabled = *next;
                                    v.commit_config(cx);
                                }),
                            ),
                        ))
                        .row(SettingRow::with_desc(
                            "Procedural Film Grain (WGSL)",
                            "Subtle dithering to eliminate gradient banding",
                            Toggle::new("fx-grain", cfg.effects.grain_enabled).on_toggle(
                                cx.listener(|v, next, _, cx| {
                                    v.snapshot.config.effects.grain_enabled = *next;
                                    v.commit_config(cx);
                                }),
                            ),
                        )),
                )
                .child(SettingsGroup::titled("Validated WGSL Shaders").rows(
                    self.shaders.list().into_iter().enumerate().map(|(i, sh)| {
                        let id = sh.id.clone();
                        let active = cfg.effects.active_shader == sh.id;
                        SettingRow::with_desc(
                            sh.label.clone(),
                            sh.description.clone(),
                            Button::new(("sh-id", i as u64), if active { "Active" } else { "Use" })
                                .size(ButtonSize::Sm)
                                .variant(if active {
                                    ButtonVariant::Primary
                                } else {
                                    ButtonVariant::Secondary
                                })
                                .on_click(cx.listener(move |v, _, _, cx| {
                                    v.snapshot.config.effects.active_shader = id.clone();
                                    v.commit_config(cx);
                                })),
                        )
                        .into_any_element()
                    }),
                ))
                .into_any_element(),

            // =================================================================
            // 5. DISPLAY (macOS Displays / Windows Display grade)
            // =================================================================
            // 5. DISPLAY (macOS + Windows 11 Interactive Multi-Monitor Studio)
            // =================================================================
            SettingsCategory::Display => {
                let bri = &self.snapshot.system.brightness;
                let bri_avail = matches!(bri.availability, ServiceAvailability::Available);
                let layouts = self.active_monitor_layouts();
                let sel_idx = self.selected_monitor_idx.min(layouts.len().saturating_sub(1));
                let sel_mon = layouts[sel_idx].clone();
                let live_sel = self
                    .snapshot
                    .monitors
                    .iter()
                    .find(|m| m.name == sel_mon.name);
                let avail_modes = live_sel
                    .map(|m| m.available_modes.as_slice())
                    .unwrap_or(&[]);
                let (resolutions, refresh_rates) = parse_monitor_modes(
                    avail_modes,
                    sel_mon.width,
                    sel_mon.height,
                    sel_mon.refresh_hz,
                );

                // Proportional 2D projection of all monitors into the interactive arrangement canvas
                const STAGE_W: f32 = 720.0;
                const STAGE_H: f32 = 228.0;
                let (px_per_logical, view_origin_x, view_origin_y) =
                    if let Some(drag) = self.monitor_drag {
                        (drag.px_per_logical, drag.view_origin_x, drag.view_origin_y)
                    } else {
                        let mut min_x = i32::MAX;
                        let mut min_y = i32::MAX;
                        let mut max_x = i32::MIN;
                        let mut max_y = i32::MIN;
                        for m in &layouts {
                            let (lw, lh) = monitor_logical_size(m);
                            min_x = min_x.min(m.x);
                            min_y = min_y.min(m.y);
                            max_x = max_x.max(m.x + lw);
                            max_y = max_y.max(m.y + lh);
                        }
                        let span_w = ((max_x - min_x).max(1280)) as f32;
                        let span_h = ((max_y - min_y).max(720)) as f32;
                        let scale_x = (STAGE_W - 104.0) / span_w;
                        let scale_y = (STAGE_H - 64.0) / span_h;
                        let ppl = scale_x.min(scale_y).clamp(0.032, 0.13);
                        let cx_log = (min_x as f32 + max_x as f32) * 0.5;
                        let cy_log = (min_y as f32 + max_y as f32) * 0.5;
                        (
                            ppl,
                            STAGE_W * 0.5 - cx_log * ppl,
                            STAGE_H * 0.5 - cy_log * ppl,
                        )
                    };

                let card_bg = if is_dark {
                    ColorRgba::from_rgb8(22, 24, 31)
                } else {
                    ColorRgba::from_rgb8(255, 255, 255)
                };
                let card_border = if is_dark {
                    ColorRgba::new(1.0, 1.0, 1.0, 0.062)
                } else {
                    ColorRgba::new(0.0, 0.0, 0.0, 0.075)
                };
                let stage_bg = if is_dark {
                    ColorRgba::from_rgb8(11, 12, 16)
                } else {
                    ColorRgba::from_rgb8(236, 239, 245)
                };
                let stage_border = if is_dark {
                    ColorRgba::new(1.0, 1.0, 1.0, 0.06)
                } else {
                    ColorRgba::new(0.0, 0.0, 0.0, 0.08)
                };
                let grid_line = if is_dark {
                    ColorRgba::new(1.0, 1.0, 1.0, 0.028)
                } else {
                    ColorRgba::new(0.0, 0.0, 0.0, 0.04)
                };
                let tile_bg = if is_dark {
                    ColorRgba::from_rgb8(21, 24, 32)
                } else {
                    ColorRgba::from_rgb8(250, 251, 254)
                };
                let tile_selected_bg = if is_dark {
                    ColorRgba::from_rgb8(29, 33, 45)
                } else {
                    ColorRgba::from_rgb8(255, 255, 255)
                };
                let tile_border = if is_dark {
                    ColorRgba::new(1.0, 1.0, 1.0, 0.11)
                } else {
                    ColorRgba::new(0.0, 0.0, 0.0, 0.13)
                };
                let menubar_cue = if is_dark {
                    ColorRgba::new(1.0, 1.0, 1.0, 0.22)
                } else {
                    ColorRgba::new(0.0, 0.0, 0.0, 0.18)
                };

                let layouts_identify = layouts.clone();
                let layouts_apply = layouts.clone();
                let layouts_drag_src = layouts.clone();
                let layouts_res = layouts.clone();
                let layouts_hz = layouts.clone();
                let layouts_sc = layouts.clone();
                let layouts_rot = layouts.clone();
                let layouts_align_b = layouts.clone();
                let layouts_align_c = layouts.clone();
                let layouts_align_t = layouts.clone();
                let layouts_swap = layouts.clone();
                let layouts_stack = layouts.clone();

                let primary_idx = cfg
                    .display
                    .preferred_monitor
                    .as_deref()
                    .and_then(|pref| layouts.iter().position(|m| m.name == pref))
                    .unwrap_or_else(|| {
                        layouts
                            .iter()
                            .enumerate()
                            .min_by_key(|(_, m)| (m.x, m.y))
                            .map(|(i, _)| i)
                            .unwrap_or(0)
                    });
                let sel_is_primary = sel_idx == primary_idx;
                let sel_name_for_primary = sel_mon.name.clone();
                let (sel_lw, sel_lh) = monitor_logical_size(&sel_mon);

                div()
                    .flex()
                    .flex_col()
                    .gap(px(20.0))
                    // 1. Interactive Drag-and-Drop Multi-Monitor Studio (macOS Sequoia / Linear grade)
                    .child(
                        div()
                            .w_full()
                            .rounded(px(12.0))
                            .bg(hsla(card_bg))
                            .border_1()
                            .border_color(hsla(card_border))
                            .p(px(16.0))
                            .flex()
                            .flex_col()
                            .gap(px(14.0))
                            // Stage Header: Title + Display Switcher Pills + Identify / Apply
                            .child(
                                div()
                                    .w_full()
                                    .flex()
                                    .flex_wrap()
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
                                                    .text_size(px(13.5))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(hsla(t.text.primary))
                                                    .child("Display Arrangement"),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(11.5))
                                                    .text_color(hsla(t.text.muted))
                                                    .child(if layouts.len() > 1 {
                                                        "Drag monitors to match your desk · Magnetic snap aligns edges"
                                                    } else {
                                                        "Connected display geometry and HiDPI scaling"
                                                    }),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(6.0))
                                            .child(
                                                Button::new("disp-identify", "Identify")
                                                    .icon(IconName::Monitor)
                                                    .variant(ButtonVariant::Secondary)
                                                    .size(ButtonSize::Sm)
                                                    .on_click(cx.listener(move |v, _, _, cx| {
                                                        identify_monitors(&layouts_identify);
                                                        v.status_note = Some(
                                                            "Display labels flashed on screen"
                                                                .into(),
                                                        );
                                                        cx.notify();
                                                    })),
                                            )
                                            .when(self.monitor_dirty, |d| {
                                                d.child(
                                                    Button::new("disp-reset", "Reset")
                                                        .variant(ButtonVariant::Ghost)
                                                        .size(ButtonSize::Sm)
                                                        .on_click(cx.listener(|v, _, _, cx| {
                                                            v.monitor_draft = None;
                                                            v.monitor_dirty = false;
                                                            v.monitor_drag = None;
                                                            v.monitor_guides = (None, None);
                                                            cx.notify();
                                                        })),
                                                )
                                                .child(
                                                    Button::new("disp-apply", "Apply Layout")
                                                        .variant(ButtonVariant::Primary)
                                                        .size(ButtonSize::Sm)
                                                        .on_click(cx.listener(
                                                            move |v, _, _, cx| {
                                                                let list = v
                                                                    .monitor_draft
                                                                    .clone()
                                                                    .unwrap_or_else(|| {
                                                                        layouts_apply.clone()
                                                                    });
                                                                v.commit_monitor_layouts(
                                                                    list, sel_idx, cx,
                                                                );
                                                            },
                                                        )),
                                                )
                                            }),
                                    ),
                            )
                            // Architectural 2D Arrangement Canvas
                            .child(
                                div()
                                    .id("disp-canvas-stage-frame")
                                    .relative()
                                    .w_full()
                                    .h(px(STAGE_H))
                                    .rounded(px(10.0))
                                    .bg(hsla(stage_bg))
                                    .border_1()
                                    .border_color(hsla(stage_border))
                                    .overflow_hidden()
                                    // Subtle architectural center crosshairs
                                    .child(
                                        div()
                                            .absolute()
                                            .left_0()
                                            .right_0()
                                            .top(gpui::relative(0.5))
                                            .h(px(1.0))
                                            .bg(hsla(grid_line)),
                                    )
                                    .child(
                                        div()
                                            .absolute()
                                            .top_0()
                                            .bottom_0()
                                            .left(gpui::relative(0.5))
                                            .w(px(1.0))
                                            .bg(hsla(grid_line)),
                                    )
                                    .child(
                                        div()
                                            .id("disp-canvas-stage")
                                            .relative()
                                            .w(px(STAGE_W))
                                            .max_w_full()
                                            .h(px(STAGE_H))
                                            .mx_auto()
                                            // Vertical magnetic alignment guide
                                            .when_some(self.monitor_guides.0, |d, gx| {
                                                let sx = view_origin_x + gx as f32 * px_per_logical;
                                                d.child(
                                                    div()
                                                        .absolute()
                                                        .top_0()
                                                        .bottom_0()
                                                        .left(px(sx))
                                                        .w(px(1.0))
                                                        .bg(hsla(t.accent.default.with_alpha(0.70))),
                                                )
                                            })
                                            // Horizontal magnetic alignment guide
                                            .when_some(self.monitor_guides.1, |d, gy| {
                                                let sy = view_origin_y + gy as f32 * px_per_logical;
                                                d.child(
                                                    div()
                                                        .absolute()
                                                        .left_0()
                                                        .right_0()
                                                        .top(px(sy))
                                                        .h(px(1.0))
                                                        .bg(hsla(t.accent.default.with_alpha(0.70))),
                                                )
                                            })
                                            // Proportional Draggable Monitor Tiles
                                            .children(layouts.iter().enumerate().map(|(mi, mon)| {
                                        let (lw, lh) = monitor_logical_size(mon);
                                        let left = view_origin_x + mon.x as f32 * px_per_logical;
                                        let top = view_origin_y + mon.y as f32 * px_per_logical;
                                        let mw = (lw as f32 * px_per_logical).max(88.0);
                                        let mh = (lh as f32 * px_per_logical).max(58.0);
                                        let active = mi == sel_idx;
                                        let is_dragging = self
                                            .monitor_drag
                                            .is_some_and(|d| d.idx == mi);
                                        let is_primary = mi == primary_idx;
                                        let draft_seed = layouts_drag_src.clone();
                                        let init_x = mon.x;
                                        let init_y = mon.y;

                                        div()
                                            .id(("disp-drag-mon", mi as u64))
                                            .absolute()
                                            .left(px(left))
                                            .top(px(top))
                                            .w(px(mw))
                                            .h(px(mh))
                                            .rounded(px(8.0))
                                            .overflow_hidden()
                                            .bg(hsla(if active {
                                                tile_selected_bg
                                            } else {
                                                tile_bg
                                            }))
                                            .border(px(if active { 1.5 } else { 1.0 }))
                                            .border_color(hsla(if active {
                                                t.accent.default
                                            } else {
                                                tile_border
                                            }))
                                            .when(is_dragging, |d| d.opacity(0.92))
                                            .cursor_pointer()
                                            .on_mouse_down(
                                                gpui::MouseButton::Left,
                                                cx.listener(move |v, ev: &gpui::MouseDownEvent, _, cx| {
                                                    v.selected_monitor_idx = mi;
                                                    if v.monitor_draft.is_none() {
                                                        v.monitor_draft = Some(draft_seed.clone());
                                                    }
                                                    v.monitor_drag = Some(MonitorDragState {
                                                        idx: mi,
                                                        start_mouse_x: f32::from(ev.position.x),
                                                        start_mouse_y: f32::from(ev.position.y),
                                                        start_mon_x: init_x,
                                                        start_mon_y: init_y,
                                                        px_per_logical,
                                                        view_origin_x,
                                                        view_origin_y,
                                                    });
                                                    cx.notify();
                                                }),
                                            )
                                            .flex()
                                            .flex_col()
                                            .justify_between()
                                            // Subtle neutral top-bar cue ONLY on the Primary display (macOS pattern)
                                            .child(
                                                div()
                                                    .w_full()
                                                    .h(px(5.0))
                                                    .bg(hsla(if is_primary {
                                                        menubar_cue
                                                    } else {
                                                        ColorRgba::new(0.0, 0.0, 0.0, 0.0)
                                                    })),
                                            )
                                            // Center Number Badge + Output Name + Compact Spec
                                            .child(
                                                div()
                                                    .w_full()
                                                    .px(px(8.0))
                                                    .flex()
                                                    .flex_col()
                                                    .items_center()
                                                    .gap(px(3.0))
                                                    .child(
                                                        div()
                                                            .flex()
                                                            .items_center()
                                                            .gap(px(5.0))
                                                            .child(
                                                                div()
                                                                    .w(px(18.0))
                                                                    .h(px(18.0))
                                                                    .rounded_full()
                                                                    .bg(hsla(if active {
                                                                        if is_dark {
                                                                            ColorRgba::from_rgb8(240, 242, 247)
                                                                        } else {
                                                                            ColorRgba::from_rgb8(20, 22, 28)
                                                                        }
                                                                    } else {
                                                                        t.text.muted.with_alpha(0.28)
                                                                    }))
                                                                    .text_size(px(10.5))
                                                                    .font_weight(FontWeight::SEMIBOLD)
                                                                    .text_color(hsla(if active {
                                                                        if is_dark {
                                                                            ColorRgba::from_rgb8(14, 15, 20)
                                                                        } else {
                                                                            ColorRgba::from_rgb8(255, 255, 255)
                                                                        }
                                                                    } else {
                                                                        t.text.primary
                                                                    }))
                                                                    .flex()
                                                                    .items_center()
                                                                    .justify_center()
                                                                    .child(format!("{}", mi + 1)),
                                                            )
                                                            .child(
                                                                div()
                                                                    .text_size(px(11.5))
                                                                    .font_weight(FontWeight::SEMIBOLD)
                                                                    .text_color(hsla(if active {
                                                                        t.text.primary
                                                                    } else {
                                                                        t.text.secondary
                                                                    }))
                                                                    .truncate()
                                                                    .child(mon.name.clone()),
                                                            ),
                                                    )
                                                    .when(mh >= 72.0, |d| {
                                                        d.child(
                                                            div()
                                                                .font_family(t.font_mono.clone())
                                                                .text_size(px(9.5))
                                                                .text_color(hsla(t.text.muted))
                                                                .child(format!(
                                                                    "{}×{} · {:.2}×",
                                                                    mon.width, mon.height, mon.scale
                                                                )),
                                                        )
                                                    }),
                                            )
                                            // Quiet bottom Primary pill (only on Main display)
                                            .child(
                                                div()
                                                    .w_full()
                                                    .h(px(18.0))
                                                    .pb(px(4.0))
                                                    .flex()
                                                    .items_center()
                                                    .justify_center()
                                                    .when(is_primary, |d| {
                                                        d.child(
                                                            div()
                                                                .px(px(6.0))
                                                                .py(px(1.0))
                                                                .rounded(px(4.0))
                                                                .bg(hsla(if is_dark {
                                                                    ColorRgba::new(1.0, 1.0, 1.0, 0.08)
                                                                } else {
                                                                    ColorRgba::new(0.0, 0.0, 0.0, 0.07)
                                                                }))
                                                                .text_size(px(8.5))
                                                                .font_weight(FontWeight::SEMIBOLD)
                                                                .text_color(hsla(t.text.secondary))
                                                                .child("MAIN"),
                                                        )
                                                    }),
                                            )
                                    })),
                                    ),
                            )
                            // Compact Unified Alignment Strip + Selected Telemetry Readout
                            .child(
                                div()
                                    .w_full()
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .justify_between()
                                    .gap(px(10.0))
                                    .when(layouts.len() > 1, |d| {
                                        d.child(
                                            SegmentedControl::new("disp-align-seg")
                                                .option(
                                                    "Top",
                                                    false,
                                                    cx.listener(move |v, _, _, cx| {
                                                        let mut list = layouts_align_t.clone();
                                                        let mut cursor_x = 0;
                                                        for m in &mut list {
                                                            let (lw, _) = monitor_logical_size(m);
                                                            m.x = cursor_x;
                                                            m.y = 0;
                                                            cursor_x += lw;
                                                        }
                                                        v.commit_monitor_layouts(list, sel_idx, cx);
                                                    }),
                                                )
                                                .option(
                                                    "Center",
                                                    false,
                                                    cx.listener(move |v, _, _, cx| {
                                                        let mut list = layouts_align_c.clone();
                                                        let max_h = list
                                                            .iter()
                                                            .map(|m| monitor_logical_size(m).1)
                                                            .max()
                                                            .unwrap_or(1080);
                                                        let mut cursor_x = 0;
                                                        for m in &mut list {
                                                            let (lw, lh) = monitor_logical_size(m);
                                                            m.x = cursor_x;
                                                            m.y = (max_h - lh) / 2;
                                                            cursor_x += lw;
                                                        }
                                                        v.commit_monitor_layouts(list, sel_idx, cx);
                                                    }),
                                                )
                                                .option(
                                                    "Bottom",
                                                    false,
                                                    cx.listener(move |v, _, _, cx| {
                                                        let mut list = layouts_align_b.clone();
                                                        let max_h = list
                                                            .iter()
                                                            .map(|m| monitor_logical_size(m).1)
                                                            .max()
                                                            .unwrap_or(1080);
                                                        let mut cursor_x = 0;
                                                        for m in &mut list {
                                                            let (lw, lh) = monitor_logical_size(m);
                                                            m.x = cursor_x;
                                                            m.y = max_h - lh;
                                                            cursor_x += lw;
                                                        }
                                                        v.commit_monitor_layouts(list, sel_idx, cx);
                                                    }),
                                                )
                                                .option(
                                                    "Swap",
                                                    false,
                                                    cx.listener(move |v, _, _, cx| {
                                                        let mut list = layouts_swap.clone();
                                                        list.reverse();
                                                        let max_h = list
                                                            .iter()
                                                            .map(|m| monitor_logical_size(m).1)
                                                            .max()
                                                            .unwrap_or(1080);
                                                        let mut cursor_x = 0;
                                                        for m in &mut list {
                                                            let (lw, lh) = monitor_logical_size(m);
                                                            m.x = cursor_x;
                                                            m.y = (max_h - lh) / 2;
                                                            cursor_x += lw;
                                                        }
                                                        v.commit_monitor_layouts(list, 0, cx);
                                                    }),
                                                )
                                                .option(
                                                    "Stack",
                                                    false,
                                                    cx.listener(move |v, _, _, cx| {
                                                        let mut list = layouts_stack.clone();
                                                        let max_w = list
                                                            .iter()
                                                            .map(|m| monitor_logical_size(m).0)
                                                            .max()
                                                            .unwrap_or(1920);
                                                        let mut cursor_y = 0;
                                                        for m in &mut list {
                                                            let (lw, lh) = monitor_logical_size(m);
                                                            m.x = (max_w - lw) / 2;
                                                            m.y = cursor_y;
                                                            cursor_y += lh;
                                                        }
                                                        v.commit_monitor_layouts(list, sel_idx, cx);
                                                    }),
                                                ),
                                        )
                                    })
                                    .child(
                                        div()
                                            .font_family(t.font_mono.clone())
                                            .text_size(px(11.0))
                                            .text_color(hsla(t.text.muted))
                                            .child(format!(
                                                "{} · ({}, {}) · {}×{} logical",
                                                sel_mon.name, sel_mon.x, sel_mon.y, sel_lw, sel_lh
                                            )),
                                    ),
                            ),
                    )
                    // 2. Selected Display Controls (Primary, Scale, Resolution, Refresh Rate, Rotation)
                    .child(
                        SettingsGroup::titled(format!(
                            "Display {} · {}{}",
                            sel_idx + 1,
                            sel_mon.name,
                            if sel_is_primary { " · Primary" } else { "" }
                        ))
                        .row(SettingRow::with_desc(
                            "Primary Display",
                            "Lock screen (DalyLock) and login prompt appear only on this monitor",
                            if sel_is_primary {
                                Badge::new("Primary", BadgeTone::Accent).into_any_element()
                            } else {
                                Button::new("disp-set-primary", "Set as Primary")
                                    .variant(ButtonVariant::Secondary)
                                    .size(ButtonSize::Sm)
                                    .on_click(cx.listener(move |v, _, _, cx| {
                                        v.snapshot.config.display.preferred_monitor =
                                            Some(sel_name_for_primary.clone());
                                        v.status_note = Some(format!(
                                            "{} set as Primary (DalyLock synced)",
                                            sel_name_for_primary
                                        ));
                                        v.commit_config(cx);
                                    }))
                                    .into_any_element()
                            },
                        ))
                        .row(SettingRow::with_desc(
                            "Scale (HiDPI)",
                            "Neighbors automatically reflow — zero overlap warnings",
                            {
                                let mut seg = SegmentedControl::new("disp-scale-arr");
                                for sc in [1.0_f32, 1.25, 1.5, 1.75, 2.0] {
                                    let list_c = layouts_sc.clone();
                                    seg = seg.option(
                                        format!("{sc}×"),
                                        (sel_mon.scale - sc).abs() < 0.05,
                                        cx.listener(move |v, _, _, cx| {
                                            let mut list = list_c.clone();
                                            if let Some(m) = list.get_mut(sel_idx) {
                                                m.scale = sc;
                                            }
                                            v.commit_monitor_layouts(list, sel_idx, cx);
                                        }),
                                    );
                                }
                                seg
                            },
                        ))
                        .row(SettingRow::with_desc(
                            "Resolution",
                            "Supported display modes detected from Hyprland",
                            {
                                let mut seg = SegmentedControl::new("disp-res");
                                for (rw, rh) in resolutions.into_iter().take(4) {
                                    let list_c = layouts_res.clone();
                                    seg = seg.option(
                                        format!("{rw}×{rh}"),
                                        sel_mon.width == rw && sel_mon.height == rh,
                                        cx.listener(move |v, _, _, cx| {
                                            let mut list = list_c.clone();
                                            if let Some(m) = list.get_mut(sel_idx) {
                                                m.width = rw;
                                                m.height = rh;
                                            }
                                            v.commit_monitor_layouts(list, sel_idx, cx);
                                        }),
                                    );
                                }
                                seg
                            },
                        ))
                        .row(SettingRow::with_desc(
                            "Refresh Rate",
                            "Native panel refresh rate for the selected resolution",
                            {
                                let mut seg = SegmentedControl::new("disp-hz");
                                for hz in refresh_rates.into_iter().take(5) {
                                    let list_c = layouts_hz.clone();
                                    seg = seg.option(
                                        format!("{hz:.0}Hz"),
                                        (sel_mon.refresh_hz - hz).abs() < 2.0,
                                        cx.listener(move |v, _, _, cx| {
                                            let mut list = list_c.clone();
                                            if let Some(m) = list.get_mut(sel_idx) {
                                                m.refresh_hz = hz;
                                            }
                                            v.commit_monitor_layouts(list, sel_idx, cx);
                                        }),
                                    );
                                }
                                seg
                            },
                        ))
                        .row(SettingRow::with_desc(
                            "Orientation",
                            "Portrait & vertical monitor rotation",
                            {
                                let mut seg = SegmentedControl::new("disp-rot");
                                for (tr, lbl) in [(0u8, "0°"), (1, "90°"), (2, "180°"), (3, "270°")] {
                                    let list_c = layouts_rot.clone();
                                    seg = seg.option(
                                        lbl,
                                        sel_mon.transform == tr,
                                        cx.listener(move |v, _, _, cx| {
                                            let mut list = list_c.clone();
                                            if let Some(m) = list.get_mut(sel_idx) {
                                                m.transform = tr;
                                            }
                                            v.commit_monitor_layouts(list, sel_idx, cx);
                                        }),
                                    );
                                }
                                seg
                            },
                        )),
                    )
                    // 3. Brightness & Night Light
                    .child(
                        SettingsGroup::titled("Brightness & Color")
                            .row(SettingRow::with_desc(
                                "Display Backlight",
                                if bri_avail {
                                    "Hardware backlight via brightnessctl / sysfs".into()
                                } else {
                                    bri.availability.display_label()
                                },
                                Slider::new(
                                    "disp-bri",
                                    bri.percent.unwrap_or(0) as f32,
                                    5.0,
                                    100.0,
                                    bri.percent
                                        .map(|p| format!("{p}%"))
                                        .unwrap_or_else(|| "—".into()),
                                )
                                .steps(19)
                                .on_change(cx.listener(|v, val: &f32, _, cx| {
                                    let pct = val.round().clamp(5.0, 100.0) as u8;
                                    v.snapshot.system.brightness.percent = Some(pct);
                                    if let Err(err) = set_brightness_percent(pct) {
                                        v.status_note = Some(err);
                                    }
                                    cx.notify();
                                })),
                            ))
                            .row(SettingRow::with_desc(
                                "Night Light",
                                format!(
                                    "Applies warm {}K tint via hyprsunset / wlsunset",
                                    cfg.display.night_light_temp_kelvin
                                ),
                                Toggle::new("disp-nl", cfg.display.night_light_enabled).on_toggle(
                                    cx.listener(|v, next, _, cx| {
                                        v.snapshot.config.display.night_light_enabled = *next;
                                        let _ = apply_night_light(
                                            *next,
                                            v.snapshot.config.display.night_light_temp_kelvin,
                                        );
                                        v.commit_config(cx);
                                    }),
                                ),
                            ))
                            .row(SettingRow::with_desc(
                                "Color Temperature",
                                "Warm amber (2700K) to neutral daylight (6500K)",
                                Slider::new(
                                    "disp-kel",
                                    cfg.display.night_light_temp_kelvin as f32,
                                    2700.0,
                                    6500.0,
                                    format!("{}K", cfg.display.night_light_temp_kelvin),
                                )
                                .steps(19)
                                .on_change(cx.listener(|v, val: &f32, _, cx| {
                                    let k = val.round() as u32;
                                    v.snapshot.config.display.night_light_temp_kelvin = k;
                                    if v.snapshot.config.display.night_light_enabled {
                                        let _ = apply_night_light(true, k);
                                    }
                                    v.commit_config(cx);
                                })),
                            )),
                    )
                    .into_any_element()
            }

            // =================================================================
            // 6. WORKSPACES
            // =================================================================
            SettingsCategory::Workspaces => {
                let ws_rule_count = (cfg.bar.visible_workspaces as i32).clamp(5, 10);
                div()
                    .flex()
                    .flex_col()
                    .gap(px(20.0))
                    .child(
                        SettingsGroup::titled("Per-Workspace Layout Rules")
                            .rows((1..=ws_rule_count).map(|ws_id| {
                            let current = cfg
                                .window_management
                                .workspace_layouts
                                .get(&ws_id)
                                .cloned()
                                .unwrap_or_else(|| cfg.window_management.default_layout.clone());
                            SettingRow::with_desc(
                                format!("Workspace {ws_id}"),
                                format!("Active: {}", current.display_name()),
                                SegmentedControl::new(format!("ws-ov-{ws_id}"))
                                    .option(
                                        "Dwindle",
                                        current == LayoutKind::Dwindle,
                                        cx.listener(move |v, _, _, cx| {
                                            v.snapshot
                                                .config
                                                .window_management
                                                .workspace_layouts
                                                .insert(ws_id, LayoutKind::Dwindle);
                                            v.commit_config(cx);
                                        }),
                                    )
                                    .option(
                                        "Master",
                                        current == LayoutKind::Master,
                                        cx.listener(move |v, _, _, cx| {
                                            v.snapshot
                                                .config
                                                .window_management
                                                .workspace_layouts
                                                .insert(ws_id, LayoutKind::Master);
                                            v.commit_config(cx);
                                        }),
                                    )
                                    .option(
                                        "Columns",
                                        current == LayoutKind::Scrolling,
                                        cx.listener(move |v, _, _, cx| {
                                            v.snapshot
                                                .config
                                                .window_management
                                                .workspace_layouts
                                                .insert(ws_id, LayoutKind::Scrolling);
                                            v.commit_config(cx);
                                        }),
                                    )
                                    .option(
                                        "Monocle",
                                        current == LayoutKind::Monocle,
                                        cx.listener(move |v, _, _, cx| {
                                            v.snapshot
                                                .config
                                                .window_management
                                                .workspace_layouts
                                                .insert(ws_id, LayoutKind::Monocle);
                                            v.commit_config(cx);
                                        }),
                                    ),
                            )
                            .into_any_element()
                        }))
                        .row(SettingRow::with_desc(
                            "Reset Workspace Overrides",
                            "Inherit global default layout on every workspace",
                            Button::new("ws-reset", "Reset All")
                                .variant(ButtonVariant::Ghost)
                                .size(ButtonSize::Sm)
                                .on_click(cx.listener(|v, _, _, cx| {
                                    v.snapshot.config.window_management.workspace_layouts.clear();
                                    v.commit_config(cx);
                                })),
                        )),
                    )
                    .into_any_element()
            }

            // =================================================================
            // 7. KEYBOARD SHORTCUTS (Single Source of Truth -> DalyKeys)
            // =================================================================
            SettingsCategory::KeyboardShortcuts => {
                let enabled_count = cfg.keybinds.entries.iter().filter(|e| e.enabled).count();
                let total_count = cfg.keybinds.entries.len();
                let profile_count = cfg.keybinds.profiles.len().max(1);
                let active_profile = if cfg.keybinds.active_profile.trim().is_empty() {
                    "Default".to_string()
                } else {
                    cfg.keybinds.active_profile.clone()
                };

                div()
                    .flex()
                    .flex_col()
                    .gap(px(20.0))
                    .child(
                        SettingsGroup::titled("DalyKeys Shortcut Manager")
                            .row(SettingRow::with_desc(
                                "Manage Shortcuts & Profiles",
                                "Create Hyprland bindings, record keys, resolve conflicts, and switch profiles in DalyKeys",
                                Button::new("open-keys", "Open DalyKeys")
                                    .icon(IconName::Keyboard)
                                    .variant(ButtonVariant::Primary)
                                    .size(ButtonSize::Sm)
                                    .on_click(cx.listener(|v, _, _, cx| {
                                        if let Err(e) = launch_command("daly-keys") {
                                            v.status_note = Some(e);
                                            cx.notify();
                                        }
                                    })),
                            ))
                            .row(SettingRow::with_desc(
                                "Primary Shell Modifier",
                                "Global $mainMod written to generated Hyprland Lua & conf files",
                                SegmentedControl::new("kb-mod")
                                    .option(
                                        "SUPER",
                                        cfg.keybinds.main_mod.eq_ignore_ascii_case("SUPER"),
                                        cx.listener(|v, _, _, cx| {
                                            v.snapshot.config.keybinds.main_mod = "SUPER".into();
                                            v.commit_config(cx);
                                        }),
                                    )
                                    .option(
                                        "ALT",
                                        cfg.keybinds.main_mod.eq_ignore_ascii_case("ALT"),
                                        cx.listener(|v, _, _, cx| {
                                            v.snapshot.config.keybinds.main_mod = "ALT".into();
                                            v.commit_config(cx);
                                        }),
                                    ),
                            )),
                    )
                    .child(
                        SettingsGroup::titled("Current Status")
                            .row(SettingRow::with_desc(
                                "Active Profile",
                                format!("{profile_count} saved profile(s)"),
                                Badge::new(active_profile, BadgeTone::Neutral),
                            ))
                            .row(SettingRow::with_desc(
                                "Configured Bindings",
                                "Managed exclusively in DalyKeys to avoid duplicate controls",
                                Badge::new(
                                    format!("{enabled_count} / {total_count} enabled"),
                                    BadgeTone::Neutral,
                                ),
                            )),
                    )
                    .into_any_element()
            }

            // =================================================================
            // 8. PANELS & LAUNCHER
            // =================================================================
            SettingsCategory::Panels => div()
                .flex()
                .flex_col()
                .gap(px(20.0))
                .child(
                    SettingsGroup::titled("DalyBar")
                        .row(SettingRow::with_desc(
                            "Bar Geometry",
                            "Full-width edge strip or rounded floating bar",
                            SegmentedControl::new("bar-geo")
                                .option(
                                    "Edge-to-Edge",
                                    cfg.bar.style == BarStyle::EdgeToEdge,
                                    cx.listener(|v, _, _, cx| {
                                        v.snapshot.config.bar.style = BarStyle::EdgeToEdge;
                                        v.commit_config(cx);
                                    }),
                                )
                                .option(
                                    "Floating",
                                    cfg.bar.style == BarStyle::Floating,
                                    cx.listener(|v, _, _, cx| {
                                        v.snapshot.config.bar.style = BarStyle::Floating;
                                        v.commit_config(cx);
                                    }),
                                )
                                .option(
                                    "Split Islands",
                                    cfg.bar.style == BarStyle::SplitIslands,
                                    cx.listener(|v, _, _, cx| {
                                        v.snapshot.config.bar.style = BarStyle::SplitIslands;
                                        v.commit_config(cx);
                                    }),
                                ),
                        ))
                        .row(SettingRow::with_desc(
                            "Edge Anchor",
                            "Place DalyBar at top or bottom monitor edge",
                            SegmentedControl::new("bar-pos")
                                .option(
                                    "Top",
                                    cfg.bar.position == BarPosition::Top,
                                    cx.listener(|v, _, _, cx| {
                                        v.snapshot.config.bar.position = BarPosition::Top;
                                        v.commit_config(cx);
                                    }),
                                )
                                .option(
                                    "Bottom",
                                    cfg.bar.position == BarPosition::Bottom,
                                    cx.listener(|v, _, _, cx| {
                                        v.snapshot.config.bar.position = BarPosition::Bottom;
                                        v.commit_config(cx);
                                    }),
                                ),
                        ))
                        .row(SettingRow::with_desc(
                            "Panel Height",
                            "Vertical exclusive zone reserved on Wayland",
                            Slider::new(
                                "bar-h",
                                cfg.bar.height as f32,
                                28.0,
                                42.0,
                                format!("{}px", cfg.bar.height),
                            )
                            .steps(7)
                            .on_change(cx.listener(|v, val: &f32, _, cx| {
                                v.snapshot.config.bar.height = val.round() as u32;
                                v.commit_config(cx);
                            })),
                        ))
                        .row(SettingRow::with_desc(
                            "Workspaces Shown",
                            "Always display 1..N workspaces in DalyBar (Auto shows only active ones)",
                            Slider::new(
                                "bar-ws-count",
                                cfg.bar.visible_workspaces.min(10) as f32,
                                0.0,
                                10.0,
                                if cfg.bar.visible_workspaces == 0 {
                                    "Auto".into()
                                } else {
                                    format!("{}", cfg.bar.visible_workspaces.min(10))
                                },
                            )
                            .steps(10)
                            .on_change(cx.listener(|v, val: &f32, _, cx| {
                                v.snapshot.config.bar.visible_workspaces =
                                    val.round().clamp(0.0, 10.0) as u32;
                                v.commit_config(cx);
                            })),
                        ))
                        .row(SettingRow::plain(
                            "Show Active Window Title",
                            Toggle::new("p-win", cfg.bar.show_active_window).on_toggle(
                                cx.listener(|v, next, _, cx| {
                                    v.snapshot.config.bar.show_active_window = *next;
                                    v.commit_config(cx);
                                }),
                            ),
                        ))
                        .row(SettingRow::plain(
                            "Show Clock Seconds",
                            Toggle::new("p-sec", cfg.bar.show_clock_seconds).on_toggle(
                                cx.listener(|v, next, _, cx| {
                                    v.snapshot.config.bar.show_clock_seconds = *next;
                                    v.commit_config(cx);
                                }),
                            ),
                        ))
                        .row(SettingRow::plain(
                            "Show Layout Indicator",
                            Toggle::new("p-lay", cfg.bar.show_layout_badge).on_toggle(cx.listener(
                                |v, next, _, cx| {
                                    v.snapshot.config.bar.show_layout_badge = *next;
                                    v.commit_config(cx);
                                },
                            )),
                        ))
                        .row(SettingRow::plain(
                            "Show Media Integration Pill",
                            Toggle::new("p-med", cfg.bar.show_media).on_toggle(cx.listener(
                                |v, next, _, cx| {
                                    v.snapshot.config.bar.show_media = *next;
                                    v.commit_config(cx);
                                },
                            )),
                        ))
                        .row(SettingRow::with_desc(
                            "Keyboard Layout Badge (EN / RU)",
                            "Show clickable active keyboard layout indicator in DalyBar",
                            Toggle::new("p-kb", cfg.bar.show_keyboard_layout).on_toggle(
                                cx.listener(|v, next, _, cx| {
                                    v.snapshot.config.bar.show_keyboard_layout = *next;
                                    v.commit_config(cx);
                                }),
                            ),
                        ))
                        .row(SettingRow::with_desc(
                            "Microphone Privacy Dot",
                            "Show subtle coral indicator whenever an app captures your mic",
                            Toggle::new("p-mic", cfg.bar.show_mic_indicator).on_toggle(
                                cx.listener(|v, next, _, cx| {
                                    v.snapshot.config.bar.show_mic_indicator = *next;
                                    v.commit_config(cx);
                                }),
                            ),
                        ))
                        .row(SettingRow::with_desc(
                            "Adaptive Wallpaper Contrast",
                            "Automatically tighten DalyBar contrast over light wallpapers",
                            Toggle::new("p-adapt", cfg.bar.adaptive_contrast).on_toggle(
                                cx.listener(|v, next, _, cx| {
                                    v.snapshot.config.bar.adaptive_contrast = *next;
                                    v.commit_config(cx);
                                }),
                            ),
                        ))
                        .row(SettingRow::with_desc(
                            "Right Module Order",
                            "Click any module pill to shift it left in DalyBar",
                            div().flex().flex_wrap().gap(px(5.0)).children(
                                cfg.bar.modules_right.iter().cloned().enumerate().map(
                                    |(idx, name)| {
                                        let hover_bg = t.hover_bg();
                                        div()
                                            .id(("bar-mod-r", idx as u64))
                                            .h(px(24.0))
                                            .px(px(8.0))
                                            .rounded(px(6.0))
                                            .bg(hsla(t.bg.elevated))
                                            .hover(move |s| s.bg(hsla(hover_bg)))
                                            .cursor_pointer()
                                            .on_mouse_down(
                                                gpui::MouseButton::Left,
                                                cx.listener(move |v, _, _, cx| {
                                                    let list =
                                                        &mut v.snapshot.config.bar.modules_right;
                                                    if idx > 0 && idx < list.len() {
                                                        list.swap(idx, idx - 1);
                                                        v.commit_config(cx);
                                                    }
                                                }),
                                            )
                                            .flex()
                                            .items_center()
                                            .text_size(px(11.0))
                                            .text_color(hsla(t.text.secondary))
                                            .child(name)
                                    },
                                ),
                            ),
                        )),
                )
                .child(
                    SettingsGroup::titled("DalyLauncher")
                        .row(SettingRow::with_desc(
                            "Launcher Width",
                            "Horizontal width of the floating command palette",
                            Slider::new(
                                "l-width",
                                cfg.launcher.width as f32,
                                560.0,
                                760.0,
                                format!("{}px", cfg.launcher.width),
                            )
                            .steps(10)
                            .on_change(cx.listener(|v, val: &f32, _, cx| {
                                v.snapshot.config.launcher.width = val.round() as u32;
                                v.commit_config(cx);
                            })),
                        ))
                        .row(SettingRow::plain(
                            "Show Contextual Footer Bar",
                            Toggle::new("l-foot", cfg.launcher.show_footer).on_toggle(cx.listener(
                                |v, next, _, cx| {
                                    v.snapshot.config.launcher.show_footer = *next;
                                    v.commit_config(cx);
                                },
                            )),
                        ))
                        .row(SettingRow::plain(
                            "Open Details Inspector by Default",
                            Toggle::new("l-prev", cfg.launcher.show_preview).on_toggle(
                                cx.listener(|v, next, _, cx| {
                                    v.snapshot.config.launcher.show_preview = *next;
                                    v.commit_config(cx);
                                }),
                            ),
                        ))
                        .row(SettingRow::with_desc(
                            "Built-in Calculator",
                            "Evaluate inline math expressions (`= 24 * 60`)",
                            Toggle::new("l-calc", cfg.launcher.enable_calculator).on_toggle(
                                cx.listener(|v, next, _, cx| {
                                    v.snapshot.config.launcher.enable_calculator = *next;
                                    v.commit_config(cx);
                                }),
                            ),
                        ))
                        .row(SettingRow::with_desc(
                            "Shell Command Execution",
                            "Run terminal commands directly with `>` prefix",
                            Toggle::new("l-cmd", cfg.launcher.enable_shell_commands).on_toggle(
                                cx.listener(|v, next, _, cx| {
                                    v.snapshot.config.launcher.enable_shell_commands = *next;
                                    v.commit_config(cx);
                                }),
                            ),
                        )),
                )
                .into_any_element(),

            // =================================================================
            // 9. NOTIFICATIONS
            // =================================================================
            SettingsCategory::Notifications => div()
                .flex()
                .flex_col()
                .gap(px(20.0))
                .child(
                    SettingsGroup::titled("Notification Behavior")
                        .row(SettingRow::with_desc(
                            "Do Not Disturb",
                            "Silence popup toasts while retaining notification history",
                            Toggle::new("n-dnd", cfg.notifications.do_not_disturb).on_toggle(
                                cx.listener(|v, next, _, cx| {
                                    v.snapshot.config.notifications.do_not_disturb = *next;
                                    v.commit_config(cx);
                                }),
                            ),
                        ))
                        .row(SettingRow::with_desc(
                            "Auto-DND in Fullscreen & Games",
                            "Suppress floating toasts automatically when a window is fullscreen",
                            Toggle::new("n-auto-fs", cfg.notifications.auto_dnd_fullscreen)
                                .on_toggle(cx.listener(|v, next, _, cx| {
                                    v.snapshot.config.notifications.auto_dnd_fullscreen = *next;
                                    v.commit_config(cx);
                                })),
                        ))
                        .row(SettingRow::with_desc(
                            "Auto-DND while Recording",
                            "Hide notification popups during DalyShot screen recordings",
                            Toggle::new("n-auto-rec", cfg.notifications.auto_dnd_recording)
                                .on_toggle(cx.listener(|v, next, _, cx| {
                                    v.snapshot.config.notifications.auto_dnd_recording = *next;
                                    v.commit_config(cx);
                                })),
                        ))
                        .row(SettingRow::with_desc(
                            "Group by Application",
                            "Cluster notifications from the same sender together",
                            Toggle::new("n-grp", cfg.notifications.group_by_app).on_toggle(
                                cx.listener(|v, next, _, cx| {
                                    v.snapshot.config.notifications.group_by_app = *next;
                                    v.commit_config(cx);
                                }),
                            ),
                        ))
                        .row(SettingRow::with_desc(
                            "Toast Auto-Dismiss Duration",
                            "Seconds before floating notification banners glide away",
                            Slider::new(
                                "n-timeout",
                                (cfg.notifications.default_timeout_ms / 1000) as f32,
                                2.0,
                                15.0,
                                format!("{}s", cfg.notifications.default_timeout_ms / 1000),
                            )
                            .steps(13)
                            .on_change(cx.listener(|v, val: &f32, _, cx| {
                                v.snapshot.config.notifications.default_timeout_ms =
                                    (val.round() as u64) * 1000;
                                v.commit_config(cx);
                            })),
                        ))
                        .row(SettingRow::with_desc(
                            "Maximum Visible Toasts",
                            "Maximum floating banners stacked simultaneously",
                            SegmentedControl::new("n-max")
                                .option(
                                    "1",
                                    cfg.notifications.max_visible_toasts == 1,
                                    cx.listener(|v, _, _, cx| {
                                        v.snapshot.config.notifications.max_visible_toasts = 1;
                                        v.commit_config(cx);
                                    }),
                                )
                                .option(
                                    "2",
                                    cfg.notifications.max_visible_toasts == 2,
                                    cx.listener(|v, _, _, cx| {
                                        v.snapshot.config.notifications.max_visible_toasts = 2;
                                        v.commit_config(cx);
                                    }),
                                )
                                .option(
                                    "3",
                                    cfg.notifications.max_visible_toasts == 3,
                                    cx.listener(|v, _, _, cx| {
                                        v.snapshot.config.notifications.max_visible_toasts = 3;
                                        v.commit_config(cx);
                                    }),
                                )
                                .option(
                                    "4",
                                    cfg.notifications.max_visible_toasts == 4,
                                    cx.listener(|v, _, _, cx| {
                                        v.snapshot.config.notifications.max_visible_toasts = 4;
                                        v.commit_config(cx);
                                    }),
                                ),
                        ))
                        .row(SettingRow::with_desc(
                            "Preview Notification Toast",
                            "Send a real Freedesktop notification right now",
                            Button::new("n-test", "Send Test")
                                .size(ButtonSize::Sm)
                                .on_click(cx.listener(|v, _, _, cx| {
                                    let _ = launch_command(
                                        "notify-send -a 'DalyShell' 'Test Notification' 'Floating toasts and spring animations are active'",
                                    );
                                    v.status_note = Some("Sent test".into());
                                    cx.notify();
                                })),
                        )),
                )
                .when(!cfg.notifications.muted_apps.is_empty(), |d| {
                    d.child(SettingsGroup::titled("Muted Applications").rows(
                        cfg.notifications.muted_apps.iter().enumerate().map(|(i, app)| {
                            SettingRow::plain(
                                app.clone(),
                                Button::new(("unmute-app", i as u64), "Unmute")
                                    .size(ButtonSize::Sm)
                                    .variant(ButtonVariant::Ghost)
                                    .on_click(cx.listener(move |v, _, _, cx| {
                                        if i < v.snapshot.config.notifications.muted_apps.len() {
                                            v.snapshot.config.notifications.muted_apps.remove(i);
                                            v.commit_config(cx);
                                        }
                                    })),
                            )
                            .into_any_element()
                        }),
                    ))
                })
                .into_any_element(),

            // =================================================================
            // 10. SOUND / AUDIO (macOS Sound & Windows Sound grade)
            // =================================================================
            SettingsCategory::Audio => {
                let aud = &self.snapshot.system.audio;
                let avail = matches!(aud.availability, ServiceAvailability::Available);
                let max_vol = if cfg.audio.allow_overamplification {
                    150.0
                } else {
                    100.0
                };
                div()
                    .flex()
                    .flex_col()
                    .gap(px(20.0))
                    .child(
                        SettingsGroup::titled("Output")
                            .row(SettingRow::with_desc(
                                "Output Volume",
                                if avail {
                                    aud.default_sink
                                        .clone()
                                        .unwrap_or_else(|| "Default PipeWire Output".into())
                                } else {
                                    aud.availability.display_label()
                                },
                                Slider::new(
                                    "aud-vol",
                                    aud.volume_percent as f32,
                                    0.0,
                                    max_vol,
                                    if avail {
                                        format!("{}%", aud.volume_percent)
                                    } else {
                                        "—".into()
                                    },
                                )
                                .steps(25)
                                .on_change(cx.listener(|v, val: &f32, _, cx| {
                                    let pct = val.round().clamp(0.0, 150.0) as u8;
                                    v.snapshot.system.audio.volume_percent = pct;
                                    if let Err(err) = set_audio_volume(pct) {
                                        v.status_note = Some(err);
                                    }
                                    cx.notify();
                                })),
                            ))
                            .row(SettingRow::with_desc(
                                "Mute Output",
                                "Silence default audio output sink",
                                Toggle::new("aud-mute", aud.muted).on_toggle(cx.listener(
                                    |v, next, _, cx| {
                                        v.snapshot.system.audio.muted = *next;
                                        if let Err(err) = set_audio_muted(*next) {
                                            v.status_note = Some(err);
                                        }
                                        cx.notify();
                                    },
                                )),
                            ))
                            .row(SettingRow::with_desc(
                                "Audio Test",
                                "Play a short Freedesktop feedback chime on current output",
                                Button::new("aud-test", "Test Sound")
                                    .size(ButtonSize::Sm)
                                    .on_click(cx.listener(|v, _, _, cx| {
                                        match play_test_sound() {
                                            Ok(()) => v.status_note = Some("Played chime".into()),
                                            Err(e) => v.status_note = Some(e),
                                        }
                                        cx.notify();
                                    })),
                            )),
                    )
                    .when(!aud.outputs.is_empty(), |d| {
                        d.child(SettingsGroup::titled("Output Devices").rows(
                            aud.outputs.iter().enumerate().map(|(i, dev)| {
                                let node_id = dev.id.clone();
                                SettingRow::with_desc(
                                    dev.name.clone(),
                                    format!("PipeWire Node #{}", dev.id),
                                    Button::new(
                                        ("sink-sel", i as u64),
                                        if dev.is_default { "Active" } else { "Select" },
                                    )
                                    .size(ButtonSize::Sm)
                                    .variant(if dev.is_default {
                                        ButtonVariant::Primary
                                    } else {
                                        ButtonVariant::Secondary
                                    })
                                    .on_click(cx.listener(move |v, _, _, cx| {
                                        match set_default_audio_node(&node_id) {
                                            Ok(()) => v.status_note = Some("Output switched".into()),
                                            Err(e) => v.status_note = Some(e),
                                        }
                                        cx.notify();
                                    })),
                                )
                                .into_any_element()
                            }),
                        ))
                    })
                    .child(
                        SettingsGroup::titled("Input (Microphone)")
                            .row(SettingRow::with_desc(
                                "Input Volume",
                                if avail {
                                    aud.default_source
                                        .clone()
                                        .unwrap_or_else(|| "Default PipeWire Microphone".into())
                                } else {
                                    aud.availability.display_label()
                                },
                                Slider::new(
                                    "mic-vol",
                                    aud.input_volume_percent as f32,
                                    0.0,
                                    100.0,
                                    if avail {
                                        format!("{}%", aud.input_volume_percent)
                                    } else {
                                        "—".into()
                                    },
                                )
                                .steps(20)
                                .on_change(cx.listener(|v, val: &f32, _, cx| {
                                    let pct = val.round().clamp(0.0, 100.0) as u8;
                                    v.snapshot.system.audio.input_volume_percent = pct;
                                    if let Err(err) = set_mic_volume(pct) {
                                        v.status_note = Some(err);
                                    }
                                    cx.notify();
                                })),
                            ))
                            .row(SettingRow::with_desc(
                                "Mute Microphone",
                                "Disable default PipeWire audio input source",
                                Toggle::new("mic-mute", aud.input_muted).on_toggle(cx.listener(
                                    |v, next, _, cx| {
                                        v.snapshot.system.audio.input_muted = *next;
                                        if let Err(err) = set_mic_muted(*next) {
                                            v.status_note = Some(err);
                                        }
                                        cx.notify();
                                    },
                                )),
                            )),
                    )
                    .when(!aud.inputs.is_empty(), |d| {
                        d.child(SettingsGroup::titled("Input Devices").rows(
                            aud.inputs.iter().enumerate().map(|(i, dev)| {
                                let node_id = dev.id.clone();
                                SettingRow::with_desc(
                                    dev.name.clone(),
                                    format!("PipeWire Node #{}", dev.id),
                                    Button::new(
                                        ("src-sel", i as u64),
                                        if dev.is_default { "Active" } else { "Select" },
                                    )
                                    .size(ButtonSize::Sm)
                                    .variant(if dev.is_default {
                                        ButtonVariant::Primary
                                    } else {
                                        ButtonVariant::Secondary
                                    })
                                    .on_click(cx.listener(move |v, _, _, cx| {
                                        match set_default_audio_node(&node_id) {
                                            Ok(()) => v.status_note = Some("Input switched".into()),
                                            Err(e) => v.status_note = Some(e),
                                        }
                                        cx.notify();
                                    })),
                                )
                                .into_any_element()
                            }),
                        ))
                    })
                    .child(
                        SettingsGroup::titled("Audio Preferences")
                            .row(SettingRow::with_desc(
                                "Volume Key Step",
                                "Increment per media volume key press",
                                SegmentedControl::new("aud-step")
                                    .option(
                                        "2%",
                                        cfg.audio.step_percent == 2,
                                        cx.listener(|v, _, _, cx| {
                                            v.snapshot.config.audio.step_percent = 2;
                                            v.commit_config(cx);
                                        }),
                                    )
                                    .option(
                                        "5%",
                                        cfg.audio.step_percent == 5,
                                        cx.listener(|v, _, _, cx| {
                                            v.snapshot.config.audio.step_percent = 5;
                                            v.commit_config(cx);
                                        }),
                                    )
                                    .option(
                                        "10%",
                                        cfg.audio.step_percent == 10,
                                        cx.listener(|v, _, _, cx| {
                                            v.snapshot.config.audio.step_percent = 10;
                                            v.commit_config(cx);
                                        }),
                                    ),
                            ))
                            .row(SettingRow::with_desc(
                                "Allow Overamplification",
                                "Permit boosting output volume up to 150%",
                                Toggle::new("aud-over", cfg.audio.allow_overamplification)
                                    .on_toggle(cx.listener(|v, next, _, cx| {
                                        v.snapshot.config.audio.allow_overamplification = *next;
                                        v.commit_config(cx);
                                    })),
                            ))
                            .row(SettingRow::plain(
                                "Show OSD on Volume Change",
                                Toggle::new("aud-osd", cfg.audio.show_osd_on_change).on_toggle(
                                    cx.listener(|v, next, _, cx| {
                                        v.snapshot.config.audio.show_osd_on_change = *next;
                                        v.commit_config(cx);
                                    }),
                                ),
                            )),
                    )
                    .into_any_element()
            }

            // =================================================================
            // 11. NETWORK
            // =================================================================
            SettingsCategory::Network => {
                let net = &self.snapshot.system.network;
                let avail = matches!(net.availability, ServiceAvailability::Available);
                let conn_desc = if !avail {
                    net.availability.display_label()
                } else {
                    let ssid = net
                        .connected_ssid
                        .clone()
                        .unwrap_or_else(|| "Not connected".into());
                    match &net.ip_address {
                        Some(ip) => format!("{ssid} · {ip}"),
                        None => ssid,
                    }
                };
                div()
                    .flex()
                    .flex_col()
                    .gap(px(20.0))
                    .child(
                        SettingsGroup::titled("Wi-Fi & Connectivity")
                            .row(SettingRow::with_desc(
                                "Wi-Fi Radio",
                                conn_desc,
                                Toggle::new("net-wifi", net.wifi_enabled).on_toggle(cx.listener(
                                    |v, next, _, cx| {
                                        v.snapshot.system.network.wifi_enabled = *next;
                                        if let Err(err) = set_wifi_enabled(*next) {
                                            v.status_note = Some(err);
                                        }
                                        cx.notify();
                                    },
                                )),
                            ))
                            .when(net.ethernet_connected, |g| {
                                g.row(SettingRow::with_desc(
                                    "Ethernet",
                                    net.ip_address
                                        .clone()
                                        .unwrap_or_else(|| "Wired interface active".into()),
                                    Badge::new("Connected", BadgeTone::Success),
                                ))
                            })
                            .row(SettingRow::with_desc(
                                "Nearby Networks",
                                "Query NetworkManager for visible Wi-Fi access points",
                                Button::new(
                                    "net-scan",
                                    if self.wifi_scanning {
                                        "Scanning…"
                                    } else {
                                        "Scan Wi-Fi"
                                    },
                                )
                                .size(ButtonSize::Sm)
                                .on_click(cx.listener(|v, _, _, cx| v.refresh_wifi(cx))),
                            )),
                    )
                    .when(!self.wifi_networks.is_empty(), |d| {
                        d.child(SettingsGroup::titled("Available Networks").rows(
                            self.wifi_networks.iter().enumerate().map(|(i, ap)| {
                                let ssid = ap.ssid.clone();
                                SettingRow::with_desc(
                                    ap.ssid.clone(),
                                    format!("{}% · {}", ap.signal, ap.security),
                                    Button::new(
                                        ("wifi-ap", i as u64),
                                        if ap.in_use { "Connected" } else { "Connect" },
                                    )
                                    .size(ButtonSize::Sm)
                                    .variant(if ap.in_use {
                                        ButtonVariant::Primary
                                    } else {
                                        ButtonVariant::Secondary
                                    })
                                    .on_click(cx.listener(move |v, _, _, cx| {
                                        match connect_wifi_ssid(&ssid) {
                                            Ok(()) => {
                                                v.status_note = Some(format!("Connected to {ssid}"))
                                            }
                                            Err(e) => v.status_note = Some(e),
                                        }
                                        cx.notify();
                                    })),
                                )
                                .into_any_element()
                            }),
                        ))
                    })
                    .child(
                        SettingsGroup::titled("Bar Integration")
                            .row(SettingRow::plain(
                                "Show SSID in DalyBar",
                                Toggle::new("net-ssid", cfg.network.show_ssid_in_bar).on_toggle(
                                    cx.listener(|v, next, _, cx| {
                                        v.snapshot.config.network.show_ssid_in_bar = *next;
                                        v.commit_config(cx);
                                    }),
                                ),
                            ))
                            .row(SettingRow::with_desc(
                                "Status Poll Interval",
                                "How often DalyShell refreshes hardware network telemetry",
                                SegmentedControl::new("net-poll")
                                    .option(
                                        "3s",
                                        cfg.network.poll_interval_secs == 3,
                                        cx.listener(|v, _, _, cx| {
                                            v.snapshot.config.network.poll_interval_secs = 3;
                                            v.commit_config(cx);
                                        }),
                                    )
                                    .option(
                                        "5s",
                                        cfg.network.poll_interval_secs == 5,
                                        cx.listener(|v, _, _, cx| {
                                            v.snapshot.config.network.poll_interval_secs = 5;
                                            v.commit_config(cx);
                                        }),
                                    )
                                    .option(
                                        "10s",
                                        cfg.network.poll_interval_secs == 10,
                                        cx.listener(|v, _, _, cx| {
                                            v.snapshot.config.network.poll_interval_secs = 10;
                                            v.commit_config(cx);
                                        }),
                                    ),
                            )),
                    )
                    .into_any_element()
            }

            // =================================================================
            // 12. BLUETOOTH
            // =================================================================
            SettingsCategory::Bluetooth => {
                let bt = &self.snapshot.system.bluetooth;
                div()
                    .flex()
                    .flex_col()
                    .gap(px(20.0))
                    .child(
                        SettingsGroup::titled("BlueZ Adapter")
                            .row(SettingRow::with_desc(
                                "Bluetooth Power",
                                bt.availability.display_label(),
                                Toggle::new("bt-pwr", bt.powered).on_toggle(cx.listener(
                                    |v, next, _, cx| {
                                        v.snapshot.system.bluetooth.powered = *next;
                                        if let Err(err) = set_bluetooth_enabled(*next) {
                                            v.status_note = Some(err);
                                        }
                                        cx.notify();
                                    },
                                )),
                            ))
                            .row(SettingRow::with_desc(
                                "Known Devices",
                                "Query BlueZ for paired and connected peripherals",
                                Button::new(
                                    "bt-refresh",
                                    if self.bt_scanning {
                                        "Refreshing…"
                                    } else {
                                        "Refresh Devices"
                                    },
                                )
                                .size(ButtonSize::Sm)
                                .on_click(cx.listener(|v, _, _, cx| v.refresh_bluetooth(cx))),
                            ))
                            .row(SettingRow::plain(
                                "Show Device Battery in Quick Settings",
                                Toggle::new("bt-bat", cfg.bluetooth.show_battery_in_control)
                                    .on_toggle(cx.listener(|v, next, _, cx| {
                                        v.snapshot.config.bluetooth.show_battery_in_control = *next;
                                        v.commit_config(cx);
                                    })),
                            )),
                    )
                    .when(!self.bt_devices.is_empty(), |d| {
                        d.child(SettingsGroup::titled("Devices").rows(
                            self.bt_devices.iter().enumerate().map(|(i, dev)| {
                                let mac = dev.mac.clone();
                                let next_conn = !dev.connected;
                                let bat = dev
                                    .battery_percent
                                    .map(|b| format!(" · {b}%"))
                                    .unwrap_or_default();
                                SettingRow::with_desc(
                                    dev.name.clone(),
                                    format!(
                                        "{}{}",
                                        if dev.connected {
                                            "Connected"
                                        } else if dev.paired {
                                            "Paired"
                                        } else {
                                            "Discovered"
                                        },
                                        bat
                                    ),
                                    Button::new(
                                        ("bt-dev", i as u64),
                                        if dev.connected {
                                            "Disconnect"
                                        } else {
                                            "Connect"
                                        },
                                    )
                                    .size(ButtonSize::Sm)
                                    .variant(if dev.connected {
                                        ButtonVariant::Secondary
                                    } else {
                                        ButtonVariant::Primary
                                    })
                                    .on_click(cx.listener(move |v, _, _, cx| {
                                        match set_bluetooth_device_connected(&mac, next_conn) {
                                            Ok(()) => v.refresh_bluetooth(cx),
                                            Err(e) => {
                                                v.status_note = Some(e);
                                                cx.notify();
                                            }
                                        }
                                    })),
                                )
                                .into_any_element()
                            }),
                        ))
                    })
                    .into_any_element()
            }

            // =================================================================
            // 13. STARTUP APPLICATIONS
            // =================================================================
            SettingsCategory::StartupApplications => div()
                .flex()
                .flex_col()
                .gap(px(20.0))
                .child(
                    SettingsGroup::titled("Autostart Entries")
                        .when(cfg.startup.entries.is_empty(), |g| {
                            g.row(SettingRow::with_desc(
                                "No startup entries configured",
                                "Add background utilities launched with your Hyprland session",
                                Badge::new("Empty", BadgeTone::Neutral),
                            ))
                        })
                        .rows(cfg.startup.entries.iter().enumerate().map(|(idx, e)| {
                            SettingRow::with_desc(
                                e.name.clone(),
                                e.command.clone(),
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .child(Toggle::new(("st-en", idx as u64), e.enabled).on_toggle(
                                        cx.listener(move |v, next, _, cx| {
                                            if let Some(entry) =
                                                v.snapshot.config.startup.entries.get_mut(idx)
                                            {
                                                entry.enabled = *next;
                                                v.commit_config(cx);
                                            }
                                        }),
                                    ))
                                    .child(
                                        Button::new(("st-del", idx as u64), "Remove")
                                            .size(ButtonSize::Sm)
                                            .variant(ButtonVariant::Ghost)
                                            .on_click(cx.listener(move |v, _, _, cx| {
                                                if idx < v.snapshot.config.startup.entries.len() {
                                                    v.snapshot.config.startup.entries.remove(idx);
                                                    v.commit_config(cx);
                                                }
                                            })),
                                    ),
                            )
                            .into_any_element()
                        })),
                )
                .child(
                    SettingsGroup::titled("Quick-Add Session Services")
                        .row(SettingRow::with_desc(
                            "DalyWave Audio Player",
                            "dalywave --minimized",
                            Button::new("add-st-wave", "Add")
                                .size(ButtonSize::Sm)
                                .on_click(cx.listener(|v, _, _, cx| {
                                    v.snapshot.config.startup.entries.push(StartupEntry {
                                        name: "DalyWave".into(),
                                        command: "dalywave --minimized".into(),
                                        enabled: true,
                                    });
                                    v.commit_config(cx);
                                })),
                        ))
                        .row(SettingRow::with_desc(
                            "Clipboard History Watcher",
                            "wl-paste --watch cliphist store",
                            Button::new("add-st-clip", "Add")
                                .size(ButtonSize::Sm)
                                .on_click(cx.listener(|v, _, _, cx| {
                                    v.snapshot.config.startup.entries.push(StartupEntry {
                                        name: "Clipboard History".into(),
                                        command: "wl-paste --watch cliphist store".into(),
                                        enabled: true,
                                    });
                                    v.commit_config(cx);
                                })),
                        ))
                        .row(SettingRow::with_desc(
                            "Idle & Screen Lock Daemon",
                            "hypridle",
                            Button::new("add-st-idle", "Add")
                                .size(ButtonSize::Sm)
                                .on_click(cx.listener(|v, _, _, cx| {
                                    v.snapshot.config.startup.entries.push(StartupEntry {
                                        name: "Hypridle".into(),
                                        command: "hypridle".into(),
                                        enabled: true,
                                    });
                                    v.commit_config(cx);
                                })),
                        )),
                )
                .into_any_element(),

            // =================================================================
            // 14. PERFORMANCE
            // =================================================================
            SettingsCategory::Performance => {
                let tel = &self.snapshot.system.telemetry;
                let mem_ratio = if tel.memory_total_mb > 0 {
                    (tel.memory_used_mb as f32 / tel.memory_total_mb as f32).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                div()
                    .flex()
                    .flex_col()
                    .gap(px(20.0))
                    .child(
                        SettingsGroup::titled("Resource & Power Budget")
                            .row(SettingRow::with_desc(
                                "Game Mode",
                                "Disable Hyprland blur/animations/gaps, pause live video wallpaper & switch to Performance",
                                Toggle::new("perf-gm", cfg.performance.game_mode).on_toggle(
                                    cx.listener(|v, next, _, cx| {
                                        v.snapshot.config.performance.game_mode = *next;
                                        v.bridge.send(IpcRequest::SetGameMode { enabled: *next });
                                        v.commit_config(cx);
                                    }),
                                ),
                            ))
                            .row(SettingRow::with_desc(
                                "Caffeine (Keep Awake)",
                                "Prevent display dimming and idle lock via systemd-inhibit",
                                Toggle::new("perf-caf", cfg.performance.caffeine_enabled)
                                    .on_toggle(cx.listener(|v, next, _, cx| {
                                        v.snapshot.config.performance.caffeine_enabled = *next;
                                        v.bridge.send(IpcRequest::SetCaffeine { enabled: *next });
                                        v.commit_config(cx);
                                    })),
                            ))
                            .row(SettingRow::with_desc(
                                "Power Profile",
                                "Active CPU / thermal policy via powerprofilesctl",
                                SegmentedControl::new("perf-prof")
                                    .option(
                                        "Quiet",
                                        cfg.performance.power_profile == "power-saver",
                                        cx.listener(|v, _, _, cx| {
                                            v.snapshot.config.performance.power_profile =
                                                "power-saver".into();
                                            v.bridge.send(IpcRequest::SetPowerProfile {
                                                profile: "power-saver".into(),
                                            });
                                            v.commit_config(cx);
                                        }),
                                    )
                                    .option(
                                        "Balanced",
                                        cfg.performance.power_profile == "balanced",
                                        cx.listener(|v, _, _, cx| {
                                            v.snapshot.config.performance.power_profile =
                                                "balanced".into();
                                            v.bridge.send(IpcRequest::SetPowerProfile {
                                                profile: "balanced".into(),
                                            });
                                            v.commit_config(cx);
                                        }),
                                    )
                                    .option(
                                        "Performance",
                                        cfg.performance.power_profile == "performance",
                                        cx.listener(|v, _, _, cx| {
                                            v.snapshot.config.performance.power_profile =
                                                "performance".into();
                                            v.bridge.send(IpcRequest::SetPowerProfile {
                                                profile: "performance".into(),
                                            });
                                            v.commit_config(cx);
                                        }),
                                    ),
                            ))
                            .row(SettingRow::with_desc(
                                "Standby Shell Surfaces",
                                "Keep unified GPU context warm for instant overlay response",
                                Toggle::new("perf-l", cfg.performance.standby_launcher).on_toggle(
                                    cx.listener(|v, next, _, cx| {
                                        v.snapshot.config.performance.standby_launcher = *next;
                                        v.commit_config(cx);
                                    }),
                                ),
                            ))
                            .row(SettingRow::with_desc(
                                "Demand-Gated FFT Streams",
                                "Pause audio spectrum visualizers whenever surfaces are hidden",
                                Toggle::new("perf-fft", cfg.performance.pause_fft_when_hidden)
                                    .on_toggle(cx.listener(|v, next, _, cx| {
                                        v.snapshot.config.performance.pause_fft_when_hidden = *next;
                                        v.commit_config(cx);
                                    })),
                            )),
                    )
                    .child(
                        SettingsGroup::titled("Updates & Shell Backup")
                            .row(SettingRow::with_desc(
                                "System Packages (Arch, AUR & Flatpak)",
                                if self.snapshot.system.pending_updates_count > 0 {
                                    format!(
                                        "{} updates available across Arch, AUR & Flathub",
                                        self.snapshot.system.pending_updates_count
                                    )
                                } else {
                                    "Manage Arch, AUR & Flatpak applications in DalyPkg".into()
                                },
                                Button::new("perf-open-pkg", "Open DalyPkg")
                                    .size(ButtonSize::Sm)
                                    .on_click(cx.listener(|_, _, _, _| {
                                        let _ = launch_command("daly-pkg");
                                    })),
                            ))
                            .row(SettingRow::with_desc(
                                "1-File Shell Backup (.dalyshell)",
                                ConfigStore::new()
                                    .ok()
                                    .map(|s| s.default_bundle_path().display().to_string())
                                    .unwrap_or_else(|| "dalyshell-backup.dalyshell".into()),
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(
                                        Button::new("perf-exp", "Export")
                                            .size(ButtonSize::Sm)
                                            .on_click(cx.listener(|v, _, _, cx| {
                                                if let Ok(store) = ConfigStore::new() {
                                                    let path = store.default_bundle_path();
                                                    match store
                                                        .export_bundle(&v.snapshot.config, &path)
                                                    {
                                                        Ok(saved) => {
                                                            v.status_note = Some(format!(
                                                                "Exported {}",
                                                                saved.display()
                                                            ));
                                                        }
                                                        Err(e) => {
                                                            v.status_note = Some(e.to_string());
                                                        }
                                                    }
                                                }
                                                cx.notify();
                                            })),
                                    )
                                    .child(
                                        Button::new("perf-imp", "Restore")
                                            .variant(ButtonVariant::Ghost)
                                            .size(ButtonSize::Sm)
                                            .on_click(cx.listener(|v, _, _, cx| {
                                                if let Ok(store) = ConfigStore::new() {
                                                    let path = store.default_bundle_path();
                                                    match store.import_bundle(&path) {
                                                        Ok(restored) => {
                                                            v.snapshot.config = restored;
                                                            v.commit_config(cx);
                                                            v.status_note = Some(
                                                                "Restored backup & synced Hyprland"
                                                                    .into(),
                                                            );
                                                        }
                                                        Err(e) => {
                                                            v.status_note = Some(e.to_string());
                                                        }
                                                    }
                                                }
                                                cx.notify();
                                            })),
                                    ),
                            )),
                    )
                    .child(
                        SettingsGroup::titled("Live System Telemetry")
                            .row(SettingRow::with_desc(
                                "Memory Usage",
                                if tel.memory_total_mb > 0 {
                                    format!(
                                        "{:.1} GiB / {:.1} GiB",
                                        tel.memory_used_mb as f64 / 1024.0,
                                        tel.memory_total_mb as f64 / 1024.0
                                    )
                                } else {
                                    tel.availability.display_label()
                                },
                                div().w(px(160.0)).child(ProgressBar::new(mem_ratio).height(5.0)),
                            ))
                            .row(SettingRow::with_desc(
                                "CPU Load Average (1m)",
                                "Real kernel scheduler load average",
                                Badge::new(format!("{:.2}", tel.load_avg_1m), BadgeTone::Neutral),
                            )),
                    )
                    .into_any_element()
            }

            // =================================================================
            // 15. EXTENSIONS
            // =================================================================
            SettingsCategory::Extensions => div()
                .flex()
                .flex_col()
                .gap(px(20.0))
                .child(
                    SettingsGroup::titled("Extension Platform")
                        .row(SettingRow::with_desc(
                            "Open IPC Extension Protocol",
                            "Allow DalyWave & third-party tools over Unix domain socket",
                            Toggle::new("ext-ipc", cfg.extensions.enable_external_ipc).on_toggle(
                                cx.listener(|v, next, _, cx| {
                                    v.snapshot.config.extensions.enable_external_ipc = *next;
                                    v.commit_config(cx);
                                }),
                            ),
                        ))
                        .row(SettingRow::with_desc(
                            "Built-in MPRIS2 Adapter",
                            "Automatic playback info for browsers, mpv, Spotify, and players",
                            Toggle::new("ext-mpris", cfg.extensions.enable_mpris_builtin)
                                .on_toggle(cx.listener(|v, next, _, cx| {
                                    v.snapshot.config.extensions.enable_mpris_builtin = *next;
                                    v.commit_config(cx);
                                })),
                        )),
                )
                .child(
                    SettingsGroup::titled("Connected Extensions")
                        .when(self.snapshot.extensions.is_empty(), |g| {
                            g.row(SettingRow::with_desc(
                                "No external clients connected",
                                "Start DalyWave or `daly-ext-demo` to connect over IPC",
                                Badge::new("Idle", BadgeTone::Neutral),
                            ))
                        })
                        .rows(self.snapshot.extensions.iter().map(|ext| {
                            SettingRow::with_desc(
                                format!("{} · v{}", ext.manifest.name, ext.manifest.version),
                                ext.manifest.description.clone(),
                                Badge::new("Connected", BadgeTone::Success),
                            )
                            .into_any_element()
                        })),
                )
                .into_any_element(),

            // =================================================================
            // 16. ABOUT
            // =================================================================
            SettingsCategory::About => {
                let comp = match &self.snapshot.compositor_status {
                    CompositorStatus::Connected { version } => format!("Hyprland {version}"),
                    CompositorStatus::Disconnected { .. } => "Wayland Session".into(),
                    CompositorStatus::UnsupportedPlatform => {
                        format!("{} Preview", std::env::consts::OS)
                    }
                };
                div()
                    .flex()
                    .flex_col()
                    .gap(px(20.0))
                    .child(
                        SettingsGroup::untitled().row(
                            div()
                                .p(px(16.0))
                                .flex()
                                .flex_col()
                                .gap(px(4.0))
                                .child(
                                    div()
                                        .text_size(px(17.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child("DalyShell 0.1.0"),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.5))
                                        .text_color(hsla(t.text.secondary))
                                        .child("GPU-accelerated Wayland desktop shell built with Rust + GPUI 0.3.0"),
                                ),
                        ),
                    )
                    .child(
                        SettingsGroup::titled("System Specifications")
                            .row(SettingRow::plain(
                                "Operating System",
                                Badge::new(self.host_info.os_name.clone(), BadgeTone::Neutral),
                            ))
                            .row(SettingRow::plain(
                                "Hostname",
                                Badge::new(self.host_info.hostname.clone(), BadgeTone::Neutral),
                            ))
                            .row(SettingRow::plain(
                                "Kernel",
                                Badge::new(self.host_info.kernel.clone(), BadgeTone::Neutral),
                            ))
                            .row(SettingRow::plain(
                                "Processor",
                                Badge::new(self.host_info.cpu_model.clone(), BadgeTone::Neutral),
                            ))
                            .row(SettingRow::plain(
                                "Memory",
                                Badge::new(
                                    self.host_info.memory_total_gb.clone(),
                                    BadgeTone::Neutral,
                                ),
                            ))
                            .row(SettingRow::plain(
                                "Uptime",
                                Badge::new(self.host_info.uptime.clone(), BadgeTone::Neutral),
                            ))
                            .row(SettingRow::plain(
                                "Compositor",
                                Badge::new(comp, BadgeTone::Accent),
                            )),
                    )
                    .child(
                        SettingsGroup::titled("Configuration")
                            .row(SettingRow::with_desc(
                                "Configuration File",
                                ConfigStore::new()
                                    .ok()
                                    .map(|s| s.config_path().display().to_string())
                                    .unwrap_or_else(|| "config.toml".into()),
                                Button::new("abt-reload", "Reload Config")
                                    .size(ButtonSize::Sm)
                                    .on_click(cx.listener(|v, _, _, cx| {
                                        if let Ok(store) = ConfigStore::new()
                                            && let Ok(fresh) = store.load_or_create()
                                        {
                                            v.snapshot.config = fresh;
                                            v.commit_config(cx);
                                            v.status_note = Some("Reloaded".into());
                                            cx.notify();
                                        }
                                    })),
                            ))
                            .row(SettingRow::with_desc(
                                "Hyprland Drop-in Config",
                                "Regenerate ~/.config/dalyshell/generated/hypr/dalyshell.lua",
                                Button::new("abt-sync", "Sync Hyprland")
                                    .size(ButtonSize::Sm)
                                    .on_click(cx.listener(|v, _, _, cx| v.sync_hyprland_now(cx))),
                            ))
                            .row(SettingRow::with_desc(
                                "First-Run Setup Wizard",
                                "Re-open DalyWelcome to adjust bar style, wallpaper & diagnostics",
                                Button::new("abt-welcome", "Launch DalyWelcome")
                                    .variant(ButtonVariant::Ghost)
                                    .size(ButtonSize::Sm)
                                    .on_click(cx.listener(|_, _, _, _| {
                                        let _ = launch_command("daly-welcome");
                                    })),
                            )),
                    )
                    .into_any_element()
            }
        }
    }
}

impl Render for SettingsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.focus_handle.is_focused(window) {
            self.focus_handle.focus(window, cx);
        }

        // Smooth macOS-grade category crossfade & live spring sandbox (zero-idle settling)
        let dt = self.clock.tick();
        let anim_cfg = &self.snapshot.config.animations;
        let mut animating = false;
        if !self.content_spring.is_settled() {
            animating |= self.content_spring.step(dt, anim_cfg);
        }
        if !self.demo_spring.is_settled() {
            animating |= self.demo_spring.step(dt, anim_cfg);
        }
        if animating {
            window.request_animation_frame();
        }
        let content_p = self.content_spring.value.clamp(0.0, 1.0);
        let content_dy = (1.0 - content_p) * 8.0;

        let t = theme(cx);
        let is_dark = t.mode == ThemeMode::Dark;
        let top_inset = overlay_top_inset();
        let vw = f32::from(window.viewport_size().width);
        let icon_rail = vw < 680.0;
        let sidebar_w = if icon_rail {
            54.0
        } else if vw < 860.0 {
            186.0
        } else {
            228.0
        };
        let content_px = if icon_rail {
            16.0
        } else if vw < 860.0 {
            22.0
        } else {
            34.0
        };

        let sidebar_bg = if is_dark {
            ColorRgba::from_rgb8(14, 15, 20)
        } else {
            ColorRgba::from_rgb8(242, 244, 248)
        };
        let sidebar_border = if is_dark {
            ColorRgba::new(1.0, 1.0, 1.0, 0.055)
        } else {
            ColorRgba::new(0.0, 0.0, 0.0, 0.07)
        };
        let canvas_bg = if is_dark {
            ColorRgba::from_rgb8(17, 19, 24)
        } else {
            ColorRgba::from_rgb8(248, 249, 252)
        };
        let active_nav_bg = if is_dark {
            ColorRgba::from_rgb8(27, 30, 39)
        } else {
            ColorRgba::from_rgb8(230, 234, 242)
        };
        let active_nav_rim = if is_dark {
            ColorRgba::new(1.0, 1.0, 1.0, 0.085)
        } else {
            ColorRgba::new(0.0, 0.0, 0.0, 0.08)
        };
        let hover = t.hover_bg();

        let q = self.filter.trim().to_ascii_lowercase();
        let filtered: Vec<SettingsCategory> = SettingsCategory::ALL
            .iter()
            .copied()
            .filter(|c| {
                q.is_empty()
                    || c.title().to_ascii_lowercase().contains(&q)
                    || c.subtitle().to_ascii_lowercase().contains(&q)
            })
            .collect();

        let mut last_group = "";
        let mut sidebar_items = Vec::new();
        for cat in filtered {
            if !icon_rail && cat.group() != last_group {
                let first_group = last_group.is_empty();
                last_group = cat.group();
                sidebar_items.push(
                    div()
                        .pt(px(if first_group { 6.0 } else { 14.0 }))
                        .pb(px(4.0))
                        .px(px(10.0))
                        .child(SectionHeader::new(last_group))
                        .into_any_element(),
                );
            }
            let active = self.active == cat;
            sidebar_items.push(
                div()
                    .id(("nav-cat", cat as u64))
                    .h(px(32.0))
                    .px(px(if icon_rail { 0.0 } else { 10.0 }))
                    .rounded(px(t.radii.sm))
                    .flex()
                    .items_center()
                    .when(icon_rail, |d| d.justify_center())
                    .gap(px(9.0))
                    .when(active, |d| {
                        d.bg(hsla(active_nav_bg))
                            .border_1()
                            .border_color(hsla(active_nav_rim))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(hsla(t.text.primary))
                    })
                    .when(!active, |d| {
                        d.text_color(hsla(t.text.secondary))
                            .hover(move |s| s.bg(hsla(hover)))
                    })
                    .text_size(px(13.0))
                    .cursor_pointer()
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        cx.listener(move |v, _, _, cx| {
                            v.select_category(cat, cx);
                        }),
                    )
                    .child(Icon::new(cat.icon()).size(14.5).color(if active {
                        t.text.primary
                    } else {
                        t.text.muted
                    }))
                    .when(!icon_rail, |d| d.child(div().truncate().child(cat.title())))
                    .into_any_element(),
            );
        }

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

        div()
            .id("daly-settings-root")
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::on_key_down))
            .on_mouse_move(cx.listener(Self::on_monitor_drag_move))
            .on_mouse_up(gpui::MouseButton::Left, cx.listener(Self::on_monitor_drag_end))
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
            // Tiling-first responsive Left Sidebar (full -> compact -> 54px icon rail)
            .child(
                div()
                    .w(px(sidebar_w))
                    .flex_shrink_0()
                    .h_full()
                    .bg(hsla(sidebar_bg))
                    .border_r_1()
                    .border_color(hsla(sidebar_border))
                    .when(client_rounded && inner_radius > 0.0, |d| {
                        d.rounded_l(px(inner_radius))
                    })
                    .pt(px(top_inset + 12.0))
                    .px(px(if icon_rail { 8.0 } else { 12.0 }))
                    .pb(px(14.0))
                    .flex()
                    .flex_col()
                    .gap(px(if icon_rail { 4.0 } else { 10.0 }))
                    .when(!icon_rail, |d| {
                        d.child(
                            div()
                                .id("settings-filter-wrap")
                                .cursor_text()
                                .on_click(cx.listener(|v, _, _, cx| {
                                    v.search_focused = true;
                                    cx.notify();
                                }))
                                .child(
                                    SearchField::new(
                                        "settings-filter",
                                        self.filter.clone(),
                                        if self.search_focused {
                                            "Type to filter… (Esc)"
                                        } else {
                                            "Filter settings… (/)"
                                        },
                                    )
                                    .focused(self.search_focused)
                                    .on_clear(cx.listener(
                                        |v, _, _, cx| {
                                            v.filter.clear();
                                            v.search_focused = false;
                                            cx.notify();
                                        },
                                    )),
                                ),
                        )
                    })
                    .child(
                        div()
                            .id("settings-nav-scroll")
                            .flex_1()
                            .overflow_y_scroll()
                            .flex()
                            .flex_col()
                            .gap(px(if icon_rail { 4.0 } else { 1.5 }))
                            .when(sidebar_items.is_empty(), |d| {
                                d.child(
                                    div()
                                        .px(px(10.0))
                                        .py(px(14.0))
                                        .text_size(px(12.0))
                                        .text_color(hsla(t.text.muted))
                                        .child("No matches · press Esc to clear"),
                                )
                            })
                            .children(sidebar_items),
                    ),
            )
            // Right Scrollable Centered Content Column
            .child(
                div()
                    .id("settings-content-scroll")
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .when(client_rounded && inner_radius > 0.0, |d| {
                        d.rounded_r(px(inner_radius))
                    })
                    .overflow_y_scroll()
                    .pt(px(top_inset + 20.0 + content_dy))
                    .pb(px(40.0))
                    .px(px(content_px))
                    .opacity(content_p.max(0.05))
                    .child(
                        div()
                            .w_full()
                            .max_w(px(760.0))
                            .mx_auto()
                            .flex()
                            .flex_col()
                            .gap(px(20.0))
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .items_start()
                                    .justify_between()
                                    .gap(px(10.0))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w(px(180.0))
                                            .flex()
                                            .flex_col()
                                            .gap(px(4.0))
                                            .child(
                                                div()
                                                    .text_size(px(19.0))
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(hsla(t.text.primary))
                                                    .child(self.active.title()),
                                            )
                                            .child(
                                                div()
                                                    .text_size(px(12.5))
                                                    .text_color(hsla(t.text.muted))
                                                    .child(self.active.subtitle()),
                                            ),
                                    )
                                    .when_some(self.status_note.clone(), |d, note| {
                                        d.child(Badge::new(note, BadgeTone::Neutral))
                                    }),
                            )
                            .child(self.render_category(cx)),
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

    let args: Vec<String> = std::env::args().collect();
    let initial_cat = args
        .iter()
        .position(|a| a == "--section")
        .and_then(|i| args.get(i + 1))
        .and_then(|s| match s.to_ascii_lowercase().as_str() {
            "display" | "displays" | "monitors" => Some(SettingsCategory::Display),
            "appearance" => Some(SettingsCategory::Appearance),
            "window" | "wm" => Some(SettingsCategory::WindowManagement),
            "audio" | "sound" => Some(SettingsCategory::Audio),
            "network" | "wifi" => Some(SettingsCategory::Network),
            "bluetooth" | "bt" => Some(SettingsCategory::Bluetooth),
            _ => None,
        });

    let cfg = ConfigStore::new()
        .and_then(|s| s.load_or_create())
        .unwrap_or_default();

    gpui_platform::application()
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(move |cx: &mut App| {
            set_theme(cx, ThemeTokens::from_config(&cfg.appearance, &cfg.effects));
            let opts = ShellSurfaceSpec::desktop_window(
                "dalyshell-settings",
                "DalySettings",
                1040.0,
                680.0,
            );
            let cfg_clone = cfg.clone();
            spawn_window(cx, opts, move |win, cx| {
                cx.new(|cx| {
                    let mut view = SettingsView::new(win, cx, cfg_clone);
                    if let Some(cat) = initial_cat {
                        view.active = cat;
                    }
                    view
                })
            });
            cx.activate(true);
        });
}
