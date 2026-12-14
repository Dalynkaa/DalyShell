//! Open Extension Protocol v1 models, permissions, and demand-gated registry
//! for first-party (e.g. DalyWave) and third-party external applications.

use daly_config::{ExtensionsConfig, VisualProfile};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use thiserror::Error;

/// Errors produced by `ExtensionRegistry`.
#[derive(Debug, Error)]
pub enum ExtensionError {
    #[error("extension '{0}' is disabled by user policy")]
    DisabledByPolicy(String),
    #[error("extension '{0}' is not registered")]
    NotRegistered(String),
    #[error("extension '{0}' lacks capability {1:?}")]
    MissingCapability(String, ExtensionCapability),
}

/// Capabilities an external application can declare in its manifest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum ExtensionCapability {
    BarModule,
    LauncherProvider,
    MediaExtended,
    ControlCard,
    ActionAndOsd,
}

/// Elevated or resource-sensitive permissions requested by an extension.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum ExtensionPermission {
    DynamicAccent,
    FftStream,
    Notifications,
    LaunchCommands,
}

/// Handshake metadata sent by an external process on connection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtensionManifest {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub capabilities: Vec<ExtensionCapability>,
    #[serde(default)]
    pub requested_permissions: Vec<ExtensionPermission>,
    #[serde(default)]
    pub launcher_prefix: Option<String>,
}

/// Bar slot where a module prefers to appear.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum BarSlot {
    Left,
    Center,
    #[default]
    Right,
}

/// Declarative widget payload rendered natively by `DalyBar` using Swiss Precision tokens.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum BarWidgetContent {
    Text {
        text: String,
        #[serde(default)]
        icon: Option<String>,
        #[serde(default)]
        muted: bool,
    },
    Metric {
        label: String,
        value: String,
        #[serde(default)]
        unit: Option<String>,
    },
    Progress {
        label: String,
        ratio: f32,
        #[serde(default)]
        detail: Option<String>,
    },
    MediaPill {
        title: String,
        artist: String,
        playing: bool,
        progress: f32,
        #[serde(default)]
        bars: Vec<f32>,
    },
}

/// A bar module published by a connected extension.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BarWidgetDescriptor {
    pub extension_id: String,
    pub module_id: String,
    pub slot: BarSlot,
    pub priority: i32,
    pub content: BarWidgetContent,
    #[serde(default)]
    pub click_action_id: Option<String>,
}

/// Search item returned by a `LauncherProvider` extension.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LauncherItem {
    pub extension_id: String,
    pub item_id: String,
    pub title: String,
    pub subtitle: String,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub badge: Option<String>,
    #[serde(default)]
    pub score: i32,
    #[serde(default)]
    pub preview: Option<LauncherPreview>,
}

/// Optional right-pane preview metadata in `DalyLauncher`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LauncherPreview {
    pub heading: String,
    pub body: String,
    #[serde(default)]
    pub metadata: Vec<(String, String)>,
}

/// Playback status for extended media integration (`DalyWave`, MPRIS bridges).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum PlaybackStatus {
    Playing,
    Paused,
    #[default]
    Stopped,
}

/// Rich media state shared with `DalyBar`, `DalyControl`, `DalyOSD`, and `DalyTheme`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MediaExtendedState {
    pub source_id: String,
    pub source_name: String,
    pub title: String,
    pub artist: String,
    #[serde(default)]
    pub album: Option<String>,
    pub status: PlaybackStatus,
    pub position_secs: f64,
    pub duration_secs: f64,
    #[serde(default)]
    pub lyric_line: Option<String>,
    #[serde(default)]
    pub queue_next: Vec<String>,
    #[serde(default)]
    pub suggested_accent_hex: Option<String>,
    #[serde(default)]
    pub art_path: Option<String>,
}

/// Audio spectrum frame for demand-gated visualizers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FftFrame {
    pub source_id: String,
    pub bands: Vec<f32>,
}

/// Compact declarative action/control inside a `DalyControl` extension card.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ControlElement {
    KeyValue {
        label: String,
        value: String,
    },
    ActionButton {
        action_id: String,
        label: String,
        #[serde(default)]
        active: bool,
    },
    ProgressBar {
        label: String,
        ratio: f32,
    },
}

/// Declarative card displayed inside `DalyControl`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ControlCardDescriptor {
    pub extension_id: String,
    pub card_id: String,
    pub title: String,
    #[serde(default)]
    pub subtitle: Option<String>,
    pub elements: Vec<ControlElement>,
}

/// Summary of an extension visible in `DalySettings -> Extensions` and IPC state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegisteredExtensionInfo {
    pub manifest: ExtensionManifest,
    pub connected: bool,
    pub fft_stream_allowed: bool,
    pub dynamic_accent_allowed: bool,
}

/// Tracks connected external extensions, published widgets, and demand-gated stream flags.
#[derive(Debug, Default)]
pub struct ExtensionRegistry {
    manifests: BTreeMap<String, ExtensionManifest>,
    bar_widgets: BTreeMap<(String, String), BarWidgetDescriptor>,
    control_cards: BTreeMap<(String, String), ControlCardDescriptor>,
    media_states: BTreeMap<String, MediaExtendedState>,
    latest_fft: BTreeMap<String, FftFrame>,
    visible_consumers: HashSet<String>,
}

impl ExtensionRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Register an external extension after checking user policy.
    pub fn register(
        &mut self,
        manifest: ExtensionManifest,
        config: &ExtensionsConfig,
    ) -> Result<(), ExtensionError> {
        if let Some(policy) = config.policies.get(&manifest.id)
            && !policy.enabled
        {
            return Err(ExtensionError::DisabledByPolicy(manifest.id));
        }
        self.manifests.insert(manifest.id.clone(), manifest);
        Ok(())
    }

    /// Unregister an extension and drop all widgets/cards/media published by it.
    pub fn unregister(&mut self, extension_id: &str) {
        self.manifests.remove(extension_id);
        self.bar_widgets.retain(|(ext, _), _| ext != extension_id);
        self.control_cards.retain(|(ext, _), _| ext != extension_id);
        self.media_states.remove(extension_id);
        self.latest_fft.remove(extension_id);
    }

    pub fn publish_bar_widget(
        &mut self,
        widget: BarWidgetDescriptor,
    ) -> Result<(), ExtensionError> {
        let manifest = self
            .manifests
            .get(&widget.extension_id)
            .ok_or_else(|| ExtensionError::NotRegistered(widget.extension_id.clone()))?;
        if !manifest
            .capabilities
            .contains(&ExtensionCapability::BarModule)
        {
            return Err(ExtensionError::MissingCapability(
                widget.extension_id,
                ExtensionCapability::BarModule,
            ));
        }
        self.bar_widgets.insert(
            (widget.extension_id.clone(), widget.module_id.clone()),
            widget,
        );
        Ok(())
    }

    pub fn publish_control_card(
        &mut self,
        card: ControlCardDescriptor,
    ) -> Result<(), ExtensionError> {
        let manifest = self
            .manifests
            .get(&card.extension_id)
            .ok_or_else(|| ExtensionError::NotRegistered(card.extension_id.clone()))?;
        if !manifest
            .capabilities
            .contains(&ExtensionCapability::ControlCard)
        {
            return Err(ExtensionError::MissingCapability(
                card.extension_id,
                ExtensionCapability::ControlCard,
            ));
        }
        self.control_cards
            .insert((card.extension_id.clone(), card.card_id.clone()), card);
        Ok(())
    }

    pub fn publish_media(&mut self, media: MediaExtendedState) -> Result<(), ExtensionError> {
        let manifest = self
            .manifests
            .get(&media.source_id)
            .ok_or_else(|| ExtensionError::NotRegistered(media.source_id.clone()))?;
        if !manifest
            .capabilities
            .contains(&ExtensionCapability::MediaExtended)
        {
            return Err(ExtensionError::MissingCapability(
                media.source_id,
                ExtensionCapability::MediaExtended,
            ));
        }
        self.media_states.insert(media.source_id.clone(), media);
        Ok(())
    }

    pub fn push_fft(&mut self, mut frame: FftFrame) -> Result<(), ExtensionError> {
        if !self.manifests.contains_key(&frame.source_id) {
            return Err(ExtensionError::NotRegistered(frame.source_id));
        }
        for band in &mut frame.bands {
            *band = band.clamp(0.0, 1.0);
        }
        self.latest_fft.insert(frame.source_id.clone(), frame);
        Ok(())
    }

    /// Track whether a consuming surface (`bar`, `control`) is currently visible.
    pub fn set_consumer_visible(&mut self, surface: impl Into<String>, visible: bool) {
        let surface = surface.into();
        if visible {
            self.visible_consumers.insert(surface);
        } else {
            self.visible_consumers.remove(&surface);
        }
    }

    /// Demand-gating predicate: FFT frames are only requested when a consumer is visible,
    /// the visual profile is not `Minimal`, and policy permits `FftStream`.
    pub fn should_stream_fft(
        &self,
        extension_id: &str,
        profile: VisualProfile,
        config: &ExtensionsConfig,
        pause_when_hidden: bool,
    ) -> bool {
        if profile == VisualProfile::Minimal {
            return false;
        }
        if pause_when_hidden && self.visible_consumers.is_empty() {
            return false;
        }
        let Some(manifest) = self.manifests.get(extension_id) else {
            return false;
        };
        if !manifest
            .requested_permissions
            .contains(&ExtensionPermission::FftStream)
        {
            return false;
        }
        config
            .policies
            .get(extension_id)
            .map(|p| p.enabled && p.allow_fft_stream)
            .unwrap_or(true)
    }

    pub fn dynamic_accent_allowed(&self, extension_id: &str, config: &ExtensionsConfig) -> bool {
        let Some(manifest) = self.manifests.get(extension_id) else {
            return false;
        };
        if !manifest
            .requested_permissions
            .contains(&ExtensionPermission::DynamicAccent)
        {
            return false;
        }
        config
            .policies
            .get(extension_id)
            .map(|p| p.enabled && p.allow_dynamic_accent)
            .unwrap_or(false)
    }

    pub fn bar_widgets(&self) -> Vec<BarWidgetDescriptor> {
        let mut widgets: Vec<_> = self.bar_widgets.values().cloned().collect();
        widgets.sort_by_key(|w| (w.priority, w.extension_id.clone(), w.module_id.clone()));
        widgets
    }

    pub fn control_cards(&self) -> Vec<ControlCardDescriptor> {
        self.control_cards.values().cloned().collect()
    }

    pub fn primary_media(&self) -> Option<MediaExtendedState> {
        self.media_states
            .values()
            .find(|m| m.status == PlaybackStatus::Playing)
            .cloned()
            .or_else(|| self.media_states.values().next().cloned())
    }

    pub fn latest_fft_for(&self, source_id: &str) -> Option<&FftFrame> {
        self.latest_fft.get(source_id)
    }

    pub fn launcher_providers(&self) -> Vec<&ExtensionManifest> {
        self.manifests
            .values()
            .filter(|m| {
                m.capabilities
                    .contains(&ExtensionCapability::LauncherProvider)
            })
            .collect()
    }

    pub fn list_registered(&self, config: &ExtensionsConfig) -> Vec<RegisteredExtensionInfo> {
        self.manifests
            .values()
            .map(|manifest| {
                let policy = config.policies.get(&manifest.id);
                RegisteredExtensionInfo {
                    manifest: manifest.clone(),
                    connected: true,
                    fft_stream_allowed: policy.map(|p| p.allow_fft_stream).unwrap_or(true),
                    dynamic_accent_allowed: policy.map(|p| p.allow_dynamic_accent).unwrap_or(false),
                }
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use daly_config::ExtensionPolicy;

    fn dalywave_manifest() -> ExtensionManifest {
        ExtensionManifest {
            id: "dev.dalynkaa.dalywave".into(),
            name: "DalyWave".into(),
            version: "0.1.0".into(),
            description: "Audio & music player".into(),
            capabilities: vec![
                ExtensionCapability::BarModule,
                ExtensionCapability::LauncherProvider,
                ExtensionCapability::MediaExtended,
                ExtensionCapability::ControlCard,
            ],
            requested_permissions: vec![
                ExtensionPermission::DynamicAccent,
                ExtensionPermission::FftStream,
            ],
            launcher_prefix: Some("wave".into()),
        }
    }

    #[test]
    fn registration_and_unregister_cleans_widgets() {
        let mut reg = ExtensionRegistry::new();
        let cfg = ExtensionsConfig::default();
        reg.register(dalywave_manifest(), &cfg).unwrap();

        reg.publish_bar_widget(BarWidgetDescriptor {
            extension_id: "dev.dalynkaa.dalywave".into(),
            module_id: "now-playing".into(),
            slot: BarSlot::Center,
            priority: 10,
            content: BarWidgetContent::MediaPill {
                title: "Midnight".into(),
                artist: "Daly".into(),
                playing: true,
                progress: 0.4,
                bars: vec![0.2, 0.7, 0.5],
            },
            click_action_id: Some("toggle".into()),
        })
        .unwrap();

        assert_eq!(reg.bar_widgets().len(), 1);
        reg.unregister("dev.dalynkaa.dalywave");
        assert!(reg.bar_widgets().is_empty());
    }

    #[test]
    fn demand_gated_fft_respects_visibility_and_minimal_profile() {
        let mut reg = ExtensionRegistry::new();
        let cfg = ExtensionsConfig::default();
        reg.register(dalywave_manifest(), &cfg).unwrap();

        assert!(!reg.should_stream_fft(
            "dev.dalynkaa.dalywave",
            VisualProfile::Balanced,
            &cfg,
            true
        ));
        reg.set_consumer_visible("bar", true);
        assert!(reg.should_stream_fft(
            "dev.dalynkaa.dalywave",
            VisualProfile::Balanced,
            &cfg,
            true
        ));
        assert!(!reg.should_stream_fft(
            "dev.dalynkaa.dalywave",
            VisualProfile::Minimal,
            &cfg,
            true
        ));
    }

    #[test]
    fn disabled_policy_rejects_registration() {
        let mut reg = ExtensionRegistry::new();
        let mut cfg = ExtensionsConfig::default();
        cfg.policies.insert(
            "dev.dalynkaa.dalywave".into(),
            ExtensionPolicy {
                enabled: false,
                ..Default::default()
            },
        );
        let err = reg.register(dalywave_manifest(), &cfg).unwrap_err();
        assert!(matches!(err, ExtensionError::DisabledByPolicy(_)));
    }
}
