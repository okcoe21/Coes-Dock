use std::time::{Duration, Instant};
use tiny_skia::{Color, PixmapMut, Rect};

use crate::services::TogglesStateData;
use crate::widgets::card::{Card, RenderCtx, WidgetAction};
use crate::widgets::draw::{build_rounded_rect, rect_contains, render_button_frame};

pub struct TogglesCard {
    pub available: bool,
    pub wifi: bool,
    pub bluetooth: bool,
    pub nightlight: bool,
    pub airplane: bool,
    pub visible_toggles: Vec<String>,
    pub in_flight: bool,
    pub needs_fetch: bool,
    pub pending_toggle: Option<WidgetAction>,
    pub ignore_nightlight_until: Option<Instant>,
}

impl TogglesCard {
    pub fn new() -> Self {
        Self {
            available: false,
            wifi: false,
            bluetooth: false,
            nightlight: false,
            airplane: false,
            visible_toggles: vec![
                "wifi".to_string(),
                "bluetooth".to_string(),
                "nightlight".to_string(),
                "airplane".to_string(),
            ],
            in_flight: false,
            needs_fetch: true,
            pending_toggle: None,
            ignore_nightlight_until: None,
        }
    }

    pub fn with_config(configured_toggles: Vec<String>, hidden: &[String]) -> Self {
        let mut card = Self::new();
        card.update_configured_toggles(configured_toggles, hidden);
        card
    }

    pub fn update_configured_toggles(&mut self, configured_toggles: Vec<String>, hidden: &[String]) {
        self.visible_toggles = configured_toggles
            .into_iter()
            .filter(|t| !hidden.contains(t))
            .collect();
    }

    pub fn update_toggles(&mut self, data: TogglesStateData) {
        self.in_flight = false;
        self.available = data.available;
        self.wifi = data.wifi;
        self.bluetooth = data.bluetooth;
        let ignore_nl = self
            .ignore_nightlight_until
            .map(|until| Instant::now() < until)
            .unwrap_or(false);
        if !ignore_nl {
            self.nightlight = data.nightlight;
        }
        self.airplane = data.airplane;
    }

    fn toggle_info(&self, id: &str) -> Option<(&'static str, WidgetAction, bool)> {
        match id {
            "wifi" => Some(("WIFI", WidgetAction::ToggleWifi, self.wifi)),
            "bluetooth" => Some(("BT", WidgetAction::ToggleBluetooth, self.bluetooth)),
            "nightlight" => Some(("NIGHT", WidgetAction::ToggleNightLight, self.nightlight)),
            "airplane" => Some(("AIR", WidgetAction::ToggleAirplane, self.airplane)),
            _ => None,
        }
    }
}

impl Default for TogglesCard {
    fn default() -> Self {
        Self::new()
    }
}

impl Card for TogglesCard {
    fn id(&self) -> &'static str {
        "toggles"
    }

    fn height(&self) -> f32 {
        if !self.available || self.visible_toggles.is_empty() {
            0.0
        } else {
            36.0
        }
    }

    fn is_visible(&self) -> bool {
        self.available && !self.visible_toggles.is_empty()
    }

    fn tick(&mut self, _now: Instant, _visible: bool) -> bool {
        false
    }

    fn step_animation(&mut self) -> bool {
        false
    }

    fn render(&self, pixmap: &mut PixmapMut, rect: &Rect, ctx: &RenderCtx) {
        if !self.available || self.visible_toggles.is_empty() {
            return;
        }

        let alpha = ctx.card_alpha;
        let card_x = rect.left() + ctx.card_slide;
        let card_w = rect.width();
        let card_y = rect.top();
        let left_x = card_x + 12.0;
        let bar_w = card_w - 24.0;

        let n = self.visible_toggles.len() as f32;
        let btn_gap = 6.0;
        let btn_w = (bar_w - (n - 1.0) * btn_gap) / n;
        let btn_h = 24.0;
        let btn_y = card_y + 6.0;

        for (i, t_id) in self.visible_toggles.iter().enumerate() {
            if let Some((label, action, is_active)) = self.toggle_info(t_id) {
                let bx = left_x + i as f32 * (btn_w + btn_gap);
                let btn_r = Rect::from_xywh(bx, btn_y, btn_w, btn_h).unwrap();

                let scale = ctx.button_press_states.get(&action).map(|s| s.scale).unwrap_or(1.0);
                let hover_amt = ctx.hover_opacities.get(&action).copied().unwrap_or(0.0);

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
                    // Active accent pill background with tactile hover glow and press scale
                    let radius = 6.0;
                    if let Some(path) = build_rounded_rect(btn_r.left(), btn_r.top(), btn_r.width(), btn_r.height(), radius) {
                        let mut fill_paint = tiny_skia::Paint::default();
                        fill_paint.anti_alias = true;
                        let ar = (ctx.palette.accent_primary.red() * 255.0) as u8;
                        let ag = (ctx.palette.accent_primary.green() * 255.0) as u8;
                        let ab = (ctx.palette.accent_primary.blue() * 255.0) as u8;
                        let fill_alpha = 245.0 + 10.0 * hover_amt;
                        fill_paint.set_color_rgba8(ar, ag, ab, (fill_alpha.min(255.0) * alpha) as u8);
                        pixmap.fill_path(&path, &fill_paint, tiny_skia::FillRule::Winding, transform, ctx.mask);

                        if hover_amt > 0.02 {
                            let mut border_paint = tiny_skia::Paint::default();
                            border_paint.anti_alias = true;
                            border_paint.set_color_rgba8(255, 255, 255, (200.0 * hover_amt * alpha) as u8);
                            let mut stroke = tiny_skia::Stroke::default();
                            stroke.width = 1.0 + 0.4 * hover_amt;
                            pixmap.stroke_path(&path, &border_paint, &stroke, transform, ctx.mask);
                        }
                    }
                } else {
                    render_button_frame(
                        pixmap,
                        &btn_r,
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
                    let text_color = if is_active {
                        Color::from_rgba8(20, 20, 25, (250.0 * alpha) as u8)
                    } else {
                        Color::from_rgba8(190, 200, 215, (220.0 * alpha) as u8)
                    };

                    let text_cy = btn_y + 16.0;
                    f.draw_text_center(pixmap, label, cx, text_cy, 9.0 * scale, text_color, true);
                }
            }
        }
    }

    fn hit_test(&self, rect: &Rect, cursor_pos: (f32, f32)) -> Option<WidgetAction> {
        if !self.available || self.visible_toggles.is_empty() {
            return None;
        }

        let (cx, cy) = cursor_pos;
        let card_x = rect.left();
        let card_w = rect.width();
        let card_y = rect.top();
        let left_x = card_x + 12.0;
        let bar_w = card_w - 24.0;

        let n = self.visible_toggles.len() as f32;
        let btn_gap = 6.0;
        let btn_w = (bar_w - (n - 1.0) * btn_gap) / n;
        let btn_h = 24.0;
        let btn_y = card_y + 6.0;

        for (i, t_id) in self.visible_toggles.iter().enumerate() {
            if let Some((_, action, _)) = self.toggle_info(t_id) {
                let bx = left_x + i as f32 * (btn_w + btn_gap);
                let btn_r = Rect::from_xywh(bx, btn_y, btn_w, btn_h).unwrap();
                if rect_contains(&btn_r, cx, cy) {
                    return Some(action);
                }
            }
        }
        None
    }

    fn on_event(&mut self, action: WidgetAction, _cursor_x: f32, _rect: &Rect) {
        match action {
            WidgetAction::ToggleWifi => {
                self.wifi = !self.wifi;
                self.pending_toggle = Some(action);
            }
            WidgetAction::ToggleBluetooth => {
                self.bluetooth = !self.bluetooth;
                self.pending_toggle = Some(action);
            }
            WidgetAction::ToggleNightLight => {
                self.nightlight = !self.nightlight;
                self.ignore_nightlight_until = Some(Instant::now() + Duration::from_millis(800));
                self.pending_toggle = Some(action);
            }
            WidgetAction::ToggleAirplane => {
                self.airplane = !self.airplane;
                self.pending_toggle = Some(action);
            }
            _ => {}
        }
    }

    fn release_press(&mut self) {}

    fn as_any_mut_toggles(&mut self) -> Option<&mut TogglesCard> {
        Some(self)
    }
}
