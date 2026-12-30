use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::BufRead;
use std::path::{Path, PathBuf};

use fontdue::{Font, FontSettings};
use serde::{Deserialize, Serialize};
use tiny_skia::{
    Color, FillRule, Paint, PathBuilder, PixmapMut, PremultipliedColorU8, Rect, Stroke, Transform,
};

use crate::theme::NeobrutalistPalette;

#[inline]
pub fn rect_contains(r: &Rect, x: f32, y: f32) -> bool {
    x >= r.left() && x <= r.right() && y >= r.top() && y <= r.bottom()
}

pub const CARD_RADIUS: f32 = 16.0;
pub const TILE_RADIUS: f32 = 10.0;

pub fn build_rounded_rect(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<tiny_skia::Path> {
    let r = r.min(w / 2.0).min(h / 2.0).max(0.0);
    let mut pb = PathBuilder::new();
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.quad_to(x + w, y, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.quad_to(x + w, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.quad_to(x, y + h, x, y + h - r);
    pb.line_to(x, y + r);
    pb.quad_to(x, y, x + r, y);
    pb.close();
    pb.finish()
}

pub fn build_top_accent_arc(x: f32, y: f32, w: f32, r: f32) -> Option<tiny_skia::Path> {
    let r = r.min(w / 2.0).max(0.0);
    let mut pb = PathBuilder::new();
    pb.move_to(x, y + r);
    pb.quad_to(x, y, x + r, y);
    pb.line_to(x + w - r, y);
    pb.quad_to(x + w, y, x + w, y + r);
    pb.finish()
}

pub const MENU_COLS: usize = 2;
pub const MENU_ROWS: usize = 7;
pub const TOTAL_MENU_APPS: usize = MENU_COLS * MENU_ROWS; // 14

pub const TILE_SIZE: f32 = 46.0;
pub const TILE_GAP: f32 = 6.0;
pub const PADDING_H: f32 = 10.0;
pub const PADDING_V: f32 = 10.0;
pub const HEADER_HEIGHT: f32 = 22.0;

// Dimensions: 2 cols * 46 + 1 gap * 6 + 20 pad = 118px wide
pub const MENU_WIDTH: f32 =
    (MENU_COLS as f32 * TILE_SIZE) + ((MENU_COLS - 1) as f32 * TILE_GAP) + (PADDING_H * 2.0);
// Dimensions: 7 rows * 46 + 6 gaps * 6 + 20 pad + 22 header = 400px tall
pub const MENU_HEIGHT: f32 = (MENU_ROWS as f32 * TILE_SIZE)
    + ((MENU_ROWS - 1) as f32 * TILE_GAP)
    + (PADDING_V * 2.0)
    + HEADER_HEIGHT;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MenuApp {
    pub id: String,
    pub name: String,
    pub icon: String,
    pub exec: Vec<String>,
}

pub struct FontEngine {
    pub regular: Font,
    pub bold: Font,
}

impl FontEngine {
    pub fn load() -> Option<Self> {
        let regular_candidates = [
            // Arch / Manjaro
            "/usr/share/fonts/TTF/JetBrainsMonoNerdFont-Regular.ttf",
            "/usr/share/fonts/TTF/JetBrainsMono-Regular.ttf",
            "/usr/share/fonts/noto/NotoSansMono-Regular.ttf",
            "/usr/share/fonts/noto/NotoSans-Regular.ttf",
            "/usr/share/fonts/liberation/LiberationMono-Regular.ttf",
            // Debian / Ubuntu
            "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationMono-Regular.ttf",
            "/usr/share/fonts/truetype/noto/NotoSansMono-Regular.ttf",
            // Fedora / openSUSE
            "/usr/share/fonts/google-noto/NotoSansMono-Regular.ttf",
            "/usr/share/fonts/liberation-mono/LiberationMono-Regular.ttf",
            "/usr/share/fonts/dejavu-sans-mono-fonts/DejaVuSansMono.ttf",
        ];

        let bold_candidates = [
            "/usr/share/fonts/TTF/JetBrainsMonoNerdFont-Bold.ttf",
            "/usr/share/fonts/TTF/JetBrainsMono-Bold.ttf",
            "/usr/share/fonts/noto/NotoSansMono-Bold.ttf",
            "/usr/share/fonts/noto/NotoSans-Bold.ttf",
            "/usr/share/fonts/liberation/LiberationMono-Bold.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSansMono-Bold.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationMono-Bold.ttf",
            "/usr/share/fonts/truetype/noto/NotoSansMono-Bold.ttf",
            "/usr/share/fonts/google-noto/NotoSansMono-Bold.ttf",
            "/usr/share/fonts/liberation-mono/LiberationMono-Bold.ttf",
            "/usr/share/fonts/dejavu-sans-mono-fonts/DejaVuSansMono-Bold.ttf",
        ];

        let reg_data = crate::paths::resolve_font_bytes(
            &regular_candidates,
            &["JetBrains Mono:regular", "monospace:regular", "sans-serif:regular"],
        )?;
        let bold_data = crate::paths::resolve_font_bytes(
            &bold_candidates,
            &["JetBrains Mono:bold", "monospace:bold", "sans-serif:bold"],
        )
        .unwrap_or_else(|| reg_data.clone());

        let regular = Font::from_bytes(reg_data, FontSettings::default()).ok()?;
        let bold = Font::from_bytes(bold_data, FontSettings::default()).ok()?;

        Some(Self { regular, bold })
    }

    pub fn draw_text(
        &self,
        pixmap: &mut PixmapMut,
        text: &str,
        start_x: f32,
        baseline_y: f32,
        px_size: f32,
        color: Color,
        use_bold: bool,
    ) -> f32 {
        let font = if use_bold { &self.bold } else { &self.regular };
        let mut pen_x = start_x;
        let c_r = color.red();
        let c_g = color.green();
        let c_b = color.blue();
        let c_a = color.alpha();

        let pix_w = pixmap.width() as i32;
        let pix_h = pixmap.height() as i32;

        for ch in text.chars() {
            let (metrics, bitmap) = font.rasterize(ch, px_size);
            if metrics.width > 0 && metrics.height > 0 {
                let glyph_x0 = (pen_x + metrics.xmin as f32).round() as i32;
                let glyph_y0 =
                    (baseline_y - (metrics.ymin + metrics.height as i32) as f32).round() as i32;

                for gy in 0..metrics.height {
                    let py = glyph_y0 + gy as i32;
                    if py < 0 || py >= pix_h {
                        continue;
                    }
                    for gx in 0..metrics.width {
                        let px = glyph_x0 + gx as i32;
                        if px < 0 || px >= pix_w {
                            continue;
                        }
                        let a_byte = bitmap[gy * metrics.width + gx];
                        if a_byte == 0 {
                            continue;
                        }

                        let glyph_alpha = (a_byte as f32 / 255.0) * c_a;
                        let out_r = (c_r * glyph_alpha * 255.0) as u8;
                        let out_g = (c_g * glyph_alpha * 255.0) as u8;
                        let out_b = (c_b * glyph_alpha * 255.0) as u8;
                        let out_a = (glyph_alpha * 255.0) as u8;

                        let pixel = pixmap.pixels_mut()[(py * pix_w + px) as usize];
                        let bg_r = pixel.red();
                        let bg_g = pixel.green();
                        let bg_b = pixel.blue();
                        let bg_a = pixel.alpha();

                        let inv_a = 1.0 - glyph_alpha;
                        let final_r = out_r.saturating_add((bg_r as f32 * inv_a) as u8);
                        let final_g = out_g.saturating_add((bg_g as f32 * inv_a) as u8);
                        let final_b = out_b.saturating_add((bg_b as f32 * inv_a) as u8);
                        let final_a = out_a.saturating_add((bg_a as f32 * inv_a) as u8);

                        if let Some(color_u8) =
                            PremultipliedColorU8::from_rgba(final_r, final_g, final_b, final_a)
                        {
                            pixmap.pixels_mut()[(py * pix_w + px) as usize] = color_u8;
                        }
                    }
                }
            }
            pen_x += metrics.advance_width;
        }

        pen_x
    }
}

pub struct AppMenuState {
    pub progress: f32,
    pub target_progress: f32,
    pub velocity: f32,
    pub hovered_app: Option<usize>,
    pub pressed_app: Option<usize>,
    pub apps: Vec<MenuApp>,
    pub icon_cache: HashMap<String, Option<tiny_skia::Pixmap>>,
    pub press_scales: [f32; TOTAL_MENU_APPS],
    pub press_velocities: [f32; TOTAL_MENU_APPS],

    // Fluid crawling highlight pill state in 2D (relative to menu card bounds)
    pub hover_pill_x: f32,
    pub hover_pill_y: f32,
    pub hover_pill_target_x: f32,
    pub hover_pill_target_y: f32,
    pub hover_pill_w: f32,
    pub hover_pill_h: f32,
    pub hover_pill_opacity: f32,
    pub hover_pill_target_opacity: f32,
}

impl AppMenuState {
    pub fn new() -> Self {
        let apps = load_or_scan_menu_apps();
        Self {
            progress: 0.0,
            target_progress: 0.0,
            velocity: 0.0,
            hovered_app: None,
            pressed_app: None,
            apps,
            icon_cache: HashMap::new(),
            press_scales: [1.0; TOTAL_MENU_APPS],
            press_velocities: [0.0; TOTAL_MENU_APPS],
            hover_pill_x: PADDING_H,
            hover_pill_y: PADDING_V + HEADER_HEIGHT,
            hover_pill_target_x: PADDING_H,
            hover_pill_target_y: PADDING_V + HEADER_HEIGHT,
            hover_pill_w: TILE_SIZE,
            hover_pill_h: TILE_SIZE,
            hover_pill_opacity: 0.0,
            hover_pill_target_opacity: 0.0,
        }
    }

    pub fn menu_bounds(&self, tab_x: f32, tab_y: f32) -> Rect {
        let x = tab_x + 8.0;
        let y = tab_y + 2.0;
        Rect::from_xywh(x, y, MENU_WIDTH, MENU_HEIGHT).unwrap()
    }

    pub fn tile_rect(&self, tab_x: f32, tab_y: f32, index: usize) -> Option<Rect> {
        if index >= TOTAL_MENU_APPS {
            return None;
        }
        let row = index / MENU_COLS;
        let col = index % MENU_COLS;

        let bounds = self.menu_bounds(tab_x, tab_y);
        let x = bounds.left() + PADDING_H + col as f32 * (TILE_SIZE + TILE_GAP);
        let y = bounds.top() + PADDING_V + HEADER_HEIGHT + row as f32 * (TILE_SIZE + TILE_GAP);

        Rect::from_xywh(x, y, TILE_SIZE, TILE_SIZE)
    }

    pub fn update_hover(&mut self, tab_x: f32, tab_y: f32, cursor: Option<(f64, f64)>) -> bool {
        let old_hover = self.hovered_app;
        if self.progress < 0.05 || cursor.is_none() {
            self.hovered_app = None;
            self.hover_pill_target_opacity = 0.0;
            return old_hover.is_some();
        }

        let (cx, cy) = cursor.unwrap();
        let fx = cx as f32;
        let fy = cy as f32;

        let bounds = self.menu_bounds(tab_x, tab_y);
        if !rect_contains(&bounds, fx, fy) {
            self.hovered_app = None;
            self.hover_pill_target_opacity = 0.0;
            return old_hover.is_some();
        }

        let mut found = None;
        for i in 0..self.apps.len().min(TOTAL_MENU_APPS) {
            if let Some(r) = self.tile_rect(tab_x, tab_y, i) {
                if rect_contains(&r, fx, fy) {
                    found = Some(i);
                    break;
                }
            }
        }

        self.hovered_app = found;
        if let Some(i) = self.hovered_app {
            let row = i / MENU_COLS;
            let col = i % MENU_COLS;
            let target_x = PADDING_H + col as f32 * (TILE_SIZE + TILE_GAP);
            let target_y = PADDING_V + HEADER_HEIGHT + row as f32 * (TILE_SIZE + TILE_GAP);

            self.hover_pill_target_x = target_x;
            self.hover_pill_target_y = target_y;
            self.hover_pill_target_opacity = 1.0;

            if self.hover_pill_opacity < 0.05 {
                self.hover_pill_x = target_x;
                self.hover_pill_y = target_y;
                self.hover_pill_w = TILE_SIZE;
                self.hover_pill_h = TILE_SIZE;
            }
        } else {
            self.hover_pill_target_opacity = 0.0;
        }

        self.hovered_app != old_hover
    }

    pub fn step_animation(&mut self) -> bool {
        if self.progress < 0.001 && self.target_progress == 0.0 {
            self.progress = 0.0;
            self.velocity = 0.0;
            self.hover_pill_opacity = 0.0;
            self.hover_pill_target_opacity = 0.0;
            return false;
        }

        let mut animating = false;

        // Smooth spring physics with bouncy overshoot for menu slideout (~700ms)
        let diff = self.target_progress - self.progress;
        if diff.abs() > 0.002 || self.velocity.abs() > 0.002 {
            let (stiffness, damping) = if self.target_progress > 0.5 {
                (0.038, 0.80) // Coming out: slower spring with juicy ~9% elastic overshoot bounce!
            } else {
                (0.035, 0.75) // Going in: smooth, graceful tuck-away with cushioned deceleration
            };
            self.velocity = (self.velocity + diff * stiffness) * damping;
            self.progress += self.velocity;
            animating = true;
        } else {
            self.progress = self.target_progress;
            self.velocity = 0.0;
        }

        // 2D Crawling highlight pill animation across game tiles
        // 1. Fluid crawl towards target X and Y positions (relaxed, buttery smooth glide)
        let dx = self.hover_pill_target_x - self.hover_pill_x;
        if dx.abs() > 0.20 {
            self.hover_pill_x += dx * 0.10;
            animating = true;
        } else {
            self.hover_pill_x = self.hover_pill_target_x;
        }

        let dy = self.hover_pill_target_y - self.hover_pill_y;
        if dy.abs() > 0.20 {
            self.hover_pill_y += dy * 0.10;
            animating = true;
        } else {
            self.hover_pill_y = self.hover_pill_target_y;
        }

        // 2. Liquid stretch calculation along motion axes
        let target_w = TILE_SIZE + (dx.abs() * 0.18).min(10.0);
        let dw = target_w - self.hover_pill_w;
        if dw.abs() > 0.20 {
            self.hover_pill_w += dw * 0.12;
            animating = true;
        } else {
            self.hover_pill_w = target_w;
            if (self.hover_pill_w - TILE_SIZE).abs() > 0.2 {
                animating = true;
            }
        }

        let target_h = TILE_SIZE + (dy.abs() * 0.18).min(10.0);
        let dh = target_h - self.hover_pill_h;
        if dh.abs() > 0.20 {
            self.hover_pill_h += dh * 0.12;
            animating = true;
        } else {
            self.hover_pill_h = target_h;
            if (self.hover_pill_h - TILE_SIZE).abs() > 0.2 {
                animating = true;
            }
        }

        // 3. Smooth Opacity fade in / out
        let dop = self.hover_pill_target_opacity - self.hover_pill_opacity;
        if dop.abs() > 0.015 {
            self.hover_pill_opacity += dop * 0.10;
            animating = true;
        } else {
            self.hover_pill_opacity = self.hover_pill_target_opacity;
        }

        // Mechanical press spring-bounce for game tiles
        for i in 0..TOTAL_MENU_APPS {
            let target_scale = if self.pressed_app == Some(i) {
                0.84 // Deep satisfying compression
            } else {
                1.00
            };

            let s_diff = target_scale - self.press_scales[i];
            if s_diff.abs() > 0.003 || self.press_velocities[i].abs() > 0.003 {
                let (stiffness, damping) = if self.pressed_app == Some(i) {
                    (0.09, 0.76) // Downward press
                } else {
                    (0.08, 0.80) // Upward rebound bounce with overshoot!
                };
                self.press_velocities[i] = (self.press_velocities[i] + s_diff * stiffness) * damping;
                self.press_scales[i] += self.press_velocities[i];
                animating = true;
            } else {
                self.press_scales[i] = target_scale;
                self.press_velocities[i] = 0.0;
            }
        }

        animating
    }

    pub fn ensure_icons_cached<F>(&mut self, mut load_fn: F)
    where
        F: FnMut(&str) -> Option<tiny_skia::Pixmap>,
    {
        for app in &self.apps {
            if !self.icon_cache.contains_key(&app.icon) {
                let pm = load_fn(&app.icon);
                self.icon_cache.insert(app.icon.clone(), pm);
            }
        }
    }

    pub fn render(
        &self,
        pixmap: &mut PixmapMut,
        tab_x: f32,
        tab_y: f32,
        palette: &NeobrutalistPalette,
        font: Option<&FontEngine>,
        dock_alpha: f32,
    ) {
        if self.progress < 0.01 {
            return;
        }

        let alpha = (self.progress * dock_alpha).clamp(0.0, 1.0);
        let slide_offset = (1.0 - self.progress) * -22.0;

        let bounds = self.menu_bounds(tab_x + slide_offset, tab_y);
        let (bx, by, bw, bh) = (bounds.left(), bounds.top(), bounds.width(), bounds.height());

        let (ar, ag, ab) = (
            (palette.accent_primary.red() * 255.0) as u8,
            (palette.accent_primary.green() * 255.0) as u8,
            (palette.accent_primary.blue() * 255.0) as u8,
        );

        // 1. Ambient outer glow border (curved with CARD_RADIUS + 1.5)
        if let Some(glow_path) = build_rounded_rect(bx - 1.5, by - 1.5, bw + 3.0, bh + 3.0, CARD_RADIUS + 1.5) {
            let mut glow_paint = Paint::default();
            glow_paint.anti_alias = true;
            glow_paint.set_color_rgba8(ar, ag, ab, (40.0 * alpha) as u8);
            pixmap.fill_path(&glow_path, &glow_paint, FillRule::Winding, Transform::identity(), None);
        }

        // 2. Main frosted acrylic glass card (curved with CARD_RADIUS)
        if let Some(card_path) = build_rounded_rect(bx, by, bw, bh, CARD_RADIUS) {
            let mut card_paint = Paint::default();
            card_paint.anti_alias = true;
            card_paint.set_color_rgba8(13, 15, 19, (235.0 * alpha) as u8);
            pixmap.fill_path(&card_path, &card_paint, FillRule::Winding, Transform::identity(), None);

            // Razor 1.2px curved card border
            let mut border_paint = Paint::default();
            border_paint.anti_alias = true;
            let (br, bg, bb) = (
                (palette.card_border.red() * 255.0) as u8,
                (palette.card_border.green() * 255.0) as u8,
                (palette.card_border.blue() * 255.0) as u8,
            );
            border_paint.set_color_rgba8(br, bg, bb, (90.0 * alpha) as u8);
            let mut stroke = Stroke::default();
            stroke.width = 1.2;
            pixmap.stroke_path(&card_path, &border_paint, &stroke, Transform::identity(), None);
        }

        // 3. Hairline top curved accent glow arc
        if let Some(accent_path) = build_top_accent_arc(bx, by, bw, CARD_RADIUS) {
            let mut arc_paint = Paint::default();
            arc_paint.anti_alias = true;
            arc_paint.set_color_rgba8(ar, ag, ab, (190.0 * alpha) as u8);
            let mut arc_stroke = Stroke::default();
            arc_stroke.width = 1.4;
            pixmap.stroke_path(&accent_path, &arc_paint, &arc_stroke, Transform::identity(), None);
        }

        // 4. Header text: "SYS.GAMES" or hovered game title
        if let Some(fe) = font {
            let header_y = by + 16.0;
            let default_text_color = Color::from_rgba(0.70, 0.74, 0.82, alpha).unwrap_or(Color::WHITE);
            let (label, text_color) = if let Some(h_idx) = self.hovered_app {
                if let Some(app) = self.apps.get(h_idx) {
                    let mut name = app.name.clone();
                    if name.chars().count() > 13 {
                        name = format!("{}…", name.chars().take(12).collect::<String>());
                    }
                    let active_color = Color::from_rgba(
                        palette.accent_primary.red(),
                        palette.accent_primary.green(),
                        palette.accent_primary.blue(),
                        (palette.accent_primary.alpha() * alpha).clamp(0.0, 1.0),
                    ).unwrap_or(palette.accent_primary);
                    (format!("▶ {}", name.to_uppercase()), active_color)
                } else {
                    ("SYS.GAMES // 14".to_string(), default_text_color)
                }
            } else {
                ("SYS.GAMES // 14".to_string(), default_text_color)
            };

            fe.draw_text(
                pixmap,
                &label,
                bx + PADDING_H,
                header_y,
                9.0,
                text_color,
                true,
            );
        }

        // 5. Render 7x2 grid of resting curvy tiles
        for i in 0..self.apps.len().min(TOTAL_MENU_APPS) {
            let Some(tile_r) = self.tile_rect(tab_x + slide_offset, tab_y, i) else {
                continue;
            };
            let scale = self.press_scales[i];

            let cx = tile_r.left() + tile_r.width() / 2.0;
            let cy = tile_r.top() + tile_r.height() / 2.0;
            let tw = tile_r.width() * scale;
            let th = tile_r.height() * scale;
            let tx = cx - tw / 2.0;
            let ty = cy - th / 2.0;
            let tr = TILE_RADIUS * scale;

            if let Some(tile_path) = build_rounded_rect(tx, ty, tw, th, tr) {
                // Curvy tile resting background
                let mut tile_paint = Paint::default();
                tile_paint.anti_alias = true;
                tile_paint.set_color_rgba8(255, 255, 255, (12.0 * alpha) as u8);
                pixmap.fill_path(&tile_path, &tile_paint, FillRule::Winding, Transform::identity(), None);

                // Subtle base border
                let mut tile_b_paint = Paint::default();
                tile_b_paint.anti_alias = true;
                tile_b_paint.set_color_rgba8(255, 255, 255, (25.0 * alpha) as u8);
                let mut t_stroke = Stroke::default();
                t_stroke.width = 1.0;
                pixmap.stroke_path(&tile_path, &tile_b_paint, &t_stroke, Transform::identity(), None);
            }
        }

        // 6. Fluid crawling highlight pill in 2D with wide 2.5px ring
        let pill_cx = bounds.left() + self.hover_pill_x + TILE_SIZE * 0.5;
        let pill_cy = bounds.top() + self.hover_pill_y + TILE_SIZE * 0.5;
        let pill_alpha = (self.hover_pill_opacity * alpha).clamp(0.0, 1.0);

        if pill_alpha > 0.01 {
            let hovered_press_scale = self.hovered_app
                .map(|i| self.press_scales[i])
                .unwrap_or(1.0);

            let pill_w = self.hover_pill_w * hovered_press_scale;
            let pill_h = self.hover_pill_h * hovered_press_scale;
            let px = pill_cx - pill_w * 0.5;
            let py = pill_cy - pill_h * 0.5;
            let r = (TILE_RADIUS * hovered_press_scale).max(2.0);

            // A. Soft ambient outer halo glow (1.8px expansion)
            let halo_expand = 1.8 * hovered_press_scale;
            if let Some(halo_p) = build_rounded_rect(px - halo_expand, py - halo_expand, pill_w + halo_expand * 2.0, pill_h + halo_expand * 2.0, r + 1.2) {
                let mut halo_paint = Paint::default();
                halo_paint.anti_alias = true;
                halo_paint.set_color_rgba8(ar, ag, ab, (50.0 * pill_alpha) as u8);
                pixmap.fill_path(&halo_p, &halo_paint, FillRule::Winding, Transform::identity(), None);
            }

            // B. Frosted / tinted body fill
            if let Some(pill_p) = build_rounded_rect(px, py, pill_w, pill_h, r) {
                let mut fill_paint = Paint::default();
                fill_paint.anti_alias = true;
                let fill_a = if hovered_press_scale < 0.95 { 90.0 } else { 42.0 };
                fill_paint.set_color_rgba8(ar, ag, ab, (fill_a * pill_alpha) as u8);
                pixmap.fill_path(&pill_p, &fill_paint, FillRule::Winding, Transform::identity(), None);

                // C. Wide 2.5px prominent Curvy Ring Border
                let mut border_paint = Paint::default();
                border_paint.anti_alias = true;
                border_paint.set_color_rgba8(ar, ag, ab, (245.0 * pill_alpha) as u8);
                let mut stroke = Stroke::default();
                stroke.width = 2.5;
                pixmap.stroke_path(&pill_p, &border_paint, &stroke, Transform::identity(), None);
            }
        }

        // 7. Render game icons on top with mechanical scale & hover response
        for i in 0..self.apps.len().min(TOTAL_MENU_APPS) {
            let app = &self.apps[i];
            let Some(tile_r) = self.tile_rect(tab_x + slide_offset, tab_y, i) else {
                continue;
            };
            let scale = self.press_scales[i];
            let cx = tile_r.left() + tile_r.width() / 2.0;
            let cy = tile_r.top() + tile_r.height() / 2.0;

            // Fluid proximity-based icon highlight scale
            let dist = ((cx - pill_cx).powi(2) + (cy - pill_cy).powi(2)).sqrt();
            let is_highlighted = dist < TILE_SIZE * 0.60 && pill_alpha > 0.35;
            let icon_scale = if is_highlighted { scale * 1.06 } else { scale };

            if let Some(Some(pm)) = self.icon_cache.get(&app.icon) {
                let target_sz = 28.0 * icon_scale;
                let ix = cx - target_sz / 2.0;
                let iy = cy - target_sz / 2.0;

                let sx = target_sz / pm.width() as f32;
                let sy = target_sz / pm.height() as f32;
                // Correct transform order: scale from (0,0) to target_sz, then translate to (ix, iy)
                let xform = Transform::from_scale(sx, sy).post_translate(ix, iy);

                let mut icon_paint = tiny_skia::PixmapPaint::default();
                icon_paint.opacity = alpha;
                pixmap.draw_pixmap(0, 0, pm.as_ref(), &icon_paint, xform, None);
            } else {
                // Curvy fallback icon placeholder
                let sz = 16.0 * icon_scale;
                let fx = cx - sz / 2.0;
                let fy = cy - sz / 2.0;
                if let Some(fb_path) = build_rounded_rect(fx, fy, sz, sz, 4.0 * icon_scale) {
                    let mut fb_paint = Paint::default();
                    fb_paint.anti_alias = true;
                    fb_paint.set_color_rgba8(ar, ag, ab, (120.0 * alpha) as u8);
                    pixmap.fill_path(&fb_path, &fb_paint, FillRule::Winding, Transform::identity(), None);
                }
            }
        }
    }
}

pub fn load_or_scan_menu_apps() -> Vec<MenuApp> {
    let cfg_path = crate::paths::menu_apps_path();

    if cfg_path.exists() {
        if let Ok(content) = fs::read_to_string(&cfg_path) {
            if let Ok(apps) = serde_json::from_str::<Vec<MenuApp>>(&content) {
                if !apps.is_empty() {
                    return apps.into_iter().take(TOTAL_MENU_APPS).collect();
                }
            }
        }
    }

    // Auto-scan system applications
    let scanned = scan_system_apps();
    if let Some(parent) = cfg_path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(json_str) = serde_json::to_string_pretty(&scanned) {
        let _ = fs::write(&cfg_path, json_str);
    }

    scanned
}

fn scan_system_apps() -> Vec<MenuApp> {
    let mut result = Vec::new();
    let mut added_ids = HashSet::new();

    let home_opt = crate::paths::home_dir();

    if let Some(home_dir) = &home_opt {
        let home = home_dir.to_string_lossy();
        // 1. Scan Heroic installed games
        let heroic_installed = home_dir.join(".config/heroic/legendaryConfig/legendary/installed.json");
        if let Ok(content) = fs::read_to_string(&heroic_installed) {
            if let Ok(val) = serde_json::from_str::<serde_json::Value>(&content) {
                if let Some(obj) = val.as_object() {
                    for (app_name, game) in obj {
                        let title = game.get("title").and_then(|t| t.as_str()).unwrap_or(app_name);
                        let icon_path = format!("{home}/.config/heroic/icons/{app_name}.jpg");
                        let icon = if Path::new(&icon_path).exists() {
                            icon_path
                        } else {
                            "heroic".to_string()
                        };
                        let exec = vec!["heroic".to_string(), format!("heroic://launch/legendary/{app_name}")];
                        if added_ids.insert(format!("heroic_{app_name}")) {
                            result.push(MenuApp {
                                id: format!("heroic_{app_name}"),
                                name: title.to_string(),
                                icon,
                                exec,
                            });
                        }
                    }
                }
            }
        }

        // 2. Scan Steam installed games from .acf files
        let steam_apps_dir = home_dir.join(".local/share/Steam/steamapps");
        if let Ok(entries) = fs::read_dir(&steam_apps_dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.file_name().and_then(|s| s.to_str()).map_or(false, |s| s.starts_with("appmanifest_") && s.ends_with(".acf")) {
                    if let Ok(content) = fs::read_to_string(&path) {
                        let mut appid = String::new();
                        let mut name = String::new();
                        for line in content.lines() {
                            let trimmed = line.trim();
                            if trimmed.starts_with("\"appid\"") {
                                if let Some(val) = trimmed.split('"').nth(3) {
                                    appid = val.to_string();
                                }
                            } else if trimmed.starts_with("\"name\"") {
                                if let Some(val) = trimmed.split('"').nth(3) {
                                    name = val.to_string();
                                }
                            }
                        }
                        if !appid.is_empty() && !name.is_empty() {
                            if !name.contains("Steamworks") && !name.contains("Proton") && !name.contains("Runtime") {
                                let icon = format!("steam_icon_{appid}");
                                let exec = vec!["steam".to_string(), format!("steam://rungameid/{appid}")];
                                if added_ids.insert(format!("steam_{appid}")) {
                                    result.push(MenuApp {
                                        id: format!("steam_{appid}"),
                                        name,
                                        icon,
                                        exec,
                                    });
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    // 3. Scan Minecraft SKlauncher if present
    let mc_jar = PathBuf::from(&home).join("Minecraft/SKlauncher-3.2.18.jar");
    if mc_jar.exists() {
        if added_ids.insert("sklauncher_minecraft".to_string()) {
            result.push(MenuApp {
                id: "sklauncher_minecraft".to_string(),
                name: "Minecraft".to_string(),
                icon: format!("{home}/.local/share/icons/sklauncher.png"),
                exec: vec!["/usr/bin/java".to_string(), "-jar".to_string(), mc_jar.to_string_lossy().to_string()],
            });
        }
    }

    // 4. Scan Outside / Wine game scripts if present
    let hercules_sh = PathBuf::from(&home).join("Downloads/hercules/run_game.sh");
    if hercules_sh.exists() {
        if added_ids.insert("outside_hercules".to_string()) {
            result.push(MenuApp {
                id: "outside_hercules".to_string(),
                name: "Disney's Hercules".to_string(),
                icon: format!("{home}/.local/share/icons/hercules.png"),
                exec: vec!["bash".to_string(), hercules_sh.to_string_lossy().to_string()],
            });
        }
    }

    // 5. Scan .desktop files in user applications directory for additional games
    let dirs = [
        format!("{home}/.local/share/applications"),
        "/usr/share/applications".to_string(),
    ];
    let mut scanned_map: HashMap<String, MenuApp> = HashMap::new();
    for d in &dirs {
        let p = Path::new(d);
        if p.exists() {
            collect_desktop_files(p, &mut scanned_map);
        }
    }

    for (_, app) in scanned_map {
        if result.len() >= TOTAL_MENU_APPS {
            break;
        }
        if added_ids.insert(app.id.clone()) {
            result.push(app);
        }
    }

    result.truncate(TOTAL_MENU_APPS);
    result
}


fn collect_desktop_files(dir: &Path, out: &mut HashMap<String, MenuApp>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };

    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file() && path.extension().and_then(|s| s.to_str()) == Some("desktop") {
            if let Some(app) = parse_desktop_file(&path) {
                let id = path.file_stem().unwrap().to_string_lossy().to_string();
                out.entry(id).or_insert(app);
            }
        }
    }
}

fn parse_desktop_file(path: &Path) -> Option<MenuApp> {
    let file = File::open(path).ok()?;
    let reader = std::io::BufReader::new(file);

    let mut name = String::new();
    let mut exec_raw = String::new();
    let mut icon = String::new();
    let mut nodisplay = false;
    let mut is_app = false;
    let mut in_desktop_entry = false;

    for line in reader.lines().flatten() {
        let line = line.trim();
        if line.starts_with('[') {
            in_desktop_entry = line == "[Desktop Entry]";
            continue;
        }
        if !in_desktop_entry {
            continue;
        }

        if let Some(val) = line.strip_prefix("Name=") {
            if name.is_empty() {
                name = val.trim().to_string();
            }
        } else if let Some(val) = line.strip_prefix("Exec=") {
            if exec_raw.is_empty() {
                exec_raw = val.trim().to_string();
            }
        } else if let Some(val) = line.strip_prefix("Icon=") {
            if icon.is_empty() {
                icon = val.trim().to_string();
            }
        } else if line == "NoDisplay=true" || line == "Hidden=true" {
            nodisplay = true;
        } else if let Some(val) = line.strip_prefix("Terminal=") {
            if val.trim().eq_ignore_ascii_case("true") {
                nodisplay = false;
            }
        } else if let Some(val) = line.strip_prefix("Type=") {
            if val.trim() == "Application" {
                is_app = true;
            }
        }
    }

    if nodisplay || !is_app || name.is_empty() || exec_raw.is_empty() {
        return None;
    }

    // Clean Exec tokens (strip %u, %F, %U, @@, etc.)
    let tokens: Vec<String> = exec_raw
        .split_whitespace()
        .filter(|t| !t.starts_with('%') && !t.starts_with("@@") && *t != "--")
        .map(|s| s.to_string())
        .collect();

    if tokens.is_empty() {
        return None;
    }

    let id = path
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .to_string();

    Some(MenuApp {
        id,
        name,
        icon: if icon.is_empty() { "application-default-icon".to_string() } else { icon },
        exec: tokens,
    })
}
