//! Embedded Lucide SVG icon registry rendered natively via `gpui::svg()`.

use crate::{hsla, theme};
use daly_theme::ColorRgba;
use gpui::{App, IntoElement, RenderOnce, Styled, Window, px, svg};

/// Available monochrome Lucide icons (`1.5px` stroke).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IconName {
    Wifi,
    Bluetooth,
    Volume,
    Brightness,
    Battery,
    Bell,
    Search,
    Music,
    Play,
    Pause,
    SkipForward,
    SkipBack,
    Moon,
    Sun,
    Power,
    Terminal,
    Folder,
    Settings,
    Sliders,
    Keyboard,
    Palette,
    Layers,
    Sparkles,
    Monitor,
    Grid,
    PanelTop,
    Rocket,
    Gauge,
    Puzzle,
    Info,
    Check,
    X,
    ChevronRight,
    ChevronLeft,
    Maximize,
    Minimize,
    Lock,
    LogOut,
    RotateCw,
    Crop,
    AppWindow,
    Clipboard,
    Pin,
    Image,
    LayoutDashboard,
    Mic,
    Shield,
    Gamepad,
    Coffee,
    Package,
    Download,
    ArrowUpRight,
    Square,
    EyeOff,
    ScanText,
}

impl IconName {
    pub const fn svg_bytes(self) -> &'static [u8] {
        match self {
            Self::Wifi => include_bytes!("../../../assets/icons/wifi.svg"),
            Self::Bluetooth => include_bytes!("../../../assets/icons/bluetooth.svg"),
            Self::Volume => include_bytes!("../../../assets/icons/volume.svg"),
            Self::Brightness => include_bytes!("../../../assets/icons/brightness.svg"),
            Self::Battery => include_bytes!("../../../assets/icons/battery.svg"),
            Self::Bell => include_bytes!("../../../assets/icons/bell.svg"),
            Self::Search => include_bytes!("../../../assets/icons/search.svg"),
            Self::Music => include_bytes!("../../../assets/icons/music.svg"),
            Self::Play => include_bytes!("../../../assets/icons/play.svg"),
            Self::Pause => include_bytes!("../../../assets/icons/pause.svg"),
            Self::SkipForward => include_bytes!("../../../assets/icons/skip-forward.svg"),
            Self::SkipBack => include_bytes!("../../../assets/icons/skip-back.svg"),
            Self::Moon => include_bytes!("../../../assets/icons/moon.svg"),
            Self::Sun => include_bytes!("../../../assets/icons/sun.svg"),
            Self::Power => include_bytes!("../../../assets/icons/power.svg"),
            Self::Terminal => include_bytes!("../../../assets/icons/terminal.svg"),
            Self::Folder => include_bytes!("../../../assets/icons/folder.svg"),
            Self::Settings => include_bytes!("../../../assets/icons/settings.svg"),
            Self::Sliders => include_bytes!("../../../assets/icons/sliders.svg"),
            Self::Keyboard => include_bytes!("../../../assets/icons/keyboard.svg"),
            Self::Palette => include_bytes!("../../../assets/icons/palette.svg"),
            Self::Layers => include_bytes!("../../../assets/icons/layers.svg"),
            Self::Sparkles => include_bytes!("../../../assets/icons/sparkles.svg"),
            Self::Monitor => include_bytes!("../../../assets/icons/monitor.svg"),
            Self::Grid => include_bytes!("../../../assets/icons/grid.svg"),
            Self::PanelTop => include_bytes!("../../../assets/icons/panel-top.svg"),
            Self::Rocket => include_bytes!("../../../assets/icons/rocket.svg"),
            Self::Gauge => include_bytes!("../../../assets/icons/gauge.svg"),
            Self::Puzzle => include_bytes!("../../../assets/icons/puzzle.svg"),
            Self::Info => include_bytes!("../../../assets/icons/info.svg"),
            Self::Check => include_bytes!("../../../assets/icons/check.svg"),
            Self::X => include_bytes!("../../../assets/icons/x.svg"),
            Self::ChevronRight => include_bytes!("../../../assets/icons/chevron-right.svg"),
            Self::ChevronLeft => include_bytes!("../../../assets/icons/chevron-left.svg"),
            Self::Maximize => include_bytes!("../../../assets/icons/maximize-2.svg"),
            Self::Minimize => include_bytes!("../../../assets/icons/minimize-2.svg"),
            Self::Lock => include_bytes!("../../../assets/icons/lock.svg"),
            Self::LogOut => include_bytes!("../../../assets/icons/log-out.svg"),
            Self::RotateCw => include_bytes!("../../../assets/icons/rotate-cw.svg"),
            Self::Crop => include_bytes!("../../../assets/icons/crop.svg"),
            Self::AppWindow => include_bytes!("../../../assets/icons/app-window.svg"),
            Self::Clipboard => include_bytes!("../../../assets/icons/clipboard.svg"),
            Self::Pin => include_bytes!("../../../assets/icons/pin.svg"),
            Self::Image => include_bytes!("../../../assets/icons/image.svg"),
            Self::LayoutDashboard => include_bytes!("../../../assets/icons/layout-dashboard.svg"),
            Self::Mic => include_bytes!("../../../assets/icons/mic.svg"),
            Self::Shield => include_bytes!("../../../assets/icons/shield.svg"),
            Self::Gamepad => include_bytes!("../../../assets/icons/gamepad.svg"),
            Self::Coffee => include_bytes!("../../../assets/icons/coffee.svg"),
            Self::Package => include_bytes!("../../../assets/icons/package.svg"),
            Self::Download => include_bytes!("../../../assets/icons/download.svg"),
            Self::ArrowUpRight => include_bytes!("../../../assets/icons/arrow-up-right.svg"),
            Self::Square => include_bytes!("../../../assets/icons/square.svg"),
            Self::EyeOff => include_bytes!("../../../assets/icons/eye-off.svg"),
            Self::ScanText => include_bytes!("../../../assets/icons/scan-text.svg"),
        }
    }
}

/// Crisp vector icon tinted to theme or explicit color.
#[derive(IntoElement)]
pub struct Icon {
    name: IconName,
    size_px: f32,
    color: Option<ColorRgba>,
}

impl Icon {
    pub fn new(name: IconName) -> Self {
        Self {
            name,
            size_px: 15.0,
            color: None,
        }
    }

    pub fn size(mut self, size_px: f32) -> Self {
        self.size_px = size_px;
        self
    }

    pub fn color(mut self, color: ColorRgba) -> Self {
        self.color = Some(color);
        self
    }
}

impl RenderOnce for Icon {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = theme(cx);
        let color = self.color.unwrap_or(t.text.secondary);
        svg()
            .data(self.name.svg_bytes())
            .size(px(self.size_px))
            .flex_shrink_0()
            .text_color(hsla(color))
    }
}
