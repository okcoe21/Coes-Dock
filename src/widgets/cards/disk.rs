use std::time::Instant;
use tiny_skia::{Color, PixmapMut, Rect};

use crate::widgets::card::{Card, RenderCtx, WidgetAction};
use crate::widgets::draw::{render_card_background, SliderBar};

pub struct DiskCard {
    pub used_bytes: u64,
    pub total_bytes: u64,
    pub free_bytes: u64,
    pub disk_pct: f32,
    pub animated_disk: f32,
}

impl DiskCard {
    pub fn new() -> Self {
        Self {
            used_bytes: 0,
            total_bytes: 0,
            free_bytes: 0,
            disk_pct: 0.0,
            animated_disk: 0.0,
        }
    }

    pub fn update_sample(
        &mut self,
        used_bytes: u64,
        total_bytes: u64,
        free_bytes: u64,
        disk_pct: f32,
    ) {
        self.used_bytes = used_bytes;
        self.total_bytes = total_bytes;
        self.free_bytes = free_bytes;
        self.disk_pct = disk_pct;
    }
}

impl Default for DiskCard {
    fn default() -> Self {
        Self::new()
    }
}

impl Card for DiskCard {
    fn id(&self) -> &'static str {
        "disk"
    }

    fn height(&self) -> f32 {
        60.0
    }

    fn tick(&mut self, _now: Instant, _visible: bool) -> bool {
        false
    }

    fn step_animation(&mut self) -> bool {
        let target = (self.disk_pct / 100.0).clamp(0.0, 1.0);
        let diff = target - self.animated_disk;
        if diff.abs() > 0.004 {
            self.animated_disk += diff * 0.16;
            true
        } else {
            self.animated_disk = target;
            false
        }
    }

    fn render(&self, pixmap: &mut PixmapMut, rect: &Rect, ctx: &RenderCtx) {
        let c_alpha = ctx.card_alpha;
        let card_x = rect.left() + ctx.card_slide;
        let card_w = rect.width();
        let card_y = rect.top();
        let card_h = rect.height();
        let left_x = card_x + 12.0;
        let right_x = card_x + card_w - 12.0;
        let bar_w = card_w - 24.0;

        render_card_background(pixmap, card_x, card_y, card_w, card_h, c_alpha, ctx.mask);

        let gib = 1024.0 * 1024.0 * 1024.0;
        let used_gib = self.used_bytes as f32 / gib;
        let free_gib = self.free_bytes as f32 / gib;

        if let Some(f) = ctx.font {
            let header_color = Color::from_rgba8(195, 205, 220, (215.0 * c_alpha) as u8);
            f.draw_text(pixmap, "STORAGE (/)", left_x, card_y + 17.0, 10.0, header_color, true);

            let val_str = format!("{:.0}%", self.disk_pct);
            let val_color = Color::from_rgba8(255, 255, 255, (235.0 * c_alpha) as u8);
            f.draw_text(pixmap, &val_str, left_x + 75.0, card_y + 17.0, 11.0, val_color, true);

            let subtext = format!("{:.1} GiB Used / {:.1} GiB Free", used_gib, free_gib);
            let sub_color = Color::from_rgba8(215, 225, 238, (215.0 * c_alpha) as u8);
            f.draw_text_right(pixmap, &subtext, right_x, card_y + 17.0, 9.0, sub_color, false);
        }

        SliderBar::render_load_bar(
            pixmap,
            left_x,
            card_y + 32.0,
            bar_w,
            6.5,
            self.animated_disk,
            ctx.palette,
            c_alpha,
            ctx.mask,
        );
    }

    fn hit_test(&self, _rect: &Rect, _cursor_pos: (f32, f32)) -> Option<WidgetAction> {
        None
    }

    fn on_event(&mut self, _action: WidgetAction, _cursor_x: f32, _rect: &Rect) {}

    fn release_press(&mut self) {}

    fn as_any_mut_disk(&mut self) -> Option<&mut DiskCard> {
        Some(self)
    }
}
