//! Graphics profile configuration, bundled WGSL shader validation via `naga`,
//! and custom `wgpu` pipeline seam for GPUI (`gpui_renderer_wgpu`).

use daly_config::{EffectsConfig, VisualProfile};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use thiserror::Error;

/// Shader validation & registry errors.
#[derive(Debug, Error)]
pub enum RendererError {
    #[error("WGSL parse error in '{name}': {detail}")]
    WgslParse { name: String, detail: String },
    #[error("WGSL validation error in '{name}': {detail}")]
    WgslValidation { name: String, detail: String },
    #[error("shader '{0}' not found in registry")]
    UnknownShader(String),
}

/// Runtime capabilities probed from the graphics backend & compositor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RendererCapabilities {
    pub backend_name: String,
    pub native_wgpu_pass_supported: bool,
    pub compositor_blur_supported: bool,
    pub vsync_preferred: bool,
}

impl RendererCapabilities {
    pub fn current_platform() -> Self {
        #[cfg(target_os = "linux")]
        {
            Self {
                backend_name: "wgpu-vulkan (gpui_renderer_wgpu)".to_string(),
                native_wgpu_pass_supported: false, // Enabled in Phase 4 patch hook
                compositor_blur_supported: true,
                vsync_preferred: true,
            }
        }
        #[cfg(target_os = "macos")]
        {
            Self {
                backend_name: "Metal (gpui_platform_macos)".to_string(),
                native_wgpu_pass_supported: false,
                compositor_blur_supported: false,
                vsync_preferred: true,
            }
        }
        #[cfg(not(any(target_os = "linux", target_os = "macos")))]
        {
            Self {
                backend_name: "Generic".to_string(),
                native_wgpu_pass_supported: false,
                compositor_blur_supported: false,
                vsync_preferred: true,
            }
        }
    }
}

/// High-level rendering effect descriptors evaluated against the active `VisualProfile`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum EffectDescriptor {
    CompositorBlur { radius: u32, passes: u32 },
    SubtleGrain,
    SoftGradient,
    BloomGlow,
}

/// Uniform block shared with custom fragment passes.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ShaderUniforms {
    pub resolution: [f32; 2],
    pub time_secs: f32,
    pub intensity: f32,
    pub accent_rgba: [f32; 4],
}

/// A validated WGSL shader program in `ShaderRegistry`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShaderProgram {
    pub id: String,
    pub label: String,
    pub description: String,
    pub source: &'static str,
}

/// Trait seam for Phase 4's `gpui_renderer_wgpu` `PrimitiveBatch::Surfaces` render-pass hook.
pub trait CustomRenderPipeline: Send + Sync {
    fn id(&self) -> &str;
    fn is_enabled(&self, profile: VisualProfile, effects: &EffectsConfig) -> bool;
}

/// Central catalog of DalyShell's built-in WGSL shaders with static `naga` validation.
#[derive(Debug, Clone)]
pub struct ShaderRegistry {
    shaders: BTreeMap<String, ShaderProgram>,
}

impl Default for ShaderRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl ShaderRegistry {
    pub fn new() -> Self {
        let mut shaders = BTreeMap::new();
        shaders.insert(
            "subtle_grain".to_string(),
            ShaderProgram {
                id: "subtle_grain".into(),
                label: "Subtle Film Grain".into(),
                description: "Low-amplitude procedural noise to prevent banding on Soft Glass"
                    .into(),
                source: include_str!("../../../assets/shaders/subtle_grain.wgsl"),
            },
        );
        shaders.insert(
            "soft_gradient".to_string(),
            ShaderProgram {
                id: "soft_gradient".into(),
                label: "Ambient Radial Gradient".into(),
                description: "Restrained accent radial wash for Expressive surfaces".into(),
                source: include_str!("../../../assets/shaders/soft_gradient.wgsl"),
            },
        );
        shaders.insert(
            "bloom_glow".to_string(),
            ShaderProgram {
                id: "bloom_glow".into(),
                label: "Focused Edge Bloom".into(),
                description: "Soft Gaussian halo for Expressive OSD/Launcher highlights".into(),
                source: include_str!("../../../assets/shaders/bloom_glow.wgsl"),
            },
        );
        Self { shaders }
    }

    pub fn list(&self) -> Vec<&ShaderProgram> {
        self.shaders.values().collect()
    }

    pub fn get(&self, id: &str) -> Option<&ShaderProgram> {
        self.shaders.get(id)
    }

    /// Parse and validate a WGSL shader module using `naga`.
    pub fn validate_shader(&self, id: &str) -> Result<(), RendererError> {
        let prog = self
            .shaders
            .get(id)
            .ok_or_else(|| RendererError::UnknownShader(id.to_string()))?;
        validate_wgsl(&prog.id, prog.source)
    }

    /// Validate all bundled WGSL shaders.
    pub fn validate_all(&self) -> Result<(), RendererError> {
        for id in self.shaders.keys() {
            self.validate_shader(id)?;
        }
        Ok(())
    }

    /// Resolve active effect stack for the current visual profile and settings.
    pub fn active_effects(
        profile: VisualProfile,
        effects: &EffectsConfig,
    ) -> Vec<EffectDescriptor> {
        if profile == VisualProfile::Minimal {
            return Vec::new();
        }
        let mut active = Vec::new();
        if effects.blur_enabled {
            active.push(EffectDescriptor::CompositorBlur {
                radius: effects.blur_radius,
                passes: effects.blur_passes,
            });
        }
        if effects.grain_enabled {
            active.push(EffectDescriptor::SubtleGrain);
        }
        if profile == VisualProfile::Expressive {
            if effects.active_shader == "soft_gradient" {
                active.push(EffectDescriptor::SoftGradient);
            }
            if effects.bloom_enabled {
                active.push(EffectDescriptor::BloomGlow);
            }
        }
        active
    }
}

/// Validate raw WGSL source via `naga`.
pub fn validate_wgsl(name: &str, source: &str) -> Result<(), RendererError> {
    let module = naga::front::wgsl::parse_str(source).map_err(|err| RendererError::WgslParse {
        name: name.to_string(),
        detail: err.emit_to_string(source),
    })?;
    let mut validator = naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::empty(),
    );
    validator
        .validate(&module)
        .map_err(|err| RendererError::WgslValidation {
            name: name.to_string(),
            detail: format!("{err:?}"),
        })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_bundled_wgsl_shaders_are_valid() {
        let registry = ShaderRegistry::new();
        assert_eq!(registry.list().len(), 3);
        registry
            .validate_all()
            .expect("WGSL shaders must validate cleanly");
    }

    #[test]
    fn minimal_profile_disables_all_extra_effects() {
        let effects = EffectsConfig {
            grain_enabled: true,
            bloom_enabled: true,
            ..Default::default()
        };
        let active = ShaderRegistry::active_effects(VisualProfile::Minimal, &effects);
        assert!(active.is_empty());
    }
}
