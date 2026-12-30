use std::cell::RefCell;
use std::time::Instant;
use tiny_skia::{Color, PixmapMut, Rect};

use crate::sampler::RingBuffer;
use crate::widgets::card::{Card, RenderCtx, WidgetAction};
use crate::widgets::draw::{render_card_background, SliderBar};
use crate::widgets::sparkline::SparklineRenderer;

pub struct MemoryCard {
    pub ram_used_bytes: u64,
    pub ram_total_bytes: u64,
    pub ram_pct: f32,
    pub animated_ram: f32,
    pub swap_used_bytes: u64,
    pub swap_total_bytes: u64,
    pub swap_available: bool,
    pub swap_pct: f32,
    pub animated_swap: f32,
    pub sparkline_buffer: RingBuffer<f32, 60>,
    pub sparkline_renderer: RefCell<SparklineRenderer>,
    pub generation: u64,
}

impl MemoryCard {
    pub fn new() -> Self {
        Self {
            ram_used_bytes: 0,
            ram_total_bytes: 0,
            ram_pct: 0.0,
            animated_ram: 0.0,
            swap_used_bytes: 0,
            swap_total_bytes: 0,
            swap_available: false,
            swap_pct: 0.0,
            animated_swap: 0.0,
            sparkline_buffer: RingBuffer::new(),
            sparkline_renderer: RefCell::new(SparklineRenderer::new()),
            generation: 0,
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn update_sample(
        &mut self,
        ram_used_bytes: u64,
        ram_total_bytes: u64,
        ram_pct: f32,
        swap_used_bytes: u64,
        swap_total_bytes: u64,
        swap_available: bool,
        swap_pct: f32,
        push_sparkline: bool,
    ) {
        self.ram_used_bytes = ram_used_bytes;
        self.ram_total_bytes = ram_total_bytes;
        self.ram_pct = ram_pct;
        self.animated_ram = (ram_pct / 100.0).clamp(0.0, 1.0);
        self.swap_used_bytes = swap_used_bytes;
        self.swap_total_bytes = swap_total_bytes;
        self.swap_available = swap_available;
        self.swap_pct = swap_pct;
        if swap_available && swap_total_bytes > 0 {
            self.animated_swap = (swap_pct / 100.0).clamp(0.0, 1.0);
        }

        if push_sparkline {
            self.sparkline_buffer.push(ram_pct);
            self.generation = self.generation.wrapping_add(1);
        }
    }

    pub fn clear_buffer(&mut self) {
        self.sparkline_buffer.clear();
        self.sparkline_renderer.borrow_mut().clear_cache();
        self.generation = 0;
    }
}

impl Default for MemoryCard {
    fn default() -> Self {
        Self::new()
    }
}

impl Card for MemoryCard {
    fn id(&self) -> &'static str {
        "memory"
    }

    fn height(&self) -> f32 {
        if self.swap_available && self.swap_total_bytes > 0 {
            126.0
        } else {
            96.0
        }
    }

    fn tick(&mut self, _now: Instant, _visible: bool) -> bool {
        false
    }

    fn step_animation(&mut self) -> bool {
        let mut still = false;
        let target_ram = (self.ram_pct / 100.0).clamp(0.0, 1.0);
        let r_diff = target_ram - self.animated_ram;
        if r_diff.abs() > 0.004 {
            self.animated_ram += r_diff * 0.16;
            still = true;
        } else {
            self.animated_ram = target_ram;
        }

        let target_swap = (self.swap_pct / 100.0).clamp(0.0, 1.0);
        let s_diff = target_swap - self.animated_swap;
        if s_diff.abs() > 0.004 {
            self.animated_swap += s_diff * 0.16;
            still = true;
        } else {
            self.animated_swap = target_swap;
        }

        still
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

        // Header
        if let Some(f) = ctx.font {
            let header_color = Color::from_rgba8(195, 205, 220, (215.0 * c_alpha) as u8);
            f.draw_text(pixmap, "MEMORY", left_x, card_y + 17.0, 10.0, header_color, true);

            let val_str = format!("{:.0}%", self.ram_pct);
            let val_color = Color::from_rgba8(255, 255, 255, (235.0 * c_alpha) as u8);
            f.draw_text(pixmap, &val_str, left_x + 58.0, card_y + 17.0, 11.0, val_color, true);
        }

        // RAM info
        let gib = 1024.0 * 1024.0 * 1024.0;
        let ram_used_gib = self.ram_used_bytes as f32 / gib;
        let ram_total_gib = self.ram_total_bytes as f32 / gib;

        let ram_y = card_y + 32.0;
        if let Some(f) = ctx.font {
            let label_color = Color::from_rgba8(255, 255, 255, (230.0 * c_alpha) as u8);
            f.draw_text(pixmap, "RAM", left_x, ram_y, 10.0, label_color, true);

            let text = format!("{:.1} / {:.1} GiB", ram_used_gib, ram_total_gib);
            let val_color = Color::from_rgba8(215, 225, 238, (220.0 * c_alpha) as u8);
            f.draw_text_right(pixmap, &text, right_x, ram_y, 9.5, val_color, false);
        }

        SliderBar::render_load_bar(
            pixmap,
            left_x,
            ram_y + 5.0,
            bar_w,
            6.5,
            self.animated_ram,
            ctx.palette,
            c_alpha,
            ctx.mask,
        );

        let mut current_y = ram_y + 17.0;

        // Swap section if available and non-zero
        if self.swap_available && self.swap_total_bytes > 0 {
            let swap_used_gib = self.swap_used_bytes as f32 / gib;
            let swap_total_gib = self.swap_total_bytes as f32 / gib;

            if let Some(f) = ctx.font {
                let label_color = Color::from_rgba8(255, 255, 255, (230.0 * c_alpha) as u8);
                f.draw_text(pixmap, "SWAP", left_x, current_y + 11.0, 10.0, label_color, true);

                let text = format!("{:.1} / {:.1} GiB", swap_used_gib, swap_total_gib);
                let val_color = Color::from_rgba8(215, 225, 238, (220.0 * c_alpha) as u8);
                f.draw_text_right(pixmap, &text, right_x, current_y + 11.0, 9.5, val_color, false);
            }

            SliderBar::render_load_bar(
                pixmap,
                left_x,
                current_y + 16.0,
                bar_w,
                6.5,
                self.animated_swap,
                ctx.palette,
                c_alpha,
                ctx.mask,
            );

            current_y += 28.0;
        }

        // Sparkline for RAM history
        let spark_h = 24.0;
        if let Some(spark_rect) = Rect::from_xywh(left_x, current_y + 5.0, bar_w, spark_h) {
            let mut renderer = self.sparkline_renderer.borrow_mut();
            renderer.update_paths(
                &self.sparkline_buffer,
                &spark_rect,
                Some(100.0), // fixed 0..100% scale
                self.generation,
            );
            renderer.render(pixmap, ctx.palette, c_alpha, ctx.mask);
        }
    }

    fn hit_test(&self, _rect: &Rect, _cursor_pos: (f32, f32)) -> Option<WidgetAction> {
        None
    }

    fn on_event(&mut self, _action: WidgetAction, _cursor_x: f32, _rect: &Rect) {}

    fn release_press(&mut self) {}

    fn as_any_mut_memory(&mut self) -> Option<&mut MemoryCard> {
        Some(self)
    }
}
