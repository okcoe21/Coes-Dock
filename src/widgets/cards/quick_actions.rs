use std::time::Instant;
use tiny_skia::{Color, PixmapMut, Rect};

use crate::config::{QuickActionConfig, QuickConfig};
use crate::widgets::card::{Card, RenderCtx, WidgetAction};
use crate::widgets::draw::{
    draw_camera_icon, draw_generic_action_icon, draw_lock_icon, draw_search_icon,
    draw_terminal_icon, rect_contains, render_button_frame, render_card_background,
};

pub struct QuickActionsCard {
    pub actions: Vec<QuickActionConfig>,
    pub pending_command: Option<Vec<String>>,
}

impl QuickActionsCard {
    pub fn new() -> Self {
        Self {
            actions: QuickConfig::default().actions,
            pending_command: None,
        }
    }

    pub fn with_actions(actions: Vec<QuickActionConfig>) -> Self {
        Self {
            actions,
            pending_command: None,
        }
    }

    pub fn update_actions(&mut self, actions: Vec<QuickActionConfig>) {
        if !actions.is_empty() {
            self.actions = actions;
        }
    }

    fn action_for_index(&self, idx: usize) -> WidgetAction {
        match idx {
            0 => WidgetAction::QuickScreenshot,
            1 => WidgetAction::QuickSearch,
            2 => WidgetAction::QuickTerminal,
            3 => WidgetAction::QuickLock,
            other => WidgetAction::QuickAction(other),
        }
    }

    fn index_for_action(&self, action: WidgetAction) -> Option<usize> {
        match action {
            WidgetAction::QuickScreenshot => Some(0),
            WidgetAction::QuickSearch => Some(1),
            WidgetAction::QuickTerminal => Some(2),
            WidgetAction::QuickLock => Some(3),
            WidgetAction::QuickAction(idx) => Some(idx),
            _ => None,
        }
    }
}

impl Default for QuickActionsCard {
    fn default() -> Self {
        Self::new()
    }
}

impl Card for QuickActionsCard {
    fn id(&self) -> &'static str {
        "quick_actions"
    }

    fn height(&self) -> f32 {
        62.0
    }

    fn tick(&mut self, _now: Instant, _visible: bool) -> bool {
        false
    }

    fn step_animation(&mut self) -> bool {
        false
    }

    fn render(&self, pixmap: &mut PixmapMut, rect: &Rect, ctx: &RenderCtx) {
        let c1_alpha = ctx.card_alpha;
        let card_x = rect.left() + ctx.card_slide;
        let card_w = rect.width();
        let quick_y = rect.top();
        let quick_h = rect.height();
        let left_x = card_x + 12.0;
        let right_x = card_x + card_w - 12.0;

        render_card_background(pixmap, card_x, quick_y, card_w, quick_h, c1_alpha, ctx.mask);

        let ar = (ctx.palette.accent_primary.red() * 255.0) as u8;
        let ag = (ctx.palette.accent_primary.green() * 255.0) as u8;
        let ab = (ctx.palette.accent_primary.blue() * 255.0) as u8;

        let hovered_idx = ctx.hovered_action.and_then(|a| self.index_for_action(a));

        let (header_title, hint_text, is_hovered) = if let Some(idx) = hovered_idx {
            if idx < self.actions.len() {
                let action = &self.actions[idx];
                let title = match idx {
                    0 => "QUICK ACTIONS • SCREENSHOT",
                    1 => "QUICK ACTIONS • SEARCH",
                    2 => "QUICK ACTIONS • TERMINAL",
                    3 => "QUICK ACTIONS • LOCK SESSION",
                    _ => "QUICK ACTIONS • SHORTCUT",
                };
                (title.to_string(), action.label.clone(), true)
            } else {
                ("QUICK ACTIONS".to_string(), "SHORTCUTS".to_string(), false)
            }
        } else {
            ("QUICK ACTIONS".to_string(), "SHORTCUTS".to_string(), false)
        };

        if let Some(f) = ctx.font {
            let title_color = if is_hovered {
                Color::from_rgba8(ar, ag, ab, (245.0 * c1_alpha) as u8)
            } else {
                Color::from_rgba8(195, 205, 220, (215.0 * c1_alpha) as u8)
            };
            f.draw_text(pixmap, &header_title, left_x, quick_y + 17.0, 9.5, title_color, true);

            let hint_color = if is_hovered {
                Color::from_rgba8(ar, ag, ab, (220.0 * c1_alpha) as u8)
            } else {
                Color::from_rgba8(170, 180, 195, (170.0 * c1_alpha) as u8)
            };
            // Truncate long labels to fit card width
            let truncated_hint: String = hint_text.chars().take(16).collect();
            f.draw_text_right(pixmap, &truncated_hint, right_x, quick_y + 17.0, 9.0, hint_color, true);
        }

        let n = self.actions.len().max(1);
        let btn_gap = 6.0;
        let q_btn_w = (card_w - 24.0 - (n as f32 - 1.0) * btn_gap) / n as f32;
        let q_btn_h = 28.0;
        let q_btn_y = quick_y + 24.0;

        for (i, action) in self.actions.iter().enumerate() {
            let bx = left_x + i as f32 * (q_btn_w + btn_gap);
            let r_btn = Rect::from_xywh(bx, q_btn_y, q_btn_w, q_btn_h).unwrap();
            let act = self.action_for_index(i);

            render_button_frame(
                pixmap,
                &r_btn,
                Some(act),
                ctx.palette,
                c1_alpha,
                false,
                ctx.hover_opacities,
                ctx.button_press_states,
                ctx.mask,
            );

            let scale = ctx
                .button_press_states
                .get(&act)
                .map(|s| s.scale)
                .unwrap_or(1.0);

            let icon_cx = r_btn.left() + r_btn.width() / 2.0;
            let icon_cy = q_btn_y + q_btn_h / 2.0;

            match action.icon.to_lowercase().as_str() {
                "screenshot" | "camera" => {
                    draw_camera_icon(pixmap, icon_cx, icon_cy, scale, c1_alpha, ctx.mask);
                }
                "search" | "krunner" => {
                    draw_search_icon(pixmap, icon_cx, icon_cy, scale, c1_alpha, ctx.mask);
                }
                "terminal" | "konsole" => {
                    draw_terminal_icon(pixmap, icon_cx, icon_cy, scale, c1_alpha, ctx.mask);
                }
                "lock" | "lock-session" => {
                    draw_lock_icon(pixmap, icon_cx, icon_cy, scale, c1_alpha, ctx.mask);
                }
                _ => {
                    // Unknown quick-action icon: render generic fallback glyph
                    draw_generic_action_icon(pixmap, icon_cx, icon_cy, scale, c1_alpha, ctx.mask);
                }
            }
        }
    }

    fn hit_test(&self, rect: &Rect, cursor_pos: (f32, f32)) -> Option<WidgetAction> {
        let (cx, cy) = cursor_pos;
        let card_x = rect.left();
        let card_w = rect.width();
        let quick_y = rect.top();
        let left_x = card_x + 12.0;

        let n = self.actions.len().max(1);
        let btn_gap = 6.0;
        let q_btn_w = (card_w - 24.0 - (n as f32 - 1.0) * btn_gap) / n as f32;
        let q_btn_h = 28.0;
        let q_btn_y = quick_y + 24.0;

        for (i, _) in self.actions.iter().enumerate() {
            let bx = left_x + i as f32 * (q_btn_w + btn_gap);
            let r_btn = Rect::from_xywh(bx, q_btn_y, q_btn_w, q_btn_h).unwrap();
            if rect_contains(&r_btn, cx, cy) {
                return Some(self.action_for_index(i));
            }
        }

        None
    }

    fn on_event(&mut self, action: WidgetAction, _cursor_x: f32, _rect: &Rect) {
        if let Some(idx) = self.index_for_action(action) {
            if idx < self.actions.len() {
                self.pending_command = Some(self.actions[idx].command.clone());
            }
        }
    }

    fn release_press(&mut self) {}

    fn as_any_mut_quick(&mut self) -> Option<&mut QuickActionsCard> {
        Some(self)
    }
}
