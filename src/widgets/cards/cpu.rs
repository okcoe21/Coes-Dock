use std::cell::RefCell;
use std::time::Instant;
use tiny_skia::{Color, PixmapMut, Rect};

use crate::sampler::RingBuffer;
use crate::widgets::card::{Card, RenderCtx, WidgetAction};
use crate::widgets::draw::{build_rounded_rect, render_button_frame, render_card_background, SliderBar};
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
        self.animated_cpu = (cpu_pct / 100.0).clamp(0.0, 1.0);
        self.animated_cores = cores.iter().map(|&c| (c / 100.0).clamp(0.0, 1.0)).collect();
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

            // Collapse toggle chevron button with tactile press bounce and hover frame
            let collapse_r = Rect::from_xywh(card_x + card_w - 40.0, card_y + 4.0, 32.0, 20.0).unwrap();
            let collapse_act = WidgetAction::ToggleCpuCollapse;
            let collapse_scale = ctx.button_press_states.get(&collapse_act).map(|s| s.scale).unwrap_or(1.0);
            let collapse_hover = ctx.hover_opacities.get(&collapse_act).copied().unwrap_or(0.0);

            if collapse_hover > 0.01 || (collapse_scale - 1.0).abs() > 0.002 {
                render_button_frame(
                    pixmap,
                    &collapse_r,
                    Some(collapse_act),
                    ctx.palette,
                    c_alpha,
                    false,
                    ctx.hover_opacities,
                    ctx.button_press_states,
                    ctx.mask,
                );
            }

            let chevron = if self.collapsed { "[+]" } else { "[-]" };
            let chev_color = if collapse_hover > 0.02 {
                let ar = (ctx.palette.accent_primary.red() * 255.0) as u8;
                let ag = (ctx.palette.accent_primary.green() * 255.0) as u8;
                let ab = (ctx.palette.accent_primary.blue() * 255.0) as u8;
                Color::from_rgba8(ar, ag, ab, (245.0 * c_alpha) as u8)
            } else {
                Color::from_rgba8(160, 175, 195, (200.0 * c_alpha) as u8)
            };
            f.draw_text_right(pixmap, chevron, right_x, card_y + 17.0, 9.5 * collapse_scale, chev_color, true);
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

                // Fill from bottom up: use smoothly animated core percentage
                let core_val = if i < self.animated_cores.len() {
                    self.animated_cores[i]
                } else if i < self.cores.len() {
                    (self.cores[i] / 100.0).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let fill_h = (bar_h * core_val).max(1.0);
                let fy = bar_y + bar_h - fill_h;

                if let Some(fp) = build_rounded_rect(bx, fy, bar_w, fill_h, 2.0) {
                    let mut fp_paint = tiny_skia::Paint::default();
                    fp_paint.anti_alias = true;
                    let ar = ctx.palette.accent_primary.red();
                    let ag = ctx.palette.accent_primary.green();
                    let ab = ctx.palette.accent_primary.blue();

                    // Threshold-aware gradient: accent -> amber (>60%) -> coral (>85%)
                    let (r, g, b) = if core_val <= 0.60 {
                        (ar, ag, ab)
                    } else if core_val <= 0.85 {
                        let t = (core_val - 0.60) / 0.25;
                        let (target_r, target_g, target_b) = (242.0 / 255.0, 175.0 / 255.0, 55.0 / 255.0);
                        (
                            ar + (target_r - ar) * t,
                            ag + (target_g - ag) * t,
                            ab + (target_b - ab) * t,
                        )
                    } else {
                        let t = ((core_val - 0.85) / 0.15).min(1.0);
                        let (start_r, start_g, start_b) = (242.0 / 255.0, 175.0 / 255.0, 55.0 / 255.0);
                        let (target_r, target_g, target_b) = (240.0 / 255.0, 75.0 / 255.0, 75.0 / 255.0);
                        (
                            start_r + (target_r - start_r) * t,
                            start_g + (target_g - start_g) * t,
                            start_b + (target_b - start_b) * t,
                        )
                    };
                    fp_paint.set_color_rgba8((r * 255.0) as u8, (g * 255.0) as u8, (b * 255.0) as u8, (220.0 * c_alpha) as u8);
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::NeobrutalistPalette;
    use crate::widgets::draw::FontEngine;

    #[test]
    fn test_cpu_core_bars_update_and_render_usage() {
        let mut cpu = CpuCard::new(false); // expanded
        assert_eq!(cpu.collapsed, false);

        // Core 0: 100%, Core 1: 50%, Core 2: 0%
        let cores = vec![100.0, 50.0, 0.0, 10.0, 80.0, 25.0, 90.0, 5.0];
        cpu.update_sample(45.0, cores.clone(), true);

        assert_eq!(cpu.cores, cores);
        assert_eq!(cpu.animated_cores.len(), 8);
        assert!((cpu.animated_cores[0] - 1.0).abs() < 0.001);
        assert!((cpu.animated_cores[1] - 0.5).abs() < 0.001);
        assert!((cpu.animated_cores[2] - 0.0).abs() < 0.001);

        // Render into pixmap
        let mut pixmap = tiny_skia::Pixmap::new(270, 140).unwrap();
        pixmap.fill(Color::TRANSPARENT);
        let palette = NeobrutalistPalette::default();
        let font = FontEngine::load();
        let hover_opacities = std::collections::HashMap::new();
        let button_press_states = std::collections::HashMap::new();

        let ctx = RenderCtx {
            palette: &palette,
            font: font.as_ref(),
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

        let rect = Rect::from_xywh(12.0, 4.0, 246.0, 132.0).unwrap();
        let mut pm = pixmap.as_mut();
        cpu.render(&mut pm, &rect, &ctx);

        // Bar y range: bar_y is rect.top() + 70.0 = 74.0, bar_h = 24.0. Top of bar is y=74, bottom is y=98.
        // Core 0 (100% usage) should have filled pixels near the top of the bar (e.g. y = 76).
        // Core 2 (0% usage) should NOT have filled pixels near the top of the bar (y = 76).
        let pixels = pixmap.data();
        let stride = 270 * 4;

        // Core 0 x is around left_x = 24.0, width ~26.0
        let c0_x = 28;
        let c0_top_idx = (76 * stride + c0_x * 4) as usize;
        assert!(
            pixels[c0_top_idx + 3] > 0,
            "Core 0 at 100% usage must have fill at the top of the bar (y=76)"
        );

        // Core 2 (index 2) x is around 24 + 2 * (bar_w + 3) ~ 82
        let c2_x = 84;
        let c2_top_idx = (76 * stride + c2_x * 4) as usize;
        // In the track area, track has alpha = 20 (255 * 0.08 ~ 20).
        // A fill has alpha = 220. Core 2 at 0% usage must not have the high fill alpha at the top.
        assert!(
            pixels[c2_top_idx + 3] < 100,
            "Core 2 at 0% usage must NOT have filled bar at the top (y=76), got alpha {}",
            pixels[c2_top_idx + 3]
        );
    }
}
