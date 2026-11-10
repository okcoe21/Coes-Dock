use std::cell::RefCell;
use std::time::Instant;
use tiny_skia::{Color, PixmapMut, Rect};

use crate::sampler::RingBuffer;
use crate::widgets::card::{Card, RenderCtx, WidgetAction};
use crate::widgets::draw::{build_rounded_rect, render_card_background, SliderBar};
use crate::widgets::sparkline::SparklineRenderer;

pub struct CpuCard {
    pub cpu_pct: f32,
    pub animated_cpu: f32,
    pub cores: Vec<f32>,
    pub animated_cores: Vec<f32>,
    pub sparkline_buffer: RingBuffer<f32, 60>,
    pub sparkline_renderer: RefCell<SparklineRenderer>,
    pub generation: u64,
    pub collapsed: bool,
}

impl CpuCard {
    pub fn new(collapsed: bool) -> Self {
        Self {
            cpu_pct: 0.0,
            animated_cpu: 0.0,
            cores: Vec::new(),
            animated_cores: Vec::new(),
            sparkline_buffer: RingBuffer::new(),
            sparkline_renderer: RefCell::new(SparklineRenderer::new()),
            generation: 0,
            collapsed,
        }
    }

    pub fn update_sample(&mut self, cpu_pct: f32, cores: Vec<f32>, push_sparkline: bool) {
        self.cpu_pct = cpu_pct;
        if self.animated_cores.len() != cores.len() {
            self.animated_cores = vec![0.0; cores.len()];
        }
        self.cores = cores;
        if push_sparkline {
            self.sparkline_buffer.push(cpu_pct);
            self.generation = self.generation.wrapping_add(1);
        }
    }

    pub fn clear_buffer(&mut self) {
        self.sparkline_buffer.clear();
        self.sparkline_renderer.borrow_mut().clear_cache();
        self.generation = 0;
    }
}

impl Default for CpuCard {
    fn default() -> Self {
        Self::new(true)
    }
}

impl Card for CpuCard {
    fn id(&self) -> &'static str {
        "cpu"
    }

    fn height(&self) -> f32 {
        if self.collapsed {
            78.0
        } else {
            132.0
        }
    }

    fn tick(&mut self, _now: Instant, _visible: bool) -> bool {
        false
    }

    fn step_animation(&mut self) -> bool {
        let mut still = false;
        let target_cpu = (self.cpu_pct / 100.0).clamp(0.0, 1.0);
        let diff = target_cpu - self.animated_cpu;
        if diff.abs() > 0.004 {
            self.animated_cpu += diff * 0.16;
            still = true;
        } else {
            self.animated_cpu = target_cpu;
        }

        for (i, &core_pct) in self.cores.iter().enumerate() {
            if i < self.animated_cores.len() {
                let target = (core_pct / 100.0).clamp(0.0, 1.0);
                let c_diff = target - self.animated_cores[i];
                if c_diff.abs() > 0.005 {
                    self.animated_cores[i] += c_diff * 0.16;
                    still = true;
                } else {
                    self.animated_cores[i] = target;
                }
            }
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
        let content_w = card_w - 24.0;

        render_card_background(pixmap, card_x, card_y, card_w, card_h, c_alpha, ctx.mask);

        // Header
        if let Some(f) = ctx.font {
            let header_color = Color::from_rgba8(195, 205, 220, (215.0 * c_alpha) as u8);
            f.draw_text(pixmap, "CPU", left_x, card_y + 17.0, 10.0, header_color, true);

            let val_str = format!("{:.0}%", self.cpu_pct);
            let val_color = Color::from_rgba8(255, 255, 255, (235.0 * c_alpha) as u8);
            f.draw_text(pixmap, &val_str, left_x + 36.0, card_y + 17.0, 11.5, val_color, true);

            // Collapse toggle chevron indicator (ASCII only: [v] or [^])
            let chevron = if self.collapsed { "[+]" } else { "[-]" };
            let chev_color = Color::from_rgba8(160, 175, 195, (200.0 * c_alpha) as u8);
            f.draw_text_right(pixmap, chevron, right_x, card_y + 17.0, 9.5, chev_color, true);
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
            Some(100.0), // Fixed 0..100% scale
            self.generation,
        );
        renderer.render(pixmap, ctx.palette, c_alpha, ctx.mask);

        // Per-core mini bars when expanded
        if !self.collapsed && !self.cores.is_empty() {
            let num_cores = self.cores.len();
            let gap = 3.0;
            let total_gaps = (num_cores - 1) as f32 * gap;
            let bar_w = ((content_w - total_gaps) / num_cores as f32).max(4.0);
            let bar_h = 24.0;
            let bar_y = card_y + 70.0;

            for i in 0..num_cores {
                let bx = left_x + i as f32 * (bar_w + gap);

                // Track
                if let Some(tp) = build_rounded_rect(bx, bar_y, bar_w, bar_h, 2.0) {
                    let mut tp_paint = tiny_skia::Paint::default();
                    tp_paint.anti_alias = true;
                    tp_paint.set_color_rgba8(255, 255, 255, (20.0 * c_alpha) as u8);
                    pixmap.fill_path(&tp, &tp_paint, tiny_skia::FillRule::Winding, tiny_skia::Transform::identity(), ctx.mask);
                }

                // Fill from bottom up
                let anim_val = if i < self.animated_cores.len() {
                    self.animated_cores[i]
                } else {
                    0.0
                };
                let fill_h = (bar_h * anim_val).max(1.0);
                let fy = bar_y + bar_h - fill_h;

                if let Some(fp) = build_rounded_rect(bx, fy, bar_w, fill_h, 2.0) {
                    let mut fp_paint = tiny_skia::Paint::default();
                    fp_paint.anti_alias = true;
                    let ar = (ctx.palette.accent_primary.red() * 255.0) as u8;
                    let ag = (ctx.palette.accent_primary.green() * 255.0) as u8;
                    let ab = (ctx.palette.accent_primary.blue() * 255.0) as u8;
                    fp_paint.set_color_rgba8(ar, ag, ab, (220.0 * c_alpha) as u8);
                    pixmap.fill_path(&fp, &fp_paint, tiny_skia::FillRule::Winding, tiny_skia::Transform::identity(), ctx.mask);
                }

                // Core index label C0..C7 below bar
                if let Some(f) = ctx.font {
                    let label = format!("C{i}");
                    let l_color = Color::from_rgba8(170, 180, 195, (190.0 * c_alpha) as u8);
                    f.draw_text(pixmap, &label, bx, bar_y + bar_h + 10.0, 7.5, l_color, false);
                }
            }

            // Expanded summary
            let _ = SliderBar;
        }
    }

    fn hit_test(&self, rect: &Rect, cursor_pos: (f32, f32)) -> Option<WidgetAction> {
        let (cx, cy) = cursor_pos;
        // Top 28px of the card is the toggle header
        if cx >= rect.left() && cx <= rect.right() && cy >= rect.top() && cy <= rect.top() + 28.0 {
            Some(WidgetAction::ToggleCpuCollapse)
        } else {
            None
        }
    }

    fn on_event(&mut self, action: WidgetAction, _cursor_x: f32, _rect: &Rect) {
        if action == WidgetAction::ToggleCpuCollapse {
            self.collapsed = !self.collapsed;
        }
    }

    fn release_press(&mut self) {}

    fn as_any_mut_cpu(&mut self) -> Option<&mut CpuCard> {
        Some(self)
    }
}
