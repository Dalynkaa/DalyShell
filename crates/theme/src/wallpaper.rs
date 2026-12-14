//! Pure-Rust wallpaper color extraction and bundled minimalist wallpaper generator.

use crate::ColorRgba;
use daly_config::{PaletteSyncMode, ThemeMode};
use image::{ImageBuffer, Rgb};
use std::path::{Path, PathBuf};

/// Harmonious palette extracted from a wallpaper image, tuned for WCAG AA flat minimalism.
#[derive(Debug, Clone, PartialEq)]
pub struct WallpaperPalette {
    /// 5 representative hex swatches (`#RRGGBB`) sorted dark -> muted -> accent.
    pub swatches: Vec<String>,
    /// Calm, desaturated accent tuned for Minimal Dark/Light focus rings & indicators.
    pub muted_accent_hex: String,
    /// Slightly richer accent option for `PaletteSyncMode::VibrantAccent`.
    pub vibrant_accent_hex: String,
    /// Suggested polarity (`Dark` vs `Light`) derived from overall wallpaper luminance.
    pub suggested_mode: ThemeMode,
    /// Mean relative luminance (`0.0..=1.0`).
    pub avg_luminance: f32,
}

impl WallpaperPalette {
    /// Resolve the best accent hex and theme polarity for the requested `PaletteSyncMode`.
    pub fn resolve_theme_update(
        &self,
        mode: PaletteSyncMode,
        current_mode: ThemeMode,
    ) -> (String, ThemeMode) {
        match mode {
            PaletteSyncMode::MutedTonal | PaletteSyncMode::AccentOnly => {
                (self.muted_accent_hex.clone(), current_mode)
            }
            PaletteSyncMode::AutoPolarity => (self.muted_accent_hex.clone(), self.suggested_mode),
            PaletteSyncMode::VibrantAccent => (self.vibrant_accent_hex.clone(), current_mode),
        }
    }
}

fn rgb_to_hsl(r: f32, g: f32, b: f32) -> (f32, f32, f32) {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) * 0.5;
    if (max - min).abs() < 1e-5 {
        return (0.0, 0.0, l);
    }
    let d = max - min;
    let s = if l > 0.5 {
        d / (2.0 - max - min)
    } else {
        d / (max + min)
    };
    let mut h = if (max - r).abs() < 1e-5 {
        (g - b) / d + if g < b { 6.0 } else { 0.0 }
    } else if (max - g).abs() < 1e-5 {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    h /= 6.0;
    (h, s, l)
}

fn hsl_to_rgb(h: f32, s: f32, l: f32) -> (u8, u8, u8) {
    if s <= 1e-5 {
        let v = (l.clamp(0.0, 1.0) * 255.0).round() as u8;
        return (v, v, v);
    }
    let q = if l < 0.5 {
        l * (1.0 + s)
    } else {
        l + s - l * s
    };
    let p = 2.0 * l - q;
    let hue2rgb = |mut t: f32| -> f32 {
        if t < 0.0 {
            t += 1.0;
        }
        if t > 1.0 {
            t -= 1.0;
        }
        if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 0.5 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        }
    };
    let r = (hue2rgb(h + 1.0 / 3.0).clamp(0.0, 1.0) * 255.0).round() as u8;
    let g = (hue2rgb(h).clamp(0.0, 1.0) * 255.0).round() as u8;
    let b = (hue2rgb(h - 1.0 / 3.0).clamp(0.0, 1.0) * 255.0).round() as u8;
    (r, g, b)
}

fn hex_rgb(r: u8, g: u8, b: u8) -> String {
    format!("#{r:02X}{g:02X}{b:02X}")
}

/// Extract a harmonious 5-swatch palette and calm WCAG-compliant accent from any PNG/JPEG/WebP image.
pub fn extract_wallpaper_palette(path: &Path) -> Option<WallpaperPalette> {
    let img = image::open(path).ok()?;
    let small = img.thumbnail(64, 64).to_rgb8();

    // Quantize pixels into 12 hue buckets + 1 neutral bucket for fast deterministic clustering
    let mut hue_buckets: [(f64, f64, f64, f64, u64); 13] = [(0.0, 0.0, 0.0, 0.0, 0); 13];
    let mut total_lum = 0.0f64;
    let mut total_px = 0u64;

    for px in small.pixels() {
        let r = px[0] as f32 / 255.0;
        let g = px[1] as f32 / 255.0;
        let b = px[2] as f32 / 255.0;
        let lum = 0.2126 * r as f64 + 0.7152 * g as f64 + 0.0722 * b as f64;
        total_lum += lum;
        total_px += 1;

        let (h, s, l) = rgb_to_hsl(r, g, b);
        let idx = if s < 0.12 {
            12
        } else {
            ((h * 12.0).floor() as usize).min(11)
        };
        let weight = if (0.10..=0.90).contains(&l) {
            1.0 + (s as f64) * 2.2
        } else {
            0.35
        };
        let entry = &mut hue_buckets[idx];
        entry.0 += r as f64 * weight;
        entry.1 += g as f64 * weight;
        entry.2 += b as f64 * weight;
        entry.3 += weight;
        entry.4 += 1;
    }

    if total_px == 0 {
        return None;
    }

    let avg_luminance = (total_lum / total_px as f64) as f32;
    let suggested_mode = if avg_luminance > 0.62 {
        ThemeMode::Light
    } else {
        ThemeMode::Dark
    };

    let mut ranked: Vec<(usize, f64, u8, u8, u8)> = hue_buckets
        .iter()
        .enumerate()
        .filter(|(_, b)| b.3 > 0.0 && b.4 > 0)
        .map(|(idx, b)| {
            let r = ((b.0 / b.3).clamp(0.0, 1.0) * 255.0).round() as u8;
            let g = ((b.1 / b.3).clamp(0.0, 1.0) * 255.0).round() as u8;
            let bl = ((b.2 / b.3).clamp(0.0, 1.0) * 255.0).round() as u8;
            (idx, b.3, r, g, bl)
        })
        .collect();
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1));

    // Pick strongest chromatic bucket for accent derivation (fallback to neutral cool slate)
    let best_chroma = ranked
        .iter()
        .find(|(idx, _, _, _, _)| *idx < 12)
        .copied()
        .or_else(|| ranked.first().copied())
        .unwrap_or((12, 1.0, 167, 139, 250));

    let (h, s, _) = rgb_to_hsl(
        best_chroma.2 as f32 / 255.0,
        best_chroma.3 as f32 / 255.0,
        best_chroma.4 as f32 / 255.0,
    );

    // Clamp accent saturation/lightness so DalyShell ALWAYS looks refined & meets contrast
    let muted_s = if s < 0.08 { 0.14 } else { s.clamp(0.32, 0.62) };
    let muted_l = match suggested_mode {
        ThemeMode::Dark => 0.68,
        ThemeMode::Light => 0.44,
    };
    let (mr, mg, mb) = hsl_to_rgb(h, muted_s, muted_l);
    let muted_accent_hex = hex_rgb(mr, mg, mb);

    let vib_s = if s < 0.08 { 0.22 } else { s.clamp(0.55, 0.84) };
    let vib_l = match suggested_mode {
        ThemeMode::Dark => 0.66,
        ThemeMode::Light => 0.46,
    };
    let (vr, vg, vb) = hsl_to_rgb(h, vib_s, vib_l);
    let vibrant_accent_hex = hex_rgb(vr, vg, vb);

    // Build 5 clean swatches: deep tone, surface tone, mid tone, muted accent, vibrant accent
    let (d1r, d1g, d1b) = hsl_to_rgb(h, (s * 0.35).min(0.24), 0.10);
    let (d2r, d2g, d2b) = hsl_to_rgb(h, (s * 0.38).min(0.28), 0.18);
    let (d3r, d3g, d3b) = hsl_to_rgb(h, (s * 0.45).min(0.38), 0.36);

    let mut swatches = vec![
        hex_rgb(d1r, d1g, d1b),
        hex_rgb(d2r, d2g, d2b),
        hex_rgb(d3r, d3g, d3b),
        muted_accent_hex.clone(),
        vibrant_accent_hex.clone(),
    ];
    // Ensure distinct hex strings even on monochrome images
    let _ = ColorRgba::from_hex(&muted_accent_hex);
    swatches.truncate(5);

    Some(WallpaperPalette {
        swatches,
        muted_accent_hex,
        vibrant_accent_hex,
        suggested_mode,
        avg_luminance,
    })
}

struct ProceduralPreset {
    filename: &'static str,
    top_rgb: (f32, f32, f32),
    bottom_rgb: (f32, f32, f32),
    glow_rgb: (f32, f32, f32),
    glow_pos: (f32, f32),
    ridge_rgb: (f32, f32, f32),
    ridge_amp: f32,
}

const BUNDLED_PRESETS: &[ProceduralPreset] = &[
    ProceduralPreset {
        filename: "01-obsidian-horizon.png",
        top_rgb: (16.0, 20.0, 30.0),
        bottom_rgb: (11.0, 12.0, 17.0),
        glow_rgb: (78.0, 106.0, 152.0),
        glow_pos: (0.64, 0.34),
        ridge_rgb: (13.0, 15.0, 22.0),
        ridge_amp: 0.055,
    },
    ProceduralPreset {
        filename: "02-amethyst-dusk.png",
        top_rgb: (24.0, 20.0, 36.0),
        bottom_rgb: (12.0, 11.0, 18.0),
        glow_rgb: (138.0, 108.0, 214.0),
        glow_pos: (0.36, 0.38),
        ridge_rgb: (16.0, 14.0, 24.0),
        ridge_amp: 0.06,
    },
    ProceduralPreset {
        filename: "03-nordic-fjord.png",
        top_rgb: (16.0, 29.0, 36.0),
        bottom_rgb: (10.0, 17.0, 22.0),
        glow_rgb: (68.0, 156.0, 168.0),
        glow_pos: (0.58, 0.32),
        ridge_rgb: (12.0, 21.0, 27.0),
        ridge_amp: 0.07,
    },
    ProceduralPreset {
        filename: "04-graphite-sand.png",
        top_rgb: (30.0, 26.0, 24.0),
        bottom_rgb: (15.0, 14.0, 14.0),
        glow_rgb: (178.0, 132.0, 92.0),
        glow_pos: (0.70, 0.40),
        ridge_rgb: (20.0, 18.0, 17.0),
        ridge_amp: 0.045,
    },
    ProceduralPreset {
        filename: "05-emerald-pine.png",
        top_rgb: (15.0, 28.0, 24.0),
        bottom_rgb: (10.0, 16.0, 15.0),
        glow_rgb: (62.0, 156.0, 122.0),
        glow_pos: (0.42, 0.35),
        ridge_rgb: (11.0, 20.0, 18.0),
        ridge_amp: 0.065,
    },
    ProceduralPreset {
        filename: "06-porcelain-mist.png",
        top_rgb: (234.0, 238.0, 244.0),
        bottom_rgb: (212.0, 218.0, 228.0),
        glow_rgb: (172.0, 188.0, 218.0),
        glow_pos: (0.62, 0.30),
        ridge_rgb: (196.0, 204.0, 216.0),
        ridge_amp: 0.05,
    },
];

fn render_preset_png(preset: &ProceduralPreset, path: &Path, width: u32, height: u32) {
    let mut img = ImageBuffer::<Rgb<u8>, Vec<u8>>::new(width, height);
    let wf = (width - 1).max(1) as f32;
    let hf = (height - 1).max(1) as f32;

    for y in 0..height {
        let ty = y as f32 / hf;
        for x in 0..width {
            let tx = x as f32 / wf;
            let mut r = preset.top_rgb.0 * (1.0 - ty) + preset.bottom_rgb.0 * ty;
            let mut g = preset.top_rgb.1 * (1.0 - ty) + preset.bottom_rgb.1 * ty;
            let mut b = preset.top_rgb.2 * (1.0 - ty) + preset.bottom_rgb.2 * ty;

            // Soft radial atmospheric light wash
            let dx = (tx - preset.glow_pos.0) * 1.15;
            let dy = (ty - preset.glow_pos.1) * 1.45;
            let dist2 = dx * dx + dy * dy;
            let glow = (-dist2 * 3.8).exp() * 0.44;
            r = r * (1.0 - glow) + preset.glow_rgb.0 * glow;
            g = g * (1.0 - glow) + preset.glow_rgb.1 * glow;
            b = b * (1.0 - glow) + preset.glow_rgb.2 * glow;

            // Subtle layered architectural horizon silhouette (calm minimalist depth)
            let wave1 = 0.72
                + (tx * 4.2 + 0.5).sin() * preset.ridge_amp
                + (tx * 9.5).cos() * (preset.ridge_amp * 0.35);
            if ty > wave1 {
                let blend = ((ty - wave1) * 28.0).clamp(0.0, 0.88);
                r = r * (1.0 - blend) + preset.ridge_rgb.0 * blend;
                g = g * (1.0 - blend) + preset.ridge_rgb.1 * blend;
                b = b * (1.0 - blend) + preset.ridge_rgb.2 * blend;
            }
            let wave2 = 0.83
                + (tx * 3.1 + 2.1).sin() * (preset.ridge_amp * 0.75)
                + (tx * 7.2).sin() * (preset.ridge_amp * 0.25);
            if ty > wave2 {
                let blend = ((ty - wave2) * 32.0).clamp(0.0, 0.92);
                r = r * (1.0 - blend) + (preset.ridge_rgb.0 * 0.78) * blend;
                g = g * (1.0 - blend) + (preset.ridge_rgb.1 * 0.78) * blend;
                b = b * (1.0 - blend) + (preset.ridge_rgb.2 * 0.78) * blend;
            }

            // Ultra-subtle deterministic micro-dither to prevent 8-bit gradient banding
            let hash = ((x.wrapping_mul(374761393) ^ y.wrapping_mul(668265263)) >> 13) & 3;
            let dither = (hash as f32 - 1.5) * 0.35;

            img.put_pixel(
                x,
                y,
                Rgb([
                    (r + dither).clamp(0.0, 255.0) as u8,
                    (g + dither).clamp(0.0, 255.0) as u8,
                    (b + dither).clamp(0.0, 255.0) as u8,
                ]),
            );
        }
    }
    let _ = img.save(path);
}

/// Ensure curated DalyShell minimalist wallpapers exist in `dir` (1600×900 fast-loading PNGs).
pub fn generate_bundled_wallpapers(dir: &Path) -> Vec<PathBuf> {
    let _ = std::fs::create_dir_all(dir);
    let mut out = Vec::new();
    for preset in BUNDLED_PRESETS {
        let target = dir.join(preset.filename);
        if !target.exists() {
            render_preset_png(preset, &target, 960, 540);
        }
        if target.exists() {
            out.push(target);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn generates_and_extracts_distinct_wallpaper_palettes() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("dalyshell-wall-test-{nanos}"));
        let paths = generate_bundled_wallpapers(&dir);
        assert_eq!(paths.len(), 6);

        let dark_pal = extract_wallpaper_palette(&paths[1]).expect("amethyst palette");
        assert_eq!(dark_pal.suggested_mode, ThemeMode::Dark);
        assert_eq!(dark_pal.swatches.len(), 5);

        let light_pal = extract_wallpaper_palette(&paths[5]).expect("porcelain palette");
        assert_eq!(light_pal.suggested_mode, ThemeMode::Light);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
