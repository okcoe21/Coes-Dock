use std::time::{Duration, Instant};
use tiny_skia::{Color, FillRule, Paint, PixmapMut, Rect, Transform};

use smithay_client_toolkit::seat::keyboard::{KeyEvent, Modifiers};

use crate::widgets::card::{Card, RenderCtx, WidgetAction};
use crate::widgets::draw::{build_rounded_rect, rect_contains, render_card_background, FontEngine};
use crate::widgets::text_input::TextInput;

pub fn sanitize_clipboard_text(text: &str) -> String {
    let single_line: String = text
        .chars()
        .map(|c| if c == '\n' || c == '\r' || c == '\t' { ' ' } else { c })
        .collect();
    let parts: Vec<&str> = single_line.split_whitespace().collect();
    parts.join(" ")
}

pub fn truncate_to_width(
    f: &FontEngine,
    text: &str,
    max_w: f32,
    px_size: f32,
    use_bold: bool,
) -> String {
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

pub struct ClipboardCard {
    pub items: Vec<String>,
    pub search_input: TextInput,
    pub scroll_offset: usize,
    pub available: bool,
    pub confirming_clear: bool,
    pub confirm_deadline: Option<Instant>,
    pub needs_fetch: bool,
    pub in_flight: bool,
    pub pending_copy: Option<String>,
    pub pending_clear: bool,
    pub is_pinned: bool,
}

impl ClipboardCard {
    pub fn new() -> Self {
        Self {
            items: Vec::new(),
            search_input: TextInput::new("Search clipboard..."),
            scroll_offset: 0,
            available: true,
            confirming_clear: false,
            confirm_deadline: None,
            needs_fetch: true,
            in_flight: false,
            pending_copy: None,
            pending_clear: false,
            is_pinned: false,
        }
    }

    pub fn update_items(&mut self, new_items: Vec<String>) {
        self.items = new_items;
        if self.items.len() > 30 {
            self.items.truncate(30);
        }
        let max_off = self.max_scroll_offset();
        if self.scroll_offset > max_off {
            self.scroll_offset = max_off;
        }
    }

    pub fn set_available(&mut self, available: bool) {
        self.available = available;
    }

    pub fn filtered_indices(&self) -> Vec<usize> {
        let q = self.search_input.text().trim().to_lowercase();
        if q.is_empty() {
            (0..self.items.len()).collect()
        } else {
            self.items
                .iter()
                .enumerate()
                .filter(|(_, text)| text.to_lowercase().contains(&q))
                .map(|(i, _)| i)
                .collect()
        }
    }

    pub fn max_scroll_offset(&self) -> usize {
        let count = self.filtered_indices().len();
        count.saturating_sub(5)
    }
}

impl Default for ClipboardCard {
    fn default() -> Self {
        Self::new()
    }
}

impl Card for ClipboardCard {
    fn id(&self) -> &'static str {
        "clipboard"
    }

    fn height(&self) -> f32 {
        if !self.available {
            return 0.0;
        }
        let filtered_count = self.filtered_indices().len();
        if self.items.is_empty() || filtered_count == 0 {
            return 88.0;
        }
        let visible_count = filtered_count.min(5);
        let mut h = 58.0; // Header (26) + Search (28) + 4 pad
        h += visible_count as f32 * 28.0;
        if filtered_count > 5 {
            h += 24.0; // Scroll footer
        }
        h + 8.0
    }

    fn is_visible(&self) -> bool {
        self.available && self.height() > 0.0
    }

    fn is_focusable(&self) -> bool {
        self.available && self.is_pinned
    }

    fn is_focused(&self) -> bool {
        self.search_input.is_focused()
    }

    fn text_inputs(&self) -> Vec<&crate::widgets::TextInput> {
        vec![&self.search_input]
    }

    fn set_focused(&mut self, focused: bool) {
        if focused && !self.is_pinned {
            return;
        }
        self.search_input.set_focused(focused);
    }

    fn on_key(&mut self, event: &KeyEvent, modifiers: &Modifiers) -> bool {
        let prev_text = self.search_input.text().to_string();
        let handled = self.search_input.handle_key(event, modifiers);
        if self.search_input.text() != prev_text {
            self.scroll_offset = 0;
        }
        handled
    }

    fn paste_text(&mut self, text: &str) -> bool {
        let prev_text = self.search_input.text().to_string();
        let handled = self.search_input.paste(text);
        if self.search_input.text() != prev_text {
            self.scroll_offset = 0;
        }
        handled
    }

    fn tick(&mut self, now: Instant, _visible: bool) -> bool {
        let mut redraw = false;
        if self.confirming_clear {
            if let Some(dl) = self.confirm_deadline {
                if now >= dl {
                    self.confirming_clear = false;
                    self.confirm_deadline = None;
                    redraw = true;
                }
            }
        }
        if self.search_input.is_focused() && self.search_input.tick_caret() {
            redraw = true;
        }
        redraw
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

        let filtered = self.filtered_indices();

        // 1. Header: Title + Count + Clear/Confirm
        let header_color = Color::from_rgba8(195, 205, 220, (215.0 * c_alpha) as u8);
        f.draw_text(pixmap, "CLIPBOARD", left_x, card_y + 17.0, 10.0, header_color, true);

        let count_str = format!(" ({})", filtered.len());
        let title_w = f.measure_text("CLIPBOARD", 10.0, true);
        let count_color = Color::from_rgba8(150, 165, 185, (180.0 * c_alpha) as u8);
        f.draw_text(pixmap, &count_str, left_x + title_w, card_y + 17.0, 9.5, count_color, false);

        if !self.items.is_empty() {
            let (btn_text, btn_color) = if self.confirming_clear {
                ("[CONFIRM]", Color::from_rgba8(255, 95, 85, (240.0 * c_alpha) as u8))
            } else {
                ("[CLEAR]", Color::from_rgba8(155, 170, 190, (180.0 * c_alpha) as u8))
            };

            let btn_w = f.measure_text(btn_text, 9.5, self.confirming_clear);
            let btn_rect = Rect::from_xywh(right_x - btn_w - 4.0, card_y + 5.0, btn_w + 8.0, 18.0).unwrap();

            let clear_act = WidgetAction::ClearClipboardHistory;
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

        // 2. Search Input Box
        let search_rect = Rect::from_xywh(left_x, card_y + 26.0, card_w - 24.0, 24.0).unwrap();
        self.search_input.render(
            pixmap,
            &search_rect,
            Some(f),
            ctx.palette,
            c_alpha,
            ctx.mask,
        );

        // "pin to type" hint when unpinned
        if !ctx.is_pinned {
            let hint = "pin to type";
            let hint_color = Color::from_rgba8(150, 165, 185, (160.0 * c_alpha) as u8);
            f.draw_text_right(
                pixmap,
                hint,
                right_x - 8.0,
                card_y + 42.0,
                9.0,
                hint_color,
                false,
            );
        }

        // 3. Rows / Empty message
        if self.items.is_empty() {
            let empty_color = Color::from_rgba8(130, 140, 155, (160.0 * c_alpha) as u8);
            f.draw_text(pixmap, "Clipboard history is empty", left_x + 4.0, card_y + 68.0, 10.5, empty_color, false);
            return;
        }

        if filtered.is_empty() {
            let empty_color = Color::from_rgba8(130, 140, 155, (160.0 * c_alpha) as u8);
            f.draw_text(pixmap, "No matches found", left_x + 4.0, card_y + 68.0, 10.5, empty_color, false);
            return;
        }

        let max_off = self.max_scroll_offset();
        let offset = self.scroll_offset.min(max_off);
        let visible_count = (filtered.len() - offset).min(5);

        for (i, &item_idx) in filtered[offset..offset + visible_count].iter().enumerate() {
            let filtered_pos = offset + i;
            let raw_text = &self.items[item_idx];
            let clean_text = sanitize_clipboard_text(raw_text);

            let row_y = card_y + 56.0 + i as f32 * 28.0;
            let row_rect = Rect::from_xywh(left_x, row_y, card_w - 24.0, 26.0).unwrap();

            let copy_act = WidgetAction::CopyClipboardItem(filtered_pos);
            let copy_hover = ctx.hover_opacities.get(&copy_act).copied().unwrap_or(0.0);
            let copy_scale = ctx.button_press_states.get(&copy_act).map(|s| s.scale).unwrap_or(1.0);

            let rcx = row_rect.left() + row_rect.width() / 2.0;
            let rcy = row_rect.top() + row_rect.height() / 2.0;
            let r_transform = if (copy_scale - 1.0).abs() > 0.002 {
                Transform::from_row(copy_scale, 0.0, 0.0, copy_scale, rcx * (1.0 - copy_scale), rcy * (1.0 - copy_scale))
            } else {
                Transform::identity()
            };

            let dis_act = WidgetAction::DismissClipboardItem(filtered_pos);
            let dis_hover = ctx.hover_opacities.get(&dis_act).copied().unwrap_or(0.0);
            let dis_scale = ctx.button_press_states.get(&dis_act).map(|s| s.scale).unwrap_or(1.0);

            // Row background pill with hover transition and press scale
            if let Some(row_pill) = build_rounded_rect(row_rect.left(), row_rect.top(), row_rect.width(), row_rect.height(), 4.0) {
                let mut row_p = Paint::default();
                row_p.anti_alias = true;
                let fill_a = 6.0 + 14.0 * copy_hover;
                row_p.set_color_rgba8(255, 255, 255, (fill_a * c_alpha) as u8);
                pixmap.fill_path(&row_pill, &row_p, FillRule::Winding, r_transform, None);
            }

            // Truncated text
            let max_text_w = card_w - 24.0 - 28.0; // Leave room for [x]
            let display_text = if f.measure_text(&clean_text, 10.0, false) > max_text_w {
                truncate_to_width(f, &clean_text, max_text_w, 10.0, false)
            } else {
                clean_text
            };

            let text_color = Color::from_rgba8(220, 230, 242, (225.0 * c_alpha) as u8);
            f.draw_text(pixmap, &display_text, left_x + 6.0, row_y + 17.0, 10.0 * copy_scale, text_color, false);

            // Dismiss [x] hit area (20x20)
            let dismiss_rect = Rect::from_xywh(right_x - 20.0, row_y + 3.0, 18.0, 20.0).unwrap();
            let dcx = dismiss_rect.left() + dismiss_rect.width() / 2.0;
            let dcy = dismiss_rect.top() + dismiss_rect.height() / 2.0;
            let d_transform = if (dis_scale - 1.0).abs() > 0.002 {
                Transform::from_row(dis_scale, 0.0, 0.0, dis_scale, dcx * (1.0 - dis_scale), dcy * (1.0 - dis_scale))
            } else {
                Transform::identity()
            };

            if dis_hover > 0.01 {
                if let Some(x_pill) = build_rounded_rect(dismiss_rect.left(), dismiss_rect.top(), dismiss_rect.width(), dismiss_rect.height(), 4.0) {
                    let mut x_p = Paint::default();
                    x_p.anti_alias = true;
                    x_p.set_color_rgba8(255, 80, 80, (40.0 * dis_hover * c_alpha) as u8);
                    pixmap.fill_path(&x_pill, &x_p, FillRule::Winding, d_transform, None);
                }
            }

            let x_color = Color::from_rgba8(
                (130.0 + 125.0 * dis_hover).min(255.0) as u8,
                (145.0 - 50.0 * dis_hover).max(95.0) as u8,
                (165.0 - 80.0 * dis_hover).max(85.0) as u8,
                ((140.0 + 90.0 * dis_hover).min(255.0) * c_alpha) as u8,
            );
            f.draw_text_right(pixmap, "x", right_x - 5.0, row_y + 17.0, 9.5 * dis_scale, x_color, false);
        }

        // 4. Scroll Footer (if filtered.len() > 5)
        if filtered.len() > 5 {
            let footer_y = card_y + 56.0 + visible_count as f32 * 28.0 + 2.0;
            let start = offset + 1;
            let end = (offset + 5).min(filtered.len());
            let page_text = format!("{}-{} of {}", start, end, filtered.len());

            let info_color = Color::from_rgba8(140, 155, 175, (180.0 * c_alpha) as u8);
            f.draw_text(pixmap, &page_text, left_x + 4.0, footer_y + 13.0, 9.5, info_color, false);

            // Up [^] button
            let up_rect = Rect::from_xywh(right_x - 44.0, footer_y, 20.0, 18.0).unwrap();
            let up_act = WidgetAction::ScrollClipboardUp;
            let up_hover = ctx.hover_opacities.get(&up_act).copied().unwrap_or(0.0);
            let up_scale = ctx.button_press_states.get(&up_act).map(|s| s.scale).unwrap_or(1.0);
            if up_hover > 0.01 && offset > 0 {
                if let Some(up_pill) = build_rounded_rect(up_rect.left(), up_rect.top(), up_rect.width(), up_rect.height(), 4.0) {
                    let mut up_p = Paint::default();
                    up_p.anti_alias = true;
                    up_p.set_color_rgba8(255, 255, 255, (20.0 * up_hover * c_alpha) as u8);
                    pixmap.fill_path(&up_pill, &up_p, FillRule::Winding, Transform::identity(), None);
                }
            }
            let up_color = if offset > 0 {
                Color::from_rgba8(180, 195, 215, (200.0 * c_alpha) as u8)
            } else {
                Color::from_rgba8(110, 120, 135, (100.0 * c_alpha) as u8)
            };
            f.draw_text(pixmap, "[^]", right_x - 42.0, footer_y + 13.0, 9.5 * up_scale, up_color, false);

            // Down [v] button
            let down_rect = Rect::from_xywh(right_x - 20.0, footer_y, 20.0, 18.0).unwrap();
            let dn_act = WidgetAction::ScrollClipboardDown;
            let dn_hover = ctx.hover_opacities.get(&dn_act).copied().unwrap_or(0.0);
            let dn_scale = ctx.button_press_states.get(&dn_act).map(|s| s.scale).unwrap_or(1.0);
            if dn_hover > 0.01 && offset < max_off {
                if let Some(dn_pill) = build_rounded_rect(down_rect.left(), down_rect.top(), down_rect.width(), down_rect.height(), 4.0) {
                    let mut dn_p = Paint::default();
                    dn_p.anti_alias = true;
                    dn_p.set_color_rgba8(255, 255, 255, (20.0 * dn_hover * c_alpha) as u8);
                    pixmap.fill_path(&dn_pill, &dn_p, FillRule::Winding, Transform::identity(), None);
                }
            }
            let down_color = if offset < max_off {
                Color::from_rgba8(180, 195, 215, (200.0 * c_alpha) as u8)
            } else {
                Color::from_rgba8(110, 120, 135, (100.0 * c_alpha) as u8)
            };
            f.draw_text(pixmap, "[v]", right_x - 18.0, footer_y + 13.0, 9.5 * dn_scale, down_color, false);
        }
    }

    fn hit_test(&self, rect: &Rect, cursor_pos: (f32, f32)) -> Option<WidgetAction> {
        if !self.available || rect.height() <= 0.0 {
            return None;
        }

        let (cx, cy) = cursor_pos;
        let card_x = rect.left();
        let card_w = rect.width();
        let card_y = rect.top();
        let left_x = card_x + 12.0;
        let right_x = card_x + card_w - 12.0;

        // 1. Header: Clear / Confirm button
        if !self.items.is_empty() {
            let clear_rect = Rect::from_xywh(right_x - 70.0, card_y + 3.0, 70.0, 22.0).unwrap();
            if rect_contains(&clear_rect, cx, cy) {
                return Some(WidgetAction::ClearClipboardHistory);
            }
        }

        // 2. Search input
        let search_rect = Rect::from_xywh(left_x, card_y + 26.0, card_w - 24.0, 24.0).unwrap();
        if rect_contains(&search_rect, cx, cy) {
            if self.is_pinned {
                return Some(WidgetAction::FocusClipboardSearch);
            } else {
                return None;
            }
        }

        let filtered = self.filtered_indices();
        if filtered.is_empty() {
            return None;
        }

        let max_off = self.max_scroll_offset();
        let offset = self.scroll_offset.min(max_off);
        let visible_count = (filtered.len() - offset).min(5);

        // 3. Rows
        for i in 0..visible_count {
            let filtered_pos = offset + i;
            let row_y = card_y + 56.0 + i as f32 * 28.0;
            let row_rect = Rect::from_xywh(left_x, row_y, card_w - 24.0, 26.0).unwrap();
            if rect_contains(&row_rect, cx, cy) {
                let dismiss_rect = Rect::from_xywh(right_x - 22.0, row_y + 2.0, 22.0, 22.0).unwrap();
                if rect_contains(&dismiss_rect, cx, cy) {
                    return Some(WidgetAction::DismissClipboardItem(filtered_pos));
                } else {
                    return Some(WidgetAction::CopyClipboardItem(filtered_pos));
                }
            }
        }

        // 4. Scroll buttons in footer
        if filtered.len() > 5 {
            let footer_y = card_y + 56.0 + visible_count as f32 * 28.0 + 2.0;
            let up_rect = Rect::from_xywh(right_x - 44.0, footer_y, 20.0, 18.0).unwrap();
            if rect_contains(&up_rect, cx, cy) {
                return Some(WidgetAction::ScrollClipboardUp);
            }
            let down_rect = Rect::from_xywh(right_x - 20.0, footer_y, 20.0, 18.0).unwrap();
            if rect_contains(&down_rect, cx, cy) {
                return Some(WidgetAction::ScrollClipboardDown);
            }
        }

        None
    }

    fn on_event(&mut self, action: WidgetAction, _cursor_x: f32, _rect: &Rect) {
        match action {
            WidgetAction::FocusClipboardSearch => {
                if self.is_pinned {
                    self.search_input.set_focused(true);
                }
            }
            WidgetAction::ClearClipboardHistory => {
                if !self.confirming_clear {
                    self.confirming_clear = true;
                    self.confirm_deadline = Some(Instant::now() + Duration::from_secs(3));
                } else {
                    self.confirming_clear = false;
                    self.confirm_deadline = None;
                    self.pending_clear = true;
                    self.items.clear();
                    self.scroll_offset = 0;
                }
            }
            WidgetAction::CopyClipboardItem(filtered_pos) => {
                let filtered = self.filtered_indices();
                if let Some(&item_idx) = filtered.get(filtered_pos) {
                    if let Some(text) = self.items.get(item_idx) {
                        self.pending_copy = Some(text.clone());
                    }
                }
            }
            WidgetAction::DismissClipboardItem(filtered_pos) => {
                let filtered = self.filtered_indices();
                if let Some(&item_idx) = filtered.get(filtered_pos) {
                    if item_idx < self.items.len() {
                        self.items.remove(item_idx);
                        let max_off = self.max_scroll_offset();
                        if self.scroll_offset > max_off {
                            self.scroll_offset = max_off;
                        }
                    }
                }
            }
            WidgetAction::ScrollClipboardUp => {
                self.scroll_offset = self.scroll_offset.saturating_sub(1);
            }
            WidgetAction::ScrollClipboardDown => {
                let max_off = self.max_scroll_offset();
                if self.scroll_offset < max_off {
                    self.scroll_offset += 1;
                }
            }
            _ => {}
        }
    }

    fn release_press(&mut self) {}

    fn as_any_mut_clipboard(&mut self) -> Option<&mut ClipboardCard> {
        Some(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::NeobrutalistPalette;

    #[test]
    fn test_clipboard_filtering_and_search() {
        let mut card = ClipboardCard::new();
        card.update_items(vec![
            "rust programming".to_string(),
            "wayland compositor".to_string(),
            "cargo test --release".to_string(),
            "RUST_LOG=debug".to_string(),
            "plasma session".to_string(),
        ]);

        assert_eq!(card.filtered_indices().len(), 5);

        // Case-insensitive match for "rust"
        card.search_input.set_text("rust");
        let matches = card.filtered_indices();
        assert_eq!(matches.len(), 2);
        assert_eq!(matches[0], 0);
        assert_eq!(matches[1], 3);

        // Empty match
        card.search_input.set_text("nonexistent query");
        assert!(card.filtered_indices().is_empty());

        // Text reset
        card.search_input.set_text("");
        assert_eq!(card.filtered_indices().len(), 5);
    }

    #[test]
    fn test_clipboard_scroll_clamping() {
        let mut card = ClipboardCard::new();
        let items: Vec<String> = (0..8).map(|i| format!("item {i}")).collect();
        card.update_items(items);

        assert_eq!(card.max_scroll_offset(), 3);
        let dummy_rect = Rect::from_xywh(0.0, 0.0, 270.0, 200.0).unwrap();

        // Scroll down
        card.on_event(WidgetAction::ScrollClipboardDown, 0.0, &dummy_rect);
        assert_eq!(card.scroll_offset, 1);
        card.on_event(WidgetAction::ScrollClipboardDown, 0.0, &dummy_rect);
        assert_eq!(card.scroll_offset, 2);
        card.on_event(WidgetAction::ScrollClipboardDown, 0.0, &dummy_rect);
        assert_eq!(card.scroll_offset, 3);
        // Clamp at max
        card.on_event(WidgetAction::ScrollClipboardDown, 0.0, &dummy_rect);
        assert_eq!(card.scroll_offset, 3);

        // Scroll up
        card.on_event(WidgetAction::ScrollClipboardUp, 0.0, &dummy_rect);
        assert_eq!(card.scroll_offset, 2);
        card.on_event(WidgetAction::ScrollClipboardUp, 0.0, &dummy_rect);
        assert_eq!(card.scroll_offset, 1);
        card.on_event(WidgetAction::ScrollClipboardUp, 0.0, &dummy_rect);
        assert_eq!(card.scroll_offset, 0);
        // Clamp at 0
        card.on_event(WidgetAction::ScrollClipboardUp, 0.0, &dummy_rect);
        assert_eq!(card.scroll_offset, 0);
    }

    #[test]
    fn test_clipboard_two_step_clear_and_timeout() {
        let mut card = ClipboardCard::new();
        card.update_items(vec!["entry 1".to_string(), "entry 2".to_string()]);
        let dummy_rect = Rect::from_xywh(0.0, 0.0, 270.0, 200.0).unwrap();

        // Step 1: Arm confirmation
        assert!(!card.confirming_clear);
        card.on_event(WidgetAction::ClearClipboardHistory, 0.0, &dummy_rect);
        assert!(card.confirming_clear);
        assert!(card.confirm_deadline.is_some());
        assert!(!card.pending_clear);
        assert_eq!(card.items.len(), 2);

        // Timeout expires without second click
        let expired_time = Instant::now() + Duration::from_secs(5);
        let redraw = card.tick(expired_time, true);
        assert!(redraw);
        assert!(!card.confirming_clear);
        assert!(card.confirm_deadline.is_none());
        assert_eq!(card.items.len(), 2);

        // Step 1 again, then Step 2: Confirm
        card.on_event(WidgetAction::ClearClipboardHistory, 0.0, &dummy_rect);
        assert!(card.confirming_clear);
        card.on_event(WidgetAction::ClearClipboardHistory, 0.0, &dummy_rect);
        assert!(!card.confirming_clear);
        assert!(card.pending_clear);
        assert!(card.items.is_empty());
    }

    #[test]
    fn test_clipboard_item_dismissal_and_copy() {
        let mut card = ClipboardCard::new();
        card.update_items(vec!["first".to_string(), "second".to_string(), "third".to_string()]);
        let dummy_rect = Rect::from_xywh(0.0, 0.0, 270.0, 200.0).unwrap();

        // Copy item 1 ("second")
        card.on_event(WidgetAction::CopyClipboardItem(1), 0.0, &dummy_rect);
        assert_eq!(card.pending_copy.as_deref(), Some("second"));

        // Dismiss item 0 ("first")
        card.on_event(WidgetAction::DismissClipboardItem(0), 0.0, &dummy_rect);
        assert_eq!(card.items.len(), 2);
        assert_eq!(card.items[0], "second");
        assert_eq!(card.items[1], "third");
    }

    #[test]
    fn test_clipboard_pinned_focus_gate() {
        let mut card = ClipboardCard::new();
        let card_rect = Rect::from_xywh(0.0, 0.0, 270.0, 150.0).unwrap();
        let search_pos = (50.0, 35.0); // Inside search rect

        // When unpinned
        card.is_pinned = false;
        assert!(!card.is_focusable());
        assert_eq!(card.hit_test(&card_rect, search_pos), None);
        card.set_focused(true);
        assert!(!card.is_focused());

        // When pinned
        card.is_pinned = true;
        assert!(card.is_focusable());
        assert_eq!(card.hit_test(&card_rect, search_pos), Some(WidgetAction::FocusClipboardSearch));
        card.on_event(WidgetAction::FocusClipboardSearch, 50.0, &card_rect);
        assert!(card.is_focused());
        card.set_focused(false);
        assert!(!card.is_focused());
    }

    #[test]
    fn test_clipboard_render_no_panic() {
        let mut card = ClipboardCard::new();
        let mut pixmap = tiny_skia::Pixmap::new(270, 200).unwrap();
        let palette = NeobrutalistPalette::default();

        let ctx_unpinned = RenderCtx {
            palette: &palette,
            font: None,
            alpha: 1.0,
            card_alpha: 1.0,
            card_slide: 0.0,
            hovered_action: None,
            hover_opacities: &std::collections::HashMap::new(),
            button_press_states: &std::collections::HashMap::new(),
            mask: None,
            clip_rect: None,
            is_pinned: false,
            has_keyboard_focus: false,
        };

        let rect = Rect::from_xywh(0.0, 0.0, 270.0, card.height()).unwrap();
        // 1. Render empty unpinned
        card.render(&mut pixmap.as_mut(), &rect, &ctx_unpinned);

        // 2. Render populated pinned
        card.update_items(vec![
            "alpha".to_string(),
            "beta\nwith newlines\rand tabs".to_string(),
            "gamma".to_string(),
            "delta".to_string(),
            "epsilon".to_string(),
            "zeta".to_string(),
        ]);
        let ctx_pinned = RenderCtx {
            palette: &palette,
            font: None,
            alpha: 1.0,
            card_alpha: 1.0,
            card_slide: 0.0,
            hovered_action: Some(WidgetAction::CopyClipboardItem(1)),
            hover_opacities: &std::collections::HashMap::new(),
            button_press_states: &std::collections::HashMap::new(),
            mask: None,
            clip_rect: None,
            is_pinned: true,
            has_keyboard_focus: true,
        };
        let rect2 = Rect::from_xywh(0.0, 0.0, 270.0, card.height()).unwrap();
        card.render(&mut pixmap.as_mut(), &rect2, &ctx_pinned);
    }
}
