use std::time::Instant;
use tiny_skia::{Color, Paint, PixmapMut, Rect, Stroke, Transform};

use crate::widgets::card::{Card, RenderCtx, WidgetAction};
use crate::widgets::draw::{build_rounded_rect, render_card_background};

#[cfg(test)]
pub static MOCK_TIME: std::sync::Mutex<Option<(String, &'static str, String)>> = std::sync::Mutex::new(None);
#[cfg(test)]
pub static MOCK_UPTIME: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

#[cfg(test)]
thread_local! {
    pub static THREAD_MOCK_TIME: std::cell::RefCell<Option<(String, &'static str, String)>> = const { std::cell::RefCell::new(None) };
    pub static THREAD_MOCK_UPTIME: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

pub fn get_current_time_and_date() -> (String, &'static str, String) {
    #[cfg(test)]
    {
        if let Some(t) = THREAD_MOCK_TIME.with(|c| c.borrow().clone()) {
            return t;
        }
        if let Ok(guard) = MOCK_TIME.lock() {
            if let Some(ref t) = *guard {
                return t.clone();
            }
        }
    }

    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    let now = unsafe { libc::time(std::ptr::null_mut()) };
    unsafe { libc::localtime_r(&now, &mut tm) };

    let is_pm = tm.tm_hour >= 12;
    let hour12 = match tm.tm_hour % 12 {
        0 => 12,
        h => h,
    };
    let am_pm = if is_pm { "PM" } else { "AM" };
    let time_str = format!("{:02}:{:02}:{:02}", hour12, tm.tm_min, tm.tm_sec);

    let days = [
        "Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday",
    ];
    let months = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let wday = (tm.tm_wday as usize).min(6);
    let mon = (tm.tm_mon as usize).min(11);
    let date_str = format!("{}, {} {:02}", days[wday], months[mon], tm.tm_mday);
    (time_str, am_pm, date_str)
}

#[allow(dead_code)]
pub fn get_system_uptime() -> String {
    #[cfg(test)]
    {
        if let Some(u) = THREAD_MOCK_UPTIME.with(|c| c.borrow().clone()) {
            return u;
        }
        if let Ok(guard) = MOCK_UPTIME.lock() {
            if let Some(ref u) = *guard {
                return u.clone();
            }
        }
    }

    crate::services::read_proc_uptime()
}

pub struct ClockCard {
    pub last_second: u8,
    pub uptime: String,
    pub in_flight: bool,
    pub last_uptime_req: Instant,
    pub needs_fetch: bool,
}

impl ClockCard {
    pub fn new() -> Self {
        Self {
            last_second: 0,
            uptime: "up 1m".to_string(),
            in_flight: false,
            last_uptime_req: Instant::now() - std::time::Duration::from_secs(10),
            needs_fetch: true,
        }
    }

    pub fn update_uptime(&mut self, uptime: String) {
        self.in_flight = false;
        self.uptime = uptime;
    }
}

impl Default for ClockCard {
    fn default() -> Self {
        Self::new()
    }
}

impl Card for ClockCard {
    fn id(&self) -> &'static str {
        "clock"
    }

    fn height(&self) -> f32 {
        66.0
    }

    fn tick(&mut self, now: Instant, visible: bool) -> bool {
        let current_sec = unsafe {
            let mut tm: libc::tm = std::mem::zeroed();
            let now_time = libc::time(std::ptr::null_mut());
            libc::localtime_r(&now_time, &mut tm);
            tm.tm_sec as u8
        };
        let sec_changed = if current_sec != self.last_second {
            self.last_second = current_sec;
            true
        } else {
            false
        };

        if visible && !self.in_flight && now.duration_since(self.last_uptime_req).as_millis() >= 5000 {
            self.needs_fetch = true;
            self.last_uptime_req = now;
        }

        sec_changed
    }

    fn step_animation(&mut self) -> bool {
        false
    }

    fn render(&self, pixmap: &mut PixmapMut, rect: &Rect, ctx: &RenderCtx) {
        let c0_alpha = ctx.card_alpha;
        let card_x = rect.left() + ctx.card_slide;
        let card_w = rect.width();
        let clock_y = rect.top();
        let clock_h = rect.height();
        let left_x = card_x + 12.0;
        let right_x = card_x + card_w - 12.0;

        render_card_background(pixmap, card_x, clock_y, card_w, clock_h, c0_alpha, ctx.mask);

        let (time_str, am_pm, date_str) = get_current_time_and_date();
        let uptime_str = {
            #[cfg(test)]
            {
                if let Some(u) = THREAD_MOCK_UPTIME.with(|c| c.borrow().clone()) {
                    u
                } else if let Ok(guard) = MOCK_UPTIME.lock() {
                    if let Some(ref u) = *guard {
                        u.clone()
                    } else {
                        self.uptime.clone()
                    }
                } else {
                    self.uptime.clone()
                }
            }
            #[cfg(not(test))]
            self.uptime.clone()
        };

        if let Some(f) = ctx.font {
            // Left: Big modern 12-hour Clock text with seconds
            let time_color = Color::from_rgba8(255, 255, 255, (255.0 * c0_alpha) as u8);
            let end_x = f.draw_text(
                pixmap,
                &time_str,
                left_x,
                clock_y + 33.0,
                24.0,
                time_color,
                true,
            );

            // AM/PM badge pill aligned cleanly next to time digits
            let pill_x = end_x + 6.0;
            let pill_y = clock_y + 18.0;
            let pill_w = 28.0;
            let pill_h = 17.0;
            if let Some(pp) = build_rounded_rect(pill_x, pill_y, pill_w, pill_h, 4.0) {
                let mut pill_paint = Paint::default();
                pill_paint.anti_alias = true;
                let ar = (ctx.palette.accent_primary.red() * 255.0) as u8;
                let ag = (ctx.palette.accent_primary.green() * 255.0) as u8;
                let ab = (ctx.palette.accent_primary.blue() * 255.0) as u8;
                pill_paint.set_color_rgba8(ar, ag, ab, (40.0 * c0_alpha) as u8);
                pixmap.fill_path(&pp, &pill_paint, tiny_skia::FillRule::Winding, Transform::identity(), ctx.mask);

                let mut pill_border = Paint::default();
                pill_border.anti_alias = true;
                pill_border.set_color_rgba8(ar, ag, ab, (210.0 * c0_alpha) as u8);
                let mut stroke = Stroke::default();
                stroke.width = 1.2;
                pixmap.stroke_path(&pp, &pill_border, &stroke, Transform::identity(), ctx.mask);

                let am_pm_color = Color::from_rgba8(ar, ag, ab, (255.0 * c0_alpha) as u8);
                f.draw_text_center(
                    pixmap,
                    am_pm,
                    pill_x + pill_w / 2.0,
                    clock_y + 30.5,
                    9.5,
                    am_pm_color,
                    true,
                );
            }

            // Top Right: Live Uptime pill badge
            let up_w = f.measure_text(&uptime_str, 9.5, true);
            let up_pill_w = up_w + 14.0;
            let up_pill_x = right_x - up_pill_w;
            let up_pill_y = clock_y + 17.0;
            let up_pill_h = 18.0;
            if let Some(up_p) = build_rounded_rect(up_pill_x, up_pill_y, up_pill_w, up_pill_h, 5.0) {
                let mut up_paint = Paint::default();
                up_paint.anti_alias = true;
                let ar = (ctx.palette.accent_primary.red() * 255.0) as u8;
                let ag = (ctx.palette.accent_primary.green() * 255.0) as u8;
                let ab = (ctx.palette.accent_primary.blue() * 255.0) as u8;
                up_paint.set_color_rgba8(ar, ag, ab, (30.0 * c0_alpha) as u8);
                pixmap.fill_path(&up_p, &up_paint, tiny_skia::FillRule::Winding, Transform::identity(), ctx.mask);

                let mut up_border = Paint::default();
                up_border.anti_alias = true;
                up_border.set_color_rgba8(ar, ag, ab, (180.0 * c0_alpha) as u8);
                let mut stroke = Stroke::default();
                stroke.width = 1.2;
                pixmap.stroke_path(&up_p, &up_border, &stroke, Transform::identity(), ctx.mask);

                let up_color = Color::from_rgba8(ar, ag, ab, (240.0 * c0_alpha) as u8);
                f.draw_text_center(
                    pixmap,
                    &uptime_str,
                    up_pill_x + up_pill_w / 2.0,
                    clock_y + 30.5,
                    9.5,
                    up_color,
                    true,
                );
            }

            // Bottom Left: Subtitle Date text
            let date_color = Color::from_rgba8(218, 226, 238, (220.0 * c0_alpha) as u8);
            f.draw_text(
                pixmap,
                &date_str,
                left_x,
                clock_y + 54.0,
                11.0,
                date_color,
                false,
            );

            // Bottom Right: System OS info
            let os_color = Color::from_rgba8(198, 210, 226, (215.0 * c0_alpha) as u8);
            f.draw_text_right(
                pixmap,
                "ARCH LINUX",
                right_x,
                clock_y + 54.0,
                9.5,
                os_color,
                true,
            );
        }
    }

    fn hit_test(&self, _rect: &Rect, _cursor_pos: (f32, f32)) -> Option<WidgetAction> {
        None
    }

    fn on_event(&mut self, _action: WidgetAction, _cursor_x: f32, _rect: &Rect) {}

    fn release_press(&mut self) {}

    fn as_any_mut_clock(&mut self) -> Option<&mut ClockCard> {
        Some(self)
    }
}
