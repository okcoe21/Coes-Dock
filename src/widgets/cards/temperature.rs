use std::time::Instant;
use tiny_skia::{Color, PixmapMut, Rect};

use crate::widgets::card::{Card, RenderCtx, WidgetAction};
use crate::widgets::draw::render_card_background;

pub struct TemperatureCard {
    pub cpu_temp_c: Option<f32>,
    pub gpu_temp_c: Option<f32>,
    pub threshold_elevated: f32,
    pub threshold_high: f32,
}

impl TemperatureCard {
    pub fn new(threshold_elevated: f32, threshold_high: f32) -> Self {
        Self {
            cpu_temp_c: None,
            gpu_temp_c: None,
            threshold_elevated,
            threshold_high,
        }
    }

    pub fn update_sample(&mut self, cpu_temp_c: Option<f32>, gpu_temp_c: Option<f32>) {
        self.cpu_temp_c = cpu_temp_c;
        self.gpu_temp_c = gpu_temp_c;
    }

    fn temp_color(&self, temp: f32, alpha: f32) -> Color {
        if temp >= self.threshold_high {
            Color::from_rgba8(240, 75, 75, (240.0 * alpha) as u8)
        } else if temp >= self.threshold_elevated {
            Color::from_rgba8(242, 175, 55, (240.0 * alpha) as u8)
        } else {
            Color::from_rgba8(230, 238, 248, (235.0 * alpha) as u8)
        }
    }
}

impl Default for TemperatureCard {
    fn default() -> Self {
        Self::new(75.0, 85.0)
    }
}

impl Card for TemperatureCard {
    fn id(&self) -> &'static str {
        "temperatures"
    }

    fn height(&self) -> f32 {
        54.0
    }

    fn tick(&mut self, _now: Instant, _visible: bool) -> bool {
        false
    }

    fn step_animation(&mut self) -> bool {
        false
    }

    fn render(&self, pixmap: &mut PixmapMut, rect: &Rect, ctx: &RenderCtx) {
        let c_alpha = ctx.card_alpha;
        let card_x = rect.left() + ctx.card_slide;
        let card_w = rect.width();
        let card_y = rect.top();
        let card_h = rect.height();
        let left_x = card_x + 12.0;
        let right_x = card_x + card_w - 12.0;

        render_card_background(pixmap, card_x, card_y, card_w, card_h, c_alpha, ctx.mask);

        if let Some(f) = ctx.font {
            let header_color = Color::from_rgba8(195, 205, 220, (215.0 * c_alpha) as u8);
            f.draw_text(pixmap, "TEMPERATURES", left_x, card_y + 17.0, 10.0, header_color, true);

            // CPU Temp
            let (cpu_str, cpu_color) = match self.cpu_temp_c {
                Some(t) => {
                    let badge = if t >= self.threshold_high {
                        " [HIGH]"
                    } else if t >= self.threshold_elevated {
                        " [ELEV]"
                    } else {
                        ""
                    };
                    (format!("CPU: {:.0} °C{}", t, badge), self.temp_color(t, c_alpha))
                }
                None => ("CPU: -- °C".to_string(), Color::from_rgba8(160, 175, 190, (190.0 * c_alpha) as u8)),
            };
            f.draw_text(pixmap, &cpu_str, left_x, card_y + 36.0, 10.5, cpu_color, true);

            // GPU Temp
            if let Some(gt) = self.gpu_temp_c {
                let badge = if gt >= self.threshold_high {
                    " [HIGH]"
                } else if gt >= self.threshold_elevated {
                    " [ELEV]"
                } else {
                    ""
                };
                let gpu_str = format!("GPU: {:.0} °C{}", gt, badge);
                let gpu_color = self.temp_color(gt, c_alpha);
                f.draw_text_right(pixmap, &gpu_str, right_x, card_y + 36.0, 10.5, gpu_color, true);
            } else {
                let gpu_str = "GPU: N/A";
                let gpu_color = Color::from_rgba8(150, 160, 175, (170.0 * c_alpha) as u8);
                f.draw_text_right(pixmap, gpu_str, right_x, card_y + 36.0, 10.0, gpu_color, false);
            }
        }
    }

    fn hit_test(&self, _rect: &Rect, _cursor_pos: (f32, f32)) -> Option<WidgetAction> {
        None
    }

    fn on_event(&mut self, _action: WidgetAction, _cursor_x: f32, _rect: &Rect) {}

    fn release_press(&mut self) {}

    fn as_any_mut_temperature(&mut self) -> Option<&mut TemperatureCard> {
        Some(self)
    }
}
