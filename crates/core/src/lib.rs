//! Central `dalyshell-core` coordinator: config persistence & live reload,
//! Hyprland IPC state mirror, extension registry, notification history, and Unix IPC hub.

use chrono::Timelike;
use daly_config::{ConfigStore, DalyConfig};
use daly_extensions::{ExtensionRegistry, LauncherItem};
use daly_hyprland::{
    CompositorBackend, CompositorStatus, HyprlandConfigGenerator, HyprlandIpcBackend,
};
use daly_ipc::{
    ClipboardEntry, IpcError, IpcEvent, IpcRequest, IpcResponse, RecordingState, ShellSnapshot,
    ShellSurface, bind_unix_listener, default_socket_path, forward_broadcast_events, read_frame,
    write_frame,
};
use daly_system::{NotificationItem, probe_system_snapshot, read_clipboard_text};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;
use tokio::net::UnixStream;
use tokio::sync::{Mutex, broadcast};
use uuid::Uuid;

struct PendingQuery {
    items: Vec<LauncherItem>,
}

pub struct CoreState {
    pub store: ConfigStore,
    pub config: DalyConfig,
    pub extensions: ExtensionRegistry,
    pub compositor: HyprlandIpcBackend,
    pub snapshot: ShellSnapshot,
    pub next_notification_id: u32,
    pending_queries: HashMap<String, PendingQuery>,
    wallpaper_stage_prev_ws: Option<i32>,
    caffeine_pid: Option<u32>,
    pending_updates_count: u32,
    last_auto_rotate: Instant,
    video_paused_for_fs: bool,
}

impl CoreState {
    pub fn new(store: ConfigStore) -> anyhow::Result<Self> {
        let config = store.load_or_create()?;
        let compositor = HyprlandIpcBackend::from_env();
        let mut state = Self {
            store,
            config,
            extensions: ExtensionRegistry::new(),
            compositor,
            snapshot: ShellSnapshot::default(),
            next_notification_id: 1,
            pending_queries: HashMap::new(),
            wallpaper_stage_prev_ws: None,
            caffeine_pid: None,
            pending_updates_count: 0,
            last_auto_rotate: Instant::now(),
            video_paused_for_fs: false,
        };
        state.refresh_snapshot();

        // Automatically resolve the primary monitor (for primary-only DalyLock / login UI)
        // when no preferred monitor is configured yet or the saved monitor is unplugged.
        if !state.snapshot.monitors.is_empty() {
            let saved_still_present = state
                .config
                .display
                .preferred_monitor
                .as_deref()
                .is_some_and(|saved| state.snapshot.monitors.iter().any(|m| m.name == saved));
            if !saved_still_present {
                let best = state
                    .snapshot
                    .monitors
                    .iter()
                    .find(|m| m.focused)
                    .or_else(|| {
                        state
                            .snapshot
                            .monitors
                            .iter()
                            .max_by_key(|m| (m.width as u64) * (m.height as u64))
                    })
                    .or_else(|| state.snapshot.monitors.first());
                if let Some(primary) = best {
                    state.config.display.preferred_monitor = Some(primary.name.clone());
                    let _ = state.store.save(&state.config);
                    state.snapshot.config = state.config.clone();
                }
            }
        }

        if state.config.window_management.auto_sync_hyprland {
            let _ = HyprlandConfigGenerator::write_all(
                &state.store.generated_hypr_dir(),
                &state.config,
            );
        }
        Ok(state)
    }

    pub fn is_toast_suppressed(&self) -> bool {
        self.config.notifications.do_not_disturb
            || self.config.performance.game_mode
            || (self.config.notifications.auto_dnd_recording && self.snapshot.recording.active)
            || (self.config.notifications.auto_dnd_fullscreen
                && self
                    .snapshot
                    .active_window
                    .as_ref()
                    .is_some_and(|w| w.fullscreen))
    }

    pub fn refresh_snapshot(&mut self) {
        let comp_status = self.compositor.status();
        let (workspaces, windows, monitors, active_window) =
            if matches!(comp_status, CompositorStatus::Connected { .. }) {
                (
                    self.compositor.list_workspaces().unwrap_or_default(),
                    self.compositor.list_windows().unwrap_or_default(),
                    self.compositor.list_monitors().unwrap_or_default(),
                    self.compositor.active_window().ok().flatten(),
                )
            } else {
                #[cfg(target_os = "linux")]
                {
                    probe_sway_fallback(&self.config.window_management.default_layout)
                }
                #[cfg(not(target_os = "linux"))]
                {
                    (Vec::new(), Vec::new(), Vec::new(), None)
                }
            };

        let mut system = probe_system_snapshot();
        system.pending_updates_count = self.pending_updates_count;
        let extensions = self.extensions.list_registered(&self.config.extensions);
        let bar_widgets = self.extensions.bar_widgets();
        let control_cards = self.extensions.control_cards();
        let primary_media = self.extensions.primary_media();

        self.snapshot.config = self.config.clone();
        self.snapshot.compositor_status = comp_status;
        self.snapshot.workspaces =
            sanitize_stage_workspaces(workspaces, self.wallpaper_stage_prev_ws);
        self.snapshot.windows = windows;
        self.snapshot.monitors = monitors;
        self.snapshot.active_window = active_window;
        self.snapshot.system = system;
        self.snapshot.extensions = extensions;
        self.snapshot.bar_widgets = bar_widgets;
        self.snapshot.control_cards = control_cards;
        self.snapshot.primary_media = primary_media;
    }

    pub fn push_notification(&mut self, mut item: NotificationItem) -> NotificationItem {
        if item.id == 0 {
            item.id = self.next_notification_id;
            self.next_notification_id += 1;
        }
        if item.timestamp_unix == 0 {
            item.timestamp_unix = chrono::Utc::now().timestamp();
        }
        self.snapshot.notifications.insert(0, item.clone());
        if self.snapshot.notifications.len() > 100 {
            self.snapshot.notifications.truncate(100);
        }
        item
    }

    pub fn push_clipboard(&mut self, text: String) -> bool {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return false;
        }
        if self
            .snapshot
            .clipboard_history
            .first()
            .is_some_and(|e| e.text == text)
        {
            return false;
        }
        let was_pinned = self
            .snapshot
            .clipboard_history
            .iter()
            .find(|e| e.text == text)
            .map(|e| e.pinned)
            .unwrap_or(false);
        self.snapshot.clipboard_history.retain(|e| e.text != text);
        let id = self.next_notification_id as u64 + 10_000;
        self.next_notification_id = self.next_notification_id.wrapping_add(1);
        let now = chrono::Utc::now().timestamp().max(0) as u64;
        self.snapshot.clipboard_history.insert(
            0,
            ClipboardEntry {
                id,
                text,
                pinned: was_pinned,
                timestamp_secs: now,
            },
        );
        self.snapshot.clipboard_history.sort_by(|a, b| {
            b.pinned
                .cmp(&a.pinned)
                .then(b.timestamp_secs.cmp(&a.timestamp_secs))
        });
        if self.snapshot.clipboard_history.len() > 50 {
            self.snapshot.clipboard_history.truncate(50);
        }
        true
    }
}

/// Shared runtime handle for `dalyshell-core`.
#[derive(Clone)]
pub struct DalyCore {
    pub state: Arc<Mutex<CoreState>>,
    pub events: broadcast::Sender<IpcEvent>,
    pub socket_path: PathBuf,
}

impl DalyCore {
    pub fn new(store: ConfigStore, socket_path: Option<PathBuf>) -> anyhow::Result<Self> {
        let state = CoreState::new(store)?;
        let (events, _) = broadcast::channel(256);
        Ok(Self {
            state: Arc::new(Mutex::new(state)),
            events,
            socket_path: socket_path.unwrap_or_else(default_socket_path),
        })
    }

    pub async fn run_server(&self) -> anyhow::Result<()> {
        let listener = bind_unix_listener(&self.socket_path).await?;
        tracing::info!(socket = %self.socket_path.display(), "dalyshell-core IPC listening");

        self.spawn_config_watcher();
        self.spawn_hyprland_listener();
        self.spawn_system_poller();
        self.spawn_background_automation();
        #[cfg(target_os = "linux")]
        {
            self.spawn_dbus_notifications();
            self.spawn_dbus_status_notifier_watcher();
        }

        loop {
            tokio::select! {
                accept_res = listener.accept() => {
                    match accept_res {
                        Ok((stream, _)) => {
                            let core = self.clone();
                            tokio::spawn(async move {
                                if let Err(err) = core.handle_connection(stream).await
                                    && !matches!(err, IpcError::Closed)
                                {
                                    tracing::debug!(?err, "IPC client disconnected");
                                }
                            });
                        }
                        Err(err) => {
                            tracing::error!(?err, "IPC accept failed");
                        }
                    }
                }
                _ = tokio::signal::ctrl_c() => {
                    tracing::info!("received Ctrl-C, shutting down dalyshell-core");
                    let _ = std::fs::remove_file(&self.socket_path);
                    break;
                }
            }
        }
        Ok(())
    }

    fn spawn_config_watcher(&self) {
        let state = self.state.clone();
        let events = self.events.clone();
        let (tx, mut rx) = tokio::sync::mpsc::channel::<()>(8);

        let store_clone = {
            let guard = tokio::task::block_in_place(|| state.blocking_lock());
            guard.store.clone()
        };

        match store_clone.watch(move || {
            let _ = tx.try_send(());
        }) {
            Ok(watcher) => {
                tokio::spawn(async move {
                    let _keep_watcher = watcher;
                    while rx.recv().await.is_some() {
                        tokio::time::sleep(std::time::Duration::from_millis(80)).await;
                        while rx.try_recv().is_ok() {}
                        let mut guard = state.lock().await;
                        if let Ok(new_cfg) = guard.store.load()
                            && new_cfg != guard.config
                        {
                            guard.config = new_cfg.clone();
                            if new_cfg.window_management.auto_sync_hyprland {
                                let _ = HyprlandConfigGenerator::write_all(
                                    &guard.store.generated_hypr_dir(),
                                    &new_cfg,
                                );
                            }
                            apply_compositor_config_live(&new_cfg);
                            guard.refresh_snapshot();
                            let snap = guard.snapshot.clone();
                            let _ = events.send(IpcEvent::ConfigUpdated {
                                config: Box::new(new_cfg),
                            });
                            let _ = events.send(IpcEvent::StateUpdated {
                                snapshot: Box::new(snap),
                            });
                        }
                    }
                });
            }
            Err(err) => {
                tracing::warn!(?err, "config file watcher unavailable");
            }
        }
    }

    fn spawn_hyprland_listener(&self) {
        #[cfg(target_os = "linux")]
        {
            let state = self.state.clone();
            let events = self.events.clone();
            tokio::spawn(async move {
                use tokio::io::{AsyncBufReadExt, BufReader};
                loop {
                    let sock2 = {
                        let guard = state.lock().await;
                        guard.compositor.socket2_path()
                    };
                    let Ok(path) = sock2 else {
                        tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                        continue;
                    };
                    let Ok(stream) = UnixStream::connect(&path).await else {
                        tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                        continue;
                    };
                    tracing::info!(socket2 = %path.display(), "connected to Hyprland socket2");
                    let mut lines = BufReader::new(stream).lines();
                    while let Ok(Some(line)) = lines.next_line().await {
                        if daly_hyprland::HyprEvent::parse_line(&line).is_some() {
                            let mut guard = state.lock().await;
                            guard.refresh_snapshot();
                            let snap = guard.snapshot.clone();
                            drop(guard);
                            let _ = events.send(IpcEvent::StateUpdated {
                                snapshot: Box::new(snap),
                            });
                        }
                    }
                    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
                }
            });
        }
    }

    fn spawn_system_poller(&self) {
        let state = self.state.clone();
        let events = self.events.clone();
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(std::time::Duration::from_secs(3));
            loop {
                interval.tick().await;
                let (compositor, default_layout) = {
                    let guard = state.lock().await;
                    (
                        guard.compositor.clone(),
                        guard.config.window_management.default_layout.clone(),
                    )
                };
                // Run subprocess probes on the blocking pool so CoreState mutex never stalls IPC
                let probed = tokio::task::spawn_blocking(move || {
                    let comp_status = compositor.status();
                    let comp_data = if matches!(comp_status, CompositorStatus::Connected { .. }) {
                        (
                            compositor.list_workspaces().unwrap_or_default(),
                            compositor.list_windows().unwrap_or_default(),
                            compositor.list_monitors().unwrap_or_default(),
                            compositor.active_window().ok().flatten(),
                        )
                    } else {
                        #[cfg(target_os = "linux")]
                        {
                            probe_sway_fallback(&default_layout)
                        }
                        #[cfg(not(target_os = "linux"))]
                        {
                            let _ = default_layout;
                            (Vec::new(), Vec::new(), Vec::new(), None)
                        }
                    };
                    let system = probe_system_snapshot();
                    let clip_text = read_clipboard_text();
                    (comp_status, comp_data, system, clip_text)
                })
                .await;

                let Ok((
                    comp_status,
                    (workspaces, windows, monitors, active_window),
                    system,
                    clip_text,
                )) = probed
                else {
                    continue;
                };

                let mut guard = state.lock().await;
                let mut system = system;
                system.pending_updates_count = guard.pending_updates_count;
                let workspaces =
                    sanitize_stage_workspaces(workspaces, guard.wallpaper_stage_prev_ws);
                let clip_changed = clip_text.is_some_and(|t| guard.push_clipboard(t));
                let changed = clip_changed
                    || guard.snapshot.system != system
                    || guard.snapshot.workspaces != workspaces
                    || guard.snapshot.windows != windows
                    || guard.snapshot.active_window != active_window
                    || guard.snapshot.monitors != monitors;
                if changed {
                    guard.snapshot.compositor_status = comp_status;
                    guard.snapshot.workspaces = workspaces;
                    guard.snapshot.windows = windows;
                    guard.snapshot.monitors = monitors;
                    guard.snapshot.active_window = active_window;
                    guard.snapshot.system = system;
                    let snap = guard.snapshot.clone();
                    drop(guard);
                    let _ = events.send(IpcEvent::StateUpdated {
                        snapshot: Box::new(snap),
                    });
                }
            }
        });
    }

    fn spawn_background_automation(&self) {
        // 1. Quiet background Arch + AUR + Flatpak update counter (after 8s grace, then every 2h).
        let state_upd = self.state.clone();
        let events_upd = self.events.clone();
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_secs(8)).await;
            loop {
                let count = tokio::task::spawn_blocking(|| {
                    daly_system::pkg::check_available_updates().len() as u32
                })
                .await
                .unwrap_or(0);
                let updated_snap = {
                    let mut guard = state_upd.lock().await;
                    if guard.pending_updates_count != count {
                        guard.pending_updates_count = count;
                        guard.snapshot.system.pending_updates_count = count;
                        Some(guard.snapshot.clone())
                    } else {
                        None
                    }
                };
                if let Some(snap) = updated_snap {
                    let _ = events_upd.send(IpcEvent::StateUpdated {
                        snapshot: Box::new(snap),
                    });
                }
                tokio::time::sleep(std::time::Duration::from_secs(7200)).await;
            }
        });

        // 2. Startup wallpaper restore (or auto-generate & apply bundled Flat Dark wallpaper on first boot)
        //    + Video wallpaper auto-pause + Day/Night & Auto-Rotate schedule.
        let state_wp_boot = self.state.clone();
        let events_wp_boot = self.events.clone();
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(650)).await;
            let wp_cfg = { state_wp_boot.lock().await.config.wallpaper.clone() };
            let target: Option<std::path::PathBuf> = wp_cfg
                .current_path
                .as_ref()
                .map(std::path::PathBuf::from)
                .filter(|p| p.is_file());

            let resolved = if let Some(p) = target {
                Some(p)
            } else {
                let folders = wp_cfg.folder_paths.clone();
                tokio::task::spawn_blocking(move || {
                    let existing = daly_system::scan_wallpaper_folders(&folders);
                    if let Some(first) = existing.into_iter().next() {
                        return Some(first);
                    }
                    let dir = folders.first().map(std::path::PathBuf::from)?;
                    let generated = daly_theme::wallpaper::generate_bundled_wallpapers(&dir);
                    generated.into_iter().next()
                })
                .await
                .ok()
                .flatten()
            };

            if let Some(wp_path) = resolved {
                let wp_str = wp_path.to_string_lossy().to_string();
                let fit = wp_cfg.fit_mode;
                let transition = wp_cfg.transition;
                let transition_ms = wp_cfg.transition_ms;
                let wp_apply = wp_path.clone();
                let res = tokio::task::spawn_blocking(move || {
                    daly_system::apply_wallpaper(&wp_apply, fit, transition, transition_ms)
                })
                .await
                .ok();
                if let Some(Ok(msg)) = res {
                    tracing::info!(path = %wp_str, msg = %msg, "applied startup wallpaper");
                    let snap = {
                        let mut guard = state_wp_boot.lock().await;
                        if guard.config.wallpaper.current_path.as_deref() != Some(wp_str.as_str()) {
                            guard.config.wallpaper.current_path = Some(wp_str);
                            let _ = guard.store.save(&guard.config);
                            guard.snapshot.config = guard.config.clone();
                            Some(guard.snapshot.clone())
                        } else {
                            None
                        }
                    };
                    if let Some(s) = snap {
                        let _ = events_wp_boot.send(IpcEvent::StateUpdated {
                            snapshot: Box::new(s),
                        });
                    }
                }
            }
        });

        let state_wp = self.state.clone();
        let events_wp = self.events.clone();
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(std::time::Duration::from_secs(15));
            loop {
                interval.tick().await;
                let (cfg, is_fs, was_paused, elapsed_mins) = {
                    let guard = state_wp.lock().await;
                    let fs = guard
                        .snapshot
                        .active_window
                        .as_ref()
                        .is_some_and(|w| w.fullscreen);
                    (
                        guard.config.clone(),
                        fs,
                        guard.video_paused_for_fs,
                        guard.last_auto_rotate.elapsed().as_secs() / 60,
                    )
                };

                // Pause/resume mpvpaper automatically during fullscreen apps or Game Mode
                if cfg.wallpaper.pause_video_in_fullscreen
                    && let Some(ref cur) = cfg.wallpaper.current_path
                    && daly_system::is_video_wallpaper(std::path::Path::new(cur))
                {
                    let should_pause = is_fs || cfg.performance.game_mode;
                    if should_pause != was_paused {
                        let _ = tokio::task::spawn_blocking(move || {
                            daly_system::set_video_wallpaper_paused(should_pause)
                        })
                        .await;
                        state_wp.lock().await.video_paused_for_fs = should_pause;
                    }
                }

                // Day / Night automatic wallpaper switch
                let mut next_wp: Option<String> = None;
                if cfg.wallpaper.day_night_enabled {
                    let hour = chrono::Local::now().hour() as u8;
                    let is_day = hour >= cfg.wallpaper.day_start_hour
                        && hour < cfg.wallpaper.night_start_hour;
                    let target = if is_day {
                        cfg.wallpaper.day_wallpaper.clone()
                    } else {
                        cfg.wallpaper.night_wallpaper.clone()
                    };
                    if let Some(t) = target
                        && !t.is_empty()
                        && cfg.wallpaper.current_path.as_deref() != Some(t.as_str())
                        && std::path::Path::new(&t).exists()
                    {
                        next_wp = Some(t);
                    }
                } else if cfg.wallpaper.auto_rotate_enabled
                    && elapsed_mins >= cfg.wallpaper.auto_rotate_mins.max(5) as u64
                {
                    let dirs = cfg.wallpaper.folder_paths.clone();
                    let cur = cfg.wallpaper.current_path.clone();
                    if let Ok(picked) = tokio::task::spawn_blocking(move || {
                        let items = daly_system::scan_wallpaper_folders(&dirs);
                        if items.len() < 2 {
                            return None;
                        }
                        let idx = cur
                            .as_deref()
                            .and_then(|c| {
                                items
                                    .iter()
                                    .position(|w| w.to_string_lossy() == c)
                            })
                            .map(|i| (i + 1) % items.len())
                            .unwrap_or(0);
                        Some(items[idx].to_string_lossy().into_owned())
                    })
                    .await
                    {
                        next_wp = picked;
                    }
                }

                if let Some(wp_path) = next_wp {
                    let fit = cfg.wallpaper.fit_mode;
                    let transition = cfg.wallpaper.transition;
                    let transition_ms = cfg.wallpaper.transition_ms;
                    let wp_clone = wp_path.clone();
                    let applied = tokio::task::spawn_blocking(move || {
                        daly_system::apply_wallpaper(
                            std::path::Path::new(&wp_clone),
                            fit,
                            transition,
                            transition_ms,
                        )
                    })
                    .await
                    .ok()
                    .and_then(Result::ok);

                    if applied.is_some() {
                        let mut guard = state_wp.lock().await;
                        guard.config.wallpaper.current_path = Some(wp_path);
                        guard.last_auto_rotate = Instant::now();
                        let _ = guard.store.save(&guard.config);
                        if guard.config.window_management.auto_sync_hyprland {
                            let _ = HyprlandConfigGenerator::write_all(
                                &guard.store.generated_hypr_dir(),
                                &guard.config,
                            );
                        }
                        guard.snapshot.config = guard.config.clone();
                        let snap = guard.snapshot.clone();
                        drop(guard);
                        let _ = events_wp.send(IpcEvent::StateUpdated {
                            snapshot: Box::new(snap),
                        });
                    }
                }
            }
        });
    }

    #[cfg(target_os = "linux")]
    fn spawn_dbus_notifications(&self) {
        let state = self.state.clone();
        let events = self.events.clone();
        tokio::spawn(async move {
            let Ok(conn) = zbus::Connection::session().await else {
                tracing::debug!("session D-Bus unavailable for notification listener");
                return;
            };
            #[derive(Clone)]
            struct NotifyBridge {
                state: Arc<Mutex<CoreState>>,
                events: broadcast::Sender<IpcEvent>,
            }
            #[zbus::interface(name = "org.freedesktop.Notifications")]
            impl NotifyBridge {
                #[allow(clippy::too_many_arguments)]
                async fn notify(
                    &self,
                    app_name: String,
                    replaces_id: u32,
                    _app_icon: String,
                    summary: String,
                    body: String,
                    actions: Vec<String>,
                    hints: HashMap<String, zbus::OwnedVariant>,
                    _expire_timeout: i32,
                ) -> u32 {
                    let urgency_byte = hints
                        .get("urgency")
                        .and_then(|v| u8::try_from(v).ok())
                        .unwrap_or(1);
                    let urgency = match urgency_byte {
                        0 => daly_system::NotificationUrgency::Low,
                        2 => daly_system::NotificationUrgency::Critical,
                        _ => daly_system::NotificationUrgency::Normal,
                    };
                    let mut parsed_actions = Vec::new();
                    for chunk in actions.chunks(2) {
                        if chunk.len() == 2 {
                            parsed_actions.push((chunk[0].clone(), chunk[1].clone()));
                        }
                    }
                    let mut guard = self.state.lock().await;
                    let suppressed = guard.is_toast_suppressed();
                    let item = guard.push_notification(NotificationItem {
                        id: replaces_id,
                        app_name,
                        summary,
                        body,
                        urgency,
                        timestamp_unix: chrono::Utc::now().timestamp(),
                        actions: parsed_actions,
                    });
                    let id = item.id;
                    let snap = guard.snapshot.clone();
                    drop(guard);
                    if !suppressed {
                        let _ = self
                            .events
                            .send(IpcEvent::NotificationReceived { notification: item });
                    }
                    let _ = self.events.send(IpcEvent::StateUpdated {
                        snapshot: Box::new(snap),
                    });
                    id
                }

                async fn close_notification(&self, id: u32) {
                    let mut guard = self.state.lock().await;
                    guard.snapshot.notifications.retain(|n| n.id != id);
                }

                async fn get_capabilities(&self) -> Vec<String> {
                    vec!["body".into(), "actions".into(), "persistence".into()]
                }

                async fn get_server_information(&self) -> (String, String, String, String) {
                    (
                        "DalyNotify".into(),
                        "DalyShell".into(),
                        "0.1.0".into(),
                        "1.2".into(),
                    )
                }
            }

            let bridge = NotifyBridge { state, events };
            if conn
                .object_server()
                .at("/org/freedesktop/Notifications", bridge)
                .await
                .is_ok()
            {
                if conn
                    .request_name("org.freedesktop.Notifications")
                    .await
                    .is_ok()
                {
                    tracing::info!("registered org.freedesktop.Notifications on session D-Bus");
                }
                // Keep the D-Bus connection alive for the lifetime of dalyshell-core.
                std::future::pending::<()>().await;
                let _ = conn;
            }
        });
    }

    /// Host `org.kde.StatusNotifierWatcher` on the session D-Bus so Linux desktop apps
    /// (Telegram, Discord, Steam, OBS, nm-applet, etc.) register real tray icons in DalyBar.
    #[cfg(target_os = "linux")]
    fn spawn_dbus_status_notifier_watcher(&self) {
        let state = self.state.clone();
        let events = self.events.clone();
        tokio::spawn(async move {
            let Ok(conn) = zbus::Connection::session().await else {
                tracing::debug!("session D-Bus unavailable for StatusNotifierWatcher");
                return;
            };

            #[derive(Clone)]
            struct SniWatcher {
                conn: zbus::Connection,
                runtime: tokio::runtime::Handle,
                state: Arc<Mutex<CoreState>>,
                events: broadcast::Sender<IpcEvent>,
            }

            #[zbus::interface(name = "org.kde.StatusNotifierWatcher")]
            impl SniWatcher {
                async fn register_status_notifier_item(
                    &self,
                    service: String,
                    #[zbus(header)] header: zbus::message::Header<'_>,
                ) {
                    let (bus_name, object_path) = if service.starts_with('/') {
                        let sender = header.sender().map(|s| s.to_string()).unwrap_or_default();
                        (sender, service)
                    } else if let Some((svc, path)) = service.split_once('/') {
                        (svc.to_string(), format!("/{path}"))
                    } else {
                        (service, "/StatusNotifierItem".to_string())
                    };
                    if bus_name.is_empty() {
                        return;
                    }

                    let id = format!("{bus_name}{object_path}");
                    let conn = self.conn.clone();
                    let state = self.state.clone();
                    let events = self.events.clone();
                    self.runtime.spawn(async move {
                        let item = fetch_sni_item(&conn, &id, &bus_name, &object_path).await;
                        let mut guard = state.lock().await;
                        guard.snapshot.tray_items.retain(|t| t.id != item.id);
                        guard.snapshot.tray_items.push(item);
                        let snap = guard.snapshot.clone();
                        drop(guard);
                        let _ = events.send(IpcEvent::StateUpdated {
                            snapshot: Box::new(snap),
                        });
                    });
                }

                async fn register_status_notifier_host(&self, _service: String) {}

                #[zbus(property)]
                async fn registered_status_notifier_items(&self) -> Vec<String> {
                    let guard = self.state.lock().await;
                    guard
                        .snapshot
                        .tray_items
                        .iter()
                        .map(|t| t.id.clone())
                        .collect()
                }

                #[zbus(property)]
                async fn is_status_notifier_host_registered(&self) -> bool {
                    true
                }

                #[zbus(property)]
                async fn protocol_version(&self) -> i32 {
                    0
                }
            }

            let watcher = SniWatcher {
                conn: conn.clone(),
                runtime: tokio::runtime::Handle::current(),
                state: state.clone(),
                events: events.clone(),
            };
            if conn
                .object_server()
                .at("/StatusNotifierWatcher", watcher)
                .await
                .is_ok()
            {
                let _ = conn.request_name("org.kde.StatusNotifierWatcher").await;
                tracing::info!("registered org.kde.StatusNotifierWatcher on session D-Bus");
            }

            // Periodically prune tray icons whose owning D-Bus client exited.
            let mut interval = tokio::time::interval(std::time::Duration::from_secs(4));
            loop {
                interval.tick().await;
                let services: Vec<String> = {
                    let guard = state.lock().await;
                    guard
                        .snapshot
                        .tray_items
                        .iter()
                        .map(|t| t.service.clone())
                        .collect()
                };
                if services.is_empty() {
                    continue;
                }
                let Ok(dbus) = zbus::fdo::DBusProxy::new(&conn).await else {
                    continue;
                };
                let mut dead = Vec::new();
                for svc in services {
                    if let Ok(bus_name) = zbus::names::BusName::try_from(svc.as_str()) {
                        match dbus.name_has_owner(bus_name).await {
                            Ok(false) => dead.push(svc),
                            Ok(true) | Err(_) => {}
                        }
                    }
                }
                if !dead.is_empty() {
                    let mut guard = state.lock().await;
                    let before = guard.snapshot.tray_items.len();
                    guard
                        .snapshot
                        .tray_items
                        .retain(|t| !dead.contains(&t.service));
                    if guard.snapshot.tray_items.len() != before {
                        let snap = guard.snapshot.clone();
                        drop(guard);
                        let _ = events.send(IpcEvent::StateUpdated {
                            snapshot: Box::new(snap),
                        });
                    }
                }
            }
        });
    }

    async fn handle_connection(&self, mut stream: UnixStream) -> Result<(), IpcError> {
        let mut owned_extension: Option<String> = None;
        let mut result = Ok(());

        loop {
            let req: IpcRequest = match read_frame(&mut stream).await {
                Ok(r) => r,
                Err(IpcError::Closed) => break,
                Err(err) => {
                    result = Err(err);
                    break;
                }
            };

            if matches!(req, IpcRequest::Subscribe) {
                if let Err(err) = write_frame(&mut stream, &IpcResponse::Subscribed).await {
                    result = Err(err);
                    break;
                }
                forward_broadcast_events(stream, self.events.subscribe()).await;
                break;
            }

            let resp = self.process_request(req, &mut owned_extension).await;
            if let Err(err) = write_frame(&mut stream, &resp).await {
                result = Err(err);
                break;
            }
        }

        if let Some(ext_id) = owned_extension.take() {
            let mut guard = self.state.lock().await;
            guard.extensions.unregister(&ext_id);
            guard.refresh_snapshot();
            let snap = guard.snapshot.clone();
            let _ = self.events.send(IpcEvent::StateUpdated {
                snapshot: Box::new(snap),
            });
        }

        result
    }

    async fn process_request(
        &self,
        req: IpcRequest,
        owned_extension: &mut Option<String>,
    ) -> IpcResponse {
        match req {
            IpcRequest::Ping => IpcResponse::Pong,
            IpcRequest::GetState => {
                let mut guard = self.state.lock().await;
                guard.refresh_snapshot();
                IpcResponse::State {
                    snapshot: Box::new(guard.snapshot.clone()),
                }
            }
            IpcRequest::UpdateConfig { config } => {
                let mut guard = self.state.lock().await;
                if let Err(err) = guard.store.save(&config) {
                    return IpcResponse::Error {
                        message: err.to_string(),
                    };
                }
                guard.config = (*config).clone();
                if config.window_management.auto_sync_hyprland {
                    let _ = HyprlandConfigGenerator::write_all(
                        &guard.store.generated_hypr_dir(),
                        &config,
                    );
                }
                apply_compositor_config_live(&config);
                guard.refresh_snapshot();
                let snap = guard.snapshot.clone();
                drop(guard);
                let _ = self.events.send(IpcEvent::ConfigUpdated { config });
                let _ = self.events.send(IpcEvent::StateUpdated {
                    snapshot: Box::new(snap),
                });
                IpcResponse::Ack
            }
            IpcRequest::ApplyVisualProfile { profile } => {
                let mut guard = self.state.lock().await;
                let mut new_cfg = guard.config.clone();
                new_cfg.apply_visual_profile(profile);
                if let Err(err) = guard.store.save(&new_cfg) {
                    return IpcResponse::Error {
                        message: err.to_string(),
                    };
                }
                guard.config = new_cfg.clone();
                if new_cfg.window_management.auto_sync_hyprland {
                    let _ = HyprlandConfigGenerator::write_all(
                        &guard.store.generated_hypr_dir(),
                        &new_cfg,
                    );
                }
                apply_compositor_config_live(&new_cfg);
                guard.refresh_snapshot();
                let snap = guard.snapshot.clone();
                drop(guard);
                let _ = self.events.send(IpcEvent::ConfigUpdated {
                    config: Box::new(new_cfg),
                });
                let _ = self.events.send(IpcEvent::StateUpdated {
                    snapshot: Box::new(snap),
                });
                IpcResponse::Ack
            }
            IpcRequest::SwitchWorkspace { id } => {
                let mut guard = self.state.lock().await;
                guard.wallpaper_stage_prev_ws = None;
                let res = match guard.compositor.switch_workspace(id) {
                    Ok(()) => Ok(()),
                    Err(e) => {
                        #[cfg(target_os = "linux")]
                        {
                            if sway_switch_workspace(id) {
                                Ok(())
                            } else {
                                Err(e.to_string())
                            }
                        }
                        #[cfg(not(target_os = "linux"))]
                        {
                            Err(e.to_string())
                        }
                    }
                };
                match res {
                    Ok(()) => {
                        guard.refresh_snapshot();
                        let snap = guard.snapshot.clone();
                        drop(guard);
                        let _ = self.events.send(IpcEvent::StateUpdated {
                            snapshot: Box::new(snap),
                        });
                        IpcResponse::Ack
                    }
                    Err(message) => IpcResponse::Error { message },
                }
            }
            IpcRequest::FocusWindow { address } => {
                let guard = self.state.lock().await;
                let res = match guard.compositor.focus_window(&address) {
                    Ok(()) => Ok(()),
                    Err(e) => {
                        #[cfg(target_os = "linux")]
                        {
                            if sway_focus_window(&address) {
                                Ok(())
                            } else {
                                Err(e.to_string())
                            }
                        }
                        #[cfg(not(target_os = "linux"))]
                        {
                            Err(e.to_string())
                        }
                    }
                };
                match res {
                    Ok(()) => IpcResponse::Ack,
                    Err(message) => IpcResponse::Error { message },
                }
            }
            IpcRequest::CloseWindow { address } => {
                let mut guard = self.state.lock().await;
                let res = match guard
                    .compositor
                    .dispatch_raw("closewindow", &format!("address:{address}"))
                {
                    Ok(()) => Ok(()),
                    Err(e) => {
                        #[cfg(target_os = "linux")]
                        {
                            if sway_close_window(&address) {
                                Ok(())
                            } else {
                                Err(e.to_string())
                            }
                        }
                        #[cfg(not(target_os = "linux"))]
                        {
                            Err(e.to_string())
                        }
                    }
                };
                match res {
                    Ok(()) => {
                        guard.refresh_snapshot();
                        let snap = guard.snapshot.clone();
                        drop(guard);
                        let _ = self.events.send(IpcEvent::StateUpdated {
                            snapshot: Box::new(snap),
                        });
                        IpcResponse::Ack
                    }
                    Err(message) => IpcResponse::Error { message },
                }
            }
            IpcRequest::MoveWindowToWorkspace {
                address,
                workspace_id,
            } => {
                let guard = self.state.lock().await;
                let res = match guard
                    .compositor
                    .move_window_to_workspace(&address, workspace_id)
                {
                    Ok(()) => Ok(()),
                    Err(e) => {
                        #[cfg(target_os = "linux")]
                        {
                            if sway_move_window_to_workspace(&address, workspace_id) {
                                Ok(())
                            } else {
                                Err(e.to_string())
                            }
                        }
                        #[cfg(not(target_os = "linux"))]
                        {
                            Err(e.to_string())
                        }
                    }
                };
                match res {
                    Ok(()) => IpcResponse::Ack,
                    Err(message) => IpcResponse::Error { message },
                }
            }
            IpcRequest::ToggleFloating { address } => {
                let guard = self.state.lock().await;
                match guard.compositor.toggle_floating(address.as_deref()) {
                    Ok(()) => IpcResponse::Ack,
                    Err(e) => IpcResponse::Error {
                        message: e.to_string(),
                    },
                }
            }
            IpcRequest::SetWallpaperStage { active } => {
                let mut guard = self.state.lock().await;
                if active {
                    if guard.wallpaper_stage_prev_ws.is_none() {
                        let prev = guard
                            .snapshot
                            .workspaces
                            .iter()
                            .find(|w| w.active && w.name != "dalyshell-stage")
                            .map(|w| w.id)
                            .unwrap_or(1);
                        guard.wallpaper_stage_prev_ws = Some(prev);
                        enter_wallpaper_stage_compositor(&guard.compositor);
                    }
                } else if let Some(prev) = guard.wallpaper_stage_prev_ws.take() {
                    leave_wallpaper_stage_compositor(&guard.compositor, prev);
                }
                IpcResponse::Ack
            }
            IpcRequest::SetLayout { layout } => {
                let mut guard = self.state.lock().await;
                let res = guard.compositor.set_layout(&layout);
                guard.config.window_management.default_layout = layout;
                let _ = guard.store.save(&guard.config);
                if guard.config.window_management.auto_sync_hyprland {
                    let _ = HyprlandConfigGenerator::write_all(
                        &guard.store.generated_hypr_dir(),
                        &guard.config,
                    );
                }
                guard.refresh_snapshot();
                let snap = guard.snapshot.clone();
                let _ = self.events.send(IpcEvent::StateUpdated {
                    snapshot: Box::new(snap),
                });
                match res {
                    Ok(()) => IpcResponse::Ack,
                    Err(e) => IpcResponse::Error {
                        message: e.to_string(),
                    },
                }
            }
            IpcRequest::DispatchHyprland { dispatcher, args } => {
                let guard = self.state.lock().await;
                match guard.compositor.dispatch_raw(&dispatcher, &args) {
                    Ok(()) => IpcResponse::Ack,
                    Err(e) => IpcResponse::Error {
                        message: e.to_string(),
                    },
                }
            }
            IpcRequest::ToggleSurface { surface } => {
                // Keep transient overlays mutually exclusive so popovers never stack/overlap.
                if is_transient_overlay(surface) {
                    if surface != ShellSurface::Paper {
                        let mut guard = self.state.lock().await;
                        if let Some(prev) = guard.wallpaper_stage_prev_ws.take() {
                            leave_wallpaper_stage_compositor(&guard.compositor, prev);
                        }
                    }
                    for other in TRANSIENT_OVERLAYS {
                        if *other != surface {
                            let _ = self.events.send(IpcEvent::SurfaceToggled {
                                surface: *other,
                                visible: Some(false),
                            });
                        }
                    }
                }
                let _ = self.events.send(IpcEvent::SurfaceToggled {
                    surface,
                    visible: None,
                });
                IpcResponse::Ack
            }
            IpcRequest::SetSurfaceVisible { surface, visible } => {
                {
                    let mut guard = self.state.lock().await;
                    let key = format!("{surface:?}");
                    guard.extensions.set_consumer_visible(key, visible);
                }
                let _ = self.events.send(IpcEvent::SurfaceToggled {
                    surface,
                    visible: Some(visible),
                });
                IpcResponse::Ack
            }
            IpcRequest::RegisterExtension { manifest } => {
                let mut guard = self.state.lock().await;
                let ext_id = manifest.id.clone();
                let ext_cfg = guard.config.extensions.clone();
                if let Err(err) = guard.extensions.register(manifest, &ext_cfg) {
                    return IpcResponse::Error {
                        message: err.to_string(),
                    };
                }
                *owned_extension = Some(ext_id);
                guard.refresh_snapshot();
                let snap = guard.snapshot.clone();
                drop(guard);
                let _ = self.events.send(IpcEvent::StateUpdated {
                    snapshot: Box::new(snap),
                });
                IpcResponse::Ack
            }
            IpcRequest::UnregisterExtension { extension_id } => {
                let mut guard = self.state.lock().await;
                guard.extensions.unregister(&extension_id);
                if owned_extension.as_deref() == Some(extension_id.as_str()) {
                    *owned_extension = None;
                }
                guard.refresh_snapshot();
                let snap = guard.snapshot.clone();
                drop(guard);
                let _ = self.events.send(IpcEvent::StateUpdated {
                    snapshot: Box::new(snap),
                });
                IpcResponse::Ack
            }
            IpcRequest::PublishBarWidget { widget } => {
                let mut guard = self.state.lock().await;
                if let Err(err) = guard.extensions.publish_bar_widget(widget) {
                    return IpcResponse::Error {
                        message: err.to_string(),
                    };
                }
                guard.refresh_snapshot();
                let snap = guard.snapshot.clone();
                drop(guard);
                let _ = self.events.send(IpcEvent::StateUpdated {
                    snapshot: Box::new(snap),
                });
                IpcResponse::Ack
            }
            IpcRequest::PublishControlCard { card } => {
                let mut guard = self.state.lock().await;
                if let Err(err) = guard.extensions.publish_control_card(card) {
                    return IpcResponse::Error {
                        message: err.to_string(),
                    };
                }
                guard.refresh_snapshot();
                let snap = guard.snapshot.clone();
                drop(guard);
                let _ = self.events.send(IpcEvent::StateUpdated {
                    snapshot: Box::new(snap),
                });
                IpcResponse::Ack
            }
            IpcRequest::PublishMediaExtended { media } => {
                let mut guard = self.state.lock().await;
                let source_id = media.source_id.clone();
                let suggested_hex = media.suggested_accent_hex.clone();
                if let Err(err) = guard.extensions.publish_media(media) {
                    return IpcResponse::Error {
                        message: err.to_string(),
                    };
                }
                let apply_accent = guard.config.appearance.dynamic_accent_from_media
                    && guard
                        .extensions
                        .dynamic_accent_allowed(&source_id, &guard.config.extensions);
                if apply_accent && let Some(hex) = suggested_hex {
                    guard.config.appearance.accent = hex;
                }
                guard.refresh_snapshot();
                let snap = guard.snapshot.clone();
                drop(guard);
                let _ = self.events.send(IpcEvent::StateUpdated {
                    snapshot: Box::new(snap),
                });
                IpcResponse::Ack
            }
            IpcRequest::PushFftFrame { frame } => {
                let mut guard = self.state.lock().await;
                if let Err(err) = guard.extensions.push_fft(frame.clone()) {
                    return IpcResponse::Error {
                        message: err.to_string(),
                    };
                }
                drop(guard);
                let _ = self.events.send(IpcEvent::FftUpdated { frame });
                IpcResponse::Ack
            }
            IpcRequest::QueryLauncherProviders { query } => {
                let has_providers = {
                    let guard = self.state.lock().await;
                    !guard.extensions.launcher_providers().is_empty()
                };
                if !has_providers {
                    return IpcResponse::LauncherResults { items: Vec::new() };
                }
                let request_id = Uuid::new_v4().to_string();
                {
                    let mut guard = self.state.lock().await;
                    guard
                        .pending_queries
                        .insert(request_id.clone(), PendingQuery { items: Vec::new() });
                }
                let _ = self.events.send(IpcEvent::LauncherQueryRequested {
                    request_id: request_id.clone(),
                    query,
                });
                tokio::time::sleep(std::time::Duration::from_millis(65)).await;
                let mut guard = self.state.lock().await;
                let mut items = guard
                    .pending_queries
                    .remove(&request_id)
                    .map(|p| p.items)
                    .unwrap_or_default();
                items.sort_by_key(|item| std::cmp::Reverse(item.score));
                IpcResponse::LauncherResults { items }
            }
            IpcRequest::SubmitLauncherResults {
                request_id,
                extension_id: _,
                items,
            } => {
                let mut guard = self.state.lock().await;
                if let Some(pending) = guard.pending_queries.get_mut(&request_id) {
                    pending.items.extend(items);
                }
                IpcResponse::Ack
            }
            IpcRequest::InvokeExtensionAction {
                extension_id,
                action_id,
                payload,
            } => {
                let _ = self.events.send(IpcEvent::ExtensionActionRequested {
                    extension_id,
                    action_id,
                    payload,
                });
                IpcResponse::Ack
            }
            IpcRequest::PushNotification { notification } => {
                let mut guard = self.state.lock().await;
                let suppressed = guard.is_toast_suppressed();
                let item = guard.push_notification(notification);
                guard.refresh_snapshot();
                let snap = guard.snapshot.clone();
                drop(guard);
                if !suppressed {
                    let _ = self
                        .events
                        .send(IpcEvent::NotificationReceived { notification: item });
                }
                let _ = self.events.send(IpcEvent::StateUpdated {
                    snapshot: Box::new(snap),
                });
                IpcResponse::Ack
            }
            IpcRequest::DismissNotification { id } => {
                let mut guard = self.state.lock().await;
                guard.snapshot.notifications.retain(|n| n.id != id);
                let snap = guard.snapshot.clone();
                drop(guard);
                let _ = self.events.send(IpcEvent::StateUpdated {
                    snapshot: Box::new(snap),
                });
                IpcResponse::Ack
            }
            IpcRequest::ClearNotifications => {
                let mut guard = self.state.lock().await;
                guard.snapshot.notifications.clear();
                let snap = guard.snapshot.clone();
                drop(guard);
                let _ = self.events.send(IpcEvent::StateUpdated {
                    snapshot: Box::new(snap),
                });
                IpcResponse::Ack
            }
            IpcRequest::ActivateTrayItem {
                service,
                object_path,
            } => {
                #[cfg(target_os = "linux")]
                {
                    tokio::spawn(async move {
                        if let Ok(conn) = zbus::Connection::session().await
                            && let Ok(proxy) = zbus::Proxy::new(
                                &conn,
                                service.as_str(),
                                object_path.as_str(),
                                "org.kde.StatusNotifierItem",
                            )
                            .await
                        {
                            let _ = proxy.call_noreply("Activate", &(0i32, 0i32)).await;
                        }
                    });
                }
                #[cfg(not(target_os = "linux"))]
                let _ = (service, object_path);
                IpcResponse::Ack
            }
            IpcRequest::TriggerOsd { osd } => {
                let _ = self.events.send(IpcEvent::OsdTriggered { osd });
                IpcResponse::Ack
            }
            IpcRequest::AddClipboardEntry { text } => {
                let mut guard = self.state.lock().await;
                if guard.push_clipboard(text) {
                    let snap = guard.snapshot.clone();
                    drop(guard);
                    let _ = self.events.send(IpcEvent::StateUpdated {
                        snapshot: Box::new(snap),
                    });
                }
                IpcResponse::Ack
            }
            IpcRequest::PinClipboardEntry { id, pinned } => {
                let mut guard = self.state.lock().await;
                if let Some(item) = guard
                    .snapshot
                    .clipboard_history
                    .iter_mut()
                    .find(|e| e.id == id)
                {
                    item.pinned = pinned;
                }
                guard.snapshot.clipboard_history.sort_by(|a, b| {
                    b.pinned
                        .cmp(&a.pinned)
                        .then(b.timestamp_secs.cmp(&a.timestamp_secs))
                });
                let snap = guard.snapshot.clone();
                drop(guard);
                let _ = self.events.send(IpcEvent::StateUpdated {
                    snapshot: Box::new(snap),
                });
                IpcResponse::Ack
            }
            IpcRequest::DeleteClipboardEntry { id } => {
                let mut guard = self.state.lock().await;
                guard.snapshot.clipboard_history.retain(|e| e.id != id);
                let snap = guard.snapshot.clone();
                drop(guard);
                let _ = self.events.send(IpcEvent::StateUpdated {
                    snapshot: Box::new(snap),
                });
                IpcResponse::Ack
            }
            IpcRequest::ClearClipboardHistory => {
                let mut guard = self.state.lock().await;
                guard.snapshot.clipboard_history.retain(|e| e.pinned);
                let snap = guard.snapshot.clone();
                drop(guard);
                let _ = self.events.send(IpcEvent::StateUpdated {
                    snapshot: Box::new(snap),
                });
                IpcResponse::Ack
            }
            IpcRequest::SetRecordingState {
                active,
                output_path,
                pid,
            } => {
                let mut guard = self.state.lock().await;
                guard.snapshot.recording = RecordingState {
                    active,
                    started_epoch_secs: if active {
                        chrono::Utc::now().timestamp().max(0) as u64
                    } else {
                        0
                    },
                    output_path,
                    pid,
                };
                let snap = guard.snapshot.clone();
                drop(guard);
                let _ = self.events.send(IpcEvent::StateUpdated {
                    snapshot: Box::new(snap),
                });
                IpcResponse::Ack
            }
            IpcRequest::SetGameMode { enabled } => {
                let mut guard = self.state.lock().await;
                guard.config.performance.game_mode = enabled;
                if enabled {
                    guard.config.performance.power_profile = "performance".into();
                } else if guard.config.performance.power_profile == "performance" {
                    guard.config.performance.power_profile = "balanced".into();
                }
                let _ = guard.store.save(&guard.config);
                let cfg_clone = guard.config.clone();
                drop(guard);
                let _ = tokio::task::spawn_blocking(move || {
                    daly_system::power_tools::apply_game_mode(
                        enabled,
                        cfg_clone.animations.enabled,
                        cfg_clone.effects.blur_enabled,
                        cfg_clone.effects.shadows_enabled,
                    );
                    if !enabled {
                        apply_compositor_config_live(&cfg_clone);
                    }
                })
                .await;
                let mut guard = self.state.lock().await;
                guard.refresh_snapshot();
                let snap = guard.snapshot.clone();
                let cfg = guard.config.clone();
                drop(guard);
                let _ = self.events.send(IpcEvent::ConfigUpdated {
                    config: Box::new(cfg),
                });
                let _ = self.events.send(IpcEvent::StateUpdated {
                    snapshot: Box::new(snap),
                });
                IpcResponse::Ack
            }
            IpcRequest::SetCaffeine { enabled } => {
                let mut guard = self.state.lock().await;
                if enabled {
                    if guard.caffeine_pid.is_none()
                        && let Some(pid) = daly_system::power_tools::start_caffeine_inhibit()
                    {
                        guard.caffeine_pid = Some(pid);
                    }
                } else {
                    daly_system::power_tools::stop_caffeine_inhibit(guard.caffeine_pid.take());
                }
                guard.config.performance.caffeine_enabled = enabled;
                let _ = guard.store.save(&guard.config);
                guard.snapshot.config = guard.config.clone();
                let snap = guard.snapshot.clone();
                let cfg = guard.config.clone();
                drop(guard);
                let _ = self.events.send(IpcEvent::ConfigUpdated {
                    config: Box::new(cfg),
                });
                let _ = self.events.send(IpcEvent::StateUpdated {
                    snapshot: Box::new(snap),
                });
                IpcResponse::Ack
            }
            IpcRequest::SetPowerProfile { profile } => {
                let p_clone = profile.clone();
                let _ = tokio::task::spawn_blocking(move || {
                    let _ = daly_system::power_tools::set_power_profile(&p_clone);
                })
                .await;
                let mut guard = self.state.lock().await;
                guard.config.performance.power_profile = profile;
                let _ = guard.store.save(&guard.config);
                guard.refresh_snapshot();
                let snap = guard.snapshot.clone();
                let cfg = guard.config.clone();
                drop(guard);
                let _ = self.events.send(IpcEvent::ConfigUpdated {
                    config: Box::new(cfg),
                });
                let _ = self.events.send(IpcEvent::StateUpdated {
                    snapshot: Box::new(snap),
                });
                IpcResponse::Ack
            }
            IpcRequest::SetDefaultAudioSink { node_id } => {
                let _ = tokio::task::spawn_blocking(move || {
                    let _ = daly_system::set_default_audio_node(&node_id);
                })
                .await;
                let mut guard = self.state.lock().await;
                guard.refresh_snapshot();
                let snap = guard.snapshot.clone();
                drop(guard);
                let _ = self.events.send(IpcEvent::StateUpdated {
                    snapshot: Box::new(snap),
                });
                IpcResponse::Ack
            }
            IpcRequest::SetAppStreamVolume {
                stream_id,
                volume_percent,
            } => {
                let _ = tokio::task::spawn_blocking(move || {
                    let _ =
                        daly_system::power_tools::set_app_stream_volume(stream_id, volume_percent);
                })
                .await;
                let mut guard = self.state.lock().await;
                if let Some(s) = guard
                    .snapshot
                    .system
                    .app_audio_streams
                    .iter_mut()
                    .find(|s| s.id == stream_id)
                {
                    s.volume_percent = volume_percent;
                }
                let snap = guard.snapshot.clone();
                drop(guard);
                let _ = self.events.send(IpcEvent::StateUpdated {
                    snapshot: Box::new(snap),
                });
                IpcResponse::Ack
            }
            IpcRequest::ToggleVpn { name, enable } => {
                let _ = tokio::task::spawn_blocking(move || {
                    let _ = daly_system::power_tools::toggle_vpn_connection(
                        name.as_deref(),
                        enable,
                    );
                })
                .await;
                let mut guard = self.state.lock().await;
                guard.refresh_snapshot();
                let snap = guard.snapshot.clone();
                drop(guard);
                let _ = self.events.send(IpcEvent::StateUpdated {
                    snapshot: Box::new(snap),
                });
                IpcResponse::Ack
            }
            IpcRequest::SwitchKeyboardLayout => {
                let _ = tokio::task::spawn_blocking(|| {
                    let _ = daly_system::power_tools::switch_keyboard_layout();
                })
                .await;
                let mut guard = self.state.lock().await;
                guard.refresh_snapshot();
                let snap = guard.snapshot.clone();
                drop(guard);
                let _ = self.events.send(IpcEvent::StateUpdated {
                    snapshot: Box::new(snap),
                });
                IpcResponse::Ack
            }
            IpcRequest::SeekMedia { position_secs } => {
                let source_id = {
                    let guard = self.state.lock().await;
                    guard
                        .snapshot
                        .primary_media
                        .as_ref()
                        .map(|m| m.source_id.clone())
                };
                if let Some(ext_id) = source_id {
                    let _ = self.events.send(IpcEvent::ExtensionActionRequested {
                        extension_id: ext_id,
                        action_id: "seek".into(),
                        payload: Some(format!("{position_secs:.1}")),
                    });
                }
                let _ = tokio::task::spawn_blocking(move || {
                    daly_system::power_tools::seek_media_position(position_secs);
                })
                .await;
                IpcResponse::Ack
            }
            IpcRequest::Subscribe => IpcResponse::Subscribed,
        }
    }
}

#[cfg(target_os = "linux")]
async fn fetch_sni_item(
    conn: &zbus::Connection,
    id: &str,
    service: &str,
    object_path: &str,
) -> daly_ipc::TrayItem {
    let mut title = String::new();
    let mut item_id = String::new();
    let mut icon_name = String::new();
    let mut icon_theme_path = String::new();
    let mut status = "Active".to_string();

    if let Ok(proxy) =
        zbus::Proxy::new(conn, service, object_path, "org.kde.StatusNotifierItem").await
    {
        if let Ok(v) = proxy.get_property::<String>("Title").await {
            title = v;
        }
        if let Ok(v) = proxy.get_property::<String>("Id").await {
            item_id = v;
        }
        if let Ok(v) = proxy.get_property::<String>("IconName").await {
            icon_name = v;
        }
        if let Ok(v) = proxy.get_property::<String>("IconThemePath").await {
            icon_theme_path = v;
        }
        if let Ok(v) = proxy.get_property::<String>("Status").await {
            status = v;
        }
    }

    if title.is_empty() {
        title = if !item_id.is_empty() {
            item_id
        } else {
            service.to_string()
        };
    }

    let icon_path = resolve_xdg_icon_path(&icon_name, &icon_theme_path);

    daly_ipc::TrayItem {
        id: id.to_string(),
        service: service.to_string(),
        object_path: object_path.to_string(),
        title,
        icon_name,
        icon_path,
        status,
    }
}

#[cfg(target_os = "linux")]
fn resolve_xdg_icon_path(icon_name: &str, theme_path: &str) -> Option<String> {
    let name = icon_name.trim();
    if name.is_empty() {
        return None;
    }
    let direct = std::path::Path::new(name);
    if direct.is_absolute() && direct.is_file() {
        return Some(name.to_string());
    }

    let mut search_dirs: Vec<PathBuf> = Vec::new();
    if !theme_path.trim().is_empty() {
        search_dirs.push(PathBuf::from(theme_path.trim()));
    }
    if let Ok(home) = std::env::var("HOME") {
        let local = PathBuf::from(home).join(".local/share/icons/hicolor");
        search_dirs.push(local.join("scalable/apps"));
        search_dirs.push(local.join("48x48/apps"));
        search_dirs.push(local.join("32x32/apps"));
        search_dirs.push(local.join("24x24/apps"));
    }
    for sub in [
        "/usr/share/icons/hicolor/scalable/apps",
        "/usr/share/icons/hicolor/scalable/status",
        "/usr/share/icons/hicolor/48x48/apps",
        "/usr/share/icons/hicolor/32x32/apps",
        "/usr/share/icons/hicolor/24x24/apps",
        "/usr/share/icons/hicolor/22x22/status",
        "/usr/share/pixmaps",
    ] {
        search_dirs.push(PathBuf::from(sub));
    }

    for dir in search_dirs {
        let png = dir.join(format!("{name}.png"));
        if png.is_file() {
            return Some(png.to_string_lossy().into_owned());
        }
        if name.ends_with("-symbolic") {
            let svg = dir.join(format!("{name}.svg"));
            if svg.is_file() {
                return Some(svg.to_string_lossy().into_owned());
            }
        }
    }
    None
}

/// Apply window-management, blur, border, and animation settings live to the active Wayland
/// compositor (Hyprland via `hyprctl --batch`, or Sway via `swaymsg` when running under Sway).
fn apply_compositor_config_live(config: &DalyConfig) {
    #[cfg(not(target_os = "linux"))]
    {
        let _ = config;
    }
    #[cfg(target_os = "linux")]
    {
        let cfg = config.clone();
        std::thread::spawn(move || {
            let wm = &cfg.window_management;
            let fx = &cfg.effects;
            let raw_hex = cfg.appearance.accent.trim_start_matches('#');
            let accent = if raw_hex.len() == 6 && raw_hex.chars().all(|c| c.is_ascii_hexdigit()) {
                raw_hex
            } else {
                "A78BFA"
            };

            if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some() {
                let layout = wm.default_layout.hyprland_name().unwrap_or("dwindle");
                let batch = format!(
                    "keyword general:gaps_in {}; \
                     keyword general:gaps_out {}; \
                     keyword general:border_size {}; \
                     keyword general:layout {}; \
                     keyword general:col.active_border rgba({}ff); \
                     keyword decoration:rounding {}; \
                     keyword decoration:blur:enabled {}; \
                     keyword decoration:blur:size {}; \
                     keyword decoration:blur:passes {}; \
                     keyword decoration:shadow:enabled {}; \
                     keyword animations:enabled {}",
                    wm.gaps_in,
                    wm.gaps_out,
                    wm.border_size,
                    layout,
                    accent,
                    wm.rounding,
                    fx.blur_enabled,
                    fx.blur_radius.max(1),
                    fx.blur_passes.max(1),
                    fx.shadows_enabled,
                    cfg.animations.enabled,
                );
        let _ = std::process::Command::new("hyprctl")
            .args(["--batch", &batch])
            .output();
        if !cfg.display.monitors.is_empty() {
            let _ = daly_system::apply_monitor_layout_atomic(&cfg.display.monitors);
        }
        return;
            }

            if std::env::var_os("SWAYSOCK").is_some() {
                // DalyShell desktop apps draw their own GPU-rounded corners & active focus
                // borders on Sway (`app_id="^dalyshell-"`), while third-party windows keep
                // Sway's crisp pixel border.
                let border_cmd = if wm.border_size == 0 {
                    "default_border none; [all] border none".to_string()
                } else {
                    format!(
                        "default_border pixel {}; [all] border pixel {}; [app_id=\"^dalyshell-\"] border none",
                        wm.border_size, wm.border_size
                    )
                };
                let cmd = format!(
                    "gaps inner all set {}; gaps outer all set {}; {}; \
                     client.focused #{} #{} #F0F1F4 #{} #{}; \
                     client.unfocused #232630 #232630 #8E93A0 #232630 #232630; \
                     client.focused_inactive #232630 #232630 #8E93A0 #232630 #232630",
                    wm.gaps_in, wm.gaps_out, border_cmd, accent, accent, accent, accent
                );
                let _ = std::process::Command::new("swaymsg").arg(cmd).output();
            }
        });
    }
}

#[cfg(target_os = "linux")]
fn sway_switch_workspace(id: i32) -> bool {
    if std::env::var_os("SWAYSOCK").is_none() {
        return false;
    }
    std::process::Command::new("swaymsg")
        .arg(format!("workspace number {id}"))
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

#[cfg(target_os = "linux")]
fn sway_focus_window(address: &str) -> bool {
    if std::env::var_os("SWAYSOCK").is_none() {
        return false;
    }
    let Some(con_id) = address.strip_prefix("sway:") else {
        return false;
    };
    std::process::Command::new("swaymsg")
        .arg(format!("[con_id={con_id}] focus"))
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

#[cfg(target_os = "linux")]
fn sway_close_window(address: &str) -> bool {
    if std::env::var_os("SWAYSOCK").is_none() {
        return false;
    }
    let Some(con_id) = address.strip_prefix("sway:") else {
        return false;
    };
    std::process::Command::new("swaymsg")
        .arg(format!("[con_id={con_id}] kill"))
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

const TRANSIENT_OVERLAYS: &[ShellSurface] = &[
    ShellSurface::Launcher,
    ShellSurface::Control,
    ShellSurface::Notify,
    ShellSurface::Overview,
    ShellSurface::Power,
    ShellSurface::Clip,
    ShellSurface::Shot,
    ShellSurface::Color,
    ShellSurface::Media,
    ShellSurface::Paper,
];

fn is_transient_overlay(surface: ShellSurface) -> bool {
    TRANSIENT_OVERLAYS.contains(&surface)
}

fn sanitize_stage_workspaces(
    mut workspaces: Vec<daly_hyprland::WorkspaceInfo>,
    stage_prev_ws: Option<i32>,
) -> Vec<daly_hyprland::WorkspaceInfo> {
    workspaces.retain(|w| w.name != "dalyshell-stage");
    if let Some(prev) = stage_prev_ws {
        for ws in &mut workspaces {
            ws.active = ws.id == prev;
        }
    }
    workspaces
}

fn enter_wallpaper_stage_compositor(compositor: &HyprlandIpcBackend) {
    if matches!(compositor.status(), CompositorStatus::Connected { .. }) {
        let _ = compositor.dispatch_raw("workspace", "name:dalyshell-stage");
    } else {
        #[cfg(target_os = "linux")]
        if std::env::var_os("SWAYSOCK").is_some() {
            let _ = std::process::Command::new("swaymsg")
                .arg("workspace dalyshell-stage")
                .status();
        }
    }
}

fn leave_wallpaper_stage_compositor(compositor: &HyprlandIpcBackend, prev_ws: i32) {
    if matches!(compositor.status(), CompositorStatus::Connected { .. }) {
        let _ = compositor.switch_workspace(prev_ws);
    } else {
        #[cfg(target_os = "linux")]
        {
            let _ = sway_switch_workspace(prev_ws);
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = prev_ws;
        }
    }
}

#[cfg(target_os = "linux")]
fn sway_move_window_to_workspace(address: &str, workspace_id: i32) -> bool {
    if std::env::var_os("SWAYSOCK").is_none() {
        return false;
    }
    let Some(con_id) = address.strip_prefix("sway:") else {
        return false;
    };
    std::process::Command::new("swaymsg")
        .arg(format!(
            "[con_id={con_id}] move container to workspace number {workspace_id}"
        ))
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

#[cfg(target_os = "linux")]
fn probe_sway_fallback(
    default_layout: &daly_config::LayoutKind,
) -> (
    Vec<daly_hyprland::WorkspaceInfo>,
    Vec<daly_hyprland::WindowInfo>,
    Vec<daly_hyprland::MonitorInfo>,
    Option<daly_hyprland::WindowInfo>,
) {
    if std::env::var_os("SWAYSOCK").is_none() {
        return (Vec::new(), Vec::new(), Vec::new(), None);
    }

    let mut workspaces = Vec::new();
    let mut focused_ws = 1i32;
    let mut occupied_ws: std::collections::HashSet<i32> = std::collections::HashSet::new();
    if let Ok(out) = std::process::Command::new("swaymsg")
        .args(["-t", "get_workspaces"])
        .output()
        && out.status.success()
        && let Ok(arr) = serde_json::from_slice::<Vec<serde_json::Value>>(&out.stdout)
    {
        for w in arr {
            if let Some(num) = w.get("num").and_then(|v| v.as_i64()) {
                let id = num as i32;
                if id > 0 {
                    occupied_ws.insert(id);
                    if w.get("focused").and_then(|v| v.as_bool()).unwrap_or(false) {
                        focused_ws = id;
                    }
                }
            }
        }
    }
    for id in 1..=5 {
        workspaces.push(daly_hyprland::WorkspaceInfo {
            id,
            name: id.to_string(),
            monitor: "HEADLESS-1".into(),
            windows: if occupied_ws.contains(&id) { 1 } else { 0 },
            active: id == focused_ws,
            layout: default_layout.clone(),
        });
    }

    let mut monitors = Vec::new();
    if let Ok(out) = std::process::Command::new("swaymsg")
        .args(["-t", "get_outputs"])
        .output()
        && out.status.success()
        && let Ok(arr) = serde_json::from_slice::<Vec<serde_json::Value>>(&out.stdout)
    {
        for (idx, m) in arr.into_iter().enumerate() {
            let name = m
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or("OUT-1")
                .to_string();
            let description = m
                .get("make")
                .and_then(|v| v.as_str())
                .unwrap_or("Wayland Display")
                .to_string();
            let width = m
                .get("current_mode")
                .and_then(|cm| cm.get("width"))
                .and_then(|v| v.as_u64())
                .unwrap_or(1280) as u32;
            let height = m
                .get("current_mode")
                .and_then(|cm| cm.get("height"))
                .and_then(|v| v.as_u64())
                .unwrap_or(800) as u32;
            let refresh_rate = m
                .get("current_mode")
                .and_then(|cm| cm.get("refresh"))
                .and_then(|v| v.as_f64())
                .map(|r| (r / 1000.0) as f32)
                .unwrap_or(60.0);
            let scale = m.get("scale").and_then(|v| v.as_f64()).unwrap_or(1.0) as f32;
            let focused = m.get("focused").and_then(|v| v.as_bool()).unwrap_or(false);
            let x = m
                .get("rect")
                .and_then(|r| r.get("x"))
                .and_then(|v| v.as_i64())
                .unwrap_or(0) as i32;
            let y = m
                .get("rect")
                .and_then(|r| r.get("y"))
                .and_then(|v| v.as_i64())
                .unwrap_or(0) as i32;
            monitors.push(daly_hyprland::MonitorInfo {
                id: idx as i32,
                name,
                description,
                width,
                height,
                refresh_rate,
                x,
                y,
                scale,
                transform: 0,
                active_workspace_id: focused_ws,
                focused,
                available_modes: vec![format!("{width}x{height}@{refresh_rate:.2}Hz")],
            });
        }
    }

    let mut windows = Vec::new();
    if let Ok(out) = std::process::Command::new("swaymsg")
        .args(["-t", "get_tree"])
        .output()
        && out.status.success()
        && let Ok(root) = serde_json::from_slice::<serde_json::Value>(&out.stdout)
    {
        collect_sway_windows(&root, focused_ws, &mut windows);
    }

    for ws in &mut workspaces {
        let count = windows.iter().filter(|w| w.workspace_id == ws.id).count() as u32;
        if count > 0 {
            ws.windows = count;
        }
    }

    let active_window = windows.iter().find(|w| w.focused).cloned();

    (workspaces, windows, monitors, active_window)
}

#[cfg(target_os = "linux")]
fn collect_sway_windows(
    node: &serde_json::Value,
    current_ws: i32,
    out: &mut Vec<daly_hyprland::WindowInfo>,
) {
    let ws_id = if node.get("type").and_then(|v| v.as_str()) == Some("workspace") {
        node.get("num")
            .and_then(|v| v.as_i64())
            .map(|n| n as i32)
            .unwrap_or(current_ws)
    } else {
        current_ws
    };

    let pid = node.get("pid").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
    let node_type = node.get("type").and_then(|v| v.as_str()).unwrap_or("");
    if pid > 0 && matches!(node_type, "con" | "floating_con") {
        let title = node
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string();
        let class = node
            .get("app_id")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or(&title)
            .to_string();
        let id = node.get("id").and_then(|v| v.as_i64()).unwrap_or(0);
        let floating = node_type == "floating_con";
        let focused = node
            .get("focused")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let fullscreen = node
            .get("fullscreen_mode")
            .and_then(|v| v.as_i64())
            .unwrap_or(0)
            > 0;
        let rect = node.get("rect");
        let rx = rect
            .and_then(|r| r.get("x"))
            .and_then(|v| v.as_i64())
            .unwrap_or(0) as i32;
        let ry = rect
            .and_then(|r| r.get("y"))
            .and_then(|v| v.as_i64())
            .unwrap_or(0) as i32;
        let rw = rect
            .and_then(|r| r.get("width"))
            .and_then(|v| v.as_i64())
            .unwrap_or(0) as i32;
        let rh = rect
            .and_then(|r| r.get("height"))
            .and_then(|v| v.as_i64())
            .unwrap_or(0) as i32;
        out.push(daly_hyprland::WindowInfo {
            address: format!("sway:{id}"),
            title,
            class,
            workspace_id: ws_id,
            workspace_name: ws_id.to_string(),
            floating,
            fullscreen,
            focused,
            pid,
            at: (rx, ry),
            size: (rw, rh),
        });
    }
    for key in ["nodes", "floating_nodes"] {
        if let Some(children) = node.get(key).and_then(|v| v.as_array()) {
            for ch in children {
                collect_sway_windows(ch, ws_id, out);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use daly_extensions::{ExtensionCapability, ExtensionManifest, LauncherPreview};
    use std::time::{SystemTime, UNIX_EPOCH};

    #[tokio::test]
    async fn core_handles_extension_registration_and_launcher_query() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("dalyshell-core-test-{nanos}"));
        let store = ConfigStore::with_path(dir.join("config.toml"));
        let sock = dir.join("core.sock");
        let core = DalyCore::new(store, Some(sock)).unwrap();

        let manifest = ExtensionManifest {
            id: "dev.dalynkaa.dalywave".into(),
            name: "DalyWave".into(),
            version: "0.1.0".into(),
            description: "Player".into(),
            capabilities: vec![ExtensionCapability::LauncherProvider],
            requested_permissions: vec![],
            launcher_prefix: Some("wave".into()),
        };

        let mut ext_owner = None;
        let resp = core
            .process_request(IpcRequest::RegisterExtension { manifest }, &mut ext_owner)
            .await;
        assert!(matches!(resp, IpcResponse::Ack));

        let mut rx = core.events.subscribe();
        let core_clone = core.clone();
        let query_task = tokio::spawn(async move {
            let mut owner = None;
            core_clone
                .process_request(
                    IpcRequest::QueryLauncherProviders {
                        query: "midnight".into(),
                    },
                    &mut owner,
                )
                .await
        });

        let evt = rx.recv().await.unwrap();
        let req_id = match evt {
            IpcEvent::LauncherQueryRequested { request_id, query } => {
                assert_eq!(query, "midnight");
                request_id
            }
            other => panic!("unexpected event: {other:?}"),
        };

        let mut owner = None;
        core.process_request(
            IpcRequest::SubmitLauncherResults {
                request_id: req_id,
                extension_id: "dev.dalynkaa.dalywave".into(),
                items: vec![LauncherItem {
                    extension_id: "dev.dalynkaa.dalywave".into(),
                    item_id: "track:1".into(),
                    title: "Midnight Echo".into(),
                    subtitle: "DalyWave · Play Track".into(),
                    icon: Some("music".into()),
                    badge: Some("DalyWave".into()),
                    score: 100,
                    preview: Some(LauncherPreview {
                        heading: "Midnight Echo".into(),
                        body: "DalyWave Library".into(),
                        metadata: vec![("BPM".into(), "124".into())],
                    }),
                }],
            },
            &mut owner,
        )
        .await;

        let res = query_task.await.unwrap();
        match res {
            IpcResponse::LauncherResults { items } => {
                assert_eq!(items.len(), 1);
                assert_eq!(items[0].title, "Midnight Echo");
            }
            other => panic!("unexpected query response: {other:?}"),
        }

        let _ = std::fs::remove_dir_all(&dir);
    }
}
