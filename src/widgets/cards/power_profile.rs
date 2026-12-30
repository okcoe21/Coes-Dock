use std::time::Instant;
use tiny_skia::{Color, PixmapMut, Rect};

use crate::services::PowerProfileStateData;
use crate::widgets::card::{Card, PowerProfile, RenderCtx, WidgetAction};
use crate::widgets::draw::{build_rounded_rect, rect_contains, render_button_frame, render_card_background};

pub struct PowerProfileCard {
    pub available: bool,
    pub active: PowerProfile,
    pub profiles: Vec<PowerProfile>,
    pub pending_profile: Option<PowerProfile>,
    pub in_flight: bool,
    pub needs_fetch: bool,
}

impl PowerProfileCard {
    pub fn new() -> Self {
        Self {
            available: false,
            active: PowerProfile::Balanced,
            profiles: vec![
                PowerProfile::PowerSaver,
                PowerProfile::Balanced,
                PowerProfile::Performance,
            ],
            pending_profile: None,
            in_flight: false,
            needs_fetch: true,
        }
    }

    pub fn update_power_profile(&mut self, data: PowerProfileStateData) {
        self.in_flight = false;
        self.available = data.available;
        if data.available {
            self.active = data.active;
            if !data.profiles.is_empty() {
                self.profiles = data.profiles;
            }
        }
    }
}

impl Default for PowerProfileCard {
    fn default() -> Self {
        Self::new()
    }
}

impl Card for PowerProfileCard {
    fn id(&self) -> &'static str {
        "power_profile"
    }

    fn height(&self) -> f32 {
        if !self.available {
            0.0
        } else {
            60.0
        }
    }

    fn is_visible(&self) -> bool {
        self.available
    }

    fn tick(&mut self, _now: Instant, _visible: bool) -> bool {
        false
    }

    fn step_animation(&mut self) -> bool {
        false
    }

    fn render(&self, pixmap: &mut PixmapMut, rect: &Rect, ctx: &RenderCtx) {
        if !self.available {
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

        let active_title = match self.active {
            PowerProfile::PowerSaver => "POWER SAVER",
            PowerProfile::Balanced => "BALANCED",
            PowerProfile::Performance => "PERFORMANCE",
        };

        if let Some(f) = ctx.font {
            let header_color = Color::from_rgba8(195, 205, 220, (215.0 * alpha) as u8);
            f.draw_text(pixmap, "POWER PROFILE", left_x, card_y + 17.0, 9.5, header_color, true);

            let ar = (ctx.palette.accent_primary.red() * 255.0) as u8;
            let ag = (ctx.palette.accent_primary.green() * 255.0) as u8;
            let ab = (ctx.palette.accent_primary.blue() * 255.0) as u8;
            let active_color = Color::from_rgba8(ar, ag, ab, (235.0 * alpha) as u8);
            f.draw_text_right(pixmap, active_title, right_x, card_y + 17.0, 9.5, active_color, true);
        }

        let btn_gap = 6.0;
        let n_btns = 3.0;
        let btn_w = (bar_w - (n_btns - 1.0) * btn_gap) / n_btns;
        let btn_h = 26.0;
        let btn_y = card_y + 24.0;

        let items = [
            ("SAVER", PowerProfile::PowerSaver),
            ("BALANCED", PowerProfile::Balanced),
            ("PERF", PowerProfile::Performance),
        ];

        for (i, (label, prof)) in items.iter().enumerate() {
            let bx = left_x + i as f32 * (btn_w + btn_gap);
            let btn_r = Rect::from_xywh(bx, btn_y, btn_w, btn_h).unwrap();
            let is_active = self.active == *prof;
            let act = WidgetAction::SetPowerProfile(*prof);
            let hover_amt = ctx.hover_opacities.get(&act).copied().unwrap_or(0.0);
            let scale = ctx
                .button_press_states
                .get(&act)
                .map(|s| s.scale)
                .unwrap_or(1.0);

            let cx = btn_r.left() + btn_w / 2.0;
            let cy = btn_y + btn_h / 2.0;
            let transform = if (scale - 1.0).abs() > 0.002 {
                tiny_skia::Transform::from_row(
                    scale,
                    0.0,
                    0.0,
                    scale,
                    cx * (1.0 - scale),
                    cy * (1.0 - scale),
                )
            } else {
                tiny_skia::Transform::identity()
            };

            if is_active {
                // Active profile accent pill with hover glow and tactile bounce
                if let Some(path) = build_rounded_rect(btn_r.left(), btn_r.top(), btn_r.width(), btn_r.height(), 6.0) {
                    let mut fill_paint = tiny_skia::Paint::default();
                    fill_paint.anti_alias = true;
                    let ar = (ctx.palette.accent_primary.red() * 255.0) as u8;
                    let ag = (ctx.palette.accent_primary.green() * 255.0) as u8;
                    let ab = (ctx.palette.accent_primary.blue() * 255.0) as u8;
                    let fill_a = 40.0 + 25.0 * hover_amt;
                    fill_paint.set_color_rgba8(ar, ag, ab, (fill_a * alpha) as u8);
                    pixmap.fill_path(&path, &fill_paint, tiny_skia::FillRule::Winding, transform, ctx.mask);

                    let mut stroke = tiny_skia::Stroke::default();
                    stroke.width = 1.2 + 0.3 * hover_amt;
                    let mut border_paint = tiny_skia::Paint::default();
                    border_paint.anti_alias = true;
                    let border_a = (200.0 + 40.0 * hover_amt).min(255.0);
                    border_paint.set_color_rgba8(ar, ag, ab, (border_a * alpha) as u8);
                    pixmap.stroke_path(&path, &border_paint, &stroke, transform, ctx.mask);
                }
            } else {
                render_button_frame(
                    pixmap,
                    &btn_r,
                    Some(act),
                    ctx.palette,
                    alpha,
                    false,
                    ctx.hover_opacities,
                    ctx.button_press_states,
                    ctx.mask,
                );
            }

            if let Some(f) = ctx.font {
                let text_color = if is_active {
                    let ar = (ctx.palette.accent_primary.red() * 255.0) as u8;
                    let ag = (ctx.palette.accent_primary.green() * 255.0) as u8;
                    let ab = (ctx.palette.accent_primary.blue() * 255.0) as u8;
                    Color::from_rgba8(ar, ag, ab, (245.0 * alpha) as u8)
                } else {
                    Color::from_rgba8(210, 220, 235, (200.0 * alpha) as u8)
                };

                let text_cy = btn_y + 17.0;
                f.draw_text_center(pixmap, label, cx, text_cy, 9.0 * scale, text_color, true);
            }
        }
    }

    fn hit_test(&self, rect: &Rect, cursor_pos: (f32, f32)) -> Option<WidgetAction> {
        if !self.available {
            return None;
        }

        let (cx, cy) = cursor_pos;
        let card_x = rect.left();
        let card_w = rect.width();
        let card_y = rect.top();
        let left_x = card_x + 12.0;
        let bar_w = card_w - 24.0;

        let btn_gap = 6.0;
        let n_btns = 3.0;
        let btn_w = (bar_w - (n_btns - 1.0) * btn_gap) / n_btns;
        let btn_h = 26.0;
        let btn_y = card_y + 24.0;

        let profiles = [
            PowerProfile::PowerSaver,
            PowerProfile::Balanced,
            PowerProfile::Performance,
        ];

        for (i, prof) in profiles.iter().enumerate() {
            let bx = left_x + i as f32 * (btn_w + btn_gap);
            let btn_r = Rect::from_xywh(bx, btn_y, btn_w, btn_h).unwrap();
            if rect_contains(&btn_r, cx, cy) {
                return Some(WidgetAction::SetPowerProfile(*prof));
            }
        }

        None
    }

    fn on_event(&mut self, action: WidgetAction, _cursor_x: f32, _rect: &Rect) {
        if let WidgetAction::SetPowerProfile(prof) = action {
            self.active = prof;
            self.pending_profile = Some(prof);
        }
    }

    fn release_press(&mut self) {}

    fn as_any_mut_power_profile(&mut self) -> Option<&mut PowerProfileCard> {
        Some(self)
    }
}
