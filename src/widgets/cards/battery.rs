use std::time::{Duration, Instant};
use tiny_skia::{Color, PixmapMut, Rect};

use crate::services::BatteryStateData;
use crate::widgets::card::{Card, RenderCtx, WidgetAction};
use crate::widgets::draw::{build_rounded_rect, render_card_background};

pub struct BatteryCard {
    pub available: bool,
    pub capacity: u8,
    pub animated_capacity: f32,
    pub status: String,
    pub time_remaining_mins: Option<u32>,
    pub in_flight: bool,
    pub needs_fetch: bool,
    pub last_fetch: Instant,
}

impl BatteryCard {
    pub fn new() -> Self {
        Self {
            available: false,
            capacity: 100,
            animated_capacity: 1.0,
            status: String::new(),
            time_remaining_mins: None,
            in_flight: false,
            needs_fetch: true,
            last_fetch: Instant::now() - Duration::from_secs(60),
        }
    }

    pub fn update_battery(&mut self, data: BatteryStateData) {
        self.in_flight = false;
        self.available = data.available;
        if data.available {
            self.capacity = data.capacity;
            self.status = data.status;
            self.time_remaining_mins = data.time_remaining_mins;
        }
    }
}

impl Default for BatteryCard {
    fn default() -> Self {
        Self::new()
    }
}

impl Card for BatteryCard {
    fn id(&self) -> &'static str {
        "battery"
    }

    fn height(&self) -> f32 {
        if !self.available {
            0.0
        } else {
            58.0
        }
    }

    fn is_visible(&self) -> bool {
        self.available
    }

    fn tick(&mut self, now: Instant, visible: bool) -> bool {
        if !visible {
            return false;
        }

        let mut changed = self.step_animation();

        if !self.in_flight && now.duration_since(self.last_fetch).as_secs() >= 30 {
            self.needs_fetch = true;
            self.last_fetch = now;
            changed = true;
        }

        changed
    }

    fn step_animation(&mut self) -> bool {
        let target = (self.capacity as f32 / 100.0).clamp(0.0, 1.0);
        let diff = target - self.animated_capacity;
        if diff.abs() > 0.004 {
            self.animated_capacity += diff * 0.18;
            true
        } else {
            self.animated_capacity = target;
            false
        }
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

        let is_charging = self.status.eq_ignore_ascii_case("charging");
        let is_full = self.status.eq_ignore_ascii_case("full");

        // Color shifts at low levels based on config
        let (r, g, b) = if is_charging {
            (105, 230, 160) // Charging mint green
        } else if (self.capacity as f32) <= 15.0 {
            (245, 95, 95) // Critical battery red
        } else if (self.capacity as f32) <= 30.0 {
            (245, 185, 75) // Low battery amber
        } else {
            let ar = (ctx.palette.accent_primary.red() * 255.0) as u8;
            let ag = (ctx.palette.accent_primary.green() * 255.0) as u8;
            let ab = (ctx.palette.accent_primary.blue() * 255.0) as u8;
            (ar, ag, ab)
        };

        if let Some(f) = ctx.font {
            let header_color = Color::from_rgba8(195, 205, 220, (215.0 * alpha) as u8);
            f.draw_text(pixmap, "BATTERY", left_x, card_y + 17.0, 9.5, header_color, true);

            let status_badge = if is_charging {
                format!("{}% [+] CHARGING", self.capacity)
            } else if is_full {
                "100% FULL".to_string()
            } else if let Some(mins) = self.time_remaining_mins {
                let h = mins / 60;
                let m = mins % 60;
                if h > 0 {
                    format!("{}% ({}h {}m)", self.capacity, h, m)
                } else {
                    format!("{}% ({}m)", self.capacity, m)
                }
            } else {
                format!("{}%", self.capacity)
            };

            let badge_color = Color::from_rgba8(r, g, b, (235.0 * alpha) as u8);
            f.draw_text_right(pixmap, &status_badge, right_x, card_y + 17.0, 10.0, badge_color, true);
        }

        // Battery Progress Load Bar
        let bar_y = card_y + 24.0;
        let radius = 4.0;

        if let Some(tp) = build_rounded_rect(left_x, bar_y, bar_w, 8.0, radius) {
            let mut track_paint = tiny_skia::Paint::default();
            track_paint.anti_alias = true;
            track_paint.set_color_rgba8(255, 255, 255, (22.0 * alpha) as u8);
            pixmap.fill_path(&tp, &track_paint, tiny_skia::FillRule::Winding, tiny_skia::Transform::identity(), ctx.mask);
        }

        let fill_w = (bar_w * self.animated_capacity.clamp(0.0, 1.0)).max(radius * 2.0);
        if let Some(fp) = build_rounded_rect(left_x, bar_y, fill_w, 8.0, radius) {
            let mut fill_paint = tiny_skia::Paint::default();
            fill_paint.anti_alias = true;
            fill_paint.set_color_rgba8(r, g, b, (235.0 * alpha) as u8);
            pixmap.fill_path(&fp, &fill_paint, tiny_skia::FillRule::Winding, tiny_skia::Transform::identity(), ctx.mask);
        }

        // Subtitle status description
        if let Some(f) = ctx.font {
            let desc = if is_charging {
                "Power Source: AC Adapter (Charging)"
            } else if is_full {
                "Power Source: AC Adapter (Fully Charged)"
            } else if let Some(mins) = self.time_remaining_mins {
                let h = mins / 60;
                if h > 0 {
                    "Estimated remaining battery runtime"
                } else {
                    "Low battery: connect charger soon"
                }
            } else {
                "Power Source: Battery"
            };

            let desc_color = Color::from_rgba8(170, 180, 195, (180.0 * alpha) as u8);
            f.draw_text(pixmap, desc, left_x, card_y + 46.0, 9.0, desc_color, false);
        }
    }

    fn hit_test(&self, _rect: &Rect, _cursor_pos: (f32, f32)) -> Option<WidgetAction> {
        None
    }

    fn on_event(&mut self, _action: WidgetAction, _cursor_x: f32, _rect: &Rect) {}

    fn release_press(&mut self) {}

    fn as_any_mut_battery(&mut self) -> Option<&mut BatteryCard> {
        Some(self)
    }
}
