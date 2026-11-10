use std::time::{Duration, Instant};
use tiny_skia::{Color, PixmapMut, Rect};

use crate::services::NextEventData;
use crate::widgets::card::{Card, RenderCtx, WidgetAction};
use crate::widgets::draw::render_card_background;

pub struct NextEventCard {
    pub ics_path: Option<String>,
    pub source: Option<String>,
    pub event: Option<NextEventData>,
    pub last_refresh_instant: Option<Instant>,
    pub needs_fetch: bool,
    pub in_flight: bool,
}

impl NextEventCard {
    pub fn new(ics_path: Option<String>, source: Option<String>) -> Self {
        let is_configured = ics_path.is_some() || source.as_deref() == Some("khal");
        Self {
            ics_path,
            source,
            event: None,
            last_refresh_instant: None,
            needs_fetch: is_configured,
            in_flight: false,
        }
    }

    pub fn is_configured(&self) -> bool {
        self.ics_path.is_some() || self.source.as_deref() == Some("khal")
    }

    pub fn update_event(&mut self, event: Option<NextEventData>) {
        self.in_flight = false;
        self.event = event;
    }
}

impl Card for NextEventCard {
    fn id(&self) -> &'static str {
        "next_event"
    }

    fn height(&self) -> f32 {
        if self.is_configured() {
            56.0
        } else {
            0.0
        }
    }

    fn is_visible(&self) -> bool {
        self.is_configured() && self.height() > 0.0
    }

    fn tick(&mut self, now: Instant, visible: bool) -> bool {
        if !visible || !self.is_configured() {
            return false;
        }

        if !self.in_flight {
            let stale = match self.last_refresh_instant {
                None => true,
                Some(last) => now.duration_since(last) >= Duration::from_secs(300),
            };
            if stale {
                self.needs_fetch = true;
                self.last_refresh_instant = Some(now);
                return true;
            }
        }
        false
    }

    fn step_animation(&mut self) -> bool {
        false
    }

    fn render(&self, pixmap: &mut PixmapMut, rect: &Rect, ctx: &RenderCtx) {
        if !self.is_configured() || rect.height() <= 0.0 {
            return;
        }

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
            f.draw_text(pixmap, "NEXT EVENT", left_x, card_y + 17.0, 10.0, header_color, true);

            if let Some(ref ev) = self.event {
                // Relative time badge on top right
                let badge_color = Color::from_rgba8(
                    (ctx.palette.accent_primary.red() * 255.0) as u8,
                    (ctx.palette.accent_primary.green() * 255.0) as u8,
                    (ctx.palette.accent_primary.blue() * 255.0) as u8,
                    (235.0 * c_alpha) as u8,
                );
                f.draw_text_right(pixmap, &ev.relative_time, right_x, card_y + 17.0, 10.0, badge_color, true);

                // Event title
                let title = if ev.title.chars().count() > 24 {
                    format!("{}...", ev.title.chars().take(22).collect::<String>())
                } else {
                    ev.title.clone()
                };
                let title_color = Color::from_rgba8(255, 255, 255, (235.0 * c_alpha) as u8);
                f.draw_text(pixmap, &title, left_x, card_y + 37.0, 11.5, title_color, true);
            } else {
                let note_color = Color::from_rgba8(160, 175, 195, (190.0 * c_alpha) as u8);
                f.draw_text(pixmap, "No upcoming events", left_x, card_y + 37.0, 10.5, note_color, false);
            }
        }
    }

    fn hit_test(&self, _rect: &Rect, _cursor_pos: (f32, f32)) -> Option<WidgetAction> {
        None
    }

    fn on_event(&mut self, _action: WidgetAction, _cursor_x: f32, _rect: &Rect) {}

    fn release_press(&mut self) {}

    fn as_any_mut_next_event(&mut self) -> Option<&mut NextEventCard> {
        Some(self)
    }
}
