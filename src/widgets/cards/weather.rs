use std::time::{Duration, Instant};
use tiny_skia::{Color, PixmapMut, Rect};

use crate::services::{WeatherCondition, WeatherData};
use crate::widgets::card::{Card, RenderCtx, WidgetAction};
use crate::widgets::draw::{
    draw_cloud_icon, draw_rain_icon, draw_snow_icon, draw_sun_icon, render_card_background,
};

pub struct WeatherCard {
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    pub units: String,
    pub location: Option<String>,
    pub data: Option<WeatherData>,
    pub last_refresh_instant: Option<Instant>,
    pub needs_fetch: bool,
    pub in_flight: bool,
}

impl WeatherCard {
    pub fn new(latitude: Option<f64>, longitude: Option<f64>, units: String) -> Self {
        // Attempt immediate load from local cache if present
        let cache_file = crate::paths::weather_cache_path();
        let cached: Option<WeatherData> = std::fs::read_to_string(&cache_file)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok());

        Self {
            latitude,
            longitude,
            units,
            location: None,
            data: cached,
            last_refresh_instant: None,
            needs_fetch: latitude.is_some() && longitude.is_some(),
            in_flight: false,
        }
    }

    pub fn with_location(mut self, location: Option<String>) -> Self {
        self.location = location;
        self
    }

    pub fn update_weather(&mut self, data: WeatherData) {
        self.in_flight = false;
        self.data = Some(data);
    }
}

impl Card for WeatherCard {
    fn id(&self) -> &'static str {
        "weather"
    }

    fn height(&self) -> f32 {
        if self.latitude.is_none() || self.longitude.is_none() {
            54.0
        } else {
            70.0
        }
    }

    fn tick(&mut self, now: Instant, visible: bool) -> bool {
        if !visible || self.latitude.is_none() || self.longitude.is_none() {
            return false;
        }

        // Refetch only when drawer opens and cache is older than 30 mins
        if !self.in_flight {
            let stale = match self.last_refresh_instant {
                None => true,
                Some(last) => now.duration_since(last) >= Duration::from_secs(1800),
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
        let c_alpha = ctx.card_alpha;
        let card_x = rect.left() + ctx.card_slide;
        let card_w = rect.width();
        let card_y = rect.top();
        let card_h = rect.height();
        let left_x = card_x + 12.0;
        let right_x = card_x + card_w - 12.0;

        render_card_background(pixmap, card_x, card_y, card_w, card_h, c_alpha, ctx.mask);

        // Location unconfigured: show hint card
        if self.latitude.is_none() || self.longitude.is_none() {
            if let Some(f) = ctx.font {
                let header_color = Color::from_rgba8(195, 205, 220, (215.0 * c_alpha) as u8);
                f.draw_text(pixmap, "WEATHER", left_x, card_y + 17.0, 10.0, header_color, true);

                let hint_color = Color::from_rgba8(240, 200, 95, (230.0 * c_alpha) as u8);
                f.draw_text(pixmap, "Set location in config.json", left_x, card_y + 35.0, 9.5, hint_color, true);

                let sub_color = Color::from_rgba8(160, 175, 195, (190.0 * c_alpha) as u8);
                f.draw_text_right(pixmap, "[no lat/lon]", right_x, card_y + 35.0, 8.5, sub_color, false);
            }
            return;
        }

        // Header
        if let Some(f) = ctx.font {
            let header_color = Color::from_rgba8(195, 205, 220, (215.0 * c_alpha) as u8);
            let title_w = f.measure_text("WEATHER", 10.0, true);
            f.draw_text(pixmap, "WEATHER", left_x, card_y + 17.0, 10.0, header_color, true);

            if let Some(ref loc) = self.location {
                let loc_color = Color::from_rgba8(140, 160, 190, (200.0 * c_alpha) as u8);
                // Truncate or simplify if width exceeds available header gap
                let max_loc_w = (right_x - left_x - title_w - 75.0).max(0.0);
                let loc_str = format!("- {}", loc);
                let text_to_draw = if f.measure_text(&loc_str, 9.0, false) <= max_loc_w {
                    loc_str
                } else if let Some((first, _)) = loc.split_once(',') {
                    format!("- {}", first.trim())
                } else {
                    loc_str
                };
                f.draw_text(pixmap, &text_to_draw, left_x + title_w + 6.0, card_y + 17.0, 9.0, loc_color, false);
            }
        }

        if let Some(ref d) = self.data {
            // Right-aligned status / high-low
            if let Some(f) = ctx.font {
                if d.is_stale_offline {
                    let now_secs = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|t| t.as_secs())
                        .unwrap_or(0);
                    let mins = (now_secs.saturating_sub(d.fetched_at_secs) / 60).max(1);
                    let offline_note = format!("Updated {}m ago (offline)", mins);
                    let off_color = Color::from_rgba8(235, 160, 90, (215.0 * c_alpha) as u8);
                    f.draw_text_right(pixmap, &offline_note, right_x, card_y + 17.0, 8.5, off_color, false);
                } else {
                    let hl_str = format!("H: {:.0}{}  L: {:.0}{}", d.temp_max, d.unit, d.temp_min, d.unit);
                    let hl_color = Color::from_rgba8(180, 195, 215, (210.0 * c_alpha) as u8);
                    f.draw_text_right(pixmap, &hl_str, right_x, card_y + 17.0, 9.5, hl_color, false);
                }
            }

            // Draw condition vector icon
            let icon_cx = left_x + 16.0;
            let icon_cy = card_y + 44.0;
            match d.condition {
                WeatherCondition::Sun => draw_sun_icon(pixmap, icon_cx, icon_cy, 6.0, c_alpha, ctx.mask),
                WeatherCondition::Cloud => draw_cloud_icon(pixmap, icon_cx, icon_cy, c_alpha, ctx.mask),
                WeatherCondition::Rain => draw_rain_icon(pixmap, icon_cx, icon_cy, c_alpha, ctx.mask),
                WeatherCondition::Snow => draw_snow_icon(pixmap, icon_cx, icon_cy, c_alpha, ctx.mask),
            }

            // Temperature text next to icon
            if let Some(f) = ctx.font {
                let temp_str = format!("{:.0}{}", d.temperature, d.unit);
                let temp_color = Color::from_rgba8(255, 255, 255, (240.0 * c_alpha) as u8);
                f.draw_text(pixmap, &temp_str, left_x + 36.0, card_y + 50.0, 17.0, temp_color, true);

                let cond_str = match d.condition {
                    WeatherCondition::Sun => "Sunny",
                    WeatherCondition::Cloud => "Cloudy",
                    WeatherCondition::Rain => "Rainy",
                    WeatherCondition::Snow => "Snowy",
                };
                let cond_color = Color::from_rgba8(190, 205, 225, (220.0 * c_alpha) as u8);
                f.draw_text_right(pixmap, cond_str, right_x, card_y + 50.0, 11.5, cond_color, false);
            }
        } else if let Some(f) = ctx.font {
            let loading_color = Color::from_rgba8(160, 175, 195, (190.0 * c_alpha) as u8);
            f.draw_text(pixmap, "Loading weather...", left_x, card_y + 45.0, 10.5, loading_color, false);
        }
    }

    fn hit_test(&self, _rect: &Rect, _cursor_pos: (f32, f32)) -> Option<WidgetAction> {
        None
    }

    fn on_event(&mut self, _action: WidgetAction, _cursor_x: f32, _rect: &Rect) {}

    fn release_press(&mut self) {}

    fn as_any_mut_weather(&mut self) -> Option<&mut WeatherCard> {
        Some(self)
    }
}
