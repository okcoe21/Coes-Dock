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
        self.animated_disk = (disk_pct / 100.0).clamp(0.0, 1.0);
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
            let title_end_x = f.draw_text(pixmap, "STORAGE (/)", left_x, card_y + 17.0, 10.0, header_color, true);

            let val_str = format!("{:.0}%", self.disk_pct);
            let val_color = Color::from_rgba8(255, 255, 255, (235.0 * c_alpha) as u8);
            f.draw_text(pixmap, &val_str, title_end_x + 8.0, card_y + 17.0, 11.0, val_color, true);

            let used_str = format!("{:.1} GiB Used", used_gib);
            let free_str = format!("{:.1} GiB Free", free_gib);
            let sub_color = Color::from_rgba8(215, 225, 238, (215.0 * c_alpha) as u8);
            f.draw_text(pixmap, &used_str, left_x, card_y + 48.0, 9.0, sub_color, false);
            f.draw_text_right(pixmap, &free_str, right_x, card_y + 48.0, 9.0, sub_color, false);
        }

        SliderBar::render_load_bar(
            pixmap,
            left_x,
            card_y + 28.0,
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::NeobrutalistPalette;
    use crate::widgets::draw::FontEngine;
    use std::collections::HashMap;

    #[test]
    fn test_disk_card_layout_no_overlap() {
        let gib = 1024u64 * 1024 * 1024;
        let mut card = DiskCard::new();
        card.update_sample(501 * gib, 927 * gib, 426 * gib, 54.0);

        let font = FontEngine::load();
        let f = font.as_ref().expect("FontEngine should load fonts");

        let left_x = 24.0;
        let card_w = 246.0;
        let right_x = left_x + card_w - 24.0;

        // Title and percentage check
        let title_w = f.measure_text("STORAGE (/)", 10.0, true);
        let val_start_x = left_x + title_w + 8.0;
        let val_w = f.measure_text("54%", 11.0, true);
        let _val_end_x = val_start_x + val_w;
        assert!(val_start_x > left_x + title_w, "Value must be positioned after title");

        // Subtext check: used on left, free on right below bar
        let used_str = "501.0 GiB Used";
        let free_str = "425.9 GiB Free";
        let used_w = f.measure_text(used_str, 9.0, false);
        let free_w = f.measure_text(free_str, 9.0, false);

        let used_end_x = left_x + used_w;
        let free_start_x = right_x - free_w;

        assert!(
            used_end_x < free_start_x,
            "Used text (end={}) must not overlap free text (start={}), gap={}",
            used_end_x,
            free_start_x,
            free_start_x - used_end_x
        );
        // Gap should be plenty (> 50px)
        assert!(free_start_x - used_end_x > 50.0);

        // Render test into pixmap
        let mut pixmap = tiny_skia::Pixmap::new(270, 70).unwrap();
        pixmap.fill(Color::TRANSPARENT);
        let palette = NeobrutalistPalette::default();
        let hover_opacities = HashMap::new();
        let button_press_states = HashMap::new();

        let ctx = RenderCtx {
            palette: &palette,
            font: Some(f),
            alpha: 1.0,
            card_alpha: 1.0,
            card_slide: 0.0,
            hovered_action: None,
            hover_opacities: &hover_opacities,
            button_press_states: &button_press_states,
            mask: None,
            clip_rect: None,
            is_pinned: false,
            has_keyboard_focus: false,
        };

        let rect = Rect::from_xywh(12.0, 4.0, card_w, 60.0).unwrap();
        card.render(&mut pixmap.as_mut(), &rect, &ctx);
    }
}
