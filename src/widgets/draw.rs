#![allow(clippy::too_many_arguments, clippy::field_reassign_with_default)]

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use fontdue::{Font, FontSettings, Metrics};

pub static GLYPH_CACHE_HITS: AtomicU64 = AtomicU64::new(0);
pub static GLYPH_CACHE_MISSES: AtomicU64 = AtomicU64::new(0);
use tiny_skia::{
    Color, FillRule, Mask, Paint, PathBuilder, PixmapMut, PremultipliedColorU8, Rect, Stroke, Transform,
};

use crate::theme::NeobrutalistPalette;
use super::card::{ButtonPressState, WidgetAction};

pub const CARD_RADIUS: f32 = 14.0;

#[inline]
pub fn rect_contains(r: &Rect, x: f32, y: f32) -> bool {
    x >= r.left() && x <= r.right() && y >= r.top() && y <= r.bottom()
}

pub fn append_rounded_rect(pb: &mut tiny_skia::PathBuilder, x: f32, y: f32, w: f32, h: f32, r: f32) {
    let r = r.min(w / 2.0).min(h / 2.0).max(0.0);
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
}

pub fn build_rounded_rect(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<tiny_skia::Path> {
    let mut pb = PathBuilder::new();
    append_rounded_rect(&mut pb, x, y, w, h, r);
    pb.finish()
}

pub fn render_card_background(
    pixmap: &mut PixmapMut,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    alpha: f32,
    mask: Option<&Mask>,
) {
    if let Some(p) = build_rounded_rect(x, y, w, h, 10.0) {
        let mut paint = Paint::default();
        paint.anti_alias = true;
        paint.set_color_rgba8(255, 255, 255, (14.0 * alpha) as u8);
        pixmap.fill_path(&p, &paint, FillRule::Winding, Transform::identity(), mask);

        let mut border = Paint::default();
        border.anti_alias = true;
        border.set_color_rgba8(255, 255, 255, (28.0 * alpha) as u8);
        let mut stroke = Stroke::default();
        stroke.width = 1.0;
        pixmap.stroke_path(&p, &border, &stroke, Transform::identity(), mask);
    }
}

pub fn render_button_frame(
    pixmap: &mut PixmapMut,
    r: &Rect,
    action: Option<WidgetAction>,
    palette: &NeobrutalistPalette,
    alpha: f32,
    disabled: bool,
    hover_opacities: &HashMap<WidgetAction, f32>,
    button_press_states: &HashMap<WidgetAction, ButtonPressState>,
    mask: Option<&Mask>,
) {
    if disabled {
        if let Some(p) = build_rounded_rect(r.left(), r.top(), r.width(), r.height(), 7.0) {
            let mut paint = Paint::default();
            paint.anti_alias = true;
            paint.set_color_rgba8(255, 255, 255, (8.0 * alpha) as u8);
            pixmap.fill_path(&p, &paint, FillRule::Winding, Transform::identity(), mask);

            let mut border = Paint::default();
            border.anti_alias = true;
            border.set_color_rgba8(255, 255, 255, (18.0 * alpha) as u8);
            let mut stroke = Stroke::default();
            stroke.width = 1.0;
            pixmap.stroke_path(&p, &border, &stroke, Transform::identity(), mask);
        }
        return;
    }

    let hover_amt = action
        .and_then(|a| hover_opacities.get(&a).copied())
        .unwrap_or(0.0);
    let press_scale = action
        .and_then(|a| button_press_states.get(&a).map(|s| s.scale))
        .unwrap_or(1.0);

    let cx = r.left() + r.width() / 2.0;
    let cy = r.top() + r.height() / 2.0;

    let transform = if (press_scale - 1.0).abs() > 0.002 {
        Transform::from_row(
            press_scale,
            0.0,
            0.0,
            press_scale,
            cx * (1.0 - press_scale),
            cy * (1.0 - press_scale),
        )
    } else {
        Transform::identity()
    };

    if let Some(p) = build_rounded_rect(r.left(), r.top(), r.width(), r.height(), 7.0) {
        let mut paint = Paint::default();
        paint.anti_alias = true;
        let fill_alpha = 18.0 + 34.0 * hover_amt;
        paint.set_color_rgba8(255, 255, 255, (fill_alpha * alpha) as u8);
        pixmap.fill_path(&p, &paint, FillRule::Winding, transform, mask);

        let mut border = Paint::default();
        border.anti_alias = true;
        let ar = (palette.accent_primary.red() * 255.0) as u8;
        let ag = (palette.accent_primary.green() * 255.0) as u8;
        let ab = (palette.accent_primary.blue() * 255.0) as u8;

        let br = (255.0 * (1.0 - hover_amt) + ar as f32 * hover_amt) as u8;
        let bg = (255.0 * (1.0 - hover_amt) + ag as f32 * hover_amt) as u8;
        let bb = (255.0 * (1.0 - hover_amt) + ab as f32 * hover_amt) as u8;
        let b_alpha = 36.0 + 200.0 * hover_amt;
        border.set_color_rgba8(br, bg, bb, (b_alpha * alpha) as u8);

        let mut stroke = Stroke::default();
        stroke.width = 1.0 + 0.4 * hover_amt;
        pixmap.stroke_path(&p, &border, &stroke, transform, mask);
    }
}

pub struct SliderBar;

impl SliderBar {
    pub fn render_progress_bar(
        pixmap: &mut PixmapMut,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        pct: f32,
        palette: &NeobrutalistPalette,
        alpha: f32,
        mask: Option<&Mask>,
    ) {
        let radius = h / 2.0;

        if let Some(tp) = build_rounded_rect(x, y, w, h, radius) {
            let mut track_paint = Paint::default();
            track_paint.anti_alias = true;
            track_paint.set_color_rgba8(255, 255, 255, (22.0 * alpha) as u8);
            pixmap.fill_path(&tp, &track_paint, FillRule::Winding, Transform::identity(), mask);
        }

        let fill_w = (w * pct.clamp(0.0, 1.0)).max(radius * 2.0);
        if let Some(fp) = build_rounded_rect(x, y, fill_w, h, radius) {
            let mut fill_paint = Paint::default();
            fill_paint.anti_alias = true;
            let ar = (palette.accent_primary.red() * 255.0) as u8;
            let ag = (palette.accent_primary.green() * 255.0) as u8;
            let ab = (palette.accent_primary.blue() * 255.0) as u8;
            fill_paint.set_color_rgba8(ar, ag, ab, (235.0 * alpha) as u8);
            pixmap.fill_path(&fp, &fill_paint, FillRule::Winding, Transform::identity(), mask);
        }
    }

    pub fn render_volume_bar(
        pixmap: &mut PixmapMut,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        vol_pct: f32,
        ghost_vol: f32,
        muted: bool,
        palette: &NeobrutalistPalette,
        alpha: f32,
        hover_amt: f32,
        press_scale: f32,
        mask: Option<&Mask>,
    ) {
        let radius = h / 2.0;

        if let Some(tp) = build_rounded_rect(x, y, w, h, radius) {
            let mut track_paint = Paint::default();
            track_paint.anti_alias = true;
            if muted {
                track_paint.set_color_rgba8(48, 22, 24, (200.0 * alpha) as u8);
            } else {
                let track_alpha = 22.0 + 16.0 * hover_amt;
                track_paint.set_color_rgba8(255, 255, 255, (track_alpha * alpha) as u8);
            }
            pixmap.fill_path(&tp, &track_paint, FillRule::Winding, Transform::identity(), mask);

            if muted {
                let mut track_border = Paint::default();
                track_border.anti_alias = true;
                let border_a = (180.0 + 40.0 * hover_amt).min(255.0);
                track_border.set_color_rgba8(235, 85, 85, (border_a * alpha) as u8);
                let mut stroke = Stroke::default();
                stroke.width = 1.2 + 0.3 * hover_amt;
                pixmap.stroke_path(&tp, &track_border, &stroke, Transform::identity(), mask);
            } else if hover_amt > 0.02 {
                let mut track_border = Paint::default();
                track_border.anti_alias = true;
                let ar = (palette.accent_primary.red() * 255.0) as u8;
                let ag = (palette.accent_primary.green() * 255.0) as u8;
                let ab = (palette.accent_primary.blue() * 255.0) as u8;
                track_border.set_color_rgba8(ar, ag, ab, (140.0 * hover_amt * alpha) as u8);
                let mut stroke = Stroke::default();
                stroke.width = 1.0;
                pixmap.stroke_path(&tp, &track_border, &stroke, Transform::identity(), mask);
            }
        }

        if muted {
            let ghost_pct = ghost_vol.clamp(0.0, 1.0);
            let fill_w = (w * ghost_pct).max(radius * 2.0);
            if let Some(fp) = build_rounded_rect(x, y, fill_w, h, radius) {
                let mut ghost_paint = Paint::default();
                ghost_paint.anti_alias = true;
                ghost_paint.set_color_rgba8(235, 85, 85, (85.0 * alpha) as u8);
                pixmap.fill_path(&fp, &ghost_paint, FillRule::Winding, Transform::identity(), mask);
            }
        } else {
            let fill_w = (w * vol_pct.clamp(0.0, 1.0)).max(radius * 2.0);
            if let Some(fp) = build_rounded_rect(x, y, fill_w, h, radius) {
                let mut fill_paint = Paint::default();
                fill_paint.anti_alias = true;
                let ar = (palette.accent_primary.red() * 255.0) as u8;
                let ag = (palette.accent_primary.green() * 255.0) as u8;
                let ab = (palette.accent_primary.blue() * 255.0) as u8;
                let fill_alpha = (235.0 + 20.0 * hover_amt).min(255.0);
                fill_paint.set_color_rgba8(ar, ag, ab, (fill_alpha * alpha) as u8);
                pixmap.fill_path(&fp, &fill_paint, FillRule::Winding, Transform::identity(), mask);
            }
        }

        // Thumb Knob (draggable handle with tactile hover/press animations)
        let base_thumb_r = 6.0;
        let effective_thumb_r = base_thumb_r * (1.0 + 0.22 * hover_amt) * press_scale;
        let active_pct = if muted { ghost_vol } else { vol_pct }.clamp(0.0, 1.0);
        let thumb_x = (x + w * active_pct).clamp(x + effective_thumb_r, x + w - effective_thumb_r);
        let thumb_cy = y + h / 2.0;

        // Hover halo glow around thumb
        if hover_amt > 0.05 {
            let halo_r = effective_thumb_r + 4.5 * hover_amt;
            if let Some(hp) = build_rounded_rect(
                thumb_x - halo_r,
                thumb_cy - halo_r,
                halo_r * 2.0,
                halo_r * 2.0,
                halo_r,
            ) {
                let mut halo_paint = Paint::default();
                halo_paint.anti_alias = true;
                let (hr, hg, hb) = if muted {
                    (235, 85, 85)
                } else {
                    (
                        (palette.accent_primary.red() * 255.0) as u8,
                        (palette.accent_primary.green() * 255.0) as u8,
                        (palette.accent_primary.blue() * 255.0) as u8,
                    )
                };
                halo_paint.set_color_rgba8(hr, hg, hb, (55.0 * hover_amt * alpha) as u8);
                pixmap.fill_path(&hp, &halo_paint, FillRule::Winding, Transform::identity(), mask);
            }
        }

        // Thumb drop shadow
        let shadow_offset = 1.0 + 0.6 * hover_amt;
        if let Some(sp) = build_rounded_rect(
            thumb_x - effective_thumb_r,
            thumb_cy - effective_thumb_r + shadow_offset,
            effective_thumb_r * 2.0,
            effective_thumb_r * 2.0,
            effective_thumb_r,
        ) {
            let mut shadow_paint = Paint::default();
            shadow_paint.anti_alias = true;
            let shadow_alpha = 70.0 + 25.0 * hover_amt;
            shadow_paint.set_color_rgba8(0, 0, 0, (shadow_alpha * alpha) as u8);
            pixmap.fill_path(&sp, &shadow_paint, FillRule::Winding, Transform::identity(), mask);
        }

        // Thumb circular body
        if let Some(tp) = build_rounded_rect(
            thumb_x - effective_thumb_r,
            thumb_cy - effective_thumb_r,
            effective_thumb_r * 2.0,
            effective_thumb_r * 2.0,
            effective_thumb_r,
        ) {
            let mut thumb_paint = Paint::default();
            thumb_paint.anti_alias = true;
            if muted {
                thumb_paint.set_color_rgba8(240, 105, 105, (230.0 * alpha) as u8);
            } else {
                thumb_paint.set_color_rgba8(255, 255, 255, (250.0 * alpha) as u8);
            }
            pixmap.fill_path(&tp, &thumb_paint, FillRule::Winding, Transform::identity(), mask);

            let mut border_paint = Paint::default();
            border_paint.anti_alias = true;
            border_paint.set_color_rgba8(25, 25, 30, (190.0 * alpha) as u8);
            let mut stroke = Stroke::default();
            stroke.width = 1.0 + 0.2 * hover_amt;
            pixmap.stroke_path(&tp, &border_paint, &stroke, Transform::identity(), mask);
        }
    }

    pub fn render_slider(
        pixmap: &mut PixmapMut,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        pct: f32,
        thumb_r: f32,
        accent_color: Option<Color>,
        palette: &NeobrutalistPalette,
        alpha: f32,
        hover_amt: f32,
        press_scale: f32,
        mask: Option<&Mask>,
    ) {
        let radius = h / 2.0;

        if let Some(tp) = build_rounded_rect(x, y, w, h, radius) {
            let mut track_paint = Paint::default();
            track_paint.anti_alias = true;
            let track_alpha = 24.0 + 16.0 * hover_amt;
            track_paint.set_color_rgba8(255, 255, 255, (track_alpha * alpha) as u8);
            pixmap.fill_path(&tp, &track_paint, FillRule::Winding, Transform::identity(), mask);

            if hover_amt > 0.02 {
                let mut track_border = Paint::default();
                track_border.anti_alias = true;
                let ar = (palette.accent_primary.red() * 255.0) as u8;
                let ag = (palette.accent_primary.green() * 255.0) as u8;
                let ab = (palette.accent_primary.blue() * 255.0) as u8;
                track_border.set_color_rgba8(ar, ag, ab, (140.0 * hover_amt * alpha) as u8);
                let mut stroke = Stroke::default();
                stroke.width = 1.0;
                pixmap.stroke_path(&tp, &track_border, &stroke, Transform::identity(), mask);
            }
        }

        let clamped_pct = pct.clamp(0.0, 1.0);
        let fill_w = (w * clamped_pct).max(radius * 2.0);
        if let Some(fp) = build_rounded_rect(x, y, fill_w, h, radius) {
            let mut fill_paint = Paint::default();
            fill_paint.anti_alias = true;
            let fill_col = accent_color.unwrap_or_else(|| {
                let ar = (palette.accent_primary.red() * 255.0) as u8;
                let ag = (palette.accent_primary.green() * 255.0) as u8;
                let ab = (palette.accent_primary.blue() * 255.0) as u8;
                Color::from_rgba8(ar, ag, ab, (235.0 * alpha) as u8)
            });
            let fa = ((fill_col.alpha() * 255.0 + 20.0 * hover_amt).min(255.0) * alpha) as u8;
            fill_paint.set_color_rgba8(
                (fill_col.red() * 255.0) as u8,
                (fill_col.green() * 255.0) as u8,
                (fill_col.blue() * 255.0) as u8,
                fa,
            );
            pixmap.fill_path(&fp, &fill_paint, FillRule::Winding, Transform::identity(), mask);
        }

        let effective_thumb_r = thumb_r * (1.0 + 0.22 * hover_amt) * press_scale;
        let thumb_x = (x + w * clamped_pct).clamp(x + effective_thumb_r, x + w - effective_thumb_r);
        let thumb_cy = y + h / 2.0;

        // Hover halo glow around thumb
        if hover_amt > 0.05 {
            let halo_r = effective_thumb_r + 4.5 * hover_amt;
            if let Some(hp) = build_rounded_rect(
                thumb_x - halo_r,
                thumb_cy - halo_r,
                halo_r * 2.0,
                halo_r * 2.0,
                halo_r,
            ) {
                let mut halo_paint = Paint::default();
                halo_paint.anti_alias = true;
                let ar = (palette.accent_primary.red() * 255.0) as u8;
                let ag = (palette.accent_primary.green() * 255.0) as u8;
                let ab = (palette.accent_primary.blue() * 255.0) as u8;
                halo_paint.set_color_rgba8(ar, ag, ab, (55.0 * hover_amt * alpha) as u8);
                pixmap.fill_path(&hp, &halo_paint, FillRule::Winding, Transform::identity(), mask);
            }
        }

        // Thumb drop shadow
        let shadow_offset = 1.0 + 0.6 * hover_amt;
        if let Some(sp) = build_rounded_rect(
            thumb_x - effective_thumb_r,
            thumb_cy - effective_thumb_r + shadow_offset,
            effective_thumb_r * 2.0,
            effective_thumb_r * 2.0,
            effective_thumb_r,
        ) {
            let mut shadow_paint = Paint::default();
            shadow_paint.anti_alias = true;
            let shadow_alpha = 70.0 + 25.0 * hover_amt;
            shadow_paint.set_color_rgba8(0, 0, 0, (shadow_alpha * alpha) as u8);
            pixmap.fill_path(&sp, &shadow_paint, FillRule::Winding, Transform::identity(), mask);
        }

        // Thumb circular body
        if let Some(tp) = build_rounded_rect(
            thumb_x - effective_thumb_r,
            thumb_cy - effective_thumb_r,
            effective_thumb_r * 2.0,
            effective_thumb_r * 2.0,
            effective_thumb_r,
        ) {
            let mut thumb_paint = Paint::default();
            thumb_paint.anti_alias = true;
            thumb_paint.set_color_rgba8(255, 255, 255, (250.0 * alpha) as u8);
            pixmap.fill_path(&tp, &thumb_paint, FillRule::Winding, Transform::identity(), mask);

            let mut border_paint = Paint::default();
            border_paint.anti_alias = true;
            border_paint.set_color_rgba8(25, 25, 30, (190.0 * alpha) as u8);
            let mut stroke = Stroke::default();
            stroke.width = 1.0 + 0.2 * hover_amt;
            pixmap.stroke_path(&tp, &border_paint, &stroke, Transform::identity(), mask);
        }
    }

    pub fn render_load_bar(
        pixmap: &mut PixmapMut,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        pct: f32,
        palette: &NeobrutalistPalette,
        alpha: f32,
        mask: Option<&Mask>,
    ) {
        let radius = h / 2.0;

        if let Some(tp) = build_rounded_rect(x, y, w, h, radius) {
            let mut track_paint = Paint::default();
            track_paint.anti_alias = true;
            track_paint.set_color_rgba8(255, 255, 255, (22.0 * alpha) as u8);
            pixmap.fill_path(&tp, &track_paint, FillRule::Winding, Transform::identity(), mask);
        }

        let fill_w = (w * pct.clamp(0.0, 1.0)).max(radius * 2.0);
        if let Some(fp) = build_rounded_rect(x, y, fill_w, h, radius) {
            let mut fill_paint = Paint::default();
            fill_paint.anti_alias = true;

            let ar = palette.accent_primary.red();
            let ag = palette.accent_primary.green();
            let ab = palette.accent_primary.blue();

            let (r, g, b) = if pct <= 0.60 {
                (ar, ag, ab)
            } else if pct <= 0.85 {
                let t = (pct - 0.60) / 0.25;
                let (target_r, target_g, target_b) = (242.0 / 255.0, 175.0 / 255.0, 55.0 / 255.0);
                (
                    ar + (target_r - ar) * t,
                    ag + (target_g - ag) * t,
                    ab + (target_b - ab) * t,
                )
            } else {
                let t = ((pct - 0.85) / 0.15).min(1.0);
                let (start_r, start_g, start_b) = (242.0 / 255.0, 175.0 / 255.0, 55.0 / 255.0);
                let (target_r, target_g, target_b) = (240.0 / 255.0, 75.0 / 255.0, 75.0 / 255.0);
                (
                    start_r + (target_r - start_r) * t,
                    start_g + (target_g - start_g) * t,
                    start_b + (target_b - start_b) * t,
                )
            };

            fill_paint.set_color_rgba8(
                (r * 255.0) as u8,
                (g * 255.0) as u8,
                (b * 255.0) as u8,
                (240.0 * alpha) as u8,
            );
            pixmap.fill_path(&fp, &fill_paint, FillRule::Winding, Transform::identity(), mask);
        }
    }
}

#[derive(Clone)]
struct CachedGlyph {
    metrics: Metrics,
    bitmap: Vec<u8>,
}

pub struct FontEngine {
    pub regular: Font,
    pub bold: Font,
    pub clip_rect: Cell<Option<Rect>>,
    glyph_cache: RefCell<HashMap<(char, u32, bool), CachedGlyph>>,
}

impl FontEngine {
    pub fn load() -> Option<Self> {
        let regular_candidates = [
            // Arch / Manjaro
            "/usr/share/fonts/noto/NotoSans-Regular.ttf",
            "/usr/share/fonts/TTF/JetBrainsMono-Regular.ttf",
            "/usr/share/fonts/TTF/JetBrainsMonoNerdFont-Regular.ttf",
            "/usr/share/fonts/liberation/LiberationSans-Regular.ttf",
            // Debian / Ubuntu
            "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
            // Fedora / openSUSE
            "/usr/share/fonts/google-noto/NotoSans-Regular.ttf",
            "/usr/share/fonts/liberation-sans/LiberationSans-Regular.ttf",
            "/usr/share/fonts/dejavu-sans-fonts/DejaVuSans.ttf",
        ];

        let bold_candidates = [
            "/usr/share/fonts/TTF/JetBrainsMono-Bold.ttf",
            "/usr/share/fonts/TTF/JetBrainsMonoNerdFont-Bold.ttf",
            "/usr/share/fonts/noto/NotoSans-Bold.ttf",
            "/usr/share/fonts/liberation/LiberationSans-Bold.ttf",
            "/usr/share/fonts/truetype/noto/NotoSans-Bold.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationSans-Bold.ttf",
            "/usr/share/fonts/google-noto/NotoSans-Bold.ttf",
            "/usr/share/fonts/liberation-sans/LiberationSans-Bold.ttf",
            "/usr/share/fonts/dejavu-sans-fonts/DejaVuSans-Bold.ttf",
        ];

        let reg_data = crate::paths::resolve_font_bytes(
            &regular_candidates,
            &["Noto Sans:regular", "sans-serif:regular", "monospace:regular"],
        )?;
        let bold_data = crate::paths::resolve_font_bytes(
            &bold_candidates,
            &["Noto Sans:bold", "sans-serif:bold", "monospace:bold"],
        )
        .unwrap_or_else(|| reg_data.clone());

        let regular = Font::from_bytes(reg_data, FontSettings::default()).ok()?;
        let bold = Font::from_bytes(bold_data, FontSettings::default()).ok()?;

        Some(Self {
            regular,
            bold,
            clip_rect: Cell::new(None),
            glyph_cache: RefCell::new(HashMap::with_capacity(256)),
        })
    }

    pub fn set_clip(&self, clip: Option<Rect>) {
        self.clip_rect.set(clip);
    }

    #[allow(dead_code)]
    pub fn clip(&self) -> Option<Rect> {
        self.clip_rect.get()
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
            let key = (ch, (px_size * 10.0).round() as u32, use_bold);
            let mut cache = self.glyph_cache.borrow_mut();
            if cache.contains_key(&key) {
                GLYPH_CACHE_HITS.fetch_add(1, Ordering::Relaxed);
            } else {
                GLYPH_CACHE_MISSES.fetch_add(1, Ordering::Relaxed);
                if cache.len() >= 512 {
                    cache.clear();
                }
                let (metrics, bitmap) = font.rasterize(ch, px_size);
                cache.insert(key, CachedGlyph { metrics, bitmap });
            }
            let glyph = cache.get(&key).unwrap();
            let metrics = glyph.metrics;
            let bitmap = &glyph.bitmap;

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

                        // Manual viewport clipping for fontdue rasterization
                        if let Some(clip) = self.clip_rect.get() {
                            if (py as f32) < clip.top()
                                || (py as f32) >= clip.bottom()
                                || (px as f32) < clip.left()
                                || (px as f32) >= clip.right()
                            {
                                continue;
                            }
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

    pub fn draw_text_right(
        &self,
        pixmap: &mut PixmapMut,
        text: &str,
        right_x: f32,
        baseline_y: f32,
        px_size: f32,
        color: Color,
        use_bold: bool,
    ) -> f32 {
        let total_w = self.measure_text(text, px_size, use_bold);
        let start_x = right_x - total_w;
        self.draw_text(pixmap, text, start_x, baseline_y, px_size, color, use_bold);
        start_x
    }

    pub fn draw_text_center(
        &self,
        pixmap: &mut PixmapMut,
        text: &str,
        center_x: f32,
        baseline_y: f32,
        px_size: f32,
        color: Color,
        use_bold: bool,
    ) {
        let total_w = self.measure_text(text, px_size, use_bold);
        let start_x = center_x - total_w / 2.0;
        self.draw_text(pixmap, text, start_x, baseline_y, px_size, color, use_bold);
    }

    pub fn measure_text(&self, text: &str, px_size: f32, use_bold: bool) -> f32 {
        let font = if use_bold { &self.bold } else { &self.regular };
        let mut width = 0.0;
        let cache = self.glyph_cache.borrow();
        for ch in text.chars() {
            let key = (ch, (px_size * 10.0).round() as u32, use_bold);
            if let Some(g) = cache.get(&key) {
                GLYPH_CACHE_HITS.fetch_add(1, Ordering::Relaxed);
                width += g.metrics.advance_width;
            } else {
                GLYPH_CACHE_MISSES.fetch_add(1, Ordering::Relaxed);
                let metrics = font.metrics(ch, px_size);
                width += metrics.advance_width;
            }
        }
        width
    }
}

// --- VECTOR ICONS (STRICTLY NO EMOJIS) ---
pub fn draw_camera_icon(
    pixmap: &mut PixmapMut,
    cx: f32,
    cy: f32,
    scale: f32,
    alpha: f32,
    mask: Option<&Mask>,
) {
    let transform = if (scale - 1.0).abs() > 0.002 {
        Transform::from_row(scale, 0.0, 0.0, scale, cx * (1.0 - scale), cy * (1.0 - scale))
    } else {
        Transform::identity()
    };

    let mut paint = Paint::default();
    paint.anti_alias = true;
    paint.set_color_rgba8(255, 255, 255, (225.0 * alpha) as u8);
    let mut stroke = Stroke::default();
    stroke.width = 1.3;

    // Camera body
    if let Some(body) = build_rounded_rect(cx - 7.0, cy - 4.0, 14.0, 9.5, 2.0) {
        pixmap.stroke_path(&body, &paint, &stroke, transform, mask);
    }
    // Top bump / flash
    let bump = Rect::from_xywh(cx - 4.0, cy - 6.0, 4.5, 2.0).unwrap();
    pixmap.fill_rect(bump, &paint, transform, mask);
    // Center lens
    if let Some(lens) = build_rounded_rect(cx - 2.5, cy - 1.7, 5.0, 5.0, 2.5) {
        pixmap.stroke_path(&lens, &paint, &stroke, transform, mask);
    }
}

pub fn draw_search_icon(
    pixmap: &mut PixmapMut,
    cx: f32,
    cy: f32,
    scale: f32,
    alpha: f32,
    mask: Option<&Mask>,
) {
    let transform = if (scale - 1.0).abs() > 0.002 {
        Transform::from_row(scale, 0.0, 0.0, scale, cx * (1.0 - scale), cy * (1.0 - scale))
    } else {
        Transform::identity()
    };

    let mut paint = Paint::default();
    paint.anti_alias = true;
    paint.set_color_rgba8(255, 255, 255, (225.0 * alpha) as u8);
    let mut stroke = Stroke::default();
    stroke.width = 1.4;

    // Magnifier lens circle
    if let Some(lens) = build_rounded_rect(cx - 5.5, cy - 5.5, 8.5, 8.5, 4.25) {
        pixmap.stroke_path(&lens, &paint, &stroke, transform, mask);
    }
    // Handle line
    let mut pb = PathBuilder::new();
    pb.move_to(cx + 1.5, cy + 1.5);
    pb.line_to(cx + 5.5, cy + 5.5);
    if let Some(p) = pb.finish() {
        let mut s = Stroke::default();
        s.width = 1.7;
        pixmap.stroke_path(&p, &paint, &s, transform, mask);
    }
}

pub fn draw_terminal_icon(
    pixmap: &mut PixmapMut,
    cx: f32,
    cy: f32,
    scale: f32,
    alpha: f32,
    mask: Option<&Mask>,
) {
    let transform = if (scale - 1.0).abs() > 0.002 {
        Transform::from_row(scale, 0.0, 0.0, scale, cx * (1.0 - scale), cy * (1.0 - scale))
    } else {
        Transform::identity()
    };

    let mut paint = Paint::default();
    paint.anti_alias = true;
    paint.set_color_rgba8(255, 255, 255, (225.0 * alpha) as u8);
    let mut stroke = Stroke::default();
    stroke.width = 1.5;

    // Prompt chevron `>`
    let mut pb = PathBuilder::new();
    pb.move_to(cx - 5.5, cy - 4.5);
    pb.line_to(cx - 1.5, cy - 1.0);
    pb.line_to(cx - 5.5, cy + 2.5);
    if let Some(p) = pb.finish() {
        pixmap.stroke_path(&p, &paint, &stroke, transform, mask);
    }

    // Underscore cursor `_`
    let cursor = Rect::from_xywh(cx + 0.5, cy + 1.5, 5.0, 1.8).unwrap();
    pixmap.fill_rect(cursor, &paint, transform, mask);
}

pub fn draw_lock_icon(
    pixmap: &mut PixmapMut,
    cx: f32,
    cy: f32,
    scale: f32,
    alpha: f32,
    mask: Option<&Mask>,
) {
    let transform = if (scale - 1.0).abs() > 0.002 {
        Transform::from_row(scale, 0.0, 0.0, scale, cx * (1.0 - scale), cy * (1.0 - scale))
    } else {
        Transform::identity()
    };

    let mut paint = Paint::default();
    paint.anti_alias = true;
    paint.set_color_rgba8(255, 255, 255, (225.0 * alpha) as u8);

    // Padlock body
    if let Some(body) = build_rounded_rect(cx - 5.0, cy - 1.0, 10.0, 7.5, 1.8) {
        pixmap.fill_path(&body, &paint, FillRule::Winding, transform, mask);
    }

    // Shackle arch
    let mut pb = PathBuilder::new();
    pb.move_to(cx - 3.2, cy - 1.0);
    pb.line_to(cx - 3.2, cy - 3.8);
    pb.cubic_to(cx - 3.2, cy - 6.2, cx + 3.2, cy - 6.2, cx + 3.2, cy - 3.8);
    pb.line_to(cx + 3.2, cy - 1.0);
    if let Some(p) = pb.finish() {
        let mut stroke = Stroke::default();
        stroke.width = 1.4;
        pixmap.stroke_path(&p, &paint, &stroke, transform, mask);
    }
}

pub fn draw_generic_action_icon(
    pixmap: &mut PixmapMut,
    cx: f32,
    cy: f32,
    scale: f32,
    alpha: f32,
    mask: Option<&Mask>,
) {
    let mut paint = Paint::default();
    paint.anti_alias = true;
    paint.set_color_rgba8(255, 255, 255, (220.0 * alpha) as u8);

    let s = 2.5 * scale;
    let offset = 4.0 * scale;
    let dots = [
        (cx - offset, cy - offset),
        (cx + offset, cy - offset),
        (cx - offset, cy + offset),
        (cx + offset, cy + offset),
    ];
    for (dx, dy) in dots {
        if let Some(r) = build_rounded_rect(dx - s / 2.0, dy - s / 2.0, s, s, 0.8) {
            pixmap.fill_path(&r, &paint, FillRule::Winding, Transform::identity(), mask);
        }
    }
}

pub fn draw_play_icon(
    pixmap: &mut PixmapMut,
    cx: f32,
    cy: f32,
    scale: f32,
    alpha: f32,
    mask: Option<&Mask>,
) {
    let transform = if (scale - 1.0).abs() > 0.002 {
        Transform::from_row(scale, 0.0, 0.0, scale, cx * (1.0 - scale), cy * (1.0 - scale))
    } else {
        Transform::identity()
    };

    let mut paint = Paint::default();
    paint.anti_alias = true;
    paint.set_color_rgba8(255, 255, 255, (240.0 * alpha) as u8);

    let mut pb = PathBuilder::new();
    pb.move_to(cx - 4.5, cy - 6.5);
    pb.line_to(cx + 6.5, cy);
    pb.line_to(cx - 4.5, cy + 6.5);
    pb.close();

    if let Some(p) = pb.finish() {
        pixmap.fill_path(&p, &paint, FillRule::Winding, transform, mask);
    }
}

pub fn draw_pause_icon(
    pixmap: &mut PixmapMut,
    cx: f32,
    cy: f32,
    scale: f32,
    alpha: f32,
    mask: Option<&Mask>,
) {
    let transform = if (scale - 1.0).abs() > 0.002 {
        Transform::from_row(scale, 0.0, 0.0, scale, cx * (1.0 - scale), cy * (1.0 - scale))
    } else {
        Transform::identity()
    };

    let mut paint = Paint::default();
    paint.anti_alias = true;
    paint.set_color_rgba8(255, 255, 255, (240.0 * alpha) as u8);

    let bar1 = Rect::from_xywh(cx - 5.5, cy - 6.5, 3.5, 13.0).unwrap();
    let bar2 = Rect::from_xywh(cx + 2.0, cy - 6.5, 3.5, 13.0).unwrap();
    pixmap.fill_rect(bar1, &paint, transform, mask);
    pixmap.fill_rect(bar2, &paint, transform, mask);
}

pub fn draw_prev_icon(
    pixmap: &mut PixmapMut,
    cx: f32,
    cy: f32,
    scale: f32,
    alpha: f32,
    mask: Option<&Mask>,
) {
    let transform = if (scale - 1.0).abs() > 0.002 {
        Transform::from_row(scale, 0.0, 0.0, scale, cx * (1.0 - scale), cy * (1.0 - scale))
    } else {
        Transform::identity()
    };

    let mut paint = Paint::default();
    paint.anti_alias = true;
    paint.set_color_rgba8(255, 255, 255, (220.0 * alpha) as u8);

    let bar = Rect::from_xywh(cx - 6.5, cy - 5.5, 2.0, 11.0).unwrap();
    pixmap.fill_rect(bar, &paint, transform, mask);

    let mut pb = PathBuilder::new();
    pb.move_to(cx + 5.5, cy - 5.5);
    pb.line_to(cx - 3.5, cy);
    pb.line_to(cx + 5.5, cy + 5.5);
    pb.close();

    if let Some(p) = pb.finish() {
        pixmap.fill_path(&p, &paint, FillRule::Winding, transform, mask);
    }
}

pub fn draw_next_icon(
    pixmap: &mut PixmapMut,
    cx: f32,
    cy: f32,
    scale: f32,
    alpha: f32,
    mask: Option<&Mask>,
) {
    let transform = if (scale - 1.0).abs() > 0.002 {
        Transform::from_row(scale, 0.0, 0.0, scale, cx * (1.0 - scale), cy * (1.0 - scale))
    } else {
        Transform::identity()
    };

    let mut paint = Paint::default();
    paint.anti_alias = true;
    paint.set_color_rgba8(255, 255, 255, (220.0 * alpha) as u8);

    let bar = Rect::from_xywh(cx + 4.5, cy - 5.5, 2.0, 11.0).unwrap();
    pixmap.fill_rect(bar, &paint, transform, mask);

    let mut pb = PathBuilder::new();
    pb.move_to(cx - 5.5, cy - 5.5);
    pb.line_to(cx + 3.5, cy);
    pb.line_to(cx - 5.5, cy + 5.5);
    pb.close();

    if let Some(p) = pb.finish() {
        pixmap.fill_path(&p, &paint, FillRule::Winding, transform, mask);
    }
}

pub fn draw_minus_icon(
    pixmap: &mut PixmapMut,
    cx: f32,
    cy: f32,
    scale: f32,
    alpha: f32,
    mask: Option<&Mask>,
) {
    let transform = if (scale - 1.0).abs() > 0.002 {
        Transform::from_row(scale, 0.0, 0.0, scale, cx * (1.0 - scale), cy * (1.0 - scale))
    } else {
        Transform::identity()
    };

    let mut paint = Paint::default();
    paint.anti_alias = true;
    paint.set_color_rgba8(255, 255, 255, (220.0 * alpha) as u8);
    let bar = Rect::from_xywh(cx - 4.5, cy - 1.0, 9.0, 2.0).unwrap();
    pixmap.fill_rect(bar, &paint, transform, mask);
}

pub fn draw_plus_icon(
    pixmap: &mut PixmapMut,
    cx: f32,
    cy: f32,
    scale: f32,
    alpha: f32,
    mask: Option<&Mask>,
) {
    let transform = if (scale - 1.0).abs() > 0.002 {
        Transform::from_row(scale, 0.0, 0.0, scale, cx * (1.0 - scale), cy * (1.0 - scale))
    } else {
        Transform::identity()
    };

    let mut paint = Paint::default();
    paint.anti_alias = true;
    paint.set_color_rgba8(255, 255, 255, (220.0 * alpha) as u8);
    let h_bar = Rect::from_xywh(cx - 4.5, cy - 1.0, 9.0, 2.0).unwrap();
    let v_bar = Rect::from_xywh(cx - 1.0, cy - 4.5, 2.0, 9.0).unwrap();
    pixmap.fill_rect(h_bar, &paint, transform, mask);
    pixmap.fill_rect(v_bar, &paint, transform, mask);
}

// --- TAB STRIP ICONS & PIN ICON (STRICTLY NO EMOJIS) ---

pub fn draw_controls_tab_icon(
    pixmap: &mut PixmapMut,
    cx: f32,
    cy: f32,
    active: bool,
    scale: f32,
    alpha: f32,
    palette: &NeobrutalistPalette,
) {
    let transform = if (scale - 1.0).abs() > 0.002 {
        Transform::from_row(scale, 0.0, 0.0, scale, cx * (1.0 - scale), cy * (1.0 - scale))
    } else {
        Transform::identity()
    };

    let mut paint = Paint::default();
    paint.anti_alias = true;
    let (r, g, b, a) = if active {
        let (ar, ag, ab) = (
            (palette.accent_primary.red() * 255.0) as u8,
            (palette.accent_primary.green() * 255.0) as u8,
            (palette.accent_primary.blue() * 255.0) as u8,
        );
        (ar, ag, ab, (245.0 * alpha) as u8)
    } else {
        (190, 195, 205, (160.0 * alpha) as u8)
    };
    paint.set_color_rgba8(r, g, b, a);

    let mut s = Stroke::default();
    s.width = 1.3;

    // Track 1 (top)
    let mut pb1 = PathBuilder::new();
    pb1.move_to(cx - 7.0, cy - 3.5);
    pb1.line_to(cx + 7.0, cy - 3.5);
    if let Some(p) = pb1.finish() {
        pixmap.stroke_path(&p, &paint, &s, transform, None);
    }
    // Knob 1 (on left)
    if let Some(kb) = build_rounded_rect(cx - 5.5, cy - 5.5, 3.5, 4.0, 1.0) {
        pixmap.fill_path(&kb, &paint, FillRule::Winding, transform, None);
    }

    // Track 2 (bottom)
    let mut pb2 = PathBuilder::new();
    pb2.move_to(cx - 7.0, cy + 3.5);
    pb2.line_to(cx + 7.0, cy + 3.5);
    if let Some(p) = pb2.finish() {
        pixmap.stroke_path(&p, &paint, &s, transform, None);
    }
    // Knob 2 (on right)
    if let Some(kb) = build_rounded_rect(cx + 2.0, cy + 1.5, 3.5, 4.0, 1.0) {
        pixmap.fill_path(&kb, &paint, FillRule::Winding, transform, None);
    }
}

pub fn draw_stats_tab_icon(
    pixmap: &mut PixmapMut,
    cx: f32,
    cy: f32,
    active: bool,
    scale: f32,
    alpha: f32,
    palette: &NeobrutalistPalette,
) {
    let transform = if (scale - 1.0).abs() > 0.002 {
        Transform::from_row(scale, 0.0, 0.0, scale, cx * (1.0 - scale), cy * (1.0 - scale))
    } else {
        Transform::identity()
    };

    let mut paint = Paint::default();
    paint.anti_alias = true;
    let (r, g, b, a) = if active {
        let (ar, ag, ab) = (
            (palette.accent_primary.red() * 255.0) as u8,
            (palette.accent_primary.green() * 255.0) as u8,
            (palette.accent_primary.blue() * 255.0) as u8,
        );
        (ar, ag, ab, (245.0 * alpha) as u8)
    } else {
        (190, 195, 205, (160.0 * alpha) as u8)
    };
    paint.set_color_rgba8(r, g, b, a);

    // 3 bars: heights 6.0, 12.0, 8.5
    let b1 = Rect::from_xywh(cx - 6.5, cy + 5.0 - 6.0, 2.8, 6.0).unwrap();
    let b2 = Rect::from_xywh(cx - 1.4, cy + 5.0 - 12.0, 2.8, 12.0).unwrap();
    let b3 = Rect::from_xywh(cx + 3.7, cy + 5.0 - 8.5, 2.8, 8.5).unwrap();

    pixmap.fill_rect(b1, &paint, transform, None);
    pixmap.fill_rect(b2, &paint, transform, None);
    pixmap.fill_rect(b3, &paint, transform, None);
}

pub fn draw_tools_tab_icon(
    pixmap: &mut PixmapMut,
    cx: f32,
    cy: f32,
    active: bool,
    scale: f32,
    alpha: f32,
    palette: &NeobrutalistPalette,
) {
    let transform = if (scale - 1.0).abs() > 0.002 {
        Transform::from_row(scale, 0.0, 0.0, scale, cx * (1.0 - scale), cy * (1.0 - scale))
    } else {
        Transform::identity()
    };

    let mut paint = Paint::default();
    paint.anti_alias = true;
    let (r, g, b, a) = if active {
        let (ar, ag, ab) = (
            (palette.accent_primary.red() * 255.0) as u8,
            (palette.accent_primary.green() * 255.0) as u8,
            (palette.accent_primary.blue() * 255.0) as u8,
        );
        (ar, ag, ab, (245.0 * alpha) as u8)
    } else {
        (190, 195, 205, (160.0 * alpha) as u8)
    };
    paint.set_color_rgba8(r, g, b, a);

    // Chevron >
    let mut stroke = Stroke::default();
    stroke.width = 1.4;
    let mut pb = PathBuilder::new();
    pb.move_to(cx - 6.0, cy - 4.5);
    pb.line_to(cx - 2.0, cy);
    pb.line_to(cx - 6.0, cy + 4.5);
    if let Some(p) = pb.finish() {
        pixmap.stroke_path(&p, &paint, &stroke, transform, None);
    }

    // Underscore _
    let mut pb2 = PathBuilder::new();
    pb2.move_to(cx, cy + 4.5);
    pb2.line_to(cx + 6.0, cy + 4.5);
    if let Some(p) = pb2.finish() {
        pixmap.stroke_path(&p, &paint, &stroke, transform, None);
    }
}

pub fn draw_fun_tab_icon(
    pixmap: &mut PixmapMut,
    cx: f32,
    cy: f32,
    active: bool,
    scale: f32,
    alpha: f32,
    palette: &NeobrutalistPalette,
) {
    let transform = if (scale - 1.0).abs() > 0.002 {
        Transform::from_row(scale, 0.0, 0.0, scale, cx * (1.0 - scale), cy * (1.0 - scale))
    } else {
        Transform::identity()
    };

    let mut paint = Paint::default();
    paint.anti_alias = true;
    let (r, g, b, a) = if active {
        let (ar, ag, ab) = (
            (palette.accent_primary.red() * 255.0) as u8,
            (palette.accent_primary.green() * 255.0) as u8,
            (palette.accent_primary.blue() * 255.0) as u8,
        );
        (ar, ag, ab, (245.0 * alpha) as u8)
    } else {
        (190, 195, 205, (160.0 * alpha) as u8)
    };
    paint.set_color_rgba8(r, g, b, a);

    // Gamepad body
    if let Some(body) = build_rounded_rect(cx - 7.5, cy - 4.5, 15.0, 9.0, 3.5) {
        let mut s = Stroke::default();
        s.width = 1.2;
        pixmap.stroke_path(&body, &paint, &s, transform, None);
    }

    // D-pad horizontal & vertical lines on left
    let mut s_inner = Stroke::default();
    s_inner.width = 1.1;
    let mut pb_cross = PathBuilder::new();
    pb_cross.move_to(cx - 5.0, cy);
    pb_cross.line_to(cx - 2.5, cy);
    pb_cross.move_to(cx - 3.75, cy - 1.25);
    pb_cross.line_to(cx - 3.75, cy + 1.25);
    if let Some(p) = pb_cross.finish() {
        pixmap.stroke_path(&p, &paint, &s_inner, transform, None);
    }

    // Action buttons on right
    let dot1 = Rect::from_xywh(cx + 2.0, cy - 1.5, 1.5, 1.5).unwrap();
    let dot2 = Rect::from_xywh(cx + 4.2, cy + 0.5, 1.5, 1.5).unwrap();
    pixmap.fill_rect(dot1, &paint, transform, None);
    pixmap.fill_rect(dot2, &paint, transform, None);
}

pub fn draw_pin_icon(
    pixmap: &mut PixmapMut,
    cx: f32,
    cy: f32,
    pinned: bool,
    scale: f32,
    alpha: f32,
    palette: &NeobrutalistPalette,
) {
    let transform = if (scale - 1.0).abs() > 0.002 {
        Transform::from_row(scale, 0.0, 0.0, scale, cx * (1.0 - scale), cy * (1.0 - scale))
    } else {
        Transform::identity()
    };

    let mut paint = Paint::default();
    paint.anti_alias = true;
    let (r, g, b, a) = if pinned {
        let (ar, ag, ab) = (
            (palette.accent_primary.red() * 255.0) as u8,
            (palette.accent_primary.green() * 255.0) as u8,
            (palette.accent_primary.blue() * 255.0) as u8,
        );
        (ar, ag, ab, (245.0 * alpha) as u8)
    } else {
        (190, 195, 205, (160.0 * alpha) as u8)
    };
    paint.set_color_rgba8(r, g, b, a);

    // Pushpin head
    let head = Rect::from_xywh(cx - 4.5, cy - 6.0, 9.0, 2.0).unwrap();
    pixmap.fill_rect(head, &paint, transform, None);

    // Body/stem
    let mut pb_stem = PathBuilder::new();
    pb_stem.move_to(cx - 2.5, cy - 4.0);
    pb_stem.line_to(cx + 2.5, cy - 4.0);
    pb_stem.line_to(cx + 4.0, cy - 0.5);
    pb_stem.line_to(cx - 4.0, cy - 0.5);
    pb_stem.close();
    if let Some(p) = pb_stem.finish() {
        pixmap.fill_path(&p, &paint, FillRule::Winding, transform, None);
    }

    // Pin needle
    let mut stroke = Stroke::default();
    stroke.width = 1.3;
    let mut pb_needle = PathBuilder::new();
    pb_needle.move_to(cx, cy - 0.5);
    pb_needle.line_to(cx, cy + 5.5);
    if let Some(p) = pb_needle.finish() {
        pixmap.stroke_path(&p, &paint, &stroke, transform, None);
    }
}

pub fn render_scrollbar(
    pixmap: &mut PixmapMut,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    opacity: f32,
    palette: &NeobrutalistPalette,
) {
    if opacity <= 0.01 {
        return;
    }
    let r = w / 2.0;
    if let Some(p) = build_rounded_rect(x, y, w, h, r) {
        let mut paint = Paint::default();
        paint.anti_alias = true;
        let ar = (palette.accent_primary.red() * 255.0) as u8;
        let ag = (palette.accent_primary.green() * 255.0) as u8;
        let ab = (palette.accent_primary.blue() * 255.0) as u8;
        paint.set_color_rgba8(ar, ag, ab, (200.0 * opacity) as u8);
        pixmap.fill_path(&p, &paint, FillRule::Winding, Transform::identity(), None);
    }
}

pub fn draw_sun_icon(
    pixmap: &mut PixmapMut,
    cx: f32,
    cy: f32,
    r: f32,
    alpha: f32,
    mask: Option<&Mask>,
) {
    let mut paint = Paint::default();
    paint.anti_alias = true;
    paint.set_color_rgba8(245, 195, 45, (240.0 * alpha) as u8);

    // Center disc
    if let Some(disc) = build_rounded_rect(cx - r, cy - r, r * 2.0, r * 2.0, r) {
        pixmap.fill_path(&disc, &paint, FillRule::Winding, Transform::identity(), mask);
    }

    // 8 rays
    let mut stroke = Stroke::default();
    stroke.width = 1.6;
    let r_in = r + 2.0;
    let r_out = r + 5.0;

    for i in 0..8 {
        let angle = i as f32 * std::f32::consts::PI / 4.0;
        let cos_a = angle.cos();
        let sin_a = angle.sin();

        let mut pb = PathBuilder::new();
        pb.move_to(cx + r_in * cos_a, cy + r_in * sin_a);
        pb.line_to(cx + r_out * cos_a, cy + r_out * sin_a);
        if let Some(path) = pb.finish() {
            pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), mask);
        }
    }
}

pub fn draw_cloud_icon(
    pixmap: &mut PixmapMut,
    cx: f32,
    cy: f32,
    alpha: f32,
    mask: Option<&Mask>,
) {
    let mut paint = Paint::default();
    paint.anti_alias = true;
    paint.set_color_rgba8(210, 225, 240, (235.0 * alpha) as u8);

    // Flat bottom pill
    if let Some(pill) = build_rounded_rect(cx - 10.0, cy + 1.0, 20.0, 7.5, 3.75) {
        pixmap.fill_path(&pill, &paint, FillRule::Winding, Transform::identity(), mask);
    }
    // Main puff
    if let Some(puff1) = build_rounded_rect(cx - 3.0, cy - 6.0, 11.0, 11.0, 5.5) {
        pixmap.fill_path(&puff1, &paint, FillRule::Winding, Transform::identity(), mask);
    }
    // Left puff
    if let Some(puff2) = build_rounded_rect(cx - 8.5, cy - 2.5, 8.5, 8.5, 4.25) {
        pixmap.fill_path(&puff2, &paint, FillRule::Winding, Transform::identity(), mask);
    }
}

pub fn draw_rain_icon(
    pixmap: &mut PixmapMut,
    cx: f32,
    cy: f32,
    alpha: f32,
    mask: Option<&Mask>,
) {
    // Cloud shifted up
    draw_cloud_icon(pixmap, cx, cy - 3.0, alpha, mask);

    let mut paint = Paint::default();
    paint.anti_alias = true;
    paint.set_color_rgba8(85, 160, 255, (230.0 * alpha) as u8);
    let mut stroke = Stroke::default();
    stroke.width = 1.4;

    for &dx in &[-5.0, 0.0, 5.0] {
        let mut pb = PathBuilder::new();
        pb.move_to(cx + dx - 1.0, cy + 6.0);
        pb.line_to(cx + dx + 1.0, cy + 11.5);
        if let Some(path) = pb.finish() {
            pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), mask);
        }
    }
}

pub fn draw_snow_icon(
    pixmap: &mut PixmapMut,
    cx: f32,
    cy: f32,
    alpha: f32,
    mask: Option<&Mask>,
) {
    // Cloud shifted up
    draw_cloud_icon(pixmap, cx, cy - 3.0, alpha, mask);

    let mut paint = Paint::default();
    paint.anti_alias = true;
    paint.set_color_rgba8(235, 245, 255, (240.0 * alpha) as u8);

    for &dx in &[-5.0, 0.0, 5.0] {
        let x = cx + dx;
        let y = cy + 8.5;
        if let Some(dot) = build_rounded_rect(x - 1.2, y - 1.2, 2.4, 2.4, 1.2) {
            pixmap.fill_path(&dot, &paint, FillRule::Winding, Transform::identity(), mask);
        }
    }
}
