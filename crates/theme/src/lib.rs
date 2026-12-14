//! Swiss Precision design tokens, dynamic accent derivation, wallpaper palette extraction, and WCAG contrast utilities.

pub mod wallpaper;
pub use wallpaper::{WallpaperPalette, extract_wallpaper_palette, generate_bundled_wallpapers};

use daly_config::{AppearanceConfig, EffectsConfig, ThemeMode, VisualProfile};
use serde::{Deserialize, Serialize};

/// Linear-friendly RGBA color (`0.0..=1.0` channels).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ColorRgba {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl ColorRgba {
    pub const fn new(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self { r, g, b, a }
    }

    pub const fn from_rgb8(r: u8, g: u8, b: u8) -> Self {
        Self {
            r: r as f32 / 255.0,
            g: g as f32 / 255.0,
            b: b as f32 / 255.0,
            a: 1.0,
        }
    }

    pub const fn with_alpha(self, a: f32) -> Self {
        Self {
            a: a.clamp(0.0, 1.0),
            ..self
        }
    }

    /// Parse `#RRGGBB` or `#RRGGBBAA` strings.
    pub fn from_hex(hex: &str) -> Option<Self> {
        let trimmed = hex.trim().trim_start_matches('#');
        if trimmed.len() != 6 && trimmed.len() != 8 {
            return None;
        }
        let r = u8::from_str_radix(&trimmed[0..2], 16).ok()?;
        let g = u8::from_str_radix(&trimmed[2..4], 16).ok()?;
        let b = u8::from_str_radix(&trimmed[4..6], 16).ok()?;
        let a = if trimmed.len() == 8 {
            u8::from_str_radix(&trimmed[6..8], 16).ok()? as f32 / 255.0
        } else {
            1.0
        };
        Some(Self {
            r: r as f32 / 255.0,
            g: g as f32 / 255.0,
            b: b as f32 / 255.0,
            a,
        })
    }

    pub fn to_hex_rgb(self) -> String {
        let r = (self.r.clamp(0.0, 1.0) * 255.0).round() as u8;
        let g = (self.g.clamp(0.0, 1.0) * 255.0).round() as u8;
        let b = (self.b.clamp(0.0, 1.0) * 255.0).round() as u8;
        format!("#{r:02X}{g:02X}{b:02X}")
    }

    /// Relative sRGB luminance per WCAG 2.1.
    pub fn relative_luminance(self) -> f32 {
        fn linearize(c: f32) -> f32 {
            if c <= 0.03928 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        }
        0.2126 * linearize(self.r) + 0.7152 * linearize(self.g) + 0.0722 * linearize(self.b)
    }

    /// Contrast ratio against another opaque color (`1.0..=21.0`).
    pub fn contrast_ratio(self, other: Self) -> f32 {
        let l1 = self.relative_luminance();
        let l2 = other.relative_luminance();
        let (hi, lo) = if l1 > l2 { (l1, l2) } else { (l2, l1) };
        (hi + 0.05) / (lo + 0.05)
    }

    /// Linearly blend toward another color.
    pub fn mix(self, target: Self, t: f32) -> Self {
        let t = t.clamp(0.0, 1.0);
        Self {
            r: self.r + (target.r - self.r) * t,
            g: self.g + (target.g - self.g) * t,
            b: self.b + (target.b - self.b) * t,
            a: self.a + (target.a - self.a) * t,
        }
    }
}

#[cfg(feature = "gpui")]
impl From<ColorRgba> for gpui::Hsla {
    fn from(c: ColorRgba) -> Self {
        gpui::Rgba {
            r: c.r,
            g: c.g,
            b: c.b,
            a: c.a,
        }
        .into()
    }
}

/// Curated accent preset entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AccentPreset {
    pub name: &'static str,
    pub hex: &'static str,
}

pub const ACCENT_PRESETS: &[AccentPreset] = &[
    AccentPreset {
        name: "Violet",
        hex: "#A78BFA",
    },
    AccentPreset {
        name: "Ice",
        hex: "#60A5FA",
    },
    AccentPreset {
        name: "Sage",
        hex: "#34D399",
    },
    AccentPreset {
        name: "Amber",
        hex: "#F59E0B",
    },
    AccentPreset {
        name: "Rose",
        hex: "#FB7185",
    },
    AccentPreset {
        name: "Monochrome",
        hex: "#E4E6EC",
    },
];

/// Background surface tokens.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BackgroundTokens {
    pub canvas: ColorRgba,
    pub surface: ColorRgba,
    pub elevated: ColorRgba,
    pub subtle: ColorRgba,
}

/// Hairline border tokens.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct BorderTokens {
    pub subtle: ColorRgba,
    pub default: ColorRgba,
    pub strong: ColorRgba,
}

/// Text color tokens.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TextTokens {
    pub primary: ColorRgba,
    pub secondary: ColorRgba,
    pub muted: ColorRgba,
}

/// Derived accent palette tokens.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct AccentTokens {
    pub default: ColorRgba,
    pub hover: ColorRgba,
    pub subtle: ColorRgba,
    pub border: ColorRgba,
    pub on_accent: ColorRgba,
}

/// Semantic status colors.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct StatusTokens {
    pub success: ColorRgba,
    pub warning: ColorRgba,
    pub danger: ColorRgba,
    pub info: ColorRgba,
}

/// Typography sizing scale (px).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TypographyTokens {
    pub xs: f32,
    pub sm: f32,
    pub base: f32,
    pub md: f32,
    pub lg: f32,
    pub xl: f32,
}

/// 4px-based spacing scale (px).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SpacingTokens {
    pub xxs: f32,
    pub xs: f32,
    pub sm: f32,
    pub md: f32,
    pub lg: f32,
    pub xl: f32,
    pub xxl: f32,
}

/// Corner radius ladder (px).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct RadiusTokens {
    pub none: f32,
    pub xs: f32,
    pub sm: f32,
    pub md: f32,
    pub lg: f32,
}

/// Full centralized theme token structure shared by every DalyShell UI component.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ThemeTokens {
    pub mode: ThemeMode,
    pub profile: VisualProfile,
    pub font_ui: String,
    pub font_mono: String,
    pub surface_opacity: f32,
    pub shadows_enabled: bool,
    pub bg: BackgroundTokens,
    pub border: BorderTokens,
    pub text: TextTokens,
    pub accent: AccentTokens,
    pub status: StatusTokens,
    pub typography: TypographyTokens,
    pub spacing: SpacingTokens,
    pub radii: RadiusTokens,
}

impl ThemeTokens {
    /// Minimal Dark (default) theme tokens.
    pub fn minimal_dark() -> Self {
        let accent = ColorRgba::from_rgb8(0xA7, 0x8B, 0xFA);
        Self {
            mode: ThemeMode::Dark,
            profile: VisualProfile::Balanced,
            font_ui: "Inter".to_string(),
            font_mono: "JetBrains Mono".to_string(),
            surface_opacity: 0.86,
            shadows_enabled: true,
            bg: BackgroundTokens {
                canvas: ColorRgba::from_rgb8(0x0D, 0x0E, 0x12),
                surface: ColorRgba::from_rgb8(0x15, 0x17, 0x1E),
                elevated: ColorRgba::from_rgb8(0x1D, 0x20, 0x2A),
                subtle: ColorRgba::from_rgb8(0x10, 0x12, 0x18),
            },
            border: BorderTokens {
                subtle: ColorRgba::new(1.0, 1.0, 1.0, 0.06),
                default: ColorRgba::new(1.0, 1.0, 1.0, 0.095),
                strong: ColorRgba::new(1.0, 1.0, 1.0, 0.16),
            },
            text: TextTokens {
                primary: ColorRgba::from_rgb8(0xF2, 0xF3, 0xF5),
                secondary: ColorRgba::from_rgb8(0x98, 0x9D, 0xA8),
                muted: ColorRgba::from_rgb8(0x63, 0x68, 0x75),
            },
            accent: derive_accent_tokens(accent, ThemeMode::Dark),
            status: StatusTokens {
                success: ColorRgba::from_rgb8(0x34, 0xD3, 0x99),
                warning: ColorRgba::from_rgb8(0xFB, 0xBF, 0x24),
                danger: ColorRgba::from_rgb8(0xF8, 0x71, 0x71),
                info: ColorRgba::from_rgb8(0x60, 0xA5, 0xFA),
            },
            typography: TypographyTokens {
                xs: 11.0,
                sm: 12.0,
                base: 13.0,
                md: 15.0,
                lg: 18.0,
                xl: 24.0,
            },
            spacing: SpacingTokens {
                xxs: 2.0,
                xs: 4.0,
                sm: 8.0,
                md: 12.0,
                lg: 16.0,
                xl: 20.0,
                xxl: 24.0,
            },
            radii: RadiusTokens {
                none: 0.0,
                xs: 4.0,
                sm: 6.0,
                md: 10.0,
                lg: 14.0,
            },
        }
    }

    /// Built-in Minimal Light theme tokens.
    pub fn minimal_light() -> Self {
        let accent = ColorRgba::from_rgb8(0x7C, 0x5C, 0xFA);
        Self {
            mode: ThemeMode::Light,
            profile: VisualProfile::Balanced,
            font_ui: "Inter".to_string(),
            font_mono: "JetBrains Mono".to_string(),
            surface_opacity: 0.88,
            shadows_enabled: true,
            bg: BackgroundTokens {
                canvas: ColorRgba::from_rgb8(0xF3, 0xF4, 0xF7),
                surface: ColorRgba::from_rgb8(0xFF, 0xFF, 0xFF),
                elevated: ColorRgba::from_rgb8(0xF6, 0xF7, 0xFA),
                subtle: ColorRgba::from_rgb8(0xEA, 0xEC, 0xEF),
            },
            border: BorderTokens {
                subtle: ColorRgba::from_rgb8(0x0F, 0x17, 0x2A).with_alpha(0.065),
                default: ColorRgba::from_rgb8(0x0F, 0x17, 0x2A).with_alpha(0.11),
                strong: ColorRgba::from_rgb8(0x0F, 0x17, 0x2A).with_alpha(0.18),
            },
            text: TextTokens {
                primary: ColorRgba::from_rgb8(0x11, 0x13, 0x18),
                secondary: ColorRgba::from_rgb8(0x5A, 0x60, 0x70),
                muted: ColorRgba::from_rgb8(0x8C, 0x93, 0xA3),
            },
            accent: derive_accent_tokens(accent, ThemeMode::Light),
            status: StatusTokens {
                success: ColorRgba::from_rgb8(0x05, 0x96, 0x69),
                warning: ColorRgba::from_rgb8(0xD9, 0x77, 0x06),
                danger: ColorRgba::from_rgb8(0xDC, 0x26, 0x26),
                info: ColorRgba::from_rgb8(0x25, 0x63, 0xEB),
            },
            ..Self::minimal_dark()
        }
    }

    /// Construct live tokens from `AppearanceConfig` and `EffectsConfig`.
    pub fn from_config(appearance: &AppearanceConfig, effects: &EffectsConfig) -> Self {
        let mut tokens = match appearance.theme_mode {
            ThemeMode::Dark => Self::minimal_dark(),
            ThemeMode::Light => Self::minimal_light(),
        };
        if let Some(accent) = ColorRgba::from_hex(&appearance.accent) {
            tokens = tokens.with_accent(accent);
        }
        tokens.profile = appearance.visual_profile;
        tokens.font_ui = appearance.font_ui.clone();
        tokens.font_mono = appearance.font_mono.clone();
        tokens.surface_opacity = match appearance.visual_profile {
            VisualProfile::Minimal => 1.0,
            _ => effects.surface_opacity.clamp(0.45, 1.0),
        };
        tokens.shadows_enabled =
            appearance.visual_profile != VisualProfile::Minimal && effects.shadows_enabled;

        let scale = appearance.corner_radius_scale.clamp(0.0, 1.8);
        tokens.radii = RadiusTokens {
            none: 0.0,
            xs: 4.0 * scale,
            sm: 6.0 * scale,
            md: 10.0 * scale,
            lg: 14.0 * scale,
        };
        tokens
    }

    /// Override the accent color and recompute hover/subtle/border/on_accent tokens.
    pub fn with_accent(mut self, accent: ColorRgba) -> Self {
        self.accent = derive_accent_tokens(accent, self.mode);
        self
    }

    /// Canvas color modulated by the active surface opacity (for Soft Glass Wayland layers).
    pub fn glass_canvas(&self) -> ColorRgba {
        self.bg.canvas.with_alpha(self.surface_opacity)
    }

    /// Surface color modulated by the active surface opacity.
    pub fn glass_surface(&self) -> ColorRgba {
        self.bg
            .surface
            .with_alpha((self.surface_opacity - 0.03).max(0.62))
    }

    /// Subtle sidebar background separating navigation from main canvas cleanly.
    pub fn sidebar_bg(&self) -> ColorRgba {
        match self.mode {
            ThemeMode::Dark => ColorRgba::from_rgb8(0x11, 0x13, 0x19),
            ThemeMode::Light => ColorRgba::from_rgb8(0xEC, 0xEE, 0xF3),
        }
    }

    /// Gentle hover surface fill without harsh borders.
    pub fn hover_bg(&self) -> ColorRgba {
        match self.mode {
            ThemeMode::Dark => ColorRgba::new(1.0, 1.0, 1.0, 0.055),
            ThemeMode::Light => ColorRgba::new(0.0, 0.0, 0.0, 0.045),
        }
    }

    #[cfg(feature = "gpui")]
    pub fn shadow_sm(&self) -> Vec<gpui::BoxShadow> {
        if !self.shadows_enabled || self.profile == VisualProfile::Minimal {
            return Vec::new();
        }
        let alpha = match self.mode {
            ThemeMode::Dark => 0.28,
            ThemeMode::Light => 0.07,
        };
        vec![gpui::BoxShadow {
            color: ColorRgba::new(0.0, 0.0, 0.0, alpha).into(),
            offset: gpui::point(gpui::px(0.0), gpui::px(2.0)),
            blur_radius: gpui::px(6.0),
            spread_radius: gpui::px(0.0),
            inset: false,
        }]
    }

    #[cfg(feature = "gpui")]
    pub fn shadow_md(&self) -> Vec<gpui::BoxShadow> {
        if !self.shadows_enabled || self.profile == VisualProfile::Minimal {
            return Vec::new();
        }
        let alpha = match self.mode {
            ThemeMode::Dark => 0.36,
            ThemeMode::Light => 0.11,
        };
        vec![
            gpui::BoxShadow {
                color: ColorRgba::new(0.0, 0.0, 0.0, alpha).into(),
                offset: gpui::point(gpui::px(0.0), gpui::px(8.0)),
                blur_radius: gpui::px(22.0),
                spread_radius: gpui::px(-2.0),
                inset: false,
            },
            gpui::BoxShadow {
                color: ColorRgba::new(0.0, 0.0, 0.0, alpha * 0.45).into(),
                offset: gpui::point(gpui::px(0.0), gpui::px(1.0)),
                blur_radius: gpui::px(3.0),
                spread_radius: gpui::px(0.0),
                inset: false,
            },
        ]
    }

    #[cfg(feature = "gpui")]
    pub fn shadow_lg(&self) -> Vec<gpui::BoxShadow> {
        if !self.shadows_enabled || self.profile == VisualProfile::Minimal {
            return Vec::new();
        }
        let alpha = match self.mode {
            ThemeMode::Dark => 0.48,
            ThemeMode::Light => 0.16,
        };
        vec![
            gpui::BoxShadow {
                color: ColorRgba::new(0.0, 0.0, 0.0, alpha).into(),
                offset: gpui::point(gpui::px(0.0), gpui::px(18.0)),
                blur_radius: gpui::px(48.0),
                spread_radius: gpui::px(-6.0),
                inset: false,
            },
            gpui::BoxShadow {
                color: ColorRgba::new(0.0, 0.0, 0.0, alpha * 0.4).into(),
                offset: gpui::point(gpui::px(0.0), gpui::px(2.0)),
                blur_radius: gpui::px(6.0),
                spread_radius: gpui::px(0.0),
                inset: false,
            },
        ]
    }
}

fn derive_accent_tokens(accent: ColorRgba, mode: ThemeMode) -> AccentTokens {
    let hover = match mode {
        ThemeMode::Dark => accent.mix(ColorRgba::from_rgb8(0xFF, 0xFF, 0xFF), 0.14),
        ThemeMode::Light => accent.mix(ColorRgba::from_rgb8(0x00, 0x00, 0x00), 0.12),
    };
    let dark_fg = ColorRgba::from_rgb8(0x10, 0x11, 0x14);
    let light_fg = ColorRgba::from_rgb8(0xFF, 0xFF, 0xFF);
    let on_accent = if accent.contrast_ratio(dark_fg) >= accent.contrast_ratio(light_fg) {
        dark_fg
    } else {
        light_fg
    };
    AccentTokens {
        default: accent,
        hover,
        subtle: accent.with_alpha(match mode {
            ThemeMode::Dark => 0.16,
            ThemeMode::Light => 0.12,
        }),
        border: accent.with_alpha(0.42),
        on_accent,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dark_and_light_meet_wcag_aa_contrast() {
        let dark = ThemeTokens::minimal_dark();
        assert!(dark.text.primary.contrast_ratio(dark.bg.canvas) >= 12.0);
        assert!(dark.text.secondary.contrast_ratio(dark.bg.canvas) >= 4.5);

        let light = ThemeTokens::minimal_light();
        assert!(light.text.primary.contrast_ratio(light.bg.canvas) >= 12.0);
        assert!(light.text.secondary.contrast_ratio(light.bg.canvas) >= 4.5);
    }

    #[test]
    fn dynamic_accent_selects_accessible_foreground() {
        let bright = ColorRgba::from_hex("#E4E6EC").unwrap();
        let dark = ThemeTokens::minimal_dark().with_accent(bright);
        assert!(dark.accent.on_accent.contrast_ratio(bright) >= 7.0);

        let deep = ColorRgba::from_hex("#2563EB").unwrap();
        let light = ThemeTokens::minimal_light().with_accent(deep);
        assert!(light.accent.on_accent.contrast_ratio(deep) >= 4.5);
    }

    #[test]
    fn minimal_profile_forces_opaque_surfaces() {
        let appearance = AppearanceConfig {
            visual_profile: VisualProfile::Minimal,
            ..Default::default()
        };
        let effects = EffectsConfig::default();
        let tokens = ThemeTokens::from_config(&appearance, &effects);
        assert_eq!(tokens.surface_opacity, 1.0);
        assert!(!tokens.shadows_enabled);
    }
}
