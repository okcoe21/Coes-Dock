use std::time::{Duration, Instant};
use smithay_client_toolkit::seat::keyboard::{KeyEvent, Keysym, Modifiers};
use tiny_skia::{Color, FillRule, Mask, Paint, PixmapMut, Rect, Stroke, Transform};

use crate::theme::NeobrutalistPalette;
use super::draw::{build_rounded_rect, FontEngine};

#[inline]
pub fn char_count(s: &str) -> usize {
    s.chars().count()
}

#[inline]
pub fn char_to_byte_idx(s: &str, char_idx: usize) -> usize {
    s.char_indices()
        .nth(char_idx)
        .map(|(idx, _)| idx)
        .unwrap_or(s.len())
}

#[inline]
#[allow(dead_code)]
pub fn byte_to_char_idx(s: &str, byte_idx: usize) -> usize {
    s.char_indices()
        .take_while(|(idx, _)| *idx < byte_idx)
        .count()
}

pub struct TextInput {
    pub text: String,
    pub placeholder: String,
    pub cursor: usize,                   // Character index (0..=char_count)
    pub selection_anchor: Option<usize>, // Character index if selection active
    pub is_focused: bool,
    pub caret_visible: bool,
    pub last_caret_blink: Instant,
    #[allow(dead_code)]
    pub height: f32,
}

#[allow(dead_code)]
impl TextInput {
    pub fn new(placeholder: &str) -> Self {
        Self {
            text: String::new(),
            placeholder: placeholder.to_string(),
            cursor: 0,
            selection_anchor: None,
            is_focused: false,
            caret_visible: false,
            last_caret_blink: Instant::now(),
            height: 32.0,
        }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn set_text(&mut self, text: &str) {
        self.text = text.chars().filter(|c| !c.is_control() || *c == ' ').collect();
        self.cursor = char_count(&self.text);
        self.selection_anchor = None;
    }

    pub fn is_focused(&self) -> bool {
        self.is_focused
    }

    pub fn set_focused(&mut self, focused: bool) {
        self.is_focused = focused;
        if focused {
            self.caret_visible = true;
            self.last_caret_blink = Instant::now();
        } else {
            self.caret_visible = false;
            self.selection_anchor = None;
        }
    }

    pub fn has_selection(&self) -> bool {
        match self.selection_anchor {
            Some(anchor) => anchor != self.cursor,
            None => false,
        }
    }

    pub fn selection_range(&self) -> Option<(usize, usize)> {
        let anchor = self.selection_anchor?;
        if anchor == self.cursor {
            None
        } else {
            Some((anchor.min(self.cursor), anchor.max(self.cursor)))
        }
    }

    pub fn delete_selection(&mut self) -> bool {
        if let Some((start_char, end_char)) = self.selection_range() {
            let start_b = char_to_byte_idx(&self.text, start_char);
            let end_b = char_to_byte_idx(&self.text, end_char);
            self.text.replace_range(start_b..end_b, "");
            self.cursor = start_char;
            self.selection_anchor = None;
            self.caret_visible = true;
            self.last_caret_blink = Instant::now();
            true
        } else {
            false
        }
    }

    pub fn insert_char_str(&mut self, s: &str) {
        self.delete_selection();
        let cursor_b = char_to_byte_idx(&self.text, self.cursor);
        self.text.insert_str(cursor_b, s);
        self.cursor += char_count(s);
        self.caret_visible = true;
        self.last_caret_blink = Instant::now();
    }

    pub fn backspace(&mut self) -> bool {
        if self.delete_selection() {
            return true;
        }
        if self.cursor > 0 {
            let prev_char = self.cursor - 1;
            let start_b = char_to_byte_idx(&self.text, prev_char);
            let end_b = char_to_byte_idx(&self.text, self.cursor);
            self.text.replace_range(start_b..end_b, "");
            self.cursor = prev_char;
            self.caret_visible = true;
            self.last_caret_blink = Instant::now();
            true
        } else {
            false
        }
    }

    pub fn delete(&mut self) -> bool {
        if self.delete_selection() {
            return true;
        }
        let total = char_count(&self.text);
        if self.cursor < total {
            let start_b = char_to_byte_idx(&self.text, self.cursor);
            let end_b = char_to_byte_idx(&self.text, self.cursor + 1);
            self.text.replace_range(start_b..end_b, "");
            self.caret_visible = true;
            self.last_caret_blink = Instant::now();
            true
        } else {
            false
        }
    }

    pub fn move_left(&mut self, extend_selection: bool) -> bool {
        if extend_selection {
            if self.selection_anchor.is_none() {
                self.selection_anchor = Some(self.cursor);
            }
            if self.cursor > 0 {
                self.cursor -= 1;
                self.caret_visible = true;
                self.last_caret_blink = Instant::now();
                return true;
            }
        } else {
            let changed = self.cursor > 0 || self.has_selection();
            if let Some((start, _)) = self.selection_range() {
                self.cursor = start;
            } else if self.cursor > 0 {
                self.cursor -= 1;
            }
            self.selection_anchor = None;
            self.caret_visible = true;
            self.last_caret_blink = Instant::now();
            return changed;
        }
        false
    }

    pub fn move_right(&mut self, extend_selection: bool) -> bool {
        let total = char_count(&self.text);
        if extend_selection {
            if self.selection_anchor.is_none() {
                self.selection_anchor = Some(self.cursor);
            }
            if self.cursor < total {
                self.cursor += 1;
                self.caret_visible = true;
                self.last_caret_blink = Instant::now();
                return true;
            }
        } else {
            let changed = self.cursor < total || self.has_selection();
            if let Some((_, end)) = self.selection_range() {
                self.cursor = end;
            } else if self.cursor < total {
                self.cursor += 1;
            }
            self.selection_anchor = None;
            self.caret_visible = true;
            self.last_caret_blink = Instant::now();
            return changed;
        }
        false
    }

    pub fn move_home(&mut self, extend_selection: bool) -> bool {
        if extend_selection {
            if self.selection_anchor.is_none() {
                self.selection_anchor = Some(self.cursor);
            }
            let changed = self.cursor != 0;
            self.cursor = 0;
            self.caret_visible = true;
            self.last_caret_blink = Instant::now();
            changed
        } else {
            let changed = self.cursor != 0 || self.has_selection();
            self.cursor = 0;
            self.selection_anchor = None;
            self.caret_visible = true;
            self.last_caret_blink = Instant::now();
            changed
        }
    }

    pub fn move_end(&mut self, extend_selection: bool) -> bool {
        let total = char_count(&self.text);
        if extend_selection {
            if self.selection_anchor.is_none() {
                self.selection_anchor = Some(self.cursor);
            }
            let changed = self.cursor != total;
            self.cursor = total;
            self.caret_visible = true;
            self.last_caret_blink = Instant::now();
            changed
        } else {
            let changed = self.cursor != total || self.has_selection();
            self.cursor = total;
            self.selection_anchor = None;
            self.caret_visible = true;
            self.last_caret_blink = Instant::now();
            changed
        }
    }

    pub fn select_all(&mut self) -> bool {
        let total = char_count(&self.text);
        if total == 0 {
            return false;
        }
        self.selection_anchor = Some(0);
        self.cursor = total;
        self.caret_visible = true;
        self.last_caret_blink = Instant::now();
        true
    }

    pub fn paste(&mut self, text: &str) -> bool {
        let normalized = text.replace("\r\n", "\n").replace('\r', "\n").replace('\n', " ");
        let cleaned: String = normalized
            .chars()
            .filter(|c| !c.is_control() || *c == ' ')
            .take(1024)
            .collect();
        if cleaned.is_empty() {
            return false;
        }
        self.insert_char_str(&cleaned);
        true
    }

    pub fn handle_key(&mut self, event: &KeyEvent, modifiers: &Modifiers) -> bool {
        if !self.is_focused {
            return false;
        }

        // 1. Ctrl shortcuts
        if modifiers.ctrl && !modifiers.alt {
            match event.keysym {
                Keysym::a | Keysym::A => return self.select_all(),
                // Other Ctrl+letter combinations must produce no text insertion
                _ => return false,
            }
        }

        // 2. Alt combinations produce no text insertion
        if modifiers.alt {
            return false;
        }

        // 3. Navigation & editing keys
        match event.keysym {
            Keysym::BackSpace => return self.backspace(),
            Keysym::Delete => return self.delete(),
            Keysym::Left => return self.move_left(modifiers.shift),
            Keysym::Right => return self.move_right(modifiers.shift),
            Keysym::Home => return self.move_home(modifiers.shift),
            Keysym::End => return self.move_end(modifiers.shift),
            // Control keys that produce no text
            Keysym::Return | Keysym::KP_Enter | Keysym::Escape | Keysym::Tab => return false,
            _ => {}
        }

        // 4. Printable characters from KeyEvent.utf8
        if let Some(ref s) = event.utf8 {
            let clean: String = s.chars().filter(|c| !c.is_control()).collect();
            if !clean.is_empty() {
                self.insert_char_str(&clean);
                return true;
            }
        }

        false
    }

    pub fn handle_click(&mut self, click_x: f32, text_start_x: f32, font: &FontEngine, px_size: f32) -> bool {
        self.set_focused(true);
        self.selection_anchor = None;

        let total = char_count(&self.text);
        if total == 0 {
            self.cursor = 0;
            return true;
        }

        let rel_x = click_x - text_start_x;
        if rel_x <= 0.0 {
            self.cursor = 0;
            return true;
        }

        let mut cumulative_w = 0.0;
        let mut best_cursor = total;

        for (i, ch) in self.text.chars().enumerate() {
            let mut buf = [0u8; 4];
            let char_str = ch.encode_utf8(&mut buf);
            let char_w = font.measure_text(char_str, px_size, false);
            let mid_w = cumulative_w + char_w / 2.0;
            if rel_x < mid_w {
                best_cursor = i;
                break;
            }
            cumulative_w += char_w;
        }

        self.cursor = best_cursor;
        self.caret_visible = true;
        self.last_caret_blink = Instant::now();
        true
    }

    pub fn tick_caret(&mut self) -> bool {
        if !self.is_focused {
            if self.caret_visible {
                self.caret_visible = false;
                return true;
            }
            return false;
        }

        if self.last_caret_blink.elapsed() >= Duration::from_millis(500) {
            self.caret_visible = !self.caret_visible;
            self.last_caret_blink = Instant::now();
            true
        } else {
            false
        }
    }

    pub fn time_until_caret_blink_ms(&self) -> i32 {
        if !self.is_focused {
            return 250;
        }
        let elapsed = self.last_caret_blink.elapsed().as_millis() as i32;
        (500 - elapsed).clamp(10, 500)
    }

    pub fn render(
        &self,
        pixmap: &mut PixmapMut,
        rect: &Rect,
        font: Option<&FontEngine>,
        palette: &NeobrutalistPalette,
        alpha: f32,
        mask: Option<&Mask>,
    ) {
        let x = rect.left();
        let y = rect.top();
        let w = rect.width();
        let h = rect.height();

        // 1. Input Box Frame
        if let Some(p) = build_rounded_rect(x, y, w, h, 6.0) {
            let mut paint = Paint::default();
            paint.anti_alias = true;
            let bg_alpha = if self.is_focused { 24.0 } else { 12.0 };
            paint.set_color_rgba8(255, 255, 255, (bg_alpha * alpha) as u8);
            pixmap.fill_path(&p, &paint, FillRule::Winding, Transform::identity(), mask);

            let mut border = Paint::default();
            border.anti_alias = true;
            let mut stroke = Stroke::default();

            if self.is_focused {
                let ar = (palette.accent_primary.red() * 255.0) as u8;
                let ag = (palette.accent_primary.green() * 255.0) as u8;
                let ab = (palette.accent_primary.blue() * 255.0) as u8;
                border.set_color_rgba8(ar, ag, ab, (230.0 * alpha) as u8);
                stroke.width = 1.4;
            } else {
                border.set_color_rgba8(255, 255, 255, (38.0 * alpha) as u8);
                stroke.width = 1.0;
            }
            pixmap.stroke_path(&p, &border, &stroke, Transform::identity(), mask);
        }

        let f = match font {
            Some(engine) => engine,
            None => return,
        };

        let text_pad_x = 10.0;
        let text_x = x + text_pad_x;
        let baseline_y = y + h / 2.0 + 4.5;
        let px_size = 11.0;

        // 2. Selection highlight
        if let Some((start_char, end_char)) = self.selection_range() {
            let start_byte = char_to_byte_idx(&self.text, start_char);
            let end_byte = char_to_byte_idx(&self.text, end_char);
            let prefix_w = f.measure_text(&self.text[..start_byte], px_size, false);
            let sel_w = f.measure_text(&self.text[start_byte..end_byte], px_size, false);

            let sel_rect = Rect::from_xywh(text_x + prefix_w, y + 4.0, sel_w, h - 8.0).unwrap();
            let mut sel_paint = Paint::default();
            sel_paint.anti_alias = true;
            let ar = (palette.accent_primary.red() * 255.0) as u8;
            let ag = (palette.accent_primary.green() * 255.0) as u8;
            let ab = (palette.accent_primary.blue() * 255.0) as u8;
            sel_paint.set_color_rgba8(ar, ag, ab, (90.0 * alpha) as u8);
            pixmap.fill_rect(sel_rect, &sel_paint, Transform::identity(), mask);
        }

        // 3. Text or Placeholder
        if self.text.is_empty() {
            let ph_color = Color::from_rgba8(160, 170, 185, (160.0 * alpha) as u8);
            f.draw_text(pixmap, &self.placeholder, text_x, baseline_y, px_size, ph_color, false);
        } else {
            let text_color = Color::from_rgba8(255, 255, 255, (245.0 * alpha) as u8);
            f.draw_text(pixmap, &self.text, text_x, baseline_y, px_size, text_color, false);
        }

        // 4. Caret
        if self.is_focused && self.caret_visible {
            let cursor_byte = char_to_byte_idx(&self.text, self.cursor);
            let cursor_x_offset = f.measure_text(&self.text[..cursor_byte], px_size, false);
            let caret_x = (text_x + cursor_x_offset).min(rect.right() - 4.0);

            let caret_rect = Rect::from_xywh(caret_x, y + 5.0, 1.5, h - 10.0).unwrap();
            let mut caret_paint = Paint::default();
            caret_paint.anti_alias = false;
            let ar = (palette.accent_primary.red() * 255.0) as u8;
            let ag = (palette.accent_primary.green() * 255.0) as u8;
            let ab = (palette.accent_primary.blue() * 255.0) as u8;
            caret_paint.set_color_rgba8(ar, ag, ab, (240.0 * alpha) as u8);
            pixmap.fill_rect(caret_rect, &caret_paint, Transform::identity(), mask);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dummy_event(keysym: Keysym, utf8: Option<&str>) -> KeyEvent {
        KeyEvent {
            time: 0,
            raw_code: 0,
            keysym,
            utf8: utf8.map(|s| s.to_string()),
        }
    }

    fn dummy_modifiers(ctrl: bool, alt: bool, shift: bool) -> Modifiers {
        Modifiers {
            ctrl,
            alt,
            shift,
            caps_lock: false,
            logo: false,
            num_lock: false,
        }
    }

    #[test]
    fn test_text_input_typing_and_backspace() {
        let mut input = TextInput::new("Type here...");
        input.set_focused(true);

        let mods = dummy_modifiers(false, false, false);

        // Type 'a', 'b', 'c'
        assert!(input.handle_key(&dummy_event(Keysym::a, Some("a")), &mods));
        assert!(input.handle_key(&dummy_event(Keysym::b, Some("b")), &mods));
        assert!(input.handle_key(&dummy_event(Keysym::c, Some("c")), &mods));
        assert_eq!(input.text(), "abc");
        assert_eq!(input.cursor, 3);

        // Backspace
        assert!(input.handle_key(&dummy_event(Keysym::BackSpace, None), &mods));
        assert_eq!(input.text(), "ab");
        assert_eq!(input.cursor, 2);

        // Move Left and insert 'z'
        assert!(input.handle_key(&dummy_event(Keysym::Left, None), &mods));
        assert_eq!(input.cursor, 1);
        assert!(input.handle_key(&dummy_event(Keysym::z, Some("z")), &mods));
        assert_eq!(input.text(), "azb");
        assert_eq!(input.cursor, 2);

        // Delete key (deletes 'b')
        assert!(input.handle_key(&dummy_event(Keysym::Delete, None), &mods));
        assert_eq!(input.text(), "az");
    }

    #[test]
    fn test_text_input_ctrl_and_control_chars_produce_no_text() {
        let mut input = TextInput::new("Search...");
        input.set_focused(true);

        // 1. Ctrl+letter produces no text insertion
        let ctrl_mod = dummy_modifiers(true, false, false);
        assert!(!input.handle_key(&dummy_event(Keysym::c, Some("c")), &ctrl_mod));
        assert!(!input.handle_key(&dummy_event(Keysym::v, Some("v")), &ctrl_mod));
        assert!(!input.handle_key(&dummy_event(Keysym::x, Some("x")), &ctrl_mod));
        assert_eq!(input.text(), "");

        // 2. Alt+letter produces no text insertion
        let alt_mod = dummy_modifiers(false, true, false);
        assert!(!input.handle_key(&dummy_event(Keysym::f, Some("f")), &alt_mod));
        assert_eq!(input.text(), "");

        // 3. Enter produces no text insertion
        let no_mods = dummy_modifiers(false, false, false);
        assert!(!input.handle_key(&dummy_event(Keysym::Return, Some("\r")), &no_mods));
        assert!(!input.handle_key(&dummy_event(Keysym::KP_Enter, Some("\n")), &no_mods));
        assert_eq!(input.text(), "");

        // 4. Esc and Tab produce no text insertion
        assert!(!input.handle_key(&dummy_event(Keysym::Escape, None), &no_mods));
        assert!(!input.handle_key(&dummy_event(Keysym::Tab, Some("\t")), &no_mods));
        assert_eq!(input.text(), "");
    }

    #[test]
    fn test_text_input_multibyte_utf8() {
        let mut input = TextInput::new("Multilingual");
        input.set_focused(true);
        let mods = dummy_modifiers(false, false, false);

        // Type "héllo" (multi-byte accented 'é')
        assert!(input.handle_key(&dummy_event(Keysym::h, Some("h")), &mods));
        assert!(input.handle_key(&dummy_event(Keysym::eacute, Some("é")), &mods));
        assert!(input.handle_key(&dummy_event(Keysym::l, Some("l")), &mods));
        assert!(input.handle_key(&dummy_event(Keysym::l, Some("l")), &mods));
        assert!(input.handle_key(&dummy_event(Keysym::o, Some("o")), &mods));
        assert_eq!(input.text(), "héllo");
        assert_eq!(input.cursor, 5); // 5 characters, though 6 bytes

        // Backspace removes 'o'
        assert!(input.backspace());
        assert_eq!(input.text(), "héll");
        assert_eq!(input.cursor, 4);

        // Move Left twice (cursor lands after 'é')
        assert!(input.move_left(false));
        assert!(input.move_left(false));
        assert_eq!(input.cursor, 2);

        // Backspace deletes multi-byte 'é' cleanly without panic
        assert!(input.backspace());
        assert_eq!(input.text(), "hll");
        assert_eq!(input.cursor, 1);

        // Type CJK string "你好世界" (3 bytes per character)
        input.set_text("你好世界");
        assert_eq!(input.cursor, 4);

        // Move Left once (after '世')
        assert!(input.move_left(false));
        assert_eq!(input.cursor, 3);

        // Delete key deletes '界'
        assert!(input.delete());
        assert_eq!(input.text(), "你好世");
        assert_eq!(input.cursor, 3);

        // Shift+Left selects '世'
        assert!(input.move_left(true));
        assert_eq!(input.selection_range(), Some((2, 3)));

        // Typing replacement replaces selected CJK char
        input.insert_char_str("天");
        assert_eq!(input.text(), "你好天");
        assert_eq!(input.cursor, 3);
    }

    #[test]
    fn test_text_input_selection_and_ctrl_a() {
        let mut input = TextInput::new("");
        input.set_focused(true);
        input.set_text("hello world");

        let ctrl_mod = dummy_modifiers(true, false, false);
        let no_mods = dummy_modifiers(false, false, false);

        // Ctrl+A selects all
        assert!(input.handle_key(&dummy_event(Keysym::a, Some("a")), &ctrl_mod));
        assert_eq!(input.selection_range(), Some((0, 11)));

        // Typing replaces the entire selection
        assert!(input.handle_key(&dummy_event(Keysym::z, Some("z")), &no_mods));
        assert_eq!(input.text(), "z");
        assert_eq!(input.cursor, 1);
        assert!(!input.has_selection());
    }

    #[test]
    fn test_text_input_paste_capping_and_cleaning() {
        let mut input = TextInput::new("");
        input.set_focused(true);

        // Clean newlines
        input.paste("line 1\nline 2\r\nline 3");
        assert_eq!(input.text(), "line 1 line 2 line 3");

        // Cap at 1024 chars
        let long_str = "a".repeat(2000);
        input.set_text("");
        input.paste(&long_str);
        assert_eq!(input.text().chars().count(), 1024);
    }

    #[test]
    fn test_text_input_caret_blink() {
        let mut input = TextInput::new("");
        assert!(!input.caret_visible);

        input.set_focused(true);
        assert!(input.caret_visible);

        // Elapsed time simulation
        input.last_caret_blink = Instant::now() - Duration::from_millis(501);
        assert!(input.tick_caret());
        assert!(!input.caret_visible); // Toggled off

        input.last_caret_blink = Instant::now() - Duration::from_millis(501);
        assert!(input.tick_caret());
        assert!(input.caret_visible); // Toggled on

        input.set_focused(false);
        assert!(!input.caret_visible);
        assert!(!input.tick_caret());
    }
}
