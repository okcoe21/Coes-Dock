use std::time::{Duration, Instant};
use tiny_skia::{Color, PixmapMut, Rect};

use crate::services::AudioSinkData;
use crate::widgets::card::{Card, RenderCtx, WidgetAction};
use crate::widgets::draw::{build_rounded_rect, rect_contains, render_button_frame, render_card_background};

pub struct OutputSwitcherCard {
    pub sinks: Vec<AudioSinkData>,
    pub in_flight: bool,
    pub needs_fetch: bool,
    pub pending_sink: Option<u32>,
    pub last_check: Instant,
    pub pill_rel_y: f32,
    pub pill_target_rel_y: f32,
    pub pill_h: f32,
    pub pill_initialized: bool,
}

impl OutputSwitcherCard {
    pub fn new() -> Self {
        Self {
            sinks: Vec::new(),
            in_flight: false,
            needs_fetch: true,
            pending_sink: None,
            last_check: Instant::now() - Duration::from_secs(10),
            pill_rel_y: 0.0,
            pill_target_rel_y: 0.0,
            pill_h: 24.0,
            pill_initialized: false,
        }
    }

    pub fn update_sinks(&mut self, sinks: Vec<AudioSinkData>) {
        self.in_flight = false;
        self.sinks = sinks.into_iter().take(6).collect();
        if let Some(idx) = self.sinks.iter().position(|s| s.is_default) {
            let target = idx as f32 * 28.0;
            self.pill_target_rel_y = target;
            if !self.pill_initialized {
                self.pill_rel_y = target;
                self.pill_h = 24.0;
                self.pill_initialized = true;
            }
        }
    }
}

impl Default for OutputSwitcherCard {
    fn default() -> Self {
        Self::new()
    }
}

impl Card for OutputSwitcherCard {
    fn id(&self) -> &'static str {
        "output_switcher"
    }

    fn height(&self) -> f32 {
        if self.sinks.is_empty() {
            0.0
        } else {
            24.0 + self.sinks.len() as f32 * 28.0 + 8.0
        }
    }

    fn is_visible(&self) -> bool {
        !self.sinks.is_empty()
    }

    fn tick(&mut self, now: Instant, visible: bool) -> bool {
        if !visible {
            return false;
        }
        if !self.in_flight && now.duration_since(self.last_check).as_millis() >= 1500 {
            self.needs_fetch = true;
            self.last_check = now;
            true
        } else {
            false
        }
    }

    fn step_animation(&mut self) -> bool {
        if !self.pill_initialized {
            return false;
        }
        let mut anim = false;
        let dy = self.pill_target_rel_y - self.pill_rel_y;
        if dy.abs() > 0.2 {
            self.pill_rel_y += dy * 0.22;
            anim = true;
        } else {
            self.pill_rel_y = self.pill_target_rel_y;
        }

        let target_h = 24.0 + (dy.abs() * 0.18).min(10.0);
        let dh = target_h - self.pill_h;
        if dh.abs() > 0.2 {
            self.pill_h += dh * 0.22;
            anim = true;
        } else {
            self.pill_h = target_h;
            if (self.pill_h - 24.0).abs() > 0.2 {
                anim = true;
            }
        }
        anim
    }

    fn render(&self, pixmap: &mut PixmapMut, rect: &Rect, ctx: &RenderCtx) {
        if self.sinks.is_empty() {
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
            f.draw_text(pixmap, "OUTPUT", left_x, card_y + 17.0, 9.5, header_color, true);

            let sub = if self.sinks.len() > 1 {
                format!("{} SINKS", self.sinks.len())
            } else {
                "SINK".to_string()
            };
            let ar = (ctx.palette.accent_primary.red() * 255.0) as u8;
            let ag = (ctx.palette.accent_primary.green() * 255.0) as u8;
            let ab = (ctx.palette.accent_primary.blue() * 255.0) as u8;
            let sub_color = Color::from_rgba8(ar, ag, ab, (220.0 * alpha) as u8);
            f.draw_text_right(pixmap, &sub, right_x, card_y + 17.0, 9.0, sub_color, true);
        }

        let row_h = 24.0;
        let row_gap = 4.0;

        // Draw gliding & liquid-stretching active sink pill behind rows
        if self.pill_initialized && self.sinks.iter().any(|s| s.is_default) {
            let pill_cy = card_y + 24.0 + self.pill_rel_y + row_h / 2.0;
            let pill_y = pill_cy - self.pill_h / 2.0;
            if let Some(path) = build_rounded_rect(left_x, pill_y, bar_w, self.pill_h, 5.0) {
                let mut fill_paint = tiny_skia::Paint::default();
                fill_paint.anti_alias = true;
                let ar = (ctx.palette.accent_primary.red() * 255.0) as u8;
                let ag = (ctx.palette.accent_primary.green() * 255.0) as u8;
                let ab = (ctx.palette.accent_primary.blue() * 255.0) as u8;
                fill_paint.set_color_rgba8(ar, ag, ab, (42.0 * alpha) as u8);
                pixmap.fill_path(&path, &fill_paint, tiny_skia::FillRule::Winding, tiny_skia::Transform::identity(), ctx.mask);

                let mut stroke = tiny_skia::Stroke::default();
                stroke.width = 1.1;
                let mut border_paint = tiny_skia::Paint::default();
                border_paint.anti_alias = true;
                border_paint.set_color_rgba8(ar, ag, ab, (210.0 * alpha) as u8);
                pixmap.stroke_path(&path, &border_paint, &stroke, tiny_skia::Transform::identity(), ctx.mask);
            }
        }

        for (i, sink) in self.sinks.iter().enumerate() {
            let ry = card_y + 24.0 + (i as f32 * (row_h + row_gap));
            let row_r = Rect::from_xywh(left_x, ry, bar_w, row_h).unwrap();

            let action = WidgetAction::SetAudioSink(sink.id);
            let scale = ctx.button_press_states.get(&action).map(|s| s.scale).unwrap_or(1.0);

            if !sink.is_default {
                render_button_frame(
                    pixmap,
                    &row_r,
                    Some(action),
                    ctx.palette,
                    alpha,
                    false,
                    ctx.hover_opacities,
                    ctx.button_press_states,
                    ctx.mask,
                );
            }

            if let Some(f) = ctx.font {
                let max_chars = 22;
                let name = if sink.name.chars().count() > max_chars {
                    let t: String = sink.name.chars().take(max_chars - 3).collect();
                    format!("{t}...")
                } else {
                    sink.name.clone()
                };

                let text_color = if sink.is_default {
                    let ar = (ctx.palette.accent_primary.red() * 255.0) as u8;
                    let ag = (ctx.palette.accent_primary.green() * 255.0) as u8;
                    let ab = (ctx.palette.accent_primary.blue() * 255.0) as u8;
                    Color::from_rgba8(ar, ag, ab, (245.0 * alpha) as u8)
                } else {
                    Color::from_rgba8(210, 220, 235, (220.0 * alpha) as u8)
                };

                let indicator = if sink.is_default { "[ACTIVE] " } else { "" };
                let full_str = format!("{indicator}{name}");
                f.draw_text(pixmap, &full_str, left_x + 8.0, ry + 16.0, 9.5 * scale, text_color, sink.is_default);
            }
        }
    }

    fn hit_test(&self, rect: &Rect, cursor_pos: (f32, f32)) -> Option<WidgetAction> {
        if self.sinks.is_empty() {
            return None;
        }

        let (cx, cy) = cursor_pos;
        let card_x = rect.left();
        let card_w = rect.width();
        let card_y = rect.top();
        let left_x = card_x + 12.0;
        let bar_w = card_w - 24.0;
        let row_h = 24.0;
        let row_gap = 4.0;

        for (i, sink) in self.sinks.iter().enumerate() {
            let ry = card_y + 24.0 + (i as f32 * (row_h + row_gap));
            let row_r = Rect::from_xywh(left_x, ry, bar_w, row_h).unwrap();
            if rect_contains(&row_r, cx, cy) {
                return Some(WidgetAction::SetAudioSink(sink.id));
            }
        }
        None
    }

    fn on_event(&mut self, action: WidgetAction, _cursor_x: f32, _rect: &Rect) {
        if let WidgetAction::SetAudioSink(id) = action {
            for (i, sink) in self.sinks.iter_mut().enumerate() {
                sink.is_default = sink.id == id;
                if sink.is_default {
                    self.pill_target_rel_y = i as f32 * 28.0;
                    self.pill_initialized = true;
                }
            }
            self.pending_sink = Some(id);
        }
    }

    fn release_press(&mut self) {}

    fn as_any_mut_output_switcher(&mut self) -> Option<&mut OutputSwitcherCard> {
        Some(self)
    }
}
