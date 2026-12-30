use std::time::{Duration, Instant};
use tiny_skia::{Color, PixmapMut, Rect};

use crate::services::DisplayBrightnessData;
use crate::widgets::card::{Card, RenderCtx, WidgetAction};
use crate::widgets::draw::{rect_contains, render_card_background, SliderBar};

#[derive(Clone, Debug, PartialEq)]
pub struct DisplayBrightness {
    pub id: String,
    pub label: String,
    pub current: i32,
    pub max: i32,
    pub is_internal: bool,
    pub animated_val: f32,
}

pub struct BrightnessCard {
    pub displays: Vec<DisplayBrightness>,
    pub in_flight: bool,
    pub needs_fetch: bool,
    pub pending_set: Option<(String, i32, i32)>,
    pub last_write_at: Option<Instant>,
    pub ignore_until: Option<Instant>,
}

impl BrightnessCard {
    pub fn new() -> Self {
        Self {
            displays: Vec::new(),
            in_flight: false,
            needs_fetch: true,
            pending_set: None,
            last_write_at: None,
            ignore_until: None,
        }
    }

    pub fn pop_pending_write(&mut self, now: Instant) -> Option<(String, i32, i32)> {
        self.pending_set.as_ref()?;
        if let Some(last) = self.last_write_at {
            if now.duration_since(last) < Duration::from_millis(30) {
                return None;
            }
        }
        self.last_write_at = Some(now);
        self.pending_set.take()
    }

    pub fn update_brightness(&mut self, data: Vec<DisplayBrightnessData>) {
        self.in_flight = false;
        let now = Instant::now();
        let ignore = self.ignore_until.map(|d| now < d).unwrap_or(false);

        if self.displays.len() != data.len() {
            self.displays = data
                .into_iter()
                .map(|d| {
                    let pct = if d.max > 0 {
                        (d.current as f32 / d.max as f32).clamp(0.0, 1.0)
                    } else {
                        0.5
                    };
                    DisplayBrightness {
                        id: d.id,
                        label: d.label,
                        current: d.current,
                        max: d.max,
                        is_internal: d.is_internal,
                        animated_val: pct,
                    }
                })
                .collect();
        } else if !ignore {
            for (curr, d) in self.displays.iter_mut().zip(data) {
                curr.id = d.id;
                curr.label = d.label;
                curr.current = d.current;
                curr.max = d.max;
                curr.is_internal = d.is_internal;
            }
        }
    }
}

impl Default for BrightnessCard {
    fn default() -> Self {
        Self::new()
    }
}

impl Card for BrightnessCard {
    fn id(&self) -> &'static str {
        "brightness"
    }

    fn height(&self) -> f32 {
        if self.displays.is_empty() {
            0.0
        } else {
            24.0 + self.displays.len() as f32 * 34.0 + 8.0
        }
    }

    fn is_visible(&self) -> bool {
        !self.displays.is_empty()
    }

    fn tick(&mut self, _now: Instant, visible: bool) -> bool {
        if !visible {
            return false;
        }
        let anim_changed = self.step_animation();
        let pending = self.pending_set.is_some();
        anim_changed || pending
    }

    fn step_animation(&mut self) -> bool {
        let mut still = false;
        for disp in &mut self.displays {
            let target = if disp.max > 0 {
                (disp.current as f32 / disp.max as f32).clamp(0.0, 1.0)
            } else {
                0.5
            };
            let diff = target - disp.animated_val;
            if diff.abs() > 0.004 {
                disp.animated_val += diff * 0.20;
                still = true;
            } else {
                disp.animated_val = target;
            }
        }
        still
    }

    fn render(&self, pixmap: &mut PixmapMut, rect: &Rect, ctx: &RenderCtx) {
        if self.displays.is_empty() {
            return;
        }

        let alpha = ctx.card_alpha;
        let card_x = rect.left() + ctx.card_slide;
        let card_w = rect.width();
        let card_y = rect.top();
        let card_h = rect.height();
        let left_x = card_x + 12.0;
        let right_x = card_x + card_w - 12.0;
        let bar_w = card_w - 24.0;

        render_card_background(pixmap, card_x, card_y, card_w, card_h, alpha, ctx.mask);

        if let Some(f) = ctx.font {
            let header_color = Color::from_rgba8(195, 205, 220, (215.0 * alpha) as u8);
            f.draw_text(pixmap, "BRIGHTNESS", left_x, card_y + 17.0, 9.5, header_color, true);

            let sub = if self.displays.len() > 1 {
                format!("{} DISPLAYS", self.displays.len())
            } else {
                "DISPLAY".to_string()
            };
            let ar = (ctx.palette.accent_primary.red() * 255.0) as u8;
            let ag = (ctx.palette.accent_primary.green() * 255.0) as u8;
            let ab = (ctx.palette.accent_primary.blue() * 255.0) as u8;
            let sub_color = Color::from_rgba8(ar, ag, ab, (220.0 * alpha) as u8);
            f.draw_text_right(pixmap, &sub, right_x, card_y + 17.0, 9.0, sub_color, true);
        }

        for (i, disp) in self.displays.iter().enumerate() {
            let row_y = card_y + 24.0 + (i as f32 * 34.0);

            if let Some(f) = ctx.font {
                let name = if disp.label.len() > 20 {
                    format!("{}...", &disp.label[..18])
                } else {
                    disp.label.clone()
                };
                let label_color = Color::from_rgba8(220, 228, 240, (230.0 * alpha) as u8);
                f.draw_text(pixmap, &name, left_x, row_y + 12.0, 10.0, label_color, false);

                let pct_num = (disp.animated_val * 100.0).round() as i32;
                let pct_str = format!("{pct_num}%");
                let pct_color = Color::from_rgba8(255, 255, 255, (235.0 * alpha) as u8);
                f.draw_text_right(pixmap, &pct_str, right_x, row_y + 12.0, 10.0, pct_color, true);
            }

            let bar_y = row_y + 18.0;
            let b_act = WidgetAction::BrightnessSeek(i);
            let b_hover = ctx.hover_opacities.get(&b_act).copied().unwrap_or(0.0);
            let b_scale = ctx.button_press_states.get(&b_act).map(|s| s.scale).unwrap_or(1.0);
            SliderBar::render_slider(
                pixmap,
                left_x,
                bar_y,
                bar_w,
                7.0,
                disp.animated_val,
                6.0,
                None,
                ctx.palette,
                alpha,
                b_hover,
                b_scale,
                ctx.mask,
            );
        }
    }

    fn hit_test(&self, rect: &Rect, cursor_pos: (f32, f32)) -> Option<WidgetAction> {
        let (cx, cy) = cursor_pos;
        let card_x = rect.left();
        let card_w = rect.width();
        let card_y = rect.top();
        let left_x = card_x + 12.0;
        let bar_w = card_w - 24.0;

        for (i, _) in self.displays.iter().enumerate() {
            let row_y = card_y + 24.0 + (i as f32 * 34.0);
            let bar_y = row_y + 18.0;
            // Generous touch target (+/- 5px vertical)
            let slider_r = Rect::from_xywh(left_x, bar_y - 5.0, bar_w, 18.0).unwrap();
            if rect_contains(&slider_r, cx, cy) {
                return Some(WidgetAction::BrightnessSeek(i));
            }
        }
        None
    }

    fn on_event(&mut self, action: WidgetAction, cursor_x: f32, rect: &Rect) {
        if let WidgetAction::BrightnessSeek(i) = action {
            if i < self.displays.len() {
                let bar_x = rect.left() + 12.0;
                let bar_w = rect.width() - 24.0;
                let pct = ((cursor_x - bar_x) / bar_w).clamp(0.0, 1.0);
                let target = (pct * self.displays[i].max as f32).round() as i32;
                self.displays[i].current = target;
                self.displays[i].animated_val = pct;
                self.ignore_until = Some(Instant::now() + Duration::from_millis(400));
                self.pending_set = Some((
                    self.displays[i].id.clone(),
                    target,
                    self.displays[i].max,
                ));
            }
        }
    }

    fn release_press(&mut self) {
        self.last_write_at = None;
    }

    fn as_any_mut_brightness(&mut self) -> Option<&mut BrightnessCard> {
        Some(self)
    }
}
