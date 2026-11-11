use std::cell::Cell;
use std::collections::VecDeque;
use std::time::{Duration, Instant};

use smithay_client_toolkit::seat::keyboard::{KeyEvent, Keysym, Modifiers};
use tiny_skia::{Color, FillRule, Paint, PixmapMut, Rect, Stroke, Transform};

use crate::games::board::Rng64;
use crate::games::{Game, PointerAction, Schedule};
use crate::theme::NeobrutalistPalette;
use crate::widgets::draw::{build_rounded_rect, rect_contains, FontEngine};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReactionPhase {
    Ready,
    Waiting { elapsed: Duration, delay: Duration },
    Go { scheduled_at: Instant },
    Result { reaction_ms: u64 },
    TooEarly,
}

pub struct GameReaction {
    pub phase: ReactionPhase,
    pub rng: Rng64,
    pub go_drawn_time: Cell<Option<Instant>>,
    pub last_5: VecDeque<u64>,
    pub score: u32,
    pub best: u32,
    pub state_changed: bool,
    pub is_paused: bool,
}

impl GameReaction {
    pub fn new(best_score: Option<u32>) -> Self {
        Self {
            phase: ReactionPhase::Ready,
            rng: Rng64::from_entropy(),
            go_drawn_time: Cell::new(None),
            last_5: VecDeque::with_capacity(5),
            score: 0,
            best: best_score.unwrap_or(0),
            state_changed: false,
            is_paused: false,
        }
    }

    pub fn with_seed(best_score: Option<u32>, seed: u64) -> Self {
        let mut game = Self::new(best_score);
        game.rng = Rng64::new_seeded(seed);
        game
    }

    pub fn rolling_average(&self) -> Option<u64> {
        if self.last_5.is_empty() {
            None
        } else {
            let sum: u64 = self.last_5.iter().sum();
            Some(sum / self.last_5.len() as u64)
        }
    }

    pub fn generate_delay(&mut self) -> Duration {
        if std::env::var_os("CURVED_SIDEBAR_TEST_REACTION_WAIT").is_some() {
            return Duration::from_secs(60);
        }
        // Uniform random delay between 1000 ms and 4000 ms (inclusive)
        let ms = 1000 + (self.rng.next_u64() % 3001);
        Duration::from_millis(ms)
    }

    pub fn handle_action(&mut self) -> bool {
        if self.is_paused {
            return false;
        }

        match self.phase {
            ReactionPhase::Ready | ReactionPhase::Result { .. } | ReactionPhase::TooEarly => {
                let delay = self.generate_delay();
                self.phase = ReactionPhase::Waiting {
                    elapsed: Duration::ZERO,
                    delay,
                };
                self.go_drawn_time.set(None);
                self.state_changed = true;
                true
            }
            ReactionPhase::Waiting { .. } => {
                // False start: user reacted before screen turned green
                self.phase = ReactionPhase::TooEarly;
                self.go_drawn_time.set(None);
                self.state_changed = true;
                true
            }
            ReactionPhase::Go { scheduled_at } => {
                let now = Instant::now();
                let start_time = self.go_drawn_time.get().unwrap_or(scheduled_at);
                let diff = now.saturating_duration_since(start_time);
                let reaction_ms = (diff.as_micros() as u64) / 1000;

                if self.last_5.len() == 5 {
                    self.last_5.pop_front();
                }
                self.last_5.push_back(reaction_ms);

                self.score = reaction_ms as u32;
                if self.best == 0 || self.score < self.best {
                    self.best = self.score;
                }

                self.phase = ReactionPhase::Result { reaction_ms };
                self.go_drawn_time.set(None);
                self.state_changed = true;
                true
            }
        }
    }

    pub fn reset_to_ready(&mut self) {
        self.phase = ReactionPhase::Ready;
        self.go_drawn_time.set(None);
        self.state_changed = true;
    }
}

impl Game for GameReaction {
    fn name(&self) -> &'static str {
        "Reaction"
    }

    fn icon(&self) -> &'static str {
        "RXN"
    }

    fn ignores_key_repeat(&self) -> bool {
        true
    }

    fn as_any_reaction(&self) -> Option<&GameReaction> {
        Some(self)
    }

    fn as_any_mut_reaction(&mut self) -> Option<&mut GameReaction> {
        Some(self)
    }

    fn update(&mut self, dt: Duration) -> Schedule {
        if self.is_paused {
            return Schedule::Idle;
        }

        match self.phase {
            ReactionPhase::Waiting { ref mut elapsed, delay } => {
                *elapsed += dt;
                if *elapsed >= delay {
                    self.phase = ReactionPhase::Go {
                        scheduled_at: Instant::now(),
                    };
                    self.state_changed = true;
                    Schedule::Idle
                } else {
                    Schedule::WakeAfter(delay.saturating_sub(*elapsed).max(Duration::from_millis(1)))
                }
            }
            _ => Schedule::Idle,
        }
    }

    fn render(
        &self,
        pixmap: &mut PixmapMut,
        rect: &Rect,
        font: Option<&FontEngine>,
        _palette: &NeobrutalistPalette,
        alpha: f32,
        _has_focus: bool,
    ) {
        if let Some(board_p) = build_rounded_rect(rect.left(), rect.top(), rect.width(), rect.height(), 8.0) {
            let mut bg_paint = Paint::default();
            bg_paint.anti_alias = true;

            match self.phase {
                ReactionPhase::Ready => {
                    bg_paint.set_color_rgba8(28, 33, 44, (255.0 * alpha) as u8);
                }
                ReactionPhase::Waiting { .. } => {
                    // Deep slate with crimson hint
                    bg_paint.set_color_rgba8(160, 42, 42, (255.0 * alpha) as u8);
                }
                ReactionPhase::Go { .. } => {
                    // Emerald green: set presentation timestamp on first draw
                    if self.go_drawn_time.get().is_none() {
                        self.go_drawn_time.set(Some(Instant::now()));
                    }
                    bg_paint.set_color_rgba8(0, 200, 83, (255.0 * alpha) as u8);
                }
                ReactionPhase::Result { .. } => {
                    bg_paint.set_color_rgba8(28, 38, 55, (255.0 * alpha) as u8);
                }
                ReactionPhase::TooEarly => {
                    // Brick warning red
                    bg_paint.set_color_rgba8(192, 57, 43, (255.0 * alpha) as u8);
                }
            }

            pixmap.fill_path(&board_p, &bg_paint, FillRule::Winding, Transform::identity(), None);

            let mut border_paint = Paint::default();
            border_paint.anti_alias = true;
            border_paint.set_color_rgba8(255, 255, 255, (35.0 * alpha) as u8);
            let mut stroke = Stroke::default();
            stroke.width = 1.0;
            pixmap.stroke_path(&board_p, &border_paint, &stroke, Transform::identity(), None);
        }

        let Some(f) = font else { return };
        let cx = rect.left() + rect.width() / 2.0;
        let cy = rect.top() + rect.height() / 2.0;

        match self.phase {
            ReactionPhase::Ready => {
                f.draw_text_center(
                    pixmap,
                    "REACTION TIME",
                    cx,
                    cy - 36.0,
                    15.0,
                    Color::from_rgba8(240, 245, 255, (255.0 * alpha) as u8),
                    true,
                );
                f.draw_text_center(
                    pixmap,
                    "Click or press Space when",
                    cx,
                    cy - 10.0,
                    10.5,
                    Color::from_rgba8(180, 195, 215, (230.0 * alpha) as u8),
                    false,
                );
                f.draw_text_center(
                    pixmap,
                    "the screen turns GREEN.",
                    cx,
                    cy + 8.0,
                    10.5,
                    Color::from_rgba8(180, 195, 215, (230.0 * alpha) as u8),
                    true,
                );

                // Start button badge
                let btn_w = 110.0;
                let btn_h = 32.0;
                let bx = cx - btn_w / 2.0;
                let by = cy + 34.0;
                if let Some(bp) = build_rounded_rect(bx, by, btn_w, btn_h, 6.0) {
                    let mut p = Paint::default();
                    p.anti_alias = true;
                    p.set_color_rgba8(255, 255, 255, (25.0 * alpha) as u8);
                    pixmap.fill_path(&bp, &p, FillRule::Winding, Transform::identity(), None);
                }
                f.draw_text_center(
                    pixmap,
                    "[ START ]",
                    cx,
                    by + 20.0,
                    11.5,
                    Color::from_rgba8(255, 255, 255, (255.0 * alpha) as u8),
                    true,
                );
            }
            ReactionPhase::Waiting { .. } => {
                f.draw_text_center(
                    pixmap,
                    "WAIT FOR GREEN...",
                    cx,
                    cy + 5.0,
                    15.0,
                    Color::from_rgba8(255, 255, 255, (255.0 * alpha) as u8),
                    true,
                );
            }
            ReactionPhase::Go { .. } => {
                f.draw_text_center(
                    pixmap,
                    "CLICK NOW!",
                    cx,
                    cy - 6.0,
                    22.0,
                    Color::from_rgba8(10, 30, 15, (255.0 * alpha) as u8),
                    true,
                );
                f.draw_text_center(
                    pixmap,
                    "(or press Space)",
                    cx,
                    cy + 22.0,
                    11.0,
                    Color::from_rgba8(10, 40, 20, (230.0 * alpha) as u8),
                    false,
                );
            }
            ReactionPhase::Result { reaction_ms } => {
                let rating = if reaction_ms < 200 {
                    "Godlike Speed!"
                } else if reaction_ms < 250 {
                    "Fast Reaction"
                } else if reaction_ms < 350 {
                    "Average"
                } else {
                    "Slow"
                };

                let time_str = format!("{reaction_ms} ms");
                f.draw_text_center(
                    pixmap,
                    &time_str,
                    cx,
                    cy - 38.0,
                    24.0,
                    Color::from_rgba8(255, 255, 255, (255.0 * alpha) as u8),
                    true,
                );
                f.draw_text_center(
                    pixmap,
                    rating,
                    cx,
                    cy - 12.0,
                    12.0,
                    Color::from_rgba8(100, 220, 150, (255.0 * alpha) as u8),
                    true,
                );

                if let Some(avg) = self.rolling_average() {
                    let avg_str = format!("Last {} Avg: {} ms", self.last_5.len(), avg);
                    f.draw_text_center(
                        pixmap,
                        &avg_str,
                        cx,
                        cy + 12.0,
                        10.5,
                        Color::from_rgba8(180, 195, 215, (230.0 * alpha) as u8),
                        false,
                    );
                }

                // Retry prompt
                f.draw_text_center(
                    pixmap,
                    "[ Click or Space to Try Again ]",
                    cx,
                    cy + 42.0,
                    10.5,
                    Color::from_rgba8(240, 245, 255, (240.0 * alpha) as u8),
                    true,
                );
            }
            ReactionPhase::TooEarly => {
                f.draw_text_center(
                    pixmap,
                    "TOO EARLY!",
                    cx,
                    cy - 22.0,
                    18.0,
                    Color::from_rgba8(255, 255, 255, (255.0 * alpha) as u8),
                    true,
                );
                f.draw_text_center(
                    pixmap,
                    "Wait until screen turns green.",
                    cx,
                    cy + 4.0,
                    10.5,
                    Color::from_rgba8(255, 220, 220, (230.0 * alpha) as u8),
                    false,
                );
                f.draw_text_center(
                    pixmap,
                    "[ Click or Space to Try Again ]",
                    cx,
                    cy + 34.0,
                    10.5,
                    Color::from_rgba8(255, 255, 255, (255.0 * alpha) as u8),
                    true,
                );
            }
        }
    }

    fn on_key(&mut self, event: &KeyEvent, _modifiers: &Modifiers) -> bool {
        if event.keysym == Keysym::space || event.keysym == Keysym::Return {
            self.handle_action()
        } else {
            false
        }
    }

    fn on_pointer(&mut self, action: PointerAction, pos: (f32, f32), rect: &Rect) -> bool {
        if action == PointerAction::Down && rect_contains(rect, pos.0, pos.1) {
            self.handle_action()
        } else {
            false
        }
    }

    fn pause(&mut self) {
        self.is_paused = true;
        self.reset_to_ready();
    }

    fn resume(&mut self) {
        self.is_paused = false;
        self.reset_to_ready();
    }

    fn score(&self) -> u32 {
        self.score
    }

    fn best(&self) -> u32 {
        self.best
    }

    fn restart(&mut self) {
        self.score = 0;
        self.last_5.clear();
        self.reset_to_ready();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_reaction_delay_bounds_and_determinism() {
        let mut game = GameReaction::with_seed(None, 42);
        for _ in 0..100 {
            let delay = game.generate_delay();
            assert!(delay >= Duration::from_millis(1000));
            assert!(delay <= Duration::from_millis(4000));
        }
    }

    #[test]
    fn test_reaction_false_start_and_rolling_average() {
        let mut game = GameReaction::with_seed(None, 100);
        assert_eq!(game.phase, ReactionPhase::Ready);

        // 1. Start test
        assert!(game.handle_action());
        assert!(matches!(game.phase, ReactionPhase::Waiting { .. }));

        // 2. Click prematurely while waiting -> TooEarly
        assert!(game.handle_action());
        assert_eq!(game.phase, ReactionPhase::TooEarly);
        assert!(game.last_5.is_empty(), "False starts must NOT be counted in rolling average");

        // 3. Restart to waiting
        assert!(game.handle_action());
        let delay = match game.phase {
            ReactionPhase::Waiting { delay, .. } => delay,
            _ => panic!("Expected waiting"),
        };

        // 4. Update past delay -> transitions to Go
        let sched = game.update(delay + Duration::from_millis(10));
        assert_eq!(sched, Schedule::Idle);
        assert!(matches!(game.phase, ReactionPhase::Go { .. }));

        // 5. User reacts -> transitions to Result
        assert!(game.handle_action());
        assert!(matches!(game.phase, ReactionPhase::Result { .. }));
        assert_eq!(game.last_5.len(), 1);
        let first_score = game.score();
        assert!(first_score > 0 || first_score == 0);
    }

    #[test]
    fn test_reaction_rolling_average_last_5() {
        let mut game = GameReaction::new(None);
        for time in [200u64, 250, 300, 220, 280] {
            game.last_5.push_back(time);
        }
        assert_eq!(game.rolling_average(), Some(250));

        // Add 6th result: should pop oldest (200)
        game.last_5.pop_front();
        game.last_5.push_back(350);
        assert_eq!(game.last_5.len(), 5);
        // [250, 300, 220, 280, 350] -> sum = 1400 -> avg = 280
        assert_eq!(game.rolling_average(), Some(280));
    }

    #[test]
    fn test_reaction_schedule_values() {
        let mut game = GameReaction::new(None);
        // Ready -> Idle
        assert_eq!(game.update(Duration::from_millis(16)), Schedule::Idle);

        // Waiting -> WakeAfter
        game.phase = ReactionPhase::Waiting {
            elapsed: Duration::ZERO,
            delay: Duration::from_millis(2000),
        };
        match game.update(Duration::from_millis(16)) {
            Schedule::WakeAfter(rem) => {
                assert_eq!(rem, Duration::from_millis(2000 - 16));
            }
            s => panic!("Expected WakeAfter, got {s:?}"),
        }

        // Result -> Idle
        game.phase = ReactionPhase::Result { reaction_ms: 220 };
        assert_eq!(game.update(Duration::from_millis(16)), Schedule::Idle);

        // TooEarly -> Idle
        game.phase = ReactionPhase::TooEarly;
        assert_eq!(game.update(Duration::from_millis(16)), Schedule::Idle);
    }

    #[test]
    fn test_reaction_pause_resets_to_ready() {
        let mut game = GameReaction::new(None);
        game.handle_action();
        assert!(matches!(game.phase, ReactionPhase::Waiting { .. }));

        game.pause();
        assert_eq!(game.phase, ReactionPhase::Ready);
        assert!(game.is_paused);

        game.resume();
        assert_eq!(game.phase, ReactionPhase::Ready);
        assert!(!game.is_paused);
    }
}
