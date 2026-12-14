//! High-craft Swiss Precision GPUI widget library shared across every DalyShell app.

pub mod bar_view;
pub mod icons;
pub mod ipc_bridge;

use daly_theme::{ColorRgba, ThemeTokens};
use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, App, Bounds, BoxShadow, ClickEvent, DispatchPhase, Div, ElementId, FontWeight,
    Global, Hsla, InteractiveElement, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, ParentElement, Pixels, RenderOnce, SharedString, StatefulInteractiveElement,
    Styled, Window, canvas, div, point, px,
};
use icons::{Icon, IconName};
use std::rc::Rc;

/// Global theme state stored on `gpui::App`.
#[derive(Clone)]
pub struct DalyThemeGlobal(pub ThemeTokens);

impl Global for DalyThemeGlobal {}

/// Active slider drag session captured on `MouseDown` so dragging stays continuous
/// even if the pointer moves outside the slider track or if compositor gaps move the window.
#[derive(Clone, Debug)]
pub struct SliderDragSession {
    pub id: SharedString,
    pub bounds: Bounds<Pixels>,
    pub last_value: f32,
}

#[derive(Clone, Default)]
struct ActiveSliderDrag(Option<SliderDragSession>);

impl Global for ActiveSliderDrag {}

/// Returns true while the user is actively dragging any DalyShell slider.
pub fn is_slider_dragging(cx: &App) -> bool {
    cx.try_global::<ActiveSliderDrag>()
        .and_then(|g| g.0.as_ref())
        .is_some()
}

/// Read the active slider drag session if it matches `id`.
pub fn active_slider_session(cx: &App, id: &str) -> Option<SliderDragSession> {
    cx.try_global::<ActiveSliderDrag>()
        .and_then(|g| g.0.clone())
        .filter(|s| s.id.as_ref() == id)
}

/// Begin or update the global slider drag capture session.
pub fn set_slider_drag_session(cx: &mut App, session: SliderDragSession) {
    cx.set_global(ActiveSliderDrag(Some(session)));
}

/// Release the active slider drag session if it matches `id`.
pub fn clear_slider_drag_session(cx: &mut App, id: &str) {
    let matches = cx
        .try_global::<ActiveSliderDrag>()
        .and_then(|g| g.0.as_ref())
        .is_some_and(|s| s.id.as_ref() == id);
    if matches {
        cx.set_global(ActiveSliderDrag(None));
    }
}

/// Compute a clamped `[0.0, 1.0]` ratio from pointer X relative to slider track bounds.
pub fn slider_ratio_from_x(x: Pixels, bounds: Bounds<Pixels>) -> f32 {
    let w = f32::from(bounds.size.width).max(1.0);
    let rel = f32::from(x - bounds.left());
    (rel / w).clamp(0.0, 1.0)
}

/// Returns true when the active Linux Wayland compositor does not natively round XDG windows
/// (e.g. standard Sway in Docker preview), so DalyShell apps draw crisp GPU-rounded corners
/// and rounded focus borders directly. On Hyprland and macOS this returns false.
pub fn needs_client_window_rounding() -> bool {
    cfg!(target_os = "linux") && std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_none()
}

/// Rounded focus border color for desktop app windows when client-side rounding is active.
pub fn app_window_border_color(is_active: bool, t: &ThemeTokens) -> ColorRgba {
    if is_active {
        t.accent.default.with_alpha(0.76)
    } else if t.mode == daly_config::ThemeMode::Dark {
        ColorRgba::new(1.0, 1.0, 1.0, 0.08)
    } else {
        ColorRgba::new(0.0, 0.0, 0.0, 0.10)
    }
}

/// Read the active `ThemeTokens` from GPUI `App`.
pub fn theme(cx: &App) -> ThemeTokens {
    cx.try_global::<DalyThemeGlobal>()
        .map(|g| g.0.clone())
        .unwrap_or_else(ThemeTokens::minimal_dark)
}

fn resolve_installed_font(requested: &str, fallbacks: &[&str], installed: &[String]) -> String {
    if installed.is_empty() {
        return requested.to_string();
    }
    if let Some(exact) = installed.iter().find(|f| f.eq_ignore_ascii_case(requested)) {
        return exact.clone();
    }
    for fb in fallbacks {
        if let Some(found) = installed.iter().find(|f| f.eq_ignore_ascii_case(fb)) {
            return found.clone();
        }
    }
    installed[0].clone()
}

/// Update the active `ThemeTokens` globally, safely resolving installed fonts so GPUI never panics.
pub fn set_theme(cx: &mut App, mut tokens: ThemeTokens) {
    let installed = cx.text_system().all_font_names();
    tokens.font_ui = resolve_installed_font(
        &tokens.font_ui,
        &[
            "Inter",
            "SF Pro Text",
            "SF Pro",
            "Noto Sans",
            "Cantarell",
            "DejaVu Sans",
            "Liberation Sans",
            "Arial",
        ],
        &installed,
    );
    tokens.font_mono = resolve_installed_font(
        &tokens.font_mono,
        &[
            "JetBrains Mono",
            "SF Mono",
            "DejaVu Sans Mono",
            "Liberation Mono",
            "Inter",
        ],
        &installed,
    );
    cx.set_global(DalyThemeGlobal(tokens));
}

pub fn hsla(c: ColorRgba) -> Hsla {
    c.into()
}

/// Safe top padding reserving space for macOS native window traffic lights when transparent titlebars are used.
pub const fn window_top_inset() -> f32 {
    if cfg!(target_os = "macos") {
        36.0
    } else {
        16.0
    }
}

/// Safe top inset for floating LayerShell overlays (`0.0` on Linux Wayland, `28.0` on macOS preview windows).
pub const fn overlay_top_inset() -> f32 {
    if cfg!(target_os = "macos") { 28.0 } else { 0.0 }
}

/// Flat matte overlay surface color respecting `ThemeTokens.surface_opacity`.
pub fn flat_surface_bg_themed(t: &ThemeTokens) -> ColorRgba {
    let is_dark = t.mode == daly_config::ThemeMode::Dark;
    let alpha = t.surface_opacity.clamp(0.55, 1.0);
    if is_dark {
        ColorRgba::from_rgb8(19, 20, 25).with_alpha(alpha)
    } else {
        ColorRgba::from_rgb8(248, 249, 251).with_alpha(alpha.max(0.75))
    }
}

/// Flat matte ambient drop shadow honoring `ThemeTokens.shadows_enabled`.
pub fn flat_ambient_shadow_themed(t: &ThemeTokens) -> Vec<BoxShadow> {
    if !t.shadows_enabled {
        return Vec::new();
    }
    flat_ambient_shadow(t.mode == daly_config::ThemeMode::Dark)
}

/// Razor-thin subtle outer hairline ONLY for floating overlay shells so dark cards stay crisp
/// over dark wallpapers or terminals without inner border spam (Linear / Raycast / Sequoia rule).
pub fn flat_overlay_hairline(is_dark: bool) -> ColorRgba {
    if is_dark {
        ColorRgba::new(1.0, 1.0, 1.0, 0.08)
    } else {
        ColorRgba::new(0.0, 0.0, 0.0, 0.085)
    }
}

/// Theme-aware floating overlay outer hairline.
pub fn flat_overlay_hairline_themed(t: &ThemeTokens) -> ColorRgba {
    flat_overlay_hairline(t.mode == daly_config::ThemeMode::Dark)
}

/// Clean human-readable wallpaper display title (strips numeric sorting prefixes like `01-`
/// and formats in clean Title Case, e.g. `01-obsidian-horizon.png` -> `Obsidian Horizon`).
pub fn format_wallpaper_title(path: &std::path::Path) -> String {
    let raw = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Wallpaper");
    let cleaned = raw.replace(['-', '_'], " ");
    let trimmed = cleaned.trim();
    // Strip leading numeric ordering prefix like "01 " or "12 " if followed by alphabetic words.
    let without_prefix = trimmed
        .split_once(' ')
        .filter(|(first, rest)| {
            !first.is_empty()
                && first.chars().all(|c| c.is_ascii_digit())
                && !rest.trim().is_empty()
        })
        .map(|(_, rest)| rest.trim())
        .unwrap_or(trimmed);
    without_prefix
        .split_whitespace()
        .map(|word| {
            let mut chars = word.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Flat matte overlay surface color (zero 3D gradients, zero hard borders).
pub fn flat_surface_bg(is_dark: bool) -> ColorRgba {
    if is_dark {
        ColorRgba::from_rgb8(19, 20, 25).with_alpha(0.95)
    } else {
        ColorRgba::from_rgb8(248, 249, 251).with_alpha(0.96)
    }
}

/// Slightly lifted flat tonal surface for headers or active panels (replaces divider lines).
pub fn flat_header_bg(is_dark: bool) -> ColorRgba {
    if is_dark {
        ColorRgba::from_rgb8(24, 26, 33).with_alpha(0.96)
    } else {
        ColorRgba::from_rgb8(255, 255, 255).with_alpha(0.97)
    }
}

/// Quiet recessed flat tonal surface for footers or secondary strips.
pub fn flat_footer_bg(is_dark: bool) -> ColorRgba {
    if is_dark {
        ColorRgba::from_rgb8(15, 16, 21).with_alpha(0.96)
    } else {
        ColorRgba::from_rgb8(239, 241, 245).with_alpha(0.97)
    }
}

/// Flat matte interactive pill fill (zero gradients, zero bevels).
pub fn flat_pill_bg(is_dark: bool, active: bool) -> ColorRgba {
    if is_dark {
        if active {
            ColorRgba::from_rgb8(236, 238, 244)
        } else {
            ColorRgba::from_rgb8(24, 26, 33).with_alpha(0.92)
        }
    } else if active {
        ColorRgba::from_rgb8(20, 22, 29)
    } else {
        ColorRgba::from_rgb8(236, 238, 244).with_alpha(0.94)
    }
}

/// Flat matte ambient drop shadow for floating overlays (zero inset bevels or specular rims).
pub fn flat_ambient_shadow(is_dark: bool) -> Vec<BoxShadow> {
    if is_dark {
        vec![
            BoxShadow {
                color: hsla(ColorRgba::new(0.0, 0.0, 0.0, 0.24)),
                offset: point(px(0.0), px(2.0)),
                blur_radius: px(8.0),
                spread_radius: px(0.0),
                inset: false,
            },
            BoxShadow {
                color: hsla(ColorRgba::new(0.0, 0.0, 0.0, 0.42)),
                offset: point(px(0.0), px(12.0)),
                blur_radius: px(28.0),
                spread_radius: px(-6.0),
                inset: false,
            },
        ]
    } else {
        vec![BoxShadow {
            color: hsla(ColorRgba::new(0.0, 0.0, 0.0, 0.11)),
            offset: point(px(0.0), px(8.0)),
            blur_radius: px(22.0),
            spread_radius: px(-4.0),
            inset: false,
        }]
    }
}

/// Flat subtle drop shadow for compact floating pills.
pub fn flat_pill_shadow(is_dark: bool) -> Vec<BoxShadow> {
    vec![BoxShadow {
        color: hsla(ColorRgba::new(
            0.0,
            0.0,
            0.0,
            if is_dark { 0.28 } else { 0.08 },
        )),
        offset: point(px(0.0), px(3.0)),
        blur_radius: px(10.0),
        spread_radius: px(-2.0),
        inset: false,
    }]
}

/// Surface elevation variant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SurfaceLevel {
    Canvas,
    Surface,
    Elevated,
    Subtle,
}

/// Styled flat matte structural container (zero border spam per docs/DESIGN_SYSTEM.md).
pub fn surface_box(t: &ThemeTokens, level: SurfaceLevel, translucent: bool) -> Div {
    let is_dark = t.mode == daly_config::ThemeMode::Dark;
    let bg = match (level, translucent) {
        (SurfaceLevel::Canvas, true) => flat_footer_bg(is_dark),
        (SurfaceLevel::Canvas, false) => t.bg.canvas,
        (SurfaceLevel::Surface, true) => flat_surface_bg(is_dark),
        (SurfaceLevel::Surface, false) => {
            if is_dark {
                ColorRgba::new(1.0, 1.0, 1.0, 0.036)
            } else {
                ColorRgba::new(0.0, 0.0, 0.0, 0.032)
            }
        }
        (SurfaceLevel::Elevated, _) => flat_header_bg(is_dark),
        (SurfaceLevel::Subtle, _) => flat_footer_bg(is_dark),
    };
    div()
        .bg(hsla(bg))
        .text_color(hsla(t.text.primary))
        .font_family(t.font_ui.clone())
}

/// `1px` hairline divider.
#[derive(IntoElement)]
pub struct Divider {
    vertical: bool,
    inset_x: f32,
}

impl Divider {
    pub fn horizontal() -> Self {
        Self {
            vertical: false,
            inset_x: 0.0,
        }
    }

    pub fn vertical() -> Self {
        Self {
            vertical: true,
            inset_x: 0.0,
        }
    }

    pub fn inset(mut self, inset_x: f32) -> Self {
        self.inset_x = inset_x;
        self
    }
}

impl RenderOnce for Divider {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = theme(cx);
        if self.vertical {
            div().w(px(1.0)).h_full().bg(hsla(t.border.subtle))
        } else {
            div()
                .w_full()
                .when(self.inset_x > 0.0, |d| d.px(px(self.inset_x)))
                .child(div().h(px(1.0)).w_full().bg(hsla(t.border.subtle)))
        }
    }
}

/// Uppercase micro-label used for section headers (`11px`).
#[derive(IntoElement)]
pub struct SectionHeader {
    label: SharedString,
}

impl SectionHeader {
    pub fn new(label: impl Into<SharedString>) -> Self {
        Self {
            label: label.into(),
        }
    }
}

impl RenderOnce for SectionHeader {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = theme(cx);
        div()
            .text_size(px(11.5))
            .font_weight(FontWeight::MEDIUM)
            .text_color(hsla(t.text.muted))
            .child(self.label)
    }
}

/// Inset macOS/Linear-style settings card that groups rows cleanly with subtle internal dividers.
#[derive(IntoElement)]
pub struct SettingsGroup {
    title: Option<SharedString>,
    children: Vec<AnyElement>,
}

impl SettingsGroup {
    pub fn new(title: Option<impl Into<SharedString>>) -> Self {
        Self {
            title: title.map(Into::into),
            children: Vec::new(),
        }
    }

    pub fn titled(title: impl Into<SharedString>) -> Self {
        Self::new(Some(title))
    }

    pub fn untitled() -> Self {
        Self {
            title: None,
            children: Vec::new(),
        }
    }

    pub fn row(mut self, child: impl IntoElement) -> Self {
        self.children.push(child.into_any_element());
        self
    }

    pub fn rows(mut self, items: impl IntoIterator<Item = AnyElement>) -> Self {
        self.children.extend(items);
        self
    }
}

impl RenderOnce for SettingsGroup {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = theme(cx);
        let is_dark = t.mode == daly_config::ThemeMode::Dark;
        let group_bg = if is_dark {
            ColorRgba::from_rgb8(22, 24, 31)
        } else {
            ColorRgba::from_rgb8(255, 255, 255)
        };
        let group_border = if is_dark {
            ColorRgba::new(1.0, 1.0, 1.0, 0.062)
        } else {
            ColorRgba::new(0.0, 0.0, 0.0, 0.075)
        };
        let row_hairline = if is_dark {
            ColorRgba::new(1.0, 1.0, 1.0, 0.045)
        } else {
            ColorRgba::new(0.0, 0.0, 0.0, 0.055)
        };

        let mut interleaved = Vec::with_capacity(self.children.len() * 2);
        for (idx, child) in self.children.into_iter().enumerate() {
            if idx > 0 {
                interleaved.push(
                    div()
                        .mx(px(16.0))
                        .h(px(1.0))
                        .bg(hsla(row_hairline))
                        .into_any_element(),
                );
            }
            interleaved.push(child);
        }

        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .when_some(self.title, |d, title| {
                d.child(div().px(px(4.0)).child(SectionHeader::new(title)))
            })
            .child(
                div()
                    .w_full()
                    .rounded(px(12.0))
                    .bg(hsla(group_bg))
                    .border_1()
                    .border_color(hsla(group_border))
                    .py(px(4.0))
                    .flex()
                    .flex_col()
                    .children(interleaved),
            )
    }
}

/// Flat monochrome keyboard shortcut cap (`Kbd`).
#[derive(IntoElement)]
pub struct Kbd {
    label: SharedString,
}

impl Kbd {
    pub fn new(label: impl Into<SharedString>) -> Self {
        Self {
            label: label.into(),
        }
    }
}

impl RenderOnce for Kbd {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = theme(cx);
        let is_dark = t.mode == daly_config::ThemeMode::Dark;
        let bg = if is_dark {
            ColorRgba::from_rgb8(28, 31, 40)
        } else {
            ColorRgba::from_rgb8(241, 243, 247)
        };
        let rim = if is_dark {
            ColorRgba::new(1.0, 1.0, 1.0, 0.095)
        } else {
            ColorRgba::new(0.0, 0.0, 0.0, 0.11)
        };
        div()
            .h(px(21.0))
            .min_w(px(21.0))
            .px(px(6.5))
            .rounded(px(5.0))
            .bg(hsla(bg))
            .border_1()
            .border_color(hsla(rim))
            .flex()
            .items_center()
            .justify_center()
            .font_family(t.font_mono.clone())
            .text_size(px(10.5))
            .font_weight(FontWeight::MEDIUM)
            .text_color(hsla(t.text.primary.with_alpha(0.88)))
            .child(self.label)
    }
}

/// Semantic flat pill badge (zero borders).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BadgeTone {
    Neutral,
    Accent,
    Success,
    Warning,
    Danger,
}

#[derive(IntoElement)]
pub struct Badge {
    label: SharedString,
    tone: BadgeTone,
}

impl Badge {
    pub fn new(label: impl Into<SharedString>, tone: BadgeTone) -> Self {
        Self {
            label: label.into(),
            tone,
        }
    }
}

impl RenderOnce for Badge {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = theme(cx);
        let is_dark = t.mode == daly_config::ThemeMode::Dark;
        let (bg, fg) = match self.tone {
            BadgeTone::Neutral => (
                if is_dark {
                    ColorRgba::new(1.0, 1.0, 1.0, 0.065)
                } else {
                    ColorRgba::new(0.0, 0.0, 0.0, 0.055)
                },
                t.text.secondary,
            ),
            BadgeTone::Accent => (
                if is_dark {
                    ColorRgba::new(1.0, 1.0, 1.0, 0.12)
                } else {
                    ColorRgba::new(0.0, 0.0, 0.0, 0.09)
                },
                t.text.primary,
            ),
            BadgeTone::Success => (t.status.success.with_alpha(0.14), t.status.success),
            BadgeTone::Warning => (t.status.warning.with_alpha(0.14), t.status.warning),
            BadgeTone::Danger => (t.status.danger.with_alpha(0.14), t.status.danger),
        };
        div()
            .px(px(7.0))
            .py(px(2.5))
            .rounded(px(t.radii.xs))
            .bg(hsla(bg))
            .text_size(px(11.0))
            .font_weight(FontWeight::MEDIUM)
            .text_color(hsla(fg))
            .child(self.label)
    }
}

/// Crisp status indicator dot.
#[derive(IntoElement)]
pub struct StatusDot {
    color: ColorRgba,
    size_px: f32,
}

impl StatusDot {
    pub fn new(color: ColorRgba) -> Self {
        Self {
            color,
            size_px: 7.0,
        }
    }
}

impl RenderOnce for StatusDot {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        div()
            .w(px(self.size_px))
            .h(px(self.size_px))
            .rounded_full()
            .bg(hsla(self.color))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonVariant {
    Primary,
    Secondary,
    Ghost,
    Danger,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonSize {
    Sm,
    Md,
}

type ClickHandler = Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

/// Tactile button with optional icon.
#[derive(IntoElement)]
pub struct Button {
    id: ElementId,
    label: SharedString,
    icon: Option<IconName>,
    variant: ButtonVariant,
    size: ButtonSize,
    active: bool,
    on_click: Option<ClickHandler>,
}

impl Button {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            icon: None,
            variant: ButtonVariant::Secondary,
            size: ButtonSize::Md,
            active: false,
            on_click: None,
        }
    }

    pub fn icon(mut self, icon: IconName) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn variant(mut self, variant: ButtonVariant) -> Self {
        self.variant = variant;
        self
    }

    pub fn size(mut self, size: ButtonSize) -> Self {
        self.size = size;
        self
    }

    pub fn active(mut self, active: bool) -> Self {
        self.active = active;
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for Button {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = theme(cx);
        let is_dark = t.mode == daly_config::ThemeMode::Dark;
        let (bg, hover_bg, fg, rim) = match self.variant {
            ButtonVariant::Primary => {
                if is_dark {
                    (
                        ColorRgba::from_rgb8(240, 242, 247),
                        ColorRgba::from_rgb8(255, 255, 255),
                        ColorRgba::from_rgb8(16, 18, 24),
                        None,
                    )
                } else {
                    (
                        ColorRgba::from_rgb8(20, 22, 28),
                        ColorRgba::from_rgb8(36, 39, 48),
                        ColorRgba::from_rgb8(248, 250, 254),
                        None,
                    )
                }
            }
            ButtonVariant::Secondary => {
                let border = if is_dark {
                    Some(ColorRgba::new(1.0, 1.0, 1.0, if self.active { 0.14 } else { 0.085 }))
                } else {
                    Some(ColorRgba::new(0.0, 0.0, 0.0, if self.active { 0.15 } else { 0.095 }))
                };
                if self.active {
                    (
                        if is_dark {
                            ColorRgba::from_rgb8(38, 42, 54)
                        } else {
                            ColorRgba::from_rgb8(228, 232, 240)
                        },
                        if is_dark {
                            ColorRgba::from_rgb8(46, 50, 64)
                        } else {
                            ColorRgba::from_rgb8(220, 225, 235)
                        },
                        t.text.primary,
                        border,
                    )
                } else {
                    (
                        if is_dark {
                            ColorRgba::from_rgb8(28, 31, 40)
                        } else {
                            ColorRgba::from_rgb8(243, 245, 249)
                        },
                        if is_dark {
                            ColorRgba::from_rgb8(36, 40, 52)
                        } else {
                            ColorRgba::from_rgb8(234, 238, 245)
                        },
                        t.text.primary,
                        border,
                    )
                }
            }
            ButtonVariant::Ghost => (
                ColorRgba::new(0.0, 0.0, 0.0, 0.0),
                t.hover_bg(),
                if self.active {
                    t.text.primary
                } else {
                    t.text.secondary
                },
                None,
            ),
            ButtonVariant::Danger => (
                t.status.danger.with_alpha(0.14),
                t.status.danger.with_alpha(0.22),
                t.status.danger,
                Some(t.status.danger.with_alpha(0.22)),
            ),
        };

        let (px_h, px_v, font_sz, icon_sz) = match self.size {
            ButtonSize::Sm => (10.5, 5.0, 12.0, 13.0),
            ButtonSize::Md => (12.5, 6.5, 12.5, 14.0),
        };

        let mut el = div()
            .id(self.id)
            .px(px(px_h))
            .py(px(px_v))
            .rounded(px(7.0))
            .bg(hsla(bg))
            .when_some(rim, |d, r| d.border_1().border_color(hsla(r)))
            .text_size(px(font_sz))
            .font_weight(FontWeight::MEDIUM)
            .text_color(hsla(fg))
            .flex()
            .items_center()
            .justify_center()
            .gap(px(6.0))
            .cursor_pointer()
            .hover(move |s| s.bg(hsla(hover_bg)))
            .when_some(self.icon, |d, ic| {
                d.child(Icon::new(ic).size(icon_sz).color(fg))
            })
            .when(!self.label.is_empty(), |d| d.child(self.label));

        if let Some(handler) = self.on_click {
            el = el.on_click(move |ev, win, cx| handler(ev, win, cx));
        }
        el
    }
}

/// Recessed pill segmented control (`SegmentedControl`).
#[derive(IntoElement)]
pub struct SegmentedControl {
    id_prefix: SharedString,
    items: Vec<(SharedString, bool, ClickHandler)>,
}

impl SegmentedControl {
    pub fn new(id_prefix: impl Into<SharedString>) -> Self {
        Self {
            id_prefix: id_prefix.into(),
            items: Vec::new(),
        }
    }

    pub fn option(
        mut self,
        label: impl Into<SharedString>,
        active: bool,
        on_select: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.items.push((label.into(), active, Rc::new(on_select)));
        self
    }
}

impl RenderOnce for SegmentedControl {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = theme(cx);
        let is_dark = t.mode == daly_config::ThemeMode::Dark;
        let track_bg = if is_dark {
            ColorRgba::from_rgb8(14, 16, 21)
        } else {
            ColorRgba::from_rgb8(236, 239, 245)
        };
        let track_rim = if is_dark {
            ColorRgba::new(1.0, 1.0, 1.0, 0.055)
        } else {
            ColorRgba::new(0.0, 0.0, 0.0, 0.065)
        };
        let active_bg = if is_dark {
            ColorRgba::from_rgb8(36, 40, 52)
        } else {
            ColorRgba::from_rgb8(255, 255, 255)
        };
        let active_rim = if is_dark {
            ColorRgba::new(1.0, 1.0, 1.0, 0.11)
        } else {
            ColorRgba::new(0.0, 0.0, 0.0, 0.10)
        };
        let hover = t.hover_bg();
        let prefix = self.id_prefix;
        div()
            .p(px(3.0))
            .rounded(px(8.0))
            .bg(hsla(track_bg))
            .border_1()
            .border_color(hsla(track_rim))
            .flex()
            .items_center()
            .gap(px(2.0))
            .children(
                self.items
                    .into_iter()
                    .enumerate()
                    .map(|(i, (label, active, handler))| {
                        let id = ElementId::Name(format!("{prefix}-{i}").into());
                        div()
                            .id(id)
                            .px(px(10.0))
                            .py(px(4.5))
                            .rounded(px(6.0))
                            .when(active, |d| {
                                d.bg(hsla(active_bg))
                                    .border_1()
                                    .border_color(hsla(active_rim))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(hsla(t.text.primary))
                            })
                            .when(!active, |d| {
                                d.text_color(hsla(t.text.secondary))
                                    .hover(move |s| s.bg(hsla(hover)))
                            })
                            .text_size(px(12.0))
                            .cursor_pointer()
                            .on_click(move |ev, win, cx| handler(ev, win, cx))
                            .child(label)
                    }),
            )
    }
}

type SliderHandler = Rc<dyn Fn(&f32, &mut Window, &mut App)>;

/// Interactive stepped slider with clickable track, accent fill, elevated thumb, and mono readout.
#[derive(IntoElement)]
pub struct Slider {
    id_prefix: SharedString,
    value: f32,
    min: f32,
    max: f32,
    steps: usize,
    readout: SharedString,
    width_px: f32,
    on_change: Option<SliderHandler>,
}

impl Slider {
    pub fn new(
        id_prefix: impl Into<SharedString>,
        value: f32,
        min: f32,
        max: f32,
        readout: impl Into<SharedString>,
    ) -> Self {
        Self {
            id_prefix: id_prefix.into(),
            value,
            min,
            max,
            steps: 16,
            readout: readout.into(),
            width_px: 136.0,
            on_change: None,
        }
    }

    pub fn width(mut self, width_px: f32) -> Self {
        self.width_px = width_px;
        self
    }

    pub fn steps(mut self, steps: usize) -> Self {
        self.steps = steps.max(2);
        self
    }

    pub fn on_change(mut self, handler: impl Fn(&f32, &mut Window, &mut App) + 'static) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for Slider {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = theme(cx);
        let is_dark = t.mode == daly_config::ThemeMode::Dark;
        let track_bg = if is_dark {
            ColorRgba::new(1.0, 1.0, 1.0, 0.09)
        } else {
            ColorRgba::new(0.0, 0.0, 0.0, 0.085)
        };
        let fill_bg = if is_dark {
            ColorRgba::from_rgb8(232, 234, 240)
        } else {
            ColorRgba::from_rgb8(20, 22, 28)
        };
        let span = (self.max - self.min).max(0.0001);
        let cur_val = self.value;
        let min_val = self.min;
        let steps = self.steps;
        let ratio = ((cur_val - min_val) / span).clamp(0.0, 1.0);
        let track_w = self.width_px;
        let thumb_left = (ratio * (track_w - 12.0)).clamp(0.0, track_w - 12.0);
        let prefix = self.id_prefix;
        let handler = self.on_change;

        let snap_value = move |x: Pixels, bounds: Bounds<Pixels>| -> f32 {
            let raw = slider_ratio_from_x(x, bounds);
            let snapped = (raw * steps as f32).round() / steps as f32;
            min_val + snapped * span
        };

        div()
            .flex()
            .items_center()
            .gap(px(10.0))
            .flex_shrink_0()
            .child(
                div()
                    .relative()
                    .w(px(track_w))
                    .h(px(24.0))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    // Flat borderless track + monochrome fill
                    .child(
                        div()
                            .w_full()
                            .h(px(5.0))
                            .rounded_full()
                            .bg(hsla(track_bg))
                            .overflow_hidden()
                            .child(
                                div()
                                    .h_full()
                                    .w(gpui::relative(ratio))
                                    .rounded_full()
                                    .bg(hsla(fill_bg)),
                            ),
                    )
                    // Flat crisp thumb (zero border, zero shadow)
                    .child(
                        div()
                            .absolute()
                            .left(px(thumb_left))
                            .w(px(12.0))
                            .h(px(12.0))
                            .rounded_full()
                            .bg(hsla(fill_bg)),
                    )
                    // Pixel-exact continuous click + drag capture canvas (frozen bounds on press
                    // so dragging never jumps or oscillates even if compositor gaps resize window)
                    .when_some(handler, |d, cb| {
                        d.child(
                            canvas(
                                |bounds, _, _| bounds,
                                move |bounds, _, window, _| {
                                    let id_down = prefix.clone();
                                    let cb_down = cb.clone();
                                    window.on_mouse_event(
                                        move |ev: &MouseDownEvent, phase, window, cx| {
                                            if phase == DispatchPhase::Bubble
                                                && ev.button == MouseButton::Left
                                                && bounds.contains(&ev.position)
                                            {
                                                let next_val = snap_value(ev.position.x, bounds);
                                                set_slider_drag_session(
                                                    cx,
                                                    SliderDragSession {
                                                        id: id_down.clone(),
                                                        bounds,
                                                        last_value: next_val,
                                                    },
                                                );
                                                if (next_val - cur_val).abs() > 1e-4 {
                                                    cb_down(&next_val, window, cx);
                                                }
                                            }
                                        },
                                    );

                                    let id_move = prefix.clone();
                                    let cb_move = cb.clone();
                                    window.on_mouse_event(
                                        move |ev: &MouseMoveEvent, phase, window, cx| {
                                            if phase != DispatchPhase::Capture {
                                                return;
                                            }
                                            if let Some(mut session) =
                                                active_slider_session(cx, id_move.as_ref())
                                            {
                                                if ev.pressed_button == Some(MouseButton::Left) {
                                                    let next_val =
                                                        snap_value(ev.position.x, session.bounds);
                                                    if (next_val - session.last_value).abs() > 1e-4
                                                    {
                                                        session.last_value = next_val;
                                                        set_slider_drag_session(cx, session);
                                                        cb_move(&next_val, window, cx);
                                                    }
                                                } else {
                                                    clear_slider_drag_session(cx, id_move.as_ref());
                                                }
                                            }
                                        },
                                    );

                                    let id_up = prefix.clone();
                                    window.on_mouse_event(
                                        move |ev: &MouseUpEvent, phase, _, cx| {
                                            if phase == DispatchPhase::Capture
                                                && ev.button == MouseButton::Left
                                            {
                                                clear_slider_drag_session(cx, id_up.as_ref());
                                            }
                                        },
                                    );
                                },
                            )
                            .absolute()
                            .inset_0(),
                        )
                    }),
            )
            .child(
                div()
                    .min_w(px(40.0))
                    .flex()
                    .justify_end()
                    .text_size(px(11.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(hsla(t.text.secondary))
                    .child(self.readout),
            )
    }
}

/// Recessed search input display with leading icon, clear action, and focus highlight.
#[derive(IntoElement)]
pub struct SearchField {
    id: ElementId,
    value: SharedString,
    placeholder: SharedString,
    focused: bool,
    on_clear: Option<ClickHandler>,
}

impl SearchField {
    pub fn new(
        id: impl Into<ElementId>,
        value: impl Into<SharedString>,
        placeholder: impl Into<SharedString>,
    ) -> Self {
        Self {
            id: id.into(),
            value: value.into(),
            placeholder: placeholder.into(),
            focused: false,
            on_clear: None,
        }
    }

    pub fn focused(mut self, focused: bool) -> Self {
        self.focused = focused;
        self
    }

    pub fn on_clear(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_clear = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for SearchField {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = theme(cx);
        let is_dark = t.mode == daly_config::ThemeMode::Dark;
        let bg = if is_dark {
            ColorRgba::new(1.0, 1.0, 1.0, 0.048)
        } else {
            ColorRgba::new(0.0, 0.0, 0.0, 0.045)
        };
        let hover = t.hover_bg();
        let is_empty = self.value.is_empty();
        div()
            .id(self.id)
            .w_full()
            .h(px(32.0))
            .px(px(10.0))
            .rounded(px(t.radii.sm + 2.0))
            .bg(hsla(bg))
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(Icon::new(IconName::Search).size(13.5).color(t.text.muted))
            .child(
                div()
                    .flex_1()
                    .truncate()
                    .text_size(px(12.5))
                    .text_color(hsla(if is_empty {
                        t.text.muted
                    } else {
                        t.text.primary
                    }))
                    .child(if is_empty {
                        self.placeholder
                    } else {
                        self.value
                    }),
            )
            .when(!is_empty && self.on_clear.is_some(), |d| {
                let clear = self.on_clear.unwrap();
                d.child(
                    div()
                        .id("search-clear")
                        .p(px(2.0))
                        .rounded(px(4.0))
                        .cursor_pointer()
                        .hover(move |s| s.bg(hsla(hover)))
                        .on_click(move |ev, win, cx| clear(ev, win, cx))
                        .child(Icon::new(IconName::X).size(12.5).color(t.text.muted)),
                )
            })
    }
}

type ToggleHandler = Rc<dyn Fn(&bool, &mut Window, &mut App)>;

/// Precision binary toggle switch (`38×22px`).
#[derive(IntoElement)]
pub struct Toggle {
    id: ElementId,
    checked: bool,
    on_toggle: Option<ToggleHandler>,
}

impl Toggle {
    pub fn new(id: impl Into<ElementId>, checked: bool) -> Self {
        Self {
            id: id.into(),
            checked,
            on_toggle: None,
        }
    }

    pub fn on_toggle(mut self, handler: impl Fn(&bool, &mut Window, &mut App) + 'static) -> Self {
        self.on_toggle = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for Toggle {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = theme(cx);
        let is_dark = t.mode == daly_config::ThemeMode::Dark;
        let checked = self.checked;
        let track_bg = if checked {
            if is_dark {
                ColorRgba::from_rgb8(236, 238, 244)
            } else {
                ColorRgba::from_rgb8(20, 22, 28)
            }
        } else if is_dark {
            ColorRgba::new(1.0, 1.0, 1.0, 0.11)
        } else {
            ColorRgba::new(0.0, 0.0, 0.0, 0.11)
        };
        let thumb_bg = if checked {
            if is_dark {
                ColorRgba::from_rgb8(18, 20, 26)
            } else {
                ColorRgba::from_rgb8(248, 250, 254)
            }
        } else {
            t.text.secondary
        };

        let mut track = div()
            .id(self.id)
            .w(px(36.0))
            .h(px(20.0))
            .p(px(2.5))
            .rounded_full()
            .bg(hsla(track_bg))
            .flex()
            .items_center()
            .when(checked, |d| d.justify_end())
            .when(!checked, |d| d.justify_start())
            .cursor_pointer()
            .child(
                div()
                    .w(px(15.0))
                    .h(px(15.0))
                    .rounded_full()
                    .bg(hsla(thumb_bg)),
            );

        if let Some(handler) = self.on_toggle {
            track = track.on_click(move |_, win, cx| {
                let next = !checked;
                handler(&next, win, cx);
            });
        }
        track
    }
}

/// Thin hairline progress bar (`3px` or `4px`).
#[derive(IntoElement)]
pub struct ProgressBar {
    ratio: f32,
    height: f32,
}

impl ProgressBar {
    pub fn new(ratio: f32) -> Self {
        Self {
            ratio: ratio.clamp(0.0, 1.0),
            height: 4.0,
        }
    }

    pub fn height(mut self, height: f32) -> Self {
        self.height = height;
        self
    }
}

impl RenderOnce for ProgressBar {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = theme(cx);
        let is_dark = t.mode == daly_config::ThemeMode::Dark;
        let track = if is_dark {
            ColorRgba::new(1.0, 1.0, 1.0, 0.085)
        } else {
            ColorRgba::new(0.0, 0.0, 0.0, 0.08)
        };
        let fill = if is_dark {
            ColorRgba::from_rgb8(232, 234, 240)
        } else {
            ColorRgba::from_rgb8(20, 22, 28)
        };
        let pct = (self.ratio * 100.0).clamp(0.0, 100.0);
        div()
            .w_full()
            .h(px(self.height))
            .rounded_full()
            .bg(hsla(track))
            .overflow_hidden()
            .child(
                div()
                    .h_full()
                    .w(gpui::relative(pct / 100.0))
                    .rounded_full()
                    .bg(hsla(fill)),
            )
    }
}

/// Audio / telemetry mini spectrum bars (`DalyWave` / `DalyBar`).
#[derive(IntoElement)]
pub struct MiniBars {
    bands: Vec<f32>,
    height: f32,
}

impl MiniBars {
    pub fn new(bands: Vec<f32>) -> Self {
        Self {
            bands,
            height: 12.0,
        }
    }
}

impl RenderOnce for MiniBars {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = theme(cx);
        let max_h = self.height;
        div().h(px(max_h)).flex().items_end().gap(px(2.0)).children(
            self.bands.into_iter().take(12).map(|v| {
                let h = (v.clamp(0.14, 1.0) * max_h).max(2.0);
                div()
                    .w(px(2.0))
                    .h(px(h))
                    .rounded(px(1.0))
                    .bg(hsla(t.text.secondary))
            }),
        )
    }
}

/// Swatch circle for choosing accent colors.
#[derive(IntoElement)]
pub struct ColorSwatch {
    id: ElementId,
    color: ColorRgba,
    selected: bool,
    on_select: Option<ClickHandler>,
}

impl ColorSwatch {
    pub fn new(id: impl Into<ElementId>, color: ColorRgba, selected: bool) -> Self {
        Self {
            id: id.into(),
            color,
            selected,
            on_select: None,
        }
    }

    pub fn on_select(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_select = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for ColorSwatch {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = theme(cx);
        let mut el = div()
            .id(self.id)
            .w(px(24.0))
            .h(px(24.0))
            .rounded_full()
            .p(px(2.5))
            .border_2()
            .border_color(hsla(if self.selected {
                t.text.primary
            } else {
                ColorRgba::new(0.0, 0.0, 0.0, 0.0)
            }))
            .cursor_pointer()
            .child(
                div()
                    .size_full()
                    .rounded_full()
                    .bg(hsla(self.color))
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(self.selected, |d| {
                        d.child(Icon::new(IconName::Check).size(11.0).color(
                            if self.color.relative_luminance() > 0.45 {
                                ColorRgba::from_rgb8(0x10, 0x11, 0x14)
                            } else {
                                ColorRgba::from_rgb8(0xFF, 0xFF, 0xFF)
                            },
                        ))
                    }),
            );
        if let Some(h) = self.on_select {
            el = el.on_click(move |ev, win, cx| h(ev, win, cx));
        }
        el
    }
}

/// Standard two-column settings row (`py(12px) px(16px)`) meant to sit inside a `SettingsGroup`.
#[derive(IntoElement)]
pub struct SettingRow {
    title: SharedString,
    description: Option<SharedString>,
    control: AnyElement,
}

impl SettingRow {
    pub fn new(
        title: impl Into<SharedString>,
        description: Option<SharedString>,
        control: impl IntoElement,
    ) -> Self {
        Self {
            title: title.into(),
            description,
            control: control.into_any_element(),
        }
    }

    pub fn with_desc(
        title: impl Into<SharedString>,
        description: impl Into<SharedString>,
        control: impl IntoElement,
    ) -> Self {
        Self::new(title, Some(description.into()), control)
    }

    pub fn plain(title: impl Into<SharedString>, control: impl IntoElement) -> Self {
        Self::new(title, None, control)
    }
}

impl RenderOnce for SettingRow {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = theme(cx);
        div()
            .w_full()
            .min_w_0()
            .py(px(10.0))
            .px(px(14.0))
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .child(
                div()
                    .flex_1()
                    .min_w(px(150.0))
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(
                        div()
                            .text_size(px(13.0))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(hsla(t.text.primary))
                            .child(self.title),
                    )
                    .when_some(self.description, |d, desc| {
                        d.child(
                            div()
                                .text_size(px(11.5))
                                .text_color(hsla(t.text.muted))
                                .child(desc),
                        )
                    }),
            )
            .child(div().flex_shrink_0().child(self.control))
    }
}
