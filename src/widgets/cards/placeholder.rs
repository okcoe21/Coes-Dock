use std::time::Instant;
use tiny_skia::{Color, PixmapMut, Rect};

use crate::theme::NeobrutalistPalette;
use super::super::card::{Card, RenderCtx, WidgetAction};
use super::super::draw::{build_rounded_rect, render_card_background};

pub struct PlaceholderCard {
    id: &'static str,
    title: &'static str,
    subtitle: &'static str,
    height: f32,
}

impl PlaceholderCard {
    #[allow(dead_code)]
    pub fn new(id: &'static str, title: &'static str, subtitle: &'static str) -> Self {
        Self {
            id,
            title,
            subtitle,
            height: 150.0,
        }
    }
}

impl Card for PlaceholderCard {
    fn id(&self) -> &'static str {
        self.id
    }

    fn height(&self) -> f32 {
        self.height
    }

    fn tick(&mut self, _now: Instant, _visible: bool) -> bool {
        false
    }

    fn step_animation(&mut self) -> bool {
        false
    }

    fn render(&self, pixmap: &mut PixmapMut, rect: &Rect, ctx: &RenderCtx) {
        let x = rect.left();
        let y = rect.top();
        let w = rect.width();
        let h = rect.height();
        let alpha = ctx.card_alpha;

        render_card_background(pixmap, x, y, w, h, alpha, ctx.mask);

        let cx = x + w / 2.0;

        // Centered badge container
        let badge_w = 120.0;
        let badge_h = 24.0;
        let badge_x = cx - badge_w / 2.0;
        let badge_y = y + 26.0;

        if let Some(bp) = build_rounded_rect(badge_x, badge_y, badge_w, badge_h, 6.0) {
            let mut paint = tiny_skia::Paint::default();
            paint.anti_alias = true;
            paint.set_color_rgba8(255, 255, 255, (12.0 * alpha) as u8);
            pixmap.fill_path(&bp, &paint, tiny_skia::FillRule::Winding, tiny_skia::Transform::identity(), ctx.mask);

            let mut stroke = tiny_skia::Stroke::default();
            stroke.width = 1.0;
            let mut border = tiny_skia::Paint::default();
            border.anti_alias = true;
            let ar = (ctx.palette.accent_primary.red() * 255.0) as u8;
            let ag = (ctx.palette.accent_primary.green() * 255.0) as u8;
            let ab = (ctx.palette.accent_primary.blue() * 255.0) as u8;
            border.set_color_rgba8(ar, ag, ab, (80.0 * alpha) as u8);
            pixmap.stroke_path(&bp, &border, &stroke, tiny_skia::Transform::identity(), ctx.mask);
        }

        if let Some(f) = ctx.font {
            // Badge text "[COMING SOON]"
            let tag_color = Color::from_rgba8(ar(ctx.palette), ag(ctx.palette), ab(ctx.palette), (240.0 * alpha) as u8);
            f.draw_text_center(pixmap, "[COMING SOON]", cx, badge_y + 16.0, 9.0, tag_color, true);

            // Title
            let title_color = Color::from_rgba8(255, 255, 255, (230.0 * alpha) as u8);
            f.draw_text_center(pixmap, self.title, cx, y + 80.0, 13.0, title_color, true);

            // Subtitle
            let sub_color = Color::from_rgba8(170, 175, 185, (180.0 * alpha) as u8);
            f.draw_text_center(pixmap, self.subtitle, cx, y + 104.0, 9.5, sub_color, false);
        }
    }

    fn hit_test(&self, _rect: &Rect, _cursor_pos: (f32, f32)) -> Option<WidgetAction> {
        None
    }

    fn on_event(&mut self, _action: WidgetAction, _cursor_x: f32, _rect: &Rect) {}

    fn release_press(&mut self) {}
}

#[inline]
fn ar(p: &NeobrutalistPalette) -> u8 {
    (p.accent_primary.red() * 255.0) as u8
}

#[inline]
fn ag(p: &NeobrutalistPalette) -> u8 {
    (p.accent_primary.green() * 255.0) as u8
}

#[inline]
fn ab(p: &NeobrutalistPalette) -> u8 {
    (p.accent_primary.blue() * 255.0) as u8
}
