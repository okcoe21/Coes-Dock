use std::cell::RefCell;
use std::time::Instant;
use tiny_skia::{Color, PixmapMut, Rect};

use crate::sampler::RingBuffer;
use crate::widgets::card::{Card, RenderCtx, WidgetAction};
use crate::widgets::draw::render_card_background;
use crate::widgets::sparkline::SparklineRenderer;

pub struct NetworkStatsCard {
    pub rx_bytes_sec: f32,
    pub tx_bytes_sec: f32,
    pub interface: String,
    pub is_wireless: bool,
    pub wifi_ssid: String,
    pub wifi_signal_pct: u8,
    pub wifi_connected: bool,
    pub sparkline_buffer: RingBuffer<f32, 60>,
    pub sparkline_renderer: RefCell<SparklineRenderer>,
    pub generation: u64,
}

fn format_speed(bytes_sec: f32) -> String {
    if bytes_sec < 1024.0 {
        format!("{:.0} B/s", bytes_sec.max(0.0))
    } else if bytes_sec < 1024.0 * 1024.0 {
        format!("{:.1} KB/s", bytes_sec / 1024.0)
    } else {
        format!("{:.2} MB/s", bytes_sec / (1024.0 * 1024.0))
    }
}

impl NetworkStatsCard {
    pub fn new() -> Self {
        Self {
            rx_bytes_sec: 0.0,
            tx_bytes_sec: 0.0,
            interface: "Offline".to_string(),
            is_wireless: false,
            wifi_ssid: String::new(),
            wifi_signal_pct: 0,
            wifi_connected: false,
            sparkline_buffer: RingBuffer::new(),
            sparkline_renderer: RefCell::new(SparklineRenderer::new()),
            generation: 0,
        }
    }

    pub fn update_sample(
        &mut self,
        rx_bytes_sec: f32,
        tx_bytes_sec: f32,
        interface: String,
        is_wireless: bool,
        push_sparkline: bool,
    ) {
        self.rx_bytes_sec = rx_bytes_sec;
        self.tx_bytes_sec = tx_bytes_sec;
        self.interface = interface;
        self.is_wireless = is_wireless;

        if push_sparkline {
            self.sparkline_buffer.push(rx_bytes_sec);
            self.generation = self.generation.wrapping_add(1);
        }
    }

    pub fn update_wifi(&mut self, ssid: String, signal_pct: u8, connected: bool) {
        self.wifi_ssid = ssid;
        self.wifi_signal_pct = signal_pct;
        self.wifi_connected = connected;
    }

    pub fn clear_buffer(&mut self) {
        self.sparkline_buffer.clear();
        self.sparkline_renderer.borrow_mut().clear_cache();
        self.generation = 0;
    }
}

impl Default for NetworkStatsCard {
    fn default() -> Self {
        Self::new()
    }
}

impl Card for NetworkStatsCard {
    fn id(&self) -> &'static str {
        "network"
    }

    fn height(&self) -> f32 {
        84.0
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
        let content_w = card_w - 24.0;

        render_card_background(pixmap, card_x, card_y, card_w, card_h, c_alpha, ctx.mask);

        // Header
        if let Some(f) = ctx.font {
            let header_color = Color::from_rgba8(195, 205, 220, (215.0 * c_alpha) as u8);
            f.draw_text(pixmap, "NETWORK", left_x, card_y + 17.0, 10.0, header_color, true);

            // Connection badge
            let badge_text = if self.is_wireless {
                if self.wifi_connected {
                    if self.wifi_ssid.is_empty() {
                        format!("Wi-Fi ({}%)", self.wifi_signal_pct)
                    } else {
                        format!("{} ({}%)", self.wifi_ssid, self.wifi_signal_pct)
                    }
                } else {
                    "[Disconnected]".to_string()
                }
            } else if self.interface == "Offline" {
                "[Offline]".to_string()
            } else {
                "[Wired]".to_string()
            };

            let badge_color = Color::from_rgba8(175, 190, 210, (210.0 * c_alpha) as u8);
            f.draw_text_right(pixmap, &badge_text, right_x, card_y + 17.0, 9.5, badge_color, false);

            // Rates line
            let dn_str = format_speed(self.rx_bytes_sec);
            let up_str = format_speed(self.tx_bytes_sec);
            let rates_text = format!("DN: {}    UP: {}", dn_str, up_str);
            let rates_color = Color::from_rgba8(255, 255, 255, (230.0 * c_alpha) as u8);
            f.draw_text(pixmap, &rates_text, left_x, card_y + 32.0, 10.0, rates_color, true);
        }

        // Sparkline for download speed
        let spark_rect = match Rect::from_xywh(left_x, card_y + 40.0, content_w, 34.0) {
            Some(r) => r,
            None => return,
        };

        let mut renderer = self.sparkline_renderer.borrow_mut();
        renderer.update_paths(
            &self.sparkline_buffer,
            &spark_rect,
            None, // Dynamic scale with 100 KB/s ceiling and smoothed peak
            self.generation,
        );
        renderer.render(pixmap, ctx.palette, c_alpha, ctx.mask);
    }

    fn hit_test(&self, _rect: &Rect, _cursor_pos: (f32, f32)) -> Option<WidgetAction> {
        None
    }

    fn on_event(&mut self, _action: WidgetAction, _cursor_x: f32, _rect: &Rect) {}

    fn release_press(&mut self) {}

    fn as_any_mut_network(&mut self) -> Option<&mut NetworkStatsCard> {
        Some(self)
    }
}
