use std::time::Instant;
use tiny_skia::{Color, PixmapMut, Rect};

use crate::widgets::card::{Card, RenderCtx, WidgetAction};
use crate::widgets::draw::{
    draw_camera_icon, draw_lock_icon, draw_search_icon, draw_terminal_icon, rect_contains,
    render_button_frame, render_card_background,
};

pub struct QuickActionsCard;

impl QuickActionsCard {
    pub fn new() -> Self {
        Self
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

        let (header_title, hint_text, is_hovered) = match ctx.hovered_action {
            Some(WidgetAction::QuickScreenshot) => ("QUICK ACTIONS • SCREENSHOT", "SPECTACLE", true),
            Some(WidgetAction::QuickSearch) => ("QUICK ACTIONS • SEARCH", "KRUNNER", true),
            Some(WidgetAction::QuickTerminal) => ("QUICK ACTIONS • TERMINAL", "KONSOLE", true),
            Some(WidgetAction::QuickLock) => ("QUICK ACTIONS • LOCK SESSION", "LOGINCTL", true),
            _ => ("QUICK ACTIONS", "SHORTCUTS", false),
        };

        if let Some(f) = ctx.font {
            let title_color = if is_hovered {
                Color::from_rgba8(ar, ag, ab, (245.0 * c1_alpha) as u8)
            } else {
                Color::from_rgba8(195, 205, 220, (215.0 * c1_alpha) as u8)
            };
            f.draw_text(pixmap, header_title, left_x, quick_y + 17.0, 9.5, title_color, true);

            let hint_color = if is_hovered {
                Color::from_rgba8(ar, ag, ab, (220.0 * c1_alpha) as u8)
            } else {
                Color::from_rgba8(170, 180, 195, (170.0 * c1_alpha) as u8)
            };
            f.draw_text_right(pixmap, hint_text, right_x, quick_y + 17.0, 9.0, hint_color, true);
        }

        let btn_gap = 6.0;
        let q_btn_w = (card_w - 24.0 - 3.0 * btn_gap) / 4.0;
        let q_btn_h = 28.0;
        let q_btn_y = quick_y + 24.0;

        // Button 1: Screenshot
        let r_shot = Rect::from_xywh(left_x, q_btn_y, q_btn_w, q_btn_h).unwrap();
        render_button_frame(pixmap, &r_shot, Some(WidgetAction::QuickScreenshot), ctx.palette, c1_alpha, false, ctx.hover_opacities, ctx.button_press_states, ctx.mask);
        let shot_scale = ctx.button_press_states.get(&WidgetAction::QuickScreenshot).map(|s| s.scale).unwrap_or(1.0);
        draw_camera_icon(pixmap, r_shot.left() + r_shot.width() / 2.0, q_btn_y + q_btn_h / 2.0, shot_scale, c1_alpha, ctx.mask);

        // Button 2: Search / KRunner
        let r_search = Rect::from_xywh(left_x + q_btn_w + btn_gap, q_btn_y, q_btn_w, q_btn_h).unwrap();
        render_button_frame(pixmap, &r_search, Some(WidgetAction::QuickSearch), ctx.palette, c1_alpha, false, ctx.hover_opacities, ctx.button_press_states, ctx.mask);
        let search_scale = ctx.button_press_states.get(&WidgetAction::QuickSearch).map(|s| s.scale).unwrap_or(1.0);
        draw_search_icon(pixmap, r_search.left() + r_search.width() / 2.0, q_btn_y + q_btn_h / 2.0, search_scale, c1_alpha, ctx.mask);

        // Button 3: Terminal
        let r_term = Rect::from_xywh(left_x + (q_btn_w + btn_gap) * 2.0, q_btn_y, q_btn_w, q_btn_h).unwrap();
        render_button_frame(pixmap, &r_term, Some(WidgetAction::QuickTerminal), ctx.palette, c1_alpha, false, ctx.hover_opacities, ctx.button_press_states, ctx.mask);
        let term_scale = ctx.button_press_states.get(&WidgetAction::QuickTerminal).map(|s| s.scale).unwrap_or(1.0);
        draw_terminal_icon(pixmap, r_term.left() + r_term.width() / 2.0, q_btn_y + q_btn_h / 2.0, term_scale, c1_alpha, ctx.mask);

        // Button 4: Lock Session
        let r_lock = Rect::from_xywh(left_x + (q_btn_w + btn_gap) * 3.0, q_btn_y, q_btn_w, q_btn_h).unwrap();
        render_button_frame(pixmap, &r_lock, Some(WidgetAction::QuickLock), ctx.palette, c1_alpha, false, ctx.hover_opacities, ctx.button_press_states, ctx.mask);
        let lock_scale = ctx.button_press_states.get(&WidgetAction::QuickLock).map(|s| s.scale).unwrap_or(1.0);
        draw_lock_icon(pixmap, r_lock.left() + r_lock.width() / 2.0, q_btn_y + q_btn_h / 2.0, lock_scale, c1_alpha, ctx.mask);
    }

    fn hit_test(&self, rect: &Rect, cursor_pos: (f32, f32)) -> Option<WidgetAction> {
        let (cx, cy) = cursor_pos;
        let card_x = rect.left();
        let card_w = rect.width();
        let quick_y = rect.top();
        let left_x = card_x + 12.0;

        let btn_gap = 6.0;
        let q_btn_w = (card_w - 24.0 - 3.0 * btn_gap) / 4.0;
        let q_btn_h = 28.0;
        let q_btn_y = quick_y + 24.0;

        let r_shot = Rect::from_xywh(left_x, q_btn_y, q_btn_w, q_btn_h).unwrap();
        let r_search = Rect::from_xywh(left_x + q_btn_w + btn_gap, q_btn_y, q_btn_w, q_btn_h).unwrap();
        let r_term = Rect::from_xywh(left_x + (q_btn_w + btn_gap) * 2.0, q_btn_y, q_btn_w, q_btn_h).unwrap();
        let r_lock = Rect::from_xywh(left_x + (q_btn_w + btn_gap) * 3.0, q_btn_y, q_btn_w, q_btn_h).unwrap();

        if rect_contains(&r_shot, cx, cy) {
            Some(WidgetAction::QuickScreenshot)
        } else if rect_contains(&r_search, cx, cy) {
            Some(WidgetAction::QuickSearch)
        } else if rect_contains(&r_term, cx, cy) {
            Some(WidgetAction::QuickTerminal)
        } else if rect_contains(&r_lock, cx, cy) {
            Some(WidgetAction::QuickLock)
        } else {
            None
        }
    }

    fn on_event(&mut self, action: WidgetAction, _cursor_x: f32, _rect: &Rect) {
        match action {
            WidgetAction::QuickScreenshot => {
                let mut cmd = std::process::Command::new("spectacle");
                cmd.arg("-r");
                crate::spawn_detached(cmd);
            }
            WidgetAction::QuickSearch => {
                let cmd = std::process::Command::new("krunner");
                crate::spawn_detached(cmd);
            }
            WidgetAction::QuickTerminal => {
                let cmd = std::process::Command::new("konsole");
                crate::spawn_detached(cmd);
            }
            WidgetAction::QuickLock => {
                let mut cmd = std::process::Command::new("loginctl");
                cmd.arg("lock-session");
                crate::spawn_detached(cmd);
            }
            _ => {}
        }
    }

    fn release_press(&mut self) {}
}
