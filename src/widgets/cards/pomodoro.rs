use std::time::{Duration, Instant};
use tiny_skia::{Color, PixmapMut, Rect};

use crate::widgets::card::{Card, RenderCtx, WidgetAction};
use crate::widgets::draw::{
    draw_pause_icon, draw_play_icon, rect_contains, render_button_frame, render_card_background,
    SliderBar,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PomodoroPhase {
    Focus,
    ShortBreak,
    LongBreak,
}

impl PomodoroPhase {
    pub fn label(&self) -> &'static str {
        match self {
            PomodoroPhase::Focus => "FOCUS",
            PomodoroPhase::ShortBreak => "BREAK",
            PomodoroPhase::LongBreak => "LONG BREAK",
        }
    }

    pub fn duration_secs(&self) -> u32 {
        match self {
            PomodoroPhase::Focus => 25 * 60,
            PomodoroPhase::ShortBreak => 5 * 60,
            PomodoroPhase::LongBreak => 15 * 60,
        }
    }

    pub fn next_mode(&self) -> Self {
        match self {
            PomodoroPhase::Focus => PomodoroPhase::ShortBreak,
            PomodoroPhase::ShortBreak => PomodoroPhase::LongBreak,
            PomodoroPhase::LongBreak => PomodoroPhase::Focus,
        }
    }
}

pub struct PomodoroCard {
    pub phase: PomodoroPhase,
    pub remaining_secs: f32,
    pub running: bool,
    pub completed_sessions: u32,
    pub last_tick: Option<Instant>,
    pub last_render_tick: Option<Instant>,
}

impl PomodoroCard {
    pub fn new() -> Self {
        let phase = PomodoroPhase::Focus;
        Self {
            phase,
            remaining_secs: phase.duration_secs() as f32,
            running: false,
            completed_sessions: 0,
            last_tick: None,
            last_render_tick: None,
        }
    }

    pub fn toggle(&mut self) {
        if self.running {
            self.advance_clock(Instant::now());
            self.running = false;
            self.last_tick = None;
        } else {
            if self.remaining_secs <= 0.5 {
                self.remaining_secs = self.phase.duration_secs() as f32;
            }
            self.running = true;
            self.last_tick = Some(Instant::now());
            self.last_render_tick = Some(Instant::now());
        }
    }

    pub fn reset(&mut self) {
        self.running = false;
        self.last_tick = None;
        self.remaining_secs = self.phase.duration_secs() as f32;
    }

    pub fn cycle_mode(&mut self) {
        self.running = false;
        self.last_tick = None;
        self.phase = self.phase.next_mode();
        self.remaining_secs = self.phase.duration_secs() as f32;
    }

    pub fn advance_clock(&mut self, now: Instant) -> bool {
        if !self.running {
            return false;
        }
        let elapsed = match self.last_tick {
            Some(prev) => now.saturating_duration_since(prev).as_secs_f32(),
            None => 0.0,
        };
        self.last_tick = Some(now);
        self.remaining_secs = (self.remaining_secs - elapsed).max(0.0);

        if self.remaining_secs <= 0.0 {
            self.running = false;
            self.last_tick = None;
            let finished = self.phase;
            if finished == PomodoroPhase::Focus {
                self.completed_sessions += 1;
                self.phase = if self.completed_sessions % 4 == 0 {
                    PomodoroPhase::LongBreak
                } else {
                    PomodoroPhase::ShortBreak
                };
            } else {
                self.phase = PomodoroPhase::Focus;
            }
            self.remaining_secs = self.phase.duration_secs() as f32;
            Self::notify_completion(finished);
            return true;
        }
        false
    }

    fn notify_completion(finished: PomodoroPhase) {
        #[cfg(not(test))]
        {
            let msg = match finished {
                PomodoroPhase::Focus => "Focus session complete! Time for a break.",
                PomodoroPhase::ShortBreak | PomodoroPhase::LongBreak => {
                    "Break finished! Ready to focus."
                }
            };
            let _ = std::process::Command::new("notify-send")
                .args(["-a", "curved-sidebar", "Pomodoro", msg])
                .spawn();
        }
        #[cfg(test)]
        {
            let _ = finished;
        }
    }
}

impl Default for PomodoroCard {
    fn default() -> Self {
        Self::new()
    }
}

impl Card for PomodoroCard {
    fn id(&self) -> &'static str {
        "pomodoro"
    }

    fn height(&self) -> f32 {
        92.0
    }

    fn tick(&mut self, now: Instant, drawer_visible: bool) -> bool {
        if !self.running {
            return false;
        }
        let completed = self.advance_clock(now);
        if completed {
            return true;
        }
        if !drawer_visible {
            return false;
        }
        let should_redraw = match self.last_render_tick {
            Some(prev) => now.duration_since(prev) >= Duration::from_millis(250),
            None => true,
        };
        if should_redraw {
            self.last_render_tick = Some(now);
            true
        } else {
            false
        }
    }

    fn step_animation(&mut self) -> bool {
        false
    }

    fn release_press(&mut self) {}

    fn render(&self, pixmap: &mut PixmapMut, rect: &Rect, ctx: &RenderCtx) {
        let alpha = ctx.card_alpha;
        let card_x = rect.left() + ctx.card_slide;
        let card_w = rect.width();
        let card_y = rect.top();
        render_card_background(pixmap, card_x, card_y, card_w, rect.height(), alpha, ctx.mask);
        let left_x = card_x + 12.0;
        let right_x = card_x + card_w - 12.0;
        let bar_w = card_w - 24.0;

        let total = self.phase.duration_secs() as f32;
        let progress = ((total - self.remaining_secs) / total).clamp(0.0, 1.0);

        let secs_ceil = self.remaining_secs.ceil() as u32;
        let mins = secs_ceil / 60;
        let secs = secs_ceil % 60;
        let time_str = format!("{:02}:{:02}", mins, secs);

        if let Some(f) = ctx.font {
            let title_color = Color::from_rgba8(148, 156, 172, (235.0 * alpha) as u8);
            let header = if self.completed_sessions > 0 {
                format!("POMODORO · {} #{}", self.phase.label(), self.completed_sessions)
            } else {
                format!("POMODORO · {}", self.phase.label())
            };
            f.draw_text(pixmap, &header, left_x, card_y + 17.0, 9.0, title_color, true);

            let time_color = Color::from_rgba8(245, 248, 255, (250.0 * alpha) as u8);
            f.draw_text_right(pixmap, &time_str, right_x, card_y + 24.0, 17.0, time_color, true);
        }

        // Progress bar
        let bar_y = card_y + 34.0;
        SliderBar::render_progress_bar(pixmap, left_x, bar_y, bar_w, 6.0, progress, ctx.palette, alpha, ctx.mask);

        // 3 buttons: Play/Pause, Reset, Mode
        let btn_y = card_y + 50.0;
        let btn_h = 28.0;
        let gap = 6.0;
        let btn_w = (bar_w - 2.0 * gap) / 3.0;

        let toggle_r = Rect::from_xywh(left_x, btn_y, btn_w, btn_h).unwrap();
        let reset_r = Rect::from_xywh(left_x + btn_w + gap, btn_y, btn_w, btn_h).unwrap();
        let mode_r = Rect::from_xywh(left_x + (btn_w + gap) * 2.0, btn_y, btn_w, btn_h).unwrap();

        render_button_frame(
            pixmap,
            &toggle_r,
            Some(WidgetAction::PomodoroToggle),
            ctx.palette,
            alpha,
            self.running,
            ctx.hover_opacities,
            ctx.button_press_states,
            ctx.mask,
        );
        let t_scale = ctx
            .button_press_states
            .get(&WidgetAction::PomodoroToggle)
            .map(|s| s.scale)
            .unwrap_or(1.0);
        if self.running {
            draw_pause_icon(
                pixmap,
                toggle_r.left() + toggle_r.width() / 2.0,
                btn_y + btn_h / 2.0,
                t_scale,
                alpha,
                ctx.mask,
            );
        } else {
            draw_play_icon(
                pixmap,
                toggle_r.left() + toggle_r.width() / 2.0,
                btn_y + btn_h / 2.0,
                t_scale,
                alpha,
                ctx.mask,
            );
        }

        render_button_frame(
            pixmap,
            &reset_r,
            Some(WidgetAction::PomodoroReset),
            ctx.palette,
            alpha,
            false,
            ctx.hover_opacities,
            ctx.button_press_states,
            ctx.mask,
        );
        if let Some(f) = ctx.font {
            let txt_color = Color::from_rgba8(230, 236, 245, (235.0 * alpha) as u8);
            f.draw_text_center(
                pixmap,
                "RESET",
                reset_r.left() + reset_r.width() / 2.0,
                btn_y + 18.0,
                9.5,
                txt_color,
                true,
            );
        }

        render_button_frame(
            pixmap,
            &mode_r,
            Some(WidgetAction::PomodoroMode),
            ctx.palette,
            alpha,
            false,
            ctx.hover_opacities,
            ctx.button_press_states,
            ctx.mask,
        );
        if let Some(f) = ctx.font {
            let txt_color = Color::from_rgba8(230, 236, 245, (235.0 * alpha) as u8);
            f.draw_text_center(
                pixmap,
                "MODE",
                mode_r.left() + mode_r.width() / 2.0,
                btn_y + 18.0,
                9.5,
                txt_color,
                true,
            );
        }
    }

    fn hit_test(&self, rect: &Rect, cursor_pos: (f32, f32)) -> Option<WidgetAction> {
        let (cx, cy) = cursor_pos;
        let left_x = rect.left() + 12.0;
        let bar_w = rect.width() - 24.0;
        let btn_y = rect.top() + 50.0;
        let btn_h = 28.0;
        let gap = 6.0;
        let btn_w = (bar_w - 2.0 * gap) / 3.0;

        let toggle_r = Rect::from_xywh(left_x, btn_y, btn_w, btn_h).unwrap();
        let reset_r = Rect::from_xywh(left_x + btn_w + gap, btn_y, btn_w, btn_h).unwrap();
        let mode_r = Rect::from_xywh(left_x + (btn_w + gap) * 2.0, btn_y, btn_w, btn_h).unwrap();

        if rect_contains(&toggle_r, cx, cy) {
            Some(WidgetAction::PomodoroToggle)
        } else if rect_contains(&reset_r, cx, cy) {
            Some(WidgetAction::PomodoroReset)
        } else if rect_contains(&mode_r, cx, cy) {
            Some(WidgetAction::PomodoroMode)
        } else {
            None
        }
    }

    fn on_event(&mut self, action: WidgetAction, _cursor_x: f32, _rect: &Rect) {
        match action {
            WidgetAction::PomodoroToggle => self.toggle(),
            WidgetAction::PomodoroReset => self.reset(),
            WidgetAction::PomodoroMode => self.cycle_mode(),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_pomodoro_toggle_reset_mode_and_completion() {
        let mut card = PomodoroCard::new();
        assert_eq!(card.phase, PomodoroPhase::Focus);
        assert_eq!(card.remaining_secs, 25.0 * 60.0);
        assert!(!card.running);

        card.toggle();
        assert!(card.running);

        // Simulate full focus completion
        let t0 = Instant::now();
        card.last_tick = Some(t0);
        let completed = card.advance_clock(t0 + Duration::from_secs(25 * 60 + 1));
        assert!(completed);
        assert!(!card.running);
        assert_eq!(card.completed_sessions, 1);
        assert_eq!(card.phase, PomodoroPhase::ShortBreak);
        assert_eq!(card.remaining_secs, 5.0 * 60.0);

        // Cycle mode & reset
        card.cycle_mode();
        assert_eq!(card.phase, PomodoroPhase::LongBreak);
        card.remaining_secs = 10.0;
        card.reset();
        assert_eq!(card.remaining_secs, 15.0 * 60.0);
    }
}
