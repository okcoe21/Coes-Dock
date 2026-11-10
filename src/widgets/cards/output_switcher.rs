use std::time::Instant;
use tiny_skia::{Color, PixmapMut, Rect};

use crate::services::AudioSinkData;
use crate::widgets::card::{Card, RenderCtx, WidgetAction};
use crate::widgets::draw::{build_rounded_rect, rect_contains, render_button_frame, render_card_background};

pub struct OutputSwitcherCard {
    pub sinks: Vec<AudioSinkData>,
    pub in_flight: bool,
    pub needs_fetch: bool,
    pub pending_sink: Option<u32>,
}

impl OutputSwitcherCard {
    pub fn new() -> Self {
        Self {
            sinks: Vec::new(),
            in_flight: false,
            needs_fetch: true,
            pending_sink: None,
        }
    }

    pub fn update_sinks(&mut self, sinks: Vec<AudioSinkData>) {
        self.in_flight = false;
        self.sinks = sinks.into_iter().take(4).collect();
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

    fn tick(&mut self, _now: Instant, _visible: bool) -> bool {
        false
    }

    fn step_animation(&mut self) -> bool {
        false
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

        for (i, sink) in self.sinks.iter().enumerate() {
            let ry = card_y + 24.0 + (i as f32 * (row_h + row_gap));
            let row_r = Rect::from_xywh(left_x, ry, bar_w, row_h).unwrap();

            let action = WidgetAction::SetAudioSink(sink.id);
            let scale = ctx.button_press_states.get(&action).map(|s| s.scale).unwrap_or(1.0);

            if sink.is_default {
                // Highlight active sink
                let radius = 5.0;
                if let Some(path) = build_rounded_rect(row_r.left(), row_r.top(), row_r.width(), row_r.height(), radius) {
                    let mut fill_paint = tiny_skia::Paint::default();
                    fill_paint.anti_alias = true;
                    let ar = (ctx.palette.accent_primary.red() * 255.0) as u8;
                    let ag = (ctx.palette.accent_primary.green() * 255.0) as u8;
                    let ab = (ctx.palette.accent_primary.blue() * 255.0) as u8;
                    fill_paint.set_color_rgba8(ar, ag, ab, (40.0 * alpha) as u8);
                    pixmap.fill_path(&path, &fill_paint, tiny_skia::FillRule::Winding, tiny_skia::Transform::identity(), ctx.mask);

                    let mut stroke = tiny_skia::Stroke::default();
                    stroke.width = 1.0;
                    let mut border_paint = tiny_skia::Paint::default();
                    border_paint.anti_alias = true;
                    border_paint.set_color_rgba8(ar, ag, ab, (200.0 * alpha) as u8);
                    pixmap.stroke_path(&path, &border_paint, &stroke, tiny_skia::Transform::identity(), ctx.mask);
                }
            } else {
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
                let name = if sink.name.len() > 24 {
                    format!("{}...", &sink.name[..22])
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
            for sink in &mut self.sinks {
                sink.is_default = sink.id == id;
            }
            self.pending_sink = Some(id);
        }
    }

    fn release_press(&mut self) {}

    fn as_any_mut_output_switcher(&mut self) -> Option<&mut OutputSwitcherCard> {
        Some(self)
    }
}
