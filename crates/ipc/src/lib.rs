//! Typed length-prefixed Unix domain socket IPC protocol shared between
//! `dalyshell-core`, all shell/app processes, and external extensions (e.g. DalyWave).

use daly_config::{DalyConfig, LayoutKind, VisualProfile};
use daly_extensions::{
    BarWidgetDescriptor, ControlCardDescriptor, ExtensionManifest, FftFrame, LauncherItem,
    MediaExtendedState, RegisteredExtensionInfo,
};
use daly_hyprland::{CompositorStatus, MonitorInfo, WindowInfo, WorkspaceInfo};
use daly_system::{NotificationItem, SystemSnapshot};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use thiserror::Error;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::broadcast;

const MAX_FRAME_BYTES: usize = 8 * 1024 * 1024;

#[derive(Debug, Error)]
pub enum IpcError {
    #[error("IPC I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("IPC JSON serialization error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("IPC frame too large ({0} bytes)")]
    FrameTooLarge(usize),
    #[error("unexpected IPC response: {0}")]
    UnexpectedResponse(String),
    #[error("IPC server closed connection")]
    Closed,
}

/// Shell overlay/panel surface identifiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShellSurface {
    Bar,
    Launcher,
    Control,
    Notify,
    Osd,
    Overview,
    Power,
    Clip,
    Shot,
    Color,
    Media,
    Paper,
}

/// Entry stored in `dalyshell-core`'s clipboard history ring buffer for `DalyClip`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClipboardEntry {
    pub id: u64,
    pub text: String,
    pub pinned: bool,
    pub timestamp_secs: u64,
}

/// Active screen recording status broadcast by `dalyshell-core` so `DalyBar` shows inline `REC`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecordingState {
    pub active: bool,
    pub started_epoch_secs: u64,
    pub output_path: Option<String>,
    pub pid: Option<u32>,
}

/// OSD trigger payload.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OsdPayload {
    pub kind: String,
    pub label: String,
    pub value_percent: Option<u8>,
    pub detail: Option<String>,
}

/// Application icon registered via Freedesktop/KDE StatusNotifierItem (SNI) over D-Bus.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrayItem {
    /// Unique identifier (`"<service><object_path>"`).
    pub id: String,
    /// D-Bus unique or well-known service name owning the item.
    pub service: String,
    /// D-Bus object path (typically `/StatusNotifierItem`).
    pub object_path: String,
    /// Human-readable application title (e.g. `"Telegram Desktop"`, `"Discord"`).
    pub title: String,
    /// Freedesktop icon name (e.g. `"telegram"`, `"discord"`, `"steam"`).
    pub icon_name: String,
    /// Resolved icon file path on disk (`.svg`, `.png`), when found in XDG icon themes.
    #[serde(default)]
    pub icon_path: Option<String>,
    /// SNI status (`"Active"`, `"Passive"`, `"NeedsAttention"`).
    pub status: String,
}

/// Full consolidated state snapshot owned by `dalyshell-core`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ShellSnapshot {
    pub config: DalyConfig,
    pub compositor_status: CompositorStatus,
    pub workspaces: Vec<WorkspaceInfo>,
    pub windows: Vec<WindowInfo>,
    pub monitors: Vec<MonitorInfo>,
    pub active_window: Option<WindowInfo>,
    pub system: SystemSnapshot,
    pub extensions: Vec<RegisteredExtensionInfo>,
    pub bar_widgets: Vec<BarWidgetDescriptor>,
    pub control_cards: Vec<ControlCardDescriptor>,
    pub primary_media: Option<MediaExtendedState>,
    pub notifications: Vec<NotificationItem>,
    #[serde(default)]
    pub tray_items: Vec<TrayItem>,
    #[serde(default)]
    pub clipboard_history: Vec<ClipboardEntry>,
    #[serde(default)]
    pub recording: RecordingState,
}

impl Default for ShellSnapshot {
    fn default() -> Self {
        Self {
            config: DalyConfig::default(),
            compositor_status: CompositorStatus::UnsupportedPlatform,
            workspaces: Vec::new(),
            windows: Vec::new(),
            monitors: Vec::new(),
            active_window: None,
            system: SystemSnapshot::default(),
            extensions: Vec::new(),
            bar_widgets: Vec::new(),
            control_cards: Vec::new(),
            primary_media: None,
            notifications: Vec::new(),
            tray_items: Vec::new(),
            clipboard_history: Vec::new(),
            recording: RecordingState::default(),
        }
    }
}

impl ShellSnapshot {
    pub fn with_config(config: DalyConfig) -> Self {
        Self {
            config,
            ..Default::default()
        }
    }
}

/// Client -> `dalyshell-core` RPC messages.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum IpcRequest {
    Ping,
    GetState,
    UpdateConfig {
        config: Box<DalyConfig>,
    },
    ApplyVisualProfile {
        profile: VisualProfile,
    },
    SwitchWorkspace {
        id: i32,
    },
    FocusWindow {
        address: String,
    },
    CloseWindow {
        address: String,
    },
    MoveWindowToWorkspace {
        address: String,
        workspace_id: i32,
    },
    ToggleFloating {
        address: Option<String>,
    },
    SetWallpaperStage {
        active: bool,
    },
    SetLayout {
        layout: LayoutKind,
    },
    DispatchHyprland {
        dispatcher: String,
        args: String,
    },
    ToggleSurface {
        surface: ShellSurface,
    },
    SetSurfaceVisible {
        surface: ShellSurface,
        visible: bool,
    },
    // --- Open Extension Protocol v1 ---
    RegisterExtension {
        manifest: ExtensionManifest,
    },
    UnregisterExtension {
        extension_id: String,
    },
    PublishBarWidget {
        widget: BarWidgetDescriptor,
    },
    PublishControlCard {
        card: ControlCardDescriptor,
    },
    PublishMediaExtended {
        media: MediaExtendedState,
    },
    PushFftFrame {
        frame: FftFrame,
    },
    QueryLauncherProviders {
        query: String,
    },
    SubmitLauncherResults {
        request_id: String,
        extension_id: String,
        items: Vec<LauncherItem>,
    },
    InvokeExtensionAction {
        extension_id: String,
        action_id: String,
        #[serde(default)]
        payload: Option<String>,
    },
    // --- Notifications & OSD ---
    PushNotification {
        notification: NotificationItem,
    },
    DismissNotification {
        id: u32,
    },
    ClearNotifications,
    // --- System Tray (StatusNotifierItem) ---
    ActivateTrayItem {
        service: String,
        object_path: String,
    },
    TriggerOsd {
        osd: OsdPayload,
    },
    // --- Clipboard History (`DalyClip`) & Screen Recording (`DalyShot` / `DalyBar`) ---
    AddClipboardEntry {
        text: String,
    },
    PinClipboardEntry {
        id: u64,
        pinned: bool,
    },
    DeleteClipboardEntry {
        id: u64,
    },
    ClearClipboardHistory,
    SetRecordingState {
        active: bool,
        output_path: Option<String>,
        pid: Option<u32>,
    },
    // --- Pro Controls (Game Mode, Caffeine, Power Profile, Audio Mixer, VPN, Layout, Media Seek) ---
    SetGameMode {
        enabled: bool,
    },
    SetCaffeine {
        enabled: bool,
    },
    SetPowerProfile {
        profile: String,
    },
    SetDefaultAudioSink {
        node_id: String,
    },
    SetAppStreamVolume {
        stream_id: u32,
        volume_percent: u8,
    },
    ToggleVpn {
        name: Option<String>,
        enable: bool,
    },
    SwitchKeyboardLayout,
    SeekMedia {
        position_secs: f64,
    },
    /// Converts the connection into a push event subscription stream.
    Subscribe,
}

/// `dalyshell-core` -> Client RPC responses.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum IpcResponse {
    Pong,
    State { snapshot: Box<ShellSnapshot> },
    LauncherResults { items: Vec<LauncherItem> },
    Ack,
    Subscribed,
    Error { message: String },
}

/// `dalyshell-core` -> Subscribed Clients real-time push events.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type")]
pub enum IpcEvent {
    StateUpdated {
        snapshot: Box<ShellSnapshot>,
    },
    ConfigUpdated {
        config: Box<DalyConfig>,
    },
    SurfaceToggled {
        surface: ShellSurface,
        visible: Option<bool>,
    },
    NotificationReceived {
        notification: NotificationItem,
    },
    OsdTriggered {
        osd: OsdPayload,
    },
    FftUpdated {
        frame: FftFrame,
    },
    LauncherQueryRequested {
        request_id: String,
        query: String,
    },
    ExtensionActionRequested {
        extension_id: String,
        action_id: String,
        payload: Option<String>,
    },
}

/// Resolve the default Unix socket path for the current user session.
pub fn default_socket_path() -> PathBuf {
    if let Ok(runtime) = std::env::var("XDG_RUNTIME_DIR")
        && !runtime.is_empty()
    {
        return PathBuf::from(runtime).join("dalyshell/core.sock");
    }
    let user = std::env::var("USER").unwrap_or_else(|_| "user".into());
    std::env::temp_dir().join(format!("dalyshell-{user}/core.sock"))
}

/// Write a single length-prefixed JSON frame to an async writer.
pub async fn write_frame<W, T>(writer: &mut W, value: &T) -> Result<(), IpcError>
where
    W: AsyncWriteExt + Unpin,
    T: Serialize,
{
    let bytes = serde_json::to_vec(value)?;
    if bytes.len() > MAX_FRAME_BYTES {
        return Err(IpcError::FrameTooLarge(bytes.len()));
    }
    let len = bytes.len() as u32;
    writer.write_all(&len.to_be_bytes()).await?;
    writer.write_all(&bytes).await?;
    writer.flush().await?;
    Ok(())
}

/// Read a single length-prefixed JSON frame from an async reader.
pub async fn read_frame<R, T>(reader: &mut R) -> Result<T, IpcError>
where
    R: AsyncReadExt + Unpin,
    T: for<'de> Deserialize<'de>,
{
    let mut len_buf = [0u8; 4];
    match reader.read_exact(&mut len_buf).await {
        Ok(_) => {}
        Err(err) if err.kind() == std::io::ErrorKind::UnexpectedEof => {
            return Err(IpcError::Closed);
        }
        Err(err) => return Err(IpcError::Io(err)),
    }
    let len = u32::from_be_bytes(len_buf) as usize;
    if len > MAX_FRAME_BYTES {
        return Err(IpcError::FrameTooLarge(len));
    }
    let mut buf = vec![0u8; len];
    reader.read_exact(&mut buf).await?;
    Ok(serde_json::from_slice(&buf)?)
}

/// Bind a Unix domain socket listener, cleaning up any stale socket file first.
pub async fn bind_unix_listener(path: &Path) -> Result<UnixListener, IpcError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    if path.exists() {
        let _ = std::fs::remove_file(path);
    }
    Ok(UnixListener::bind(path)?)
}

/// Lightweight IPC client for shell surfaces, apps, and external extensions.
#[derive(Debug, Clone)]
pub struct IpcClient {
    socket_path: PathBuf,
}

impl Default for IpcClient {
    fn default() -> Self {
        Self::new(default_socket_path())
    }
}

impl IpcClient {
    pub fn new(socket_path: impl Into<PathBuf>) -> Self {
        Self {
            socket_path: socket_path.into(),
        }
    }

    pub fn socket_path(&self) -> &Path {
        &self.socket_path
    }

    /// Send a single request and await one response.
    pub async fn request(&self, req: &IpcRequest) -> Result<IpcResponse, IpcError> {
        let mut stream = UnixStream::connect(&self.socket_path).await?;
        write_frame(&mut stream, req).await?;
        read_frame(&mut stream).await
    }

    /// Open a persistent subscription stream yielding real-time `IpcEvent`s.
    pub async fn subscribe(&self) -> Result<EventSubscription, IpcError> {
        let mut stream = UnixStream::connect(&self.socket_path).await?;
        write_frame(&mut stream, &IpcRequest::Subscribe).await?;
        let ack: IpcResponse = read_frame(&mut stream).await?;
        match ack {
            IpcResponse::Subscribed => Ok(EventSubscription { stream }),
            other => Err(IpcError::UnexpectedResponse(format!("{other:?}"))),
        }
    }

    /// Open a persistent session connection that can issue multiple requests and then `into_subscription()`.
    pub async fn connect(&self) -> Result<IpcConnection, IpcError> {
        let stream = UnixStream::connect(&self.socket_path).await?;
        Ok(IpcConnection { stream })
    }

    pub async fn ping(&self) -> bool {
        matches!(self.request(&IpcRequest::Ping).await, Ok(IpcResponse::Pong))
    }

    pub async fn get_state(&self) -> Result<ShellSnapshot, IpcError> {
        match self.request(&IpcRequest::GetState).await? {
            IpcResponse::State { snapshot } => Ok(*snapshot),
            IpcResponse::Error { message } => Err(IpcError::UnexpectedResponse(message)),
            other => Err(IpcError::UnexpectedResponse(format!("{other:?}"))),
        }
    }
}

/// Persistent bidirectional IPC connection before switching to `EventSubscription`.
pub struct IpcConnection {
    stream: UnixStream,
}

impl IpcConnection {
    pub async fn request(&mut self, req: &IpcRequest) -> Result<IpcResponse, IpcError> {
        write_frame(&mut self.stream, req).await?;
        read_frame(&mut self.stream).await
    }

    pub async fn into_subscription(mut self) -> Result<EventSubscription, IpcError> {
        write_frame(&mut self.stream, &IpcRequest::Subscribe).await?;
        let ack: IpcResponse = read_frame(&mut self.stream).await?;
        match ack {
            IpcResponse::Subscribed => Ok(EventSubscription {
                stream: self.stream,
            }),
            other => Err(IpcError::UnexpectedResponse(format!("{other:?}"))),
        }
    }
}

/// Persistent event stream returned by `IpcClient::subscribe`.
pub struct EventSubscription {
    stream: UnixStream,
}

impl EventSubscription {
    pub async fn next_event(&mut self) -> Result<IpcEvent, IpcError> {
        read_frame(&mut self.stream).await
    }
}

/// Helper to spawn a broadcast forwarding loop to a subscribed client stream.
pub async fn forward_broadcast_events(
    mut stream: UnixStream,
    mut rx: broadcast::Receiver<IpcEvent>,
) {
    while let Ok(event) = rx.recv().await {
        if write_frame(&mut stream, &event).await.is_err() {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[tokio::test]
    async fn unix_socket_framing_and_subscription_roundtrip() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let sock = std::env::temp_dir().join(format!("dalyshell-ipc-test-{nanos}.sock"));
        let listener = bind_unix_listener(&sock).await.unwrap();
        let (tx, _) = broadcast::channel::<IpcEvent>(16);

        let tx_srv = tx.clone();
        let server_task = tokio::spawn(async move {
            loop {
                let Ok((mut stream, _)) = listener.accept().await else {
                    break;
                };
                let tx_conn = tx_srv.clone();
                tokio::spawn(async move {
                    let req: IpcRequest = read_frame(&mut stream).await.unwrap();
                    match req {
                        IpcRequest::Ping => {
                            write_frame(&mut stream, &IpcResponse::Pong).await.unwrap();
                        }
                        IpcRequest::Subscribe => {
                            write_frame(&mut stream, &IpcResponse::Subscribed)
                                .await
                                .unwrap();
                            forward_broadcast_events(stream, tx_conn.subscribe()).await;
                        }
                        _ => {
                            write_frame(&mut stream, &IpcResponse::Ack).await.unwrap();
                        }
                    }
                });
            }
        });

        let client = IpcClient::new(&sock);
        assert!(client.ping().await);

        let mut sub = client.subscribe().await.unwrap();
        let mut cfg = DalyConfig::default();
        cfg.appearance.accent = "#34D399".into();
        tx.send(IpcEvent::ConfigUpdated {
            config: Box::new(cfg.clone()),
        })
        .unwrap();

        let evt = sub.next_event().await.unwrap();
        assert_eq!(
            evt,
            IpcEvent::ConfigUpdated {
                config: Box::new(cfg)
            }
        );

        server_task.abort();
        let _ = std::fs::remove_file(&sock);
    }
}
