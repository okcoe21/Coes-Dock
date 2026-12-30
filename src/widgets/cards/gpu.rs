use std::cell::RefCell;
use std::time::Instant;
use tiny_skia::{Color, PixmapMut, Rect};

use crate::sampler::RingBuffer;
use crate::widgets::card::{Card, RenderCtx, WidgetAction};
use crate::widgets::draw::render_card_background;
use crate::widgets::sparkline::SparklineRenderer;

pub struct GpuCard {
    pub available: bool,
    pub busy_pct: Option<f32>,
    pub animated_busy: f32,
    pub sparkline_buffer: RingBuffer<f32, 60>,
    pub sparkline_renderer: RefCell<SparklineRenderer>,
    pub generation: u64,
}

impl GpuCard {
    pub fn new() -> Self {
        Self {
            available: false,
            busy_pct: None,
            animated_busy: 0.0,
            sparkline_buffer: RingBuffer::new(),
            sparkline_renderer: RefCell::new(SparklineRenderer::new()),
            generation: 0,
        }
    }

    pub fn update_sample(&mut self, busy_pct: Option<f32>, available: bool, push_sparkline: bool) {
        self.available = available;
        self.busy_pct = busy_pct;

        if let Some(pct) = busy_pct {
            self.animated_busy = (pct / 100.0).clamp(0.0, 1.0);
            if push_sparkline {
                self.sparkline_buffer.push(pct);
                self.generation = self.generation.wrapping_add(1);
            }
        }
    }

    pub fn clear_buffer(&mut self) {
        self.sparkline_buffer.clear();
        self.sparkline_renderer.borrow_mut().clear_cache();
        self.generation = 0;
    }
}

impl Default for GpuCard {
    fn default() -> Self {
        Self::new()
    }
}

impl Card for GpuCard {
    fn id(&self) -> &'static str {
        "gpu"
    }

    fn height(&self) -> f32 {
        if self.available {
            78.0
        } else {
            0.0
        }
    }

    fn is_visible(&self) -> bool {
        self.available && self.height() > 0.0
    }

    fn tick(&mut self, _now: Instant, _visible: bool) -> bool {
        false
    }

    fn step_animation(&mut self) -> bool {
        if !self.available {
            return false;
        }
        let target = self.busy_pct.map(|p| (p / 100.0).clamp(0.0, 1.0)).unwrap_or(0.0);
        let diff = target - self.animated_busy;
        if diff.abs() > 0.004 {
            self.animated_busy += diff * 0.16;
            true
        } else {
            self.animated_busy = target;
            false
        }
    }

    fn render(&self, pixmap: &mut PixmapMut, rect: &Rect, ctx: &RenderCtx) {
        if !self.available || rect.height() <= 0.0 {
            return;
        }

        let c_alpha = ctx.card_alpha;
        let card_x = rect.left() + ctx.card_slide;
        let card_w = rect.width();
        let card_y = rect.top();
        let card_h = rect.height();
        let left_x = card_x + 12.0;
        let content_w = card_w - 24.0;

        render_card_background(pixmap, card_x, card_y, card_w, card_h, c_alpha, ctx.mask);

        if let Some(f) = ctx.font {
            let header_color = Color::from_rgba8(195, 205, 220, (215.0 * c_alpha) as u8);
            f.draw_text(pixmap, "GPU", left_x, card_y + 17.0, 10.0, header_color, true);

            let val_str = match self.busy_pct {
                Some(pct) => format!("{:.0}%", pct),
                None => "Idle".to_string(),
            };
            let val_color = Color::from_rgba8(255, 255, 255, (235.0 * c_alpha) as u8);
            f.draw_text(pixmap, &val_str, left_x + 36.0, card_y + 17.0, 11.0, val_color, true);
        }

        // Sparkline
        let spark_rect = match Rect::from_xywh(left_x, card_y + 26.0, content_w, 36.0) {
            Some(r) => r,
            None => return,
        };

        let mut renderer = self.sparkline_renderer.borrow_mut();
        renderer.update_paths(
            &self.sparkline_buffer,
            &spark_rect,
            Some(100.0),
            self.generation,
        );
        renderer.render(pixmap, ctx.palette, c_alpha, ctx.mask);
    }

    fn hit_test(&self, _rect: &Rect, _cursor_pos: (f32, f32)) -> Option<WidgetAction> {
        None
    }

    fn on_event(&mut self, _action: WidgetAction, _cursor_x: f32, _rect: &Rect) {}

    fn release_press(&mut self) {}

    fn as_any_mut_gpu(&mut self) -> Option<&mut GpuCard> {
        Some(self)
    }
}
