//! CleanShot-style Flat Minimalist Screenshot Annotator (`daly-shot --annotate <path>`).
//!
//! Pure-Rust image rasterizer supporting:
//! - Arrow (`A`) — crisp line + filled arrowhead
//! - Rectangle (`R`) — clean 3px highlight frame
//! - Redact / Pixelate (`B`) — blocky privacy mosaic for hiding passwords, tokens & emails
//! - 4 flat ink colors, Undo (`Ctrl+Z`), Copy (`Ctrl+C` -> `wl-copy --type image/png`), Save (`Ctrl+S`).

use daly_config::{DalyConfig, ThemeMode};
use daly_theme::ColorRgba;
use daly_wayland::{ShellSurfaceSpec, spawn_window};
use daly_widgets::icons::{Icon, IconName};
use daly_widgets::{
    Button, ButtonSize, ButtonVariant, Kbd, app_window_border_color, flat_header_bg,
    flat_surface_bg_themed, hsla, needs_client_window_rounding, set_theme, theme,
};
use gpui::prelude::FluentBuilder;
use gpui::{
    App, AppContext, Bounds, Context, DispatchPhase, FocusHandle, Focusable, FontWeight,
    InteractiveElement, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, ObjectFit, ParentElement, PathBuilder, Pixels, Point, QuitMode, Render, Styled,
    StyledImage, Window, canvas, div, img, point, px,
};
use image::{Rgba, RgbaImage};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnnotateTool {
    Arrow,
    Rect,
    Redact,
}

#[derive(Debug, Clone, Copy)]
pub struct Annotation {
    pub tool: AnnotateTool,
    /// Normalized `0.0..=1.0` coordinates relative to the image bounds.
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
    pub color: [u8; 4],
}

const INK_PALETTE: &[(&str, [u8; 4])] = &[
    ("Coral", [248, 113, 113, 255]),
    ("Amber", [251, 191, 36, 255]),
    ("Sky", [96, 165, 250, 255]),
    ("White", [244, 245, 248, 255]),
];

/// Compute the fitted image rectangle inside an outer container preserving aspect ratio.
fn fit_image_rect(bounds: Bounds<Pixels>, img_w: u32, img_h: u32) -> (f32, f32, f32, f32) {
    let bw = f32::from(bounds.size.width).max(1.0);
    let bh = f32::from(bounds.size.height).max(1.0);
    let ox = f32::from(bounds.origin.x);
    let oy = f32::from(bounds.origin.y);
    let aspect = (img_w.max(1) as f32) / (img_h.max(1) as f32);
    let box_aspect = bw / bh;
    if box_aspect > aspect {
        let h = bh;
        let w = h * aspect;
        (ox + (bw - w) * 0.5, oy, w, h)
    } else {
        let w = bw;
        let h = w / aspect;
        (ox, oy + (bh - h) * 0.5, w, h)
    }
}

/// Pure-Rust pixel rasterizer applying all annotations cleanly onto an `RgbaImage`.
pub fn rasterize_annotations(img: &mut RgbaImage, items: &[Annotation]) {
    let w = img.width().max(1) as f32;
    let h = img.height().max(1) as f32;
    let stroke = ((w.min(h) * 0.005).round() as i32).clamp(2, 6);

    for item in items {
        let x0 = (item.x0.clamp(0.0, 1.0) * (w - 1.0)) as i32;
        let y0 = (item.y0.clamp(0.0, 1.0) * (h - 1.0)) as i32;
        let x1 = (item.x1.clamp(0.0, 1.0) * (w - 1.0)) as i32;
        let y1 = (item.y1.clamp(0.0, 1.0) * (h - 1.0)) as i32;
        let col = Rgba(item.color);

        match item.tool {
            AnnotateTool::Rect => {
                let lx = x0.min(x1);
                let rx = x0.max(x1);
                let ty = y0.min(y1);
                let by = y0.max(y1);
                draw_thick_line(img, lx, ty, rx, ty, stroke, col);
                draw_thick_line(img, rx, ty, rx, by, stroke, col);
                draw_thick_line(img, rx, by, lx, by, stroke, col);
                draw_thick_line(img, lx, by, lx, ty, stroke, col);
            }
            AnnotateTool::Arrow => {
                draw_thick_line(img, x0, y0, x1, y1, stroke, col);
                let dx = (x1 - x0) as f32;
                let dy = (y1 - y0) as f32;
                let len = (dx * dx + dy * dy).sqrt();
                if len > 4.0 {
                    let ux = dx / len;
                    let uy = dy / len;
                    let head = (len * 0.22).clamp(14.0, 32.0);
                    let wing = head * 0.52;
                    let bx = x1 as f32 - ux * head;
                    let by = y1 as f32 - uy * head;
                    let px1 = (bx - uy * wing) as i32;
                    let py1 = (by + ux * wing) as i32;
                    let px2 = (bx + uy * wing) as i32;
                    let py2 = (by - ux * wing) as i32;
                    draw_thick_line(img, x1, y1, px1, py1, stroke, col);
                    draw_thick_line(img, x1, y1, px2, py2, stroke, col);
                }
            }
            AnnotateTool::Redact => {
                let lx = x0.min(x1).max(0) as u32;
                let rx = (x0.max(x1).max(0) as u32).min(img.width().saturating_sub(1));
                let ty = y0.min(y1).max(0) as u32;
                let by = (y0.max(y1).max(0) as u32).min(img.height().saturating_sub(1));
                let block = ((w.min(h) * 0.018) as u32).clamp(8, 22);
                let mut by_y = ty;
                while by_y <= by {
                    let mut bx_x = lx;
                    while bx_x <= rx {
                        let ex = (bx_x + block - 1).min(rx);
                        let ey = (by_y + block - 1).min(by);
                        let mut sum = [0u64; 3];
                        let mut cnt = 0u64;
                        for py in by_y..=ey {
                            for px in bx_x..=ex {
                                let p = img.get_pixel(px, py).0;
                                sum[0] += p[0] as u64;
                                sum[1] += p[1] as u64;
                                sum[2] += p[2] as u64;
                                cnt += 1;
                            }
                        }
                        let denom = cnt.max(1);
                        let avg = Rgba([
                            (sum[0] / denom) as u8,
                            (sum[1] / denom) as u8,
                            (sum[2] / denom) as u8,
                            255,
                        ]);
                        for py in by_y..=ey {
                            for px in bx_x..=ex {
                                img.put_pixel(px, py, avg);
                            }
                        }
                        bx_x = bx_x.saturating_add(block);
                    }
                    by_y = by_y.saturating_add(block);
                }
            }
        }
    }
}

fn draw_thick_line(
    img: &mut RgbaImage,
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
    radius: i32,
    color: Rgba<u8>,
) {
    let w = img.width() as i32;
    let h = img.height() as i32;
    let steps = (x1 - x0).abs().max((y1 - y0).abs()).max(1);
    let r2 = radius * radius;
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let cx = (x0 as f32 + (x1 - x0) as f32 * t).round() as i32;
        let cy = (y0 as f32 + (y1 - y0) as f32 * t).round() as i32;
        for dy in -radius..=radius {
            for dx in -radius..=radius {
                if dx * dx + dy * dy <= r2 {
                    let px = cx + dx;
                    let py = cy + dy;
                    if px >= 0 && px < w && py >= 0 && py < h {
                        img.put_pixel(px as u32, py as u32, color);
                    }
                }
            }
        }
    }
}

struct AnnotateView {
    focus_handle: FocusHandle,
    source_path: PathBuf,
    img_dims: (u32, u32),
    tool: AnnotateTool,
    ink_idx: usize,
    items: Vec<Annotation>,
    draft: Option<Annotation>,
    status: Option<String>,
    win_rounding: f32,
    win_border_size: f32,
    saw_wayland_focus: bool,
}

impl Focusable for AnnotateView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl AnnotateView {
    fn new(
        window: &mut Window,
        cx: &mut Context<Self>,
        source_path: PathBuf,
        win_rounding: f32,
        win_border_size: f32,
    ) -> Self {
        cx.observe_window_activation(window, |view, _, cx| {
            view.saw_wayland_focus = true;
            cx.notify();
        })
        .detach();
        let img_dims = image::image_dimensions(&source_path).unwrap_or((1280, 720));
        Self {
            focus_handle: cx.focus_handle(),
            source_path,
            img_dims,
            tool: AnnotateTool::Arrow,
            ink_idx: 0,
            items: Vec::new(),
            draft: None,
            status: None,
            win_rounding,
            win_border_size,
            saw_wayland_focus: false,
        }
    }

    fn export_image(&self, copy_to_clipboard: bool) -> Result<PathBuf, String> {
        let mut rgba = image::open(&self.source_path)
            .map_err(|e| format!("open image failed: {e}"))?
            .to_rgba8();
        rasterize_annotations(&mut rgba, &self.items);

        let dir = self
            .source_path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("/tmp"));
        let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
        let out_path = dir.join(format!("annotated-{stamp}.png"));
        rgba.save(&out_path)
            .map_err(|e| format!("save PNG failed: {e}"))?;

        if copy_to_clipboard
            && let Ok(bytes) = std::fs::read(&out_path)
            && let Ok(mut child) = Command::new("wl-copy")
                .args(["--type", "image/png"])
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
        {
            if let Some(mut stdin) = child.stdin.take() {
                use std::io::Write;
                let _ = stdin.write_all(&bytes);
            }
            let _ = child.wait();
        }
        Ok(out_path)
    }

    fn on_key_down(&mut self, ev: &KeyDownEvent, _window: &mut Window, cx: &mut Context<Self>) {
        let ctrl = ev.keystroke.modifiers.control || ev.keystroke.modifiers.platform;
        match ev.keystroke.key.as_str() {
            "escape" => cx.quit(),
            "a" if !ctrl => {
                self.tool = AnnotateTool::Arrow;
                cx.notify();
            }
            "r" if !ctrl => {
                self.tool = AnnotateTool::Rect;
                cx.notify();
            }
            "b" if !ctrl => {
                self.tool = AnnotateTool::Redact;
                cx.notify();
            }
            "z" if ctrl => {
                self.items.pop();
                cx.notify();
            }
            "c" if ctrl => {
                match self.export_image(true) {
                    Ok(_) => self.status = Some("Copied to clipboard".into()),
                    Err(e) => self.status = Some(e),
                }
                cx.notify();
            }
            "s" if ctrl => {
                match self.export_image(false) {
                    Ok(p) => {
                        let name = p
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or("saved.png");
                        self.status = Some(format!("Saved {name}"));
                    }
                    Err(e) => self.status = Some(e),
                }
                cx.notify();
            }
            _ => {}
        }
    }
}

impl Render for AnnotateView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.focus_handle.is_focused(window) {
            self.focus_handle.focus(window, cx);
        }

        let t = theme(cx);
        let is_dark = t.mode == ThemeMode::Dark;
        let client_rounded = needs_client_window_rounding();
        let win_radius = if client_rounded {
            self.win_rounding
        } else {
            0.0
        };
        let win_border = if client_rounded {
            self.win_border_size
        } else {
            0.0
        };
        let inner_radius = (win_radius - win_border).max(0.0);
        let win_active = window.is_window_active() || !self.saw_wayland_focus;
        let pill_bg = if is_dark {
            ColorRgba::new(1.0, 1.0, 1.0, 0.055)
        } else {
            ColorRgba::new(0.0, 0.0, 0.0, 0.05)
        };
        let active_bg = t.accent.default.with_alpha(if is_dark { 0.24 } else { 0.18 });
        let hover = t.hover_bg();
        let stage_bg = if is_dark {
            ColorRgba::from_rgb8(13, 14, 18)
        } else {
            ColorRgba::from_rgb8(236, 238, 242)
        };

        let all_shapes: Vec<Annotation> = self
            .items
            .iter()
            .copied()
            .chain(self.draft)
            .collect();
        let img_dims = self.img_dims;
        let ent = cx.entity().downgrade();

        div()
            .id("daly-annotate-root")
            .track_focus(&self.focus_handle)
            .on_key_down(cx.listener(Self::on_key_down))
            .size_full()
            .bg(hsla(flat_surface_bg_themed(&t)))
            .when(client_rounded, |d| {
                d.rounded(px(win_radius))
                    .overflow_hidden()
                    .when(win_border > 0.0, |d| {
                        d.border(px(win_border))
                            .border_color(hsla(app_window_border_color(win_active, &t)))
                    })
            })
            .font_family(t.font_ui.clone())
            .text_color(hsla(t.text.primary))
            .flex()
            .flex_col()
            // Top Minimalist Annotation Toolbar
            .child(
                div()
                    .w_full()
                    .h(px(48.0))
                    .px(px(14.0))
                    .bg(hsla(flat_header_bg(is_dark)))
                    .when(client_rounded && inner_radius > 0.0, |d| {
                        d.rounded_t(px(inner_radius))
                    })
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(10.0))
                    .flex_shrink_0()
                    // Tool selector
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(5.0))
                            .children([
                                (AnnotateTool::Arrow, IconName::ArrowUpRight, "Arrow", "A"),
                                (AnnotateTool::Rect, IconName::Square, "Rect", "R"),
                                (AnnotateTool::Redact, IconName::EyeOff, "Redact", "B"),
                            ].into_iter().map(|(tool, ico, lbl, key)| {
                                let on = self.tool == tool;
                                div()
                                    .id(gpui::ElementId::Name(format!("ann-tool-{lbl}").into()))
                                    .h(px(30.0))
                                    .px(px(9.0))
                                    .rounded(px(7.0))
                                    .bg(hsla(if on { active_bg } else { pill_bg }))
                                    .hover(move |s| s.bg(hsla(hover)))
                                    .cursor_pointer()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |v, _, _, cx| {
                                            v.tool = tool;
                                            cx.notify();
                                        }),
                                    )
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(Icon::new(ico).size(13.5).color(if on {
                                        t.accent.default
                                    } else {
                                        t.text.secondary
                                    }))
                                    .child(
                                        div()
                                            .text_size(px(12.0))
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(hsla(if on {
                                                t.text.primary
                                            } else {
                                                t.text.secondary
                                            }))
                                            .child(lbl),
                                    )
                                    .child(Kbd::new(key))
                            })),
                    )
                    // Ink color swatches
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(7.0))
                            .children(INK_PALETTE.iter().enumerate().map(|(idx, (name, rgba))| {
                                let active = self.ink_idx == idx;
                                let col = ColorRgba::from_rgb8(rgba[0], rgba[1], rgba[2]);
                                div()
                                    .id(gpui::ElementId::Name(format!("ann-ink-{name}").into()))
                                    .w(px(18.0))
                                    .h(px(18.0))
                                    .rounded_full()
                                    .bg(hsla(col))
                                    .when(active, |d| {
                                        d.border_2().border_color(hsla(t.text.primary))
                                    })
                                    .cursor_pointer()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |v, _, _, cx| {
                                            v.ink_idx = idx;
                                            cx.notify();
                                        }),
                                    )
                            })),
                    )
                    // Right Actions: Undo · Copy · Save
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .when_some(self.status.clone(), |d, note| {
                                d.child(
                                    div()
                                        .pr(px(4.0))
                                        .text_size(px(11.5))
                                        .text_color(hsla(t.accent.default))
                                        .child(note),
                                )
                            })
                            .child(
                                Button::new("ann-undo", "Undo")
                                    .variant(ButtonVariant::Ghost)
                                    .size(ButtonSize::Sm)
                                    .on_click(cx.listener(|v, _, _, cx| {
                                        v.items.pop();
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("ann-copy", "Copy")
                                    .variant(ButtonVariant::Secondary)
                                    .size(ButtonSize::Sm)
                                    .on_click(cx.listener(|v, _, _, cx| {
                                        match v.export_image(true) {
                                            Ok(_) => v.status = Some("Copied".into()),
                                            Err(e) => v.status = Some(e),
                                        }
                                        cx.notify();
                                    })),
                            )
                            .child(
                                Button::new("ann-save", "Save")
                                    .variant(ButtonVariant::Primary)
                                    .size(ButtonSize::Sm)
                                    .on_click(cx.listener(|v, _, _, cx| {
                                        match v.export_image(false) {
                                            Ok(_) => v.status = Some("Saved PNG".into()),
                                            Err(e) => v.status = Some(e),
                                        }
                                        cx.notify();
                                    })),
                            ),
                    ),
            )
            // Main Image + Vector Canvas Stage
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .p(px(16.0))
                    .bg(hsla(stage_bg))
                    .child(
                        div()
                            .relative()
                            .size_full()
                            .child(
                                img(self.source_path.clone())
                                    .size_full()
                                    .rounded(px(8.0))
                                    .object_fit(ObjectFit::Contain),
                            )
                            .child(
                                canvas(
                                    |bounds, _, _| bounds,
                                    move |bounds, _, window, _| {
                                        let (ix, iy, iw, ih) =
                                            fit_image_rect(bounds, img_dims.0, img_dims.1);
                                        let to_pt = |nx: f32, ny: f32| -> Point<Pixels> {
                                            point(px(ix + nx * iw), px(iy + ny * ih))
                                        };

                                        // Paint all live shapes directly onto GPU quad/path canvas
                                        for sh in &all_shapes {
                                            let p0 = to_pt(sh.x0, sh.y0);
                                            let p1 = to_pt(sh.x1, sh.y1);
                                            let col = hsla(ColorRgba::from_rgb8(
                                                sh.color[0],
                                                sh.color[1],
                                                sh.color[2],
                                            ));
                                            match sh.tool {
                                                AnnotateTool::Redact => {
                                                    let lx = f32::from(p0.x).min(f32::from(p1.x));
                                                    let ty = f32::from(p0.y).min(f32::from(p1.y));
                                                    let rw = (f32::from(p1.x) - f32::from(p0.x))
                                                        .abs()
                                                        .max(4.0);
                                                    let rh = (f32::from(p1.y) - f32::from(p0.y))
                                                        .abs()
                                                        .max(4.0);
                                                    window.paint_quad(gpui::fill(
                                                        Bounds::new(
                                                            point(px(lx), px(ty)),
                                                            gpui::size(px(rw), px(rh)),
                                                        ),
                                                        hsla(ColorRgba::from_rgb8(20, 22, 28)
                                                            .with_alpha(0.92)),
                                                    ));
                                                }
                                                AnnotateTool::Rect => {
                                                    let lx = f32::from(p0.x).min(f32::from(p1.x));
                                                    let rx = f32::from(p0.x).max(f32::from(p1.x));
                                                    let ty = f32::from(p0.y).min(f32::from(p1.y));
                                                    let by = f32::from(p0.y).max(f32::from(p1.y));
                                                    let mut pb = PathBuilder::stroke(px(3.0));
                                                    pb.move_to(point(px(lx), px(ty)));
                                                    pb.line_to(point(px(rx), px(ty)));
                                                    pb.line_to(point(px(rx), px(by)));
                                                    pb.line_to(point(px(lx), px(by)));
                                                    pb.line_to(point(px(lx), px(ty)));
                                                    if let Ok(path) = pb.build() {
                                                        window.paint_path(path, col);
                                                    }
                                                }
                                                AnnotateTool::Arrow => {
                                                    let mut pb = PathBuilder::stroke(px(3.0));
                                                    pb.move_to(p0);
                                                    pb.line_to(p1);
                                                    let dx = f32::from(p1.x) - f32::from(p0.x);
                                                    let dy = f32::from(p1.y) - f32::from(p0.y);
                                                    let len = (dx * dx + dy * dy).sqrt();
                                                    if len > 6.0 {
                                                        let ux = dx / len;
                                                        let uy = dy / len;
                                                        let head = (len * 0.22).clamp(12.0, 24.0);
                                                        let wing = head * 0.52;
                                                        let bx = f32::from(p1.x) - ux * head;
                                                        let by = f32::from(p1.y) - uy * head;
                                                        pb.move_to(p1);
                                                        pb.line_to(point(
                                                            px(bx - uy * wing),
                                                            px(by + ux * wing),
                                                        ));
                                                        pb.move_to(p1);
                                                        pb.line_to(point(
                                                            px(bx + uy * wing),
                                                            px(by - ux * wing),
                                                        ));
                                                    }
                                                    if let Ok(path) = pb.build() {
                                                        window.paint_path(path, col);
                                                    }
                                                }
                                            }
                                        }

                                        // Pointer drag events
                                        let ent_down = ent.clone();
                                        window.on_mouse_event(
                                            move |ev: &MouseDownEvent, phase, _, cx| {
                                                if phase == DispatchPhase::Bubble
                                                    && ev.button == MouseButton::Left
                                                    && bounds.contains(&ev.position)
                                                {
                                                    let nx = ((f32::from(ev.position.x) - ix) / iw)
                                                        .clamp(0.0, 1.0);
                                                    let ny = ((f32::from(ev.position.y) - iy) / ih)
                                                        .clamp(0.0, 1.0);
                                                    let _ = ent_down.update(cx, |v, cx| {
                                                        let color = INK_PALETTE
                                                            .get(v.ink_idx)
                                                            .map(|(_, c)| *c)
                                                            .unwrap_or([248, 113, 113, 255]);
                                                        v.draft = Some(Annotation {
                                                            tool: v.tool,
                                                            x0: nx,
                                                            y0: ny,
                                                            x1: nx,
                                                            y1: ny,
                                                            color,
                                                        });
                                                        cx.notify();
                                                    });
                                                }
                                            },
                                        );

                                        let ent_move = ent.clone();
                                        window.on_mouse_event(
                                            move |ev: &MouseMoveEvent, phase, _, cx| {
                                                if phase == DispatchPhase::Capture
                                                    && ev.pressed_button == Some(MouseButton::Left)
                                                {
                                                    let nx = ((f32::from(ev.position.x) - ix) / iw)
                                                        .clamp(0.0, 1.0);
                                                    let ny = ((f32::from(ev.position.y) - iy) / ih)
                                                        .clamp(0.0, 1.0);
                                                    let _ = ent_move.update(cx, |v, cx| {
                                                        if let Some(d) = &mut v.draft {
                                                            d.x1 = nx;
                                                            d.y1 = ny;
                                                            cx.notify();
                                                        }
                                                    });
                                                }
                                            },
                                        );

                                        let ent_up = ent.clone();
                                        window.on_mouse_event(
                                            move |ev: &MouseUpEvent, phase, _, cx| {
                                                if phase == DispatchPhase::Capture
                                                    && ev.button == MouseButton::Left
                                                {
                                                    let _ = ent_up.update(cx, |v, cx| {
                                                        if let Some(d) = v.draft.take()
                                                            && ((d.x1 - d.x0).abs() > 0.004
                                                                || (d.y1 - d.y0).abs() > 0.004)
                                                        {
                                                            v.items.push(d);
                                                        }
                                                        cx.notify();
                                                    });
                                                }
                                            },
                                        );
                                    },
                                )
                                .absolute()
                                .inset_0()
                                .cursor_crosshair(),
                            ),
                    ),
            )
    }
}

pub fn run_annotator_window(image_path: PathBuf, cfg: DalyConfig) {
    gpui_platform::application()
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(move |cx: &mut App| {
            set_theme(
                cx,
                daly_theme::ThemeTokens::from_config(&cfg.appearance, &cfg.effects),
            );
            let spec = ShellSurfaceSpec::desktop_window(
                "dalyshell-shot-annotate",
                "DalyShot Annotate",
                960.0,
                620.0,
            );
            let p = image_path.clone();
            let rounding = cfg.window_management.rounding as f32;
            let border_size = cfg.window_management.border_size as f32;
            spawn_window(cx, spec, move |window, cx| {
                cx.new(|cx| AnnotateView::new(window, cx, p, rounding, border_size))
            });
            cx.activate(true);
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rasterizer_draws_arrow_rect_and_redact_pixels() {
        let mut img = RgbaImage::from_fn(200, 120, |x, y| {
            Rgba([((x * 2) % 255) as u8, ((y * 2) % 255) as u8, 40, 255])
        });
        let items = vec![
            Annotation {
                tool: AnnotateTool::Arrow,
                x0: 0.1,
                y0: 0.2,
                x1: 0.45,
                y1: 0.5,
                color: [248, 113, 113, 255],
            },
            Annotation {
                tool: AnnotateTool::Rect,
                x0: 0.55,
                y0: 0.15,
                x1: 0.9,
                y1: 0.6,
                color: [251, 191, 36, 255],
            },
            Annotation {
                tool: AnnotateTool::Redact,
                x0: 0.1,
                y0: 0.7,
                x1: 0.4,
                y1: 0.9,
                color: [0, 0, 0, 255],
            },
        ];
        rasterize_annotations(&mut img, &items);

        // Arrow start pixel has Coral ink
        assert_eq!(img.get_pixel(20, 24).0, [248, 113, 113, 255]);
        // Rect top-left border pixel has Amber ink
        assert_eq!(img.get_pixel(110, 18).0, [251, 191, 36, 255]);
        // Redacted block has uniform averaged pixels inside its first 8×8 tile
        assert_eq!(img.get_pixel(20, 84).0, img.get_pixel(24, 86).0);
    }
}
