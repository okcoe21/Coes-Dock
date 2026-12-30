use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tiny_skia::{Color, FillRule, Paint, PixmapMut, Rect, Transform};

use crate::services::{format_relative_time, NotificationItem};
use crate::widgets::card::{Card, RenderCtx, WidgetAction};
use crate::widgets::draw::{build_rounded_rect, rect_contains, render_card_background, FontEngine};

pub struct NotificationCard {
    pub items: Vec<NotificationItem>,
    pub available: bool,
    pub confirming_clear: bool,
    pub confirm_deadline: Option<Instant>,
    pub pending_dismiss: Vec<u64>,
    pub pending_clear: bool,
}

impl NotificationCard {
    pub fn new() -> Self {
        Self {
            items: Vec::new(),
            available: true,
            confirming_clear: false,
            confirm_deadline: None,
            pending_dismiss: Vec::new(),
            pending_clear: false,
        }
    }

    pub fn set_available(&mut self, avail: bool) {
        self.available = avail;
    }

    pub fn set_initial(&mut self, items: Vec<NotificationItem>) {
        self.items = items;
    }

    pub fn add_item(&mut self, item: NotificationItem, max_history: usize) {
        self.items.insert(0, item);
        if self.items.len() > max_history {
            self.items.truncate(max_history);
        }
    }

    pub fn update_item(&mut self, item: NotificationItem) {
        if let Some(existing) = self.items.iter_mut().find(|it| it.id == item.id) {
            existing.summary = item.summary;
            existing.body = item.body;
            existing.timestamp_secs = item.timestamp_secs;
        }
    }

    pub fn remove_item(&mut self, id: u64) {
        if let Some(pos) = self.items.iter().position(|it| it.id == id) {
            self.items.remove(pos);
        }
    }

    pub fn clear_items(&mut self) {
        self.items.clear();
        self.confirming_clear = false;
        self.confirm_deadline = None;
    }
}

impl Default for NotificationCard {
    fn default() -> Self {
        Self::new()
    }
}

fn truncate_with_ellipsis(
    f: &FontEngine,
    text: &str,
    max_w: f32,
    px_size: f32,
    use_bold: bool,
) -> String {
    if max_w <= 0.0 {
        return String::new();
    }
    if f.measure_text(text, px_size, use_bold) <= max_w {
        return text.to_string();
    }
    let ellipsis_w = f.measure_text("...", px_size, use_bold);
    let avail = max_w - ellipsis_w;
    if avail <= 0.0 {
        return "...".to_string();
    }
    let mut current = String::new();
    for ch in text.chars() {
        let mut test = current.clone();
        test.push(ch);
        if f.measure_text(&test, px_size, use_bold) > avail {
            break;
        }
        current.push(ch);
    }
    current.push_str("...");
    current
}

impl Card for NotificationCard {
    fn id(&self) -> &'static str {
        "notifications"
    }

    fn height(&self) -> f32 {
        if !self.available {
            return 0.0;
        }
        if self.items.is_empty() {
            return 54.0;
        }
        let visible_count = self.items.len().min(5);
        let mut h = 32.0;
        h += visible_count as f32 * 46.0;
        if self.items.len() > 5 {
            h += 22.0;
        }
        h + 8.0
    }

    fn is_visible(&self) -> bool {
        self.available && self.height() > 0.0
    }

    fn tick(&mut self, now: Instant, _visible: bool) -> bool {
        if self.confirming_clear {
            if let Some(dl) = self.confirm_deadline {
                if now >= dl {
                    self.confirming_clear = false;
                    self.confirm_deadline = None;
                    return true;
                }
            }
        }
        false
    }

    fn step_animation(&mut self) -> bool {
        false
    }

    fn render(&self, pixmap: &mut PixmapMut, rect: &Rect, ctx: &RenderCtx) {
        if !self.available || rect.height() <= 0.0 {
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

        let f = match ctx.font {
            Some(engine) => engine,
            None => return,
        };

        // Header
        let header_color = Color::from_rgba8(195, 205, 220, (215.0 * c_alpha) as u8);
        f.draw_text(pixmap, "NOTIFICATIONS", left_x, card_y + 17.0, 10.0, header_color, true);

        if !self.items.is_empty() {
            let count_str = format!(" ({})", self.items.len());
            let title_w = f.measure_text("NOTIFICATIONS", 10.0, true);
            let count_color = Color::from_rgba8(150, 165, 185, (180.0 * c_alpha) as u8);
            f.draw_text(pixmap, &count_str, left_x + title_w, card_y + 17.0, 9.5, count_color, false);

            // Clear All / Confirm button
            let (btn_text, btn_color) = if self.confirming_clear {
                ("[CONFIRM]", Color::from_rgba8(255, 95, 85, (240.0 * c_alpha) as u8))
            } else {
                ("[CLEAR ALL]", Color::from_rgba8(155, 170, 190, (180.0 * c_alpha) as u8))
            };

            let btn_w = f.measure_text(btn_text, 9.5, self.confirming_clear);
            let btn_rect = Rect::from_xywh(right_x - btn_w - 4.0, card_y + 5.0, btn_w + 8.0, 18.0).unwrap();

            let clear_act = WidgetAction::ClearAllNotifications;
            let clear_hover = ctx.hover_opacities.get(&clear_act).copied().unwrap_or(0.0);
            let clear_scale = ctx.button_press_states.get(&clear_act).map(|s| s.scale).unwrap_or(1.0);
            let bcx = btn_rect.left() + btn_rect.width() / 2.0;
            let bcy = btn_rect.top() + btn_rect.height() / 2.0;
            let b_transform = if (clear_scale - 1.0).abs() > 0.002 {
                Transform::from_row(clear_scale, 0.0, 0.0, clear_scale, bcx * (1.0 - clear_scale), bcy * (1.0 - clear_scale))
            } else {
                Transform::identity()
            };

            if clear_hover > 0.01 || self.confirming_clear {
                if let Some(pill) = build_rounded_rect(btn_rect.left(), btn_rect.top(), btn_rect.width(), btn_rect.height(), 4.0) {
                    let mut fill_p = Paint::default();
                    fill_p.anti_alias = true;
                    if self.confirming_clear {
                        fill_p.set_color_rgba8(255, 80, 80, (40.0 * c_alpha) as u8);
                    } else {
                        fill_p.set_color_rgba8(255, 255, 255, (20.0 * clear_hover * c_alpha) as u8);
                    }
                    pixmap.fill_path(&pill, &fill_p, FillRule::Winding, b_transform, None);
                }
            }

            f.draw_text_right(pixmap, btn_text, right_x, card_y + 17.0, 9.5 * clear_scale, btn_color, self.confirming_clear);
        }

        // Body
        if self.items.is_empty() {
            let empty_color = Color::from_rgba8(130, 140, 155, (160.0 * c_alpha) as u8);
            f.draw_text(pixmap, "No notifications", left_x, card_y + 38.0, 11.0, empty_color, false);
            return;
        }

        let now_secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();

        let visible_items = self.items.iter().take(5);

        for (i, item) in visible_items.enumerate() {
            let row_y = card_y + 26.0 + i as f32 * 46.0;

            // Row background pill
            if let Some(row_pill) = build_rounded_rect(left_x - 4.0, row_y, card_w - 16.0, 42.0, 6.0) {
                let mut row_p = Paint::default();
                row_p.anti_alias = true;
                row_p.set_color_rgba8(255, 255, 255, (6.0 * c_alpha) as u8);
                pixmap.fill_path(&row_pill, &row_p, FillRule::Winding, Transform::identity(), None);
            }

            // Dismiss [x] hit area (at least 18px -> 20x20) with hover glow and press bounce
            let dismiss_rect = Rect::from_xywh(right_x - 20.0, row_y + 2.0, 20.0, 20.0).unwrap();
            let dis_act = WidgetAction::DismissNotification(item.id);
            let dis_hover = ctx.hover_opacities.get(&dis_act).copied().unwrap_or(0.0);
            let dis_scale = ctx.button_press_states.get(&dis_act).map(|s| s.scale).unwrap_or(1.0);
            let dcx = dismiss_rect.left() + dismiss_rect.width() / 2.0;
            let dcy = dismiss_rect.top() + dismiss_rect.height() / 2.0;
            let d_transform = if (dis_scale - 1.0).abs() > 0.002 {
                Transform::from_row(dis_scale, 0.0, 0.0, dis_scale, dcx * (1.0 - dis_scale), dcy * (1.0 - dis_scale))
            } else {
                Transform::identity()
            };

            if dis_hover > 0.01 {
                if let Some(x_pill) = build_rounded_rect(dismiss_rect.left(), dismiss_rect.top(), dismiss_rect.width(), dismiss_rect.height(), 4.0) {
                    let mut fill_p = Paint::default();
                    fill_p.anti_alias = true;
                    fill_p.set_color_rgba8(255, 95, 85, (35.0 * dis_hover * c_alpha) as u8);
                    pixmap.fill_path(&x_pill, &fill_p, FillRule::Winding, d_transform, None);
                }
            }
            let x_color = Color::from_rgba8(
                (150.0 + 90.0 * dis_hover).min(255.0) as u8,
                (160.0 + 80.0 * dis_hover).min(255.0) as u8,
                (175.0 + 70.0 * dis_hover).min(255.0) as u8,
                ((160.0 + 70.0 * dis_hover).min(255.0) * c_alpha) as u8,
            );
            f.draw_text_center(pixmap, "[x]", dismiss_rect.left() + 10.0, dismiss_rect.top() + 14.0, 9.5 * dis_scale, x_color, false);

            // Relative time string right-aligned before dismiss button
            let rel_time = format_relative_time(item.timestamp_secs, now_secs);
            let time_w = f.measure_text(&rel_time, 9.5, false);
            let time_color = Color::from_rgba8(140, 155, 175, (170.0 * c_alpha) as u8);
            let time_right_x = right_x - 24.0;
            f.draw_text_right(pixmap, &rel_time, time_right_x, row_y + 15.0, 9.5, time_color, false);

            // App Name (bold)
            let app_max_w = (time_right_x - time_w - 6.0 - left_x).max(10.0);
            let app_truncated = truncate_with_ellipsis(f, &item.app, app_max_w, 10.5, true);
            let app_color = Color::from_rgba8(235, 240, 250, (235.0 * c_alpha) as u8);
            f.draw_text(pixmap, &app_truncated, left_x, row_y + 15.0, 10.5, app_color, true);

            // Summary (or body first line if summary is empty)
            let raw_text = if !item.summary.trim().is_empty() {
                &item.summary
            } else {
                item.body.lines().next().unwrap_or("")
            };
            let text_max_w = card_w - 32.0;
            let summary_truncated = truncate_with_ellipsis(f, raw_text, text_max_w, 10.5, false);
            let summary_color = Color::from_rgba8(185, 195, 210, (200.0 * c_alpha) as u8);
            f.draw_text(pixmap, &summary_truncated, left_x, row_y + 32.0, 10.5, summary_color, false);
        }

        if self.items.len() > 5 {
            let more_y = card_y + 26.0 + 5.0 * 46.0 + 14.0;
            let more_text = format!("+{} more", self.items.len() - 5);
            let more_color = Color::from_rgba8(140, 155, 175, (170.0 * c_alpha) as u8);
            f.draw_text_center(pixmap, &more_text, left_x + (card_w - 24.0) / 2.0, more_y, 9.5, more_color, false);
        }
    }

    fn hit_test(&self, rect: &Rect, cursor_pos: (f32, f32)) -> Option<WidgetAction> {
        if !self.available {
            return None;
        }

        let card_x = rect.left();
        let card_w = rect.width();
        let card_y = rect.top();
        let right_x = card_x + card_w - 12.0;

        // Clear All button hit test
        if !self.items.is_empty() {
            let btn_w = if self.confirming_clear { 56.0 } else { 68.0 };
            let clear_r = Rect::from_xywh(right_x - btn_w - 4.0, card_y + 4.0, btn_w + 8.0, 20.0).unwrap();
            if rect_contains(&clear_r, cursor_pos.0, cursor_pos.1) {
                return Some(WidgetAction::ClearAllNotifications);
            }
        }

        // Dismiss [x] hit tests for visible items
        for (i, item) in self.items.iter().take(5).enumerate() {
            let row_y = card_y + 26.0 + i as f32 * 46.0;
            // 20x20 hit area (>= 18px required)
            let dismiss_rect = Rect::from_xywh(right_x - 20.0, row_y + 2.0, 20.0, 20.0).unwrap();
            if rect_contains(&dismiss_rect, cursor_pos.0, cursor_pos.1) {
                return Some(WidgetAction::DismissNotification(item.id));
            }
        }

        None
    }

    fn on_event(&mut self, action: WidgetAction, _cursor_x: f32, _rect: &Rect) {
        match action {
            WidgetAction::ClearAllNotifications => {
                if self.confirming_clear {
                    self.confirming_clear = false;
                    self.confirm_deadline = None;
                    self.pending_clear = true;
                } else {
                    self.confirming_clear = true;
                    self.confirm_deadline = Some(Instant::now() + Duration::from_secs(3));
                }
            }
            WidgetAction::DismissNotification(id) => {
                self.pending_dismiss.push(id);
            }
            _ => {}
        }
    }

    fn release_press(&mut self) {}

    fn as_any_mut_notifications(&mut self) -> Option<&mut NotificationCard> {
        Some(self)
    }
}
