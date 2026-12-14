//! Reference external extension client demonstrating the DalyShell Open Extension Protocol v1
//! (modeled after DalyWave music player integration).

use daly_extensions::{
    BarSlot, BarWidgetContent, BarWidgetDescriptor, ControlCardDescriptor, ControlElement,
    ExtensionCapability, ExtensionManifest, ExtensionPermission, FftFrame, LauncherItem,
    LauncherPreview, MediaExtendedState, PlaybackStatus,
};
use daly_ipc::{IpcClient, IpcEvent, IpcRequest, OsdPayload};
use std::time::Duration;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let once_mode = std::env::args().any(|a| a == "--once");
    let client = IpcClient::default();

    let manifest = ExtensionManifest {
        id: "dev.dalynkaa.dalywave".into(),
        name: "DalyWave".into(),
        version: "0.1.0".into(),
        description: "Reference audio player & visualizer integration".into(),
        capabilities: vec![
            ExtensionCapability::BarModule,
            ExtensionCapability::LauncherProvider,
            ExtensionCapability::MediaExtended,
            ExtensionCapability::ControlCard,
            ExtensionCapability::ActionAndOsd,
        ],
        requested_permissions: vec![
            ExtensionPermission::DynamicAccent,
            ExtensionPermission::FftStream,
            ExtensionPermission::Notifications,
        ],
        launcher_prefix: Some("wave".into()),
    };

    let mut conn = client.connect().await?;
    conn.request(&IpcRequest::RegisterExtension { manifest })
        .await?;
    tracing::info!("registered DalyWave reference extension");

    let mut playing = true;
    let mut track_idx = 0usize;
    let tracks = [
        (
            "Midnight Echo",
            "DalyWave Studio",
            "#A78BFA",
            "Walking through glass lines",
        ),
        (
            "Subtle Horizon",
            "Kora Synth",
            "#60A5FA",
            "Zero noise, pure signal",
        ),
        (
            "Archival Pulse",
            "N. Takahashi",
            "#34D399",
            "Clockwork in steady orbit",
        ),
    ];

    let publish_all = |client: IpcClient, idx: usize, is_playing: bool| async move {
        let (title, artist, accent, lyric) = tracks[idx % tracks.len()];
        let status = if is_playing {
            PlaybackStatus::Playing
        } else {
            PlaybackStatus::Paused
        };
        let _ = client
            .request(&IpcRequest::PublishMediaExtended {
                media: MediaExtendedState {
                    source_id: "dev.dalynkaa.dalywave".into(),
                    source_name: "DalyWave".into(),
                    title: title.into(),
                    artist: artist.into(),
                    album: Some("Swiss Precision Sessions".into()),
                    status,
                    position_secs: 42.0,
                    duration_secs: 196.0,
                    lyric_line: Some(lyric.into()),
                    queue_next: vec!["Subtle Horizon".into(), "Archival Pulse".into()],
                    suggested_accent_hex: Some(accent.into()),
                    art_path: None,
                },
            })
            .await;

        let _ = client
            .request(&IpcRequest::PublishBarWidget {
                widget: BarWidgetDescriptor {
                    extension_id: "dev.dalynkaa.dalywave".into(),
                    module_id: "wave-status".into(),
                    slot: BarSlot::Right,
                    priority: 5,
                    content: BarWidgetContent::MediaPill {
                        title: title.into(),
                        artist: artist.into(),
                        playing: is_playing,
                        progress: 0.22,
                        bars: vec![0.3, 0.7, 0.5, 0.85, 0.45, 0.65],
                    },
                    click_action_id: Some("play_pause".into()),
                },
            })
            .await;

        let _ = client
            .request(&IpcRequest::PublishControlCard {
                card: ControlCardDescriptor {
                    extension_id: "dev.dalynkaa.dalywave".into(),
                    card_id: "wave-queue".into(),
                    title: "DalyWave Queue".into(),
                    subtitle: Some("24-bit / 96kHz PipeWire".into()),
                    elements: vec![
                        ControlElement::KeyValue {
                            label: "Next".into(),
                            value: tracks[(idx + 1) % tracks.len()].0.into(),
                        },
                        ControlElement::ActionButton {
                            action_id: "next".into(),
                            label: "Skip Track".into(),
                            active: false,
                        },
                    ],
                },
            })
            .await;
    };

    publish_all(client.clone(), track_idx, playing).await;

    if once_mode {
        tracing::info!("--once completed, staying alive 200ms then exiting");
        tokio::time::sleep(Duration::from_millis(200)).await;
        return Ok(());
    }

    let mut sub = conn.into_subscription().await?;
    let mut fft_tick = tokio::time::interval(Duration::from_millis(120));
    let mut phase = 0.0_f32;

    loop {
        tokio::select! {
            evt = sub.next_event() => {
                match evt {
                    Ok(IpcEvent::LauncherQueryRequested { request_id, query }) => {
                        let q = query.trim().strip_prefix("wave").unwrap_or(&query).trim().to_ascii_lowercase();
                        let mut items = Vec::new();
                        for (idx, (title, artist, _, lyric)) in tracks.iter().enumerate() {
                            if q.is_empty() || title.to_ascii_lowercase().contains(&q) || artist.to_ascii_lowercase().contains(&q) {
                                items.push(LauncherItem {
                                    extension_id: "dev.dalynkaa.dalywave".into(),
                                    item_id: format!("track:{idx}"),
                                    title: (*title).into(),
                                    subtitle: format!("DalyWave · {artist}"),
                                    icon: Some("music".into()),
                                    badge: Some("DalyWave".into()),
                                    score: 90 - idx as i32,
                                    preview: Some(LauncherPreview {
                                        heading: (*title).into(),
                                        body: format!("Lyric: {lyric}"),
                                        metadata: vec![("Artist".into(), (*artist).into())],
                                    }),
                                });
                            }
                        }
                        let _ = client.request(&IpcRequest::SubmitLauncherResults {
                            request_id,
                            extension_id: "dev.dalynkaa.dalywave".into(),
                            items,
                        }).await;
                    }
                    Ok(IpcEvent::ExtensionActionRequested { extension_id, action_id, payload })
                        if extension_id == "dev.dalynkaa.dalywave" =>
                    {
                        match action_id.as_str() {
                            "play_pause" => playing = !playing,
                            "next" => track_idx = (track_idx + 1) % tracks.len(),
                            "previous" => track_idx = (track_idx + tracks.len() - 1) % tracks.len(),
                            "launcher_activate" => {
                                if let Some(idx_str) = payload.as_deref().and_then(|s| s.strip_prefix("track:"))
                                    && let Ok(idx) = idx_str.parse::<usize>()
                                {
                                    track_idx = idx % tracks.len();
                                    playing = true;
                                }
                            }
                            _ => {}
                        }
                        publish_all(client.clone(), track_idx, playing).await;
                        let (title, _, _, _) = tracks[track_idx % tracks.len()];
                        let _ = client.request(&IpcRequest::TriggerOsd {
                            osd: OsdPayload {
                                kind: "media".into(),
                                label: format!("{}: {title}", if playing { "Playing" } else { "Paused" }),
                                value_percent: None,
                                detail: None,
                            },
                        }).await;
                    }
                    Err(err) => {
                        tracing::warn!(?err, "IPC subscription ended");
                        break;
                    }
                    _ => {}
                }
            }
            _ = fft_tick.tick() => {
                if playing {
                    phase += 0.35;
                    let bands: Vec<f32> = (0..8)
                        .map(|b| ((phase + b as f32 * 0.7).sin() * 0.4 + 0.5).clamp(0.1, 0.95))
                        .collect();
                    let _ = client.request(&IpcRequest::PushFftFrame {
                        frame: FftFrame {
                            source_id: "dev.dalynkaa.dalywave".into(),
                            bands,
                        },
                    }).await;
                }
            }
            _ = tokio::signal::ctrl_c() => {
                let _ = client.request(&IpcRequest::UnregisterExtension {
                    extension_id: "dev.dalynkaa.dalywave".into(),
                }).await;
                break;
            }
        }
    }

    Ok(())
}
