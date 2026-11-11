use std::collections::VecDeque;
use std::time::{Duration, Instant};
use tiny_skia::{Color, FillRule, Paint, PathBuilder, PixmapMut, Rect, Stroke, Transform};

use smithay_client_toolkit::seat::keyboard::{KeyEvent, Keysym, Modifiers};

use crate::theme::NeobrutalistPalette;
use crate::widgets::draw::{append_rounded_rect, build_rounded_rect, rect_contains, FontEngine};
use super::board::{
    compute_retry_button_rect, draw_board_frame, Direction, Rng64, BOARD_SIZE,
};
use super::{Game, PointerAction, Schedule};

const GRID_SIZE: i32 = 16;
const CELL_SIZE: f32 = 15.0; // 16 * 15 = 240px inside 246px board (3px margin)
const BOARD_MARGIN: f32 = (BOARD_SIZE - (GRID_SIZE as f32 * CELL_SIZE)) / 2.0; // 3.0px

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Coord {
    pub col: i32,
    pub row: i32,
}

pub struct GameSnake {
    pub body: VecDeque<Coord>,
    pub heading: Direction,
    pub last_applied_dir: Direction,
    pub input_queue: VecDeque<Direction>,
    pub food: Coord,
    pub score: u32,
    pub best_score: u32,
    pub snake_wrap: bool,
    pub waiting_to_start: bool,
    pub is_paused: bool,
    pub game_over: bool,
    pub has_won: bool,
    pub rng: Rng64,
    pub last_due: Option<Instant>,
    pub next_due: Option<Instant>,
    pub drag_start: Option<(f32, f32)>,
    pub steps_total: u64,
}

impl GameSnake {
    pub fn new(best_score: u32, snake_wrap: bool) -> Self {
        let rng = Rng64::from_entropy();
        let mut game = Self {
            body: VecDeque::new(),
            heading: Direction::Right,
            last_applied_dir: Direction::Right,
            input_queue: VecDeque::with_capacity(2),
            food: Coord { col: 12, row: 8 },
            score: 0,
            best_score,
            snake_wrap,
            waiting_to_start: true,
            is_paused: false,
            game_over: false,
            has_won: false,
            rng,
            last_due: None,
            next_due: None,
            drag_start: None,
            steps_total: 0,
        };
        game.reset_state();
        game
    }

    pub fn with_seed(best_score: u32, snake_wrap: bool, seed: u64) -> Self {
        let mut game = Self::new(best_score, snake_wrap);
        game.rng = Rng64::new_seeded(seed);
        game.reset_state();
        game
    }

    pub fn reset_state(&mut self) {
        self.body.clear();
        // Initial heading Right and length 3: [(6, 8), (5, 8), (4, 8)]
        self.body.push_back(Coord { col: 6, row: 8 });
        self.body.push_back(Coord { col: 5, row: 8 });
        self.body.push_back(Coord { col: 4, row: 8 });
        self.heading = Direction::Right;
        self.last_applied_dir = Direction::Right;
        self.input_queue.clear();
        self.score = 0;
        self.waiting_to_start = true;
        self.is_paused = false;
        self.game_over = false;
        self.has_won = false;
        self.last_due = None;
        self.next_due = None;
        self.drag_start = None;
        self.spawn_food();
    }

    pub fn current_tick_interval(&self) -> Duration {
        let interval_ms = (150u64.saturating_sub((self.score as u64) * 4)).max(70);
        Duration::from_millis(interval_ms)
    }

    pub fn spawn_food(&mut self) {
        let total_cells = GRID_SIZE * GRID_SIZE;
        if self.body.len() as i32 >= total_cells {
            self.has_won = true;
            return;
        }

        // Gather all free coordinates
        let mut free_cells = Vec::with_capacity(total_cells as usize);
        for row in 0..GRID_SIZE {
            for col in 0..GRID_SIZE {
                let c = Coord { col, row };
                if !self.body.contains(&c) {
                    free_cells.push(c);
                }
            }
        }

        if free_cells.is_empty() {
            self.has_won = true;
            return;
        }

        let idx = self.rng.next_bounded(free_cells.len());
        self.food = free_cells[idx];
    }

    pub fn queue_turn(&mut self, dir: Direction) -> bool {
        if self.waiting_to_start {
            self.waiting_to_start = false;
            let now = Instant::now();
            let interval = self.current_tick_interval();
            self.last_due = Some(now);
            self.next_due = Some(now + interval);

            // A first key opposite or identical to the heading starts the game without queuing a redundant turn
            if dir == self.heading.opposite() || dir == self.heading {
                return true;
            }
        }

        let last_intended = self
            .input_queue
            .back()
            .copied()
            .unwrap_or(self.last_applied_dir);

        // Ignore if equal to last queued direction (key repeat) or instant reverse
        if dir == last_intended || dir == last_intended.opposite() {
            return false;
        }

        if self.input_queue.len() < 2 {
            self.input_queue.push_back(dir);
            true
        } else {
            false
        }
    }

    pub fn tick_step(&mut self) {
        if self.game_over || self.has_won || self.is_paused || self.waiting_to_start {
            return;
        }

        self.steps_total += 1;

        if let Some(next_dir) = self.input_queue.pop_front() {
            self.heading = next_dir;
        }
        self.last_applied_dir = self.heading;

        let head = self.body.front().copied().unwrap_or(Coord { col: 0, row: 0 });
        let (dc, dr) = match self.heading {
            Direction::Up => (0, -1),
            Direction::Down => (0, 1),
            Direction::Left => (-1, 0),
            Direction::Right => (1, 0),
        };

        let mut next_col = head.col + dc;
        let mut next_row = head.row + dr;

        if self.snake_wrap {
            next_col = (next_col + GRID_SIZE) % GRID_SIZE;
            next_row = (next_row + GRID_SIZE) % GRID_SIZE;
        } else if next_col < 0 || next_col >= GRID_SIZE || next_row < 0 || next_row >= GRID_SIZE {
            self.game_over = true;
            return;
        }

        let next_coord = Coord {
            col: next_col,
            row: next_row,
        };

        // Self-collision check (if not eating, tail moves away, but collision with body holds)
        let is_eating = next_coord == self.food;
        let collision_len = if is_eating {
            self.body.len()
        } else {
            self.body.len().saturating_sub(1)
        };

        for segment in self.body.iter().take(collision_len) {
            if *segment == next_coord {
                self.game_over = true;
                return;
            }
        }

        // Move head
        self.body.push_front(next_coord);

        if is_eating {
            self.score += 1;
            if self.score > self.best_score {
                self.best_score = self.score;
            }
            self.spawn_food();
        } else {
            self.body.pop_back();
        }
    }
}

impl Game for GameSnake {
    fn name(&self) -> &'static str {
        "Snake"
    }

    fn icon(&self) -> &'static str {
        "snake"
    }

    fn update(&mut self, _dt: Duration) -> Schedule {
        if self.waiting_to_start || self.is_paused || self.game_over || self.has_won {
            return Schedule::Idle;
        }

        let now = Instant::now();
        let interval = self.current_tick_interval();

        let (mut last_due, mut next_due) = match (self.last_due, self.next_due) {
            (Some(l), Some(n)) => (l, n),
            _ => {
                self.last_due = Some(now);
                self.next_due = Some(now + interval);
                return Schedule::WakeAfter(interval);
            }
        };

        if now < next_due {
            return Schedule::WakeAfter(next_due.saturating_duration_since(now).max(Duration::from_millis(1)));
        }

        // At most 2 steps per update to prevent catch-up bursts
        let mut steps = 0;
        while now >= next_due && steps < 2 {
            self.tick_step();
            if self.game_over || self.has_won {
                return Schedule::Idle;
            }
            last_due = next_due;
            next_due = last_due + self.current_tick_interval();
            steps += 1;
        }

        if now >= next_due {
            // Clamp schedule if still behind
            last_due = now;
            next_due = now + self.current_tick_interval();
        }

        self.last_due = Some(last_due);
        self.next_due = Some(next_due);

        Schedule::WakeAfter(next_due.saturating_duration_since(now).max(Duration::from_millis(1)))
    }

    fn render(
        &self,
        pixmap: &mut PixmapMut,
        rect: &Rect,
        font: Option<&FontEngine>,
        palette: &NeobrutalistPalette,
        alpha: f32,
        has_focus: bool,
    ) {
        // 1. Draw board frame
        draw_board_frame(pixmap, rect, alpha);

        let grid_x0 = rect.left() + BOARD_MARGIN;
        let grid_y0 = rect.top() + BOARD_MARGIN;

        // Subtle grid cells: batched into a single path for fast rasterization
        let mut pb = PathBuilder::new();
        for r in 0..GRID_SIZE {
            for c in 0..GRID_SIZE {
                let cx = grid_x0 + c as f32 * CELL_SIZE;
                let cy = grid_y0 + r as f32 * CELL_SIZE;
                append_rounded_rect(&mut pb, cx + 0.5, cy + 0.5, CELL_SIZE - 1.0, CELL_SIZE - 1.0, 1.0);
            }
        }
        if let Some(path) = pb.finish() {
            let mut cell_paint = Paint::default();
            cell_paint.anti_alias = true;
            cell_paint.set_color_rgba8(255, 255, 255, (4.0 * alpha) as u8);
            pixmap.fill_path(&path, &cell_paint, FillRule::Winding, Transform::identity(), None);
        }

        // 2. Draw Food (glowing red/accent rounded rectangle)
        let fx = grid_x0 + self.food.col as f32 * CELL_SIZE;
        let fy = grid_y0 + self.food.row as f32 * CELL_SIZE;
        if let Some(fp) = build_rounded_rect(fx + 1.5, fy + 1.5, CELL_SIZE - 3.0, CELL_SIZE - 3.0, 3.0) {
            let mut p = Paint::default();
            p.anti_alias = true;
            p.set_color_rgba8(255, 85, 85, (235.0 * alpha) as u8);
            pixmap.fill_path(&fp, &p, FillRule::Winding, Transform::identity(), None);

            let mut stroke = Stroke::default();
            stroke.width = 1.0;
            let mut sp = Paint::default();
            sp.anti_alias = true;
            sp.set_color_rgba8(255, 180, 180, (200.0 * alpha) as u8);
            pixmap.stroke_path(&fp, &sp, &stroke, Transform::identity(), None);
        }

        // 3. Draw Snake Body
        let head_r = (palette.accent_primary.red() * 255.0) as u8;
        let head_g = (palette.accent_primary.green() * 255.0) as u8;
        let head_b = (palette.accent_primary.blue() * 255.0) as u8;

        for (i, segment) in self.body.iter().enumerate() {
            let sx = grid_x0 + segment.col as f32 * CELL_SIZE;
            let sy = grid_y0 + segment.row as f32 * CELL_SIZE;
            if let Some(sp) = build_rounded_rect(sx + 1.0, sy + 1.0, CELL_SIZE - 2.0, CELL_SIZE - 2.0, 2.5) {
                let mut p = Paint::default();
                p.anti_alias = true;
                if i == 0 {
                    // Head
                    p.set_color_rgba8(head_r, head_g, head_b, (250.0 * alpha) as u8);
                } else {
                    // Body gradient falloff
                    let factor = (1.0 - (i as f32 / (self.body.len() as f32 + 5.0))).clamp(0.4, 0.9);
                    let br = (head_r as f32 * factor) as u8;
                    let bg = (head_g as f32 * factor) as u8;
                    let bb = (head_b as f32 * factor) as u8;
                    p.set_color_rgba8(br, bg, bb, (220.0 * alpha) as u8);
                }
                pixmap.fill_path(&sp, &p, FillRule::Winding, Transform::identity(), None);
            }
        }

        // 4. Overlays (Start, Pause, Game Over, Win)
        let f = match font {
            Some(engine) => engine,
            None => return,
        };

        let board_cx = rect.left() + rect.width() / 2.0;
        let board_cy = rect.top() + rect.height() / 2.0;

        if self.waiting_to_start {
            // Start Overlay
            if let Some(op) = build_rounded_rect(rect.left() + 16.0, board_cy - 34.0, rect.width() - 32.0, 68.0, 6.0) {
                let mut p = Paint::default();
                p.anti_alias = true;
                p.set_color_rgba8(16, 20, 28, (230.0 * alpha) as u8);
                pixmap.fill_path(&op, &p, FillRule::Winding, Transform::identity(), None);

                let mut stroke = Stroke::default();
                stroke.width = 1.0;
                let mut sp = Paint::default();
                sp.anti_alias = true;
                sp.set_color_rgba8(255, 255, 255, (30.0 * alpha) as u8);
                pixmap.stroke_path(&op, &sp, &stroke, Transform::identity(), None);
            }
            let title = "SNAKE";
            let tw = f.measure_text(title, 13.0, true);
            f.draw_text(pixmap, title, board_cx - tw / 2.0, board_cy - 10.0, 13.0, Color::from_rgba8(240, 245, 255, (250.0 * alpha) as u8), true);

            let hint = if has_focus {
                "Press Arrow / WASD to start"
            } else {
                "Click or swipe to start"
            };
            let hw = f.measure_text(hint, 9.5, false);
            f.draw_text(pixmap, hint, board_cx - hw / 2.0, board_cy + 14.0, 9.5, Color::from_rgba8(180, 195, 215, (210.0 * alpha) as u8), false);
        } else if self.is_paused {
            // Pause Overlay
            if let Some(op) = build_rounded_rect(rect.left() + 20.0, board_cy - 28.0, rect.width() - 40.0, 56.0, 6.0) {
                let mut p = Paint::default();
                p.anti_alias = true;
                p.set_color_rgba8(16, 20, 28, (225.0 * alpha) as u8);
                pixmap.fill_path(&op, &p, FillRule::Winding, Transform::identity(), None);
            }
            let msg = "PAUSED";
            let mw = f.measure_text(msg, 13.0, true);
            f.draw_text(pixmap, msg, board_cx - mw / 2.0, board_cy - 5.0, 13.0, Color::from_rgba8(240, 245, 255, (250.0 * alpha) as u8), true);
            let hint = "Press Space to resume";
            let hw = f.measure_text(hint, 9.5, false);
            f.draw_text(pixmap, hint, board_cx - hw / 2.0, board_cy + 15.0, 9.5, Color::from_rgba8(170, 185, 205, (200.0 * alpha) as u8), false);
        } else if self.game_over || self.has_won {
            // Game Over / Win Overlay
            if let Some(op) = build_rounded_rect(rect.left() + 14.0, board_cy - 48.0, rect.width() - 28.0, 96.0, 6.0) {
                let mut p = Paint::default();
                p.anti_alias = true;
                p.set_color_rgba8(16, 20, 28, (235.0 * alpha) as u8);
                pixmap.fill_path(&op, &p, FillRule::Winding, Transform::identity(), None);

                let mut stroke = Stroke::default();
                stroke.width = 1.0;
                let mut sp = Paint::default();
                sp.anti_alias = true;
                sp.set_color_rgba8(255, 255, 255, (30.0 * alpha) as u8);
                pixmap.stroke_path(&op, &sp, &stroke, Transform::identity(), None);
            }

            let title = if self.has_won { "YOU WON!" } else { "GAME OVER" };
            let title_color = if self.has_won {
                Color::from_rgba8(110, 230, 140, (250.0 * alpha) as u8)
            } else {
                Color::from_rgba8(255, 95, 85, (250.0 * alpha) as u8)
            };
            let tw = f.measure_text(title, 13.5, true);
            f.draw_text(pixmap, title, board_cx - tw / 2.0, board_cy - 24.0, 13.5, title_color, true);

            let score_text = format!("Score: {}  (Best: {})", self.score, self.best_score);
            let sw = f.measure_text(&score_text, 10.0, false);
            f.draw_text(pixmap, &score_text, board_cx - sw / 2.0, board_cy - 6.0, 10.0, Color::from_rgba8(210, 225, 245, (220.0 * alpha) as u8), false);

            // Retry button (>= 24px high)
            let retry_r = compute_retry_button_rect(rect);
            if let Some(rp) = build_rounded_rect(retry_r.left(), retry_r.top(), retry_r.width(), retry_r.height(), 4.0) {
                let mut p = Paint::default();
                p.anti_alias = true;
                p.set_color_rgba8(head_r, head_g, head_b, (40.0 * alpha) as u8);
                pixmap.fill_path(&rp, &p, FillRule::Winding, Transform::identity(), None);

                let mut stroke = Stroke::default();
                stroke.width = 1.0;
                let mut sp = Paint::default();
                sp.anti_alias = true;
                sp.set_color_rgba8(head_r, head_g, head_b, (180.0 * alpha) as u8);
                pixmap.stroke_path(&rp, &sp, &stroke, Transform::identity(), None);
            }
            let btn_label = "[RETRY]";
            let bw = f.measure_text(btn_label, 10.0, true);
            f.draw_text(pixmap, btn_label, retry_r.left() + (retry_r.width() - bw) / 2.0, retry_r.top() + 17.0, 10.0, Color::from_rgba8(255, 255, 255, (240.0 * alpha) as u8), true);
        }
    }

    fn on_key(&mut self, event: &KeyEvent, _modifiers: &Modifiers) -> bool {
        match event.keysym {
            Keysym::Up | Keysym::w | Keysym::W => self.queue_turn(Direction::Up),
            Keysym::Down | Keysym::s | Keysym::S => self.queue_turn(Direction::Down),
            Keysym::Left | Keysym::a | Keysym::A => self.queue_turn(Direction::Left),
            Keysym::Right | Keysym::d | Keysym::D => self.queue_turn(Direction::Right),
            Keysym::space => {
                if !self.waiting_to_start && !self.game_over && !self.has_won {
                    self.is_paused = !self.is_paused;
                    if !self.is_paused {
                        self.last_due = Some(Instant::now());
                        self.next_due = Some(Instant::now() + self.current_tick_interval());
                    }
                    true
                } else {
                    false
                }
            }
            Keysym::r | Keysym::R => {
                self.restart();
                true
            }
            _ => false,
        }
    }

    fn on_pointer(&mut self, action: PointerAction, pos: (f32, f32), rect: &Rect) -> bool {
        if self.game_over || self.has_won {
            let retry_r = compute_retry_button_rect(rect);
            if action == PointerAction::Up && rect_contains(&retry_r, pos.0, pos.1) {
                self.restart();
                return true;
            }
        }

        match action {
            PointerAction::Down => {
                if rect_contains(rect, pos.0, pos.1) {
                    self.drag_start = Some(pos);
                    true
                } else {
                    false
                }
            }
            PointerAction::Motion => {
                if let Some(start) = self.drag_start {
                    let dx = pos.0 - start.0;
                    let dy = pos.1 - start.1;
                    if dx.hypot(dy) >= 28.0 {
                        let dir = if dx.abs() > dy.abs() {
                            if dx > 0.0 { Direction::Right } else { Direction::Left }
                        } else if dy > 0.0 {
                            Direction::Down
                        } else {
                            Direction::Up
                        };
                        self.queue_turn(dir);
                        // Re-anchor drag origin after each fired swipe for chained turns
                        self.drag_start = Some(pos);
                        true
                    } else {
                        false
                    }
                } else {
                    false
                }
            }
            PointerAction::Up | PointerAction::Cancel => {
                self.drag_start = None;
                false
            }
        }
    }

    fn pause(&mut self) {
        self.is_paused = true;
    }

    fn resume(&mut self) {
        self.is_paused = false;
        let now = Instant::now();
        self.last_due = Some(now);
        self.next_due = Some(now + self.current_tick_interval());
    }

    fn score(&self) -> u32 {
        self.score
    }

    fn best(&self) -> u32 {
        self.best_score
    }

    fn restart(&mut self) {
        self.reset_state();
    }

    fn as_any_snake(&self) -> Option<&GameSnake> {
        Some(self)
    }

    fn as_any_mut_snake(&mut self) -> Option<&mut GameSnake> {
        Some(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_snake_no_instant_reverse_single_and_queued() {
        let mut snake = GameSnake::new(0, false);
        snake.waiting_to_start = false;
        assert_eq!(snake.heading, Direction::Right);
        assert_eq!(snake.last_applied_dir, Direction::Right);

        // Instant reverse against Right (i.e. Left) must be rejected
        assert!(!snake.queue_turn(Direction::Left));
        assert!(snake.input_queue.is_empty());

        // Valid turn Down accepted
        assert!(snake.queue_turn(Direction::Down));
        assert_eq!(snake.input_queue.len(), 1);

        // Turn Up (reverse against pending Down) must be rejected
        assert!(!snake.queue_turn(Direction::Up));
        assert_eq!(snake.input_queue.len(), 1);

        // Second turn Left accepted (queue capacity 2)
        assert!(snake.queue_turn(Direction::Left));
        assert_eq!(snake.input_queue.len(), 2);

        // Third turn rejected (queue full)
        assert!(!snake.queue_turn(Direction::Up));
    }

    #[test]
    fn test_snake_wall_collision_and_wrap_mode() {
        // Mode 1: snake_wrap = false -> crashes into right wall
        let mut snake = GameSnake::new(0, false);
        snake.waiting_to_start = false;
        snake.body = VecDeque::from([Coord { col: 15, row: 8 }, Coord { col: 14, row: 8 }, Coord { col: 13, row: 8 }]);
        snake.heading = Direction::Right;
        snake.last_applied_dir = Direction::Right;

        snake.tick_step();
        assert!(snake.game_over);

        // Mode 2: snake_wrap = true -> wraps to col 0
        let mut wrap_snake = GameSnake::new(0, true);
        wrap_snake.waiting_to_start = false;
        wrap_snake.body = VecDeque::from([Coord { col: 15, row: 8 }, Coord { col: 14, row: 8 }, Coord { col: 13, row: 8 }]);
        wrap_snake.heading = Direction::Right;
        wrap_snake.last_applied_dir = Direction::Right;

        wrap_snake.tick_step();
        assert!(!wrap_snake.game_over);
        assert_eq!(wrap_snake.body.front().copied(), Some(Coord { col: 0, row: 8 }));
    }

    #[test]
    fn test_snake_self_collision() {
        let mut snake = GameSnake::new(0, false);
        snake.waiting_to_start = false;
        // Construct a snake looping into itself
        snake.body = VecDeque::from([
            Coord { col: 5, row: 5 },
            Coord { col: 5, row: 6 },
            Coord { col: 6, row: 6 },
            Coord { col: 6, row: 5 },
            Coord { col: 7, row: 5 },
        ]);
        snake.heading = Direction::Right;
        snake.last_applied_dir = Direction::Right;

        // Moving right hits (6, 5), which is segment 3 -> death
        snake.tick_step();
        assert!(snake.game_over);
    }

    #[test]
    fn test_snake_food_never_spawns_on_body() {
        let mut snake = GameSnake::with_seed(0, false, 9999);
        // Fill half the board with snake
        snake.body.clear();
        for r in 0..8 {
            for c in 0..16 {
                snake.body.push_back(Coord { col: c, row: r });
            }
        }

        // Spawn food 50 times
        for _ in 0..50 {
            snake.spawn_food();
            assert!(!snake.body.contains(&snake.food));
            assert!(snake.food.row >= 8 && snake.food.row < 16);
        }
    }

    #[test]
    fn test_snake_growth_and_score() {
        let mut snake = GameSnake::new(0, false);
        snake.waiting_to_start = false;
        snake.food = Coord { col: 7, row: 8 }; // Right in front of head at (6, 8)
        assert_eq!(snake.score, 0);
        assert_eq!(snake.body.len(), 3);

        snake.tick_step();
        assert_eq!(snake.score, 1);
        assert_eq!(snake.body.len(), 4);
        assert_eq!(snake.body.front().copied(), Some(Coord { col: 7, row: 8 }));
    }

    #[test]
    fn test_snake_tick_interval_floor() {
        let mut snake = GameSnake::new(0, false);
        assert_eq!(snake.current_tick_interval(), Duration::from_millis(150));

        snake.score = 10;
        assert_eq!(snake.current_tick_interval(), Duration::from_millis(110)); // 150 - 40 = 110

        snake.score = 20;
        assert_eq!(snake.current_tick_interval(), Duration::from_millis(70)); // floor 70

        snake.score = 50;
        assert_eq!(snake.current_tick_interval(), Duration::from_millis(70)); // strictly clamped at 70ms floor
    }

    #[test]
    fn test_snake_update_never_returns_animating() {
        let mut snake = GameSnake::new(0, false);
        // In waiting state -> Idle
        assert_eq!(snake.update(Duration::from_millis(16)), Schedule::Idle);

        // Start game
        snake.queue_turn(Direction::Down);
        assert!(!snake.waiting_to_start);

        // While running -> WakeAfter
        let s1 = snake.update(Duration::from_millis(16));
        assert!(matches!(s1, Schedule::WakeAfter(_)));

        // Paused -> Idle
        snake.pause();
        assert_eq!(snake.update(Duration::from_millis(16)), Schedule::Idle);

        // Game over -> Idle
        snake.resume();
        snake.game_over = true;
        assert_eq!(snake.update(Duration::from_millis(16)), Schedule::Idle);
    }

    #[test]
    fn test_snake_first_key_opposite_starts_without_turning() {
        let mut snake = GameSnake::new(0, false);
        assert!(snake.waiting_to_start);
        assert_eq!(snake.heading, Direction::Right);

        // Pressing Left starts the game, but heading stays Right
        assert!(snake.queue_turn(Direction::Left));
        assert!(!snake.waiting_to_start);
        assert_eq!(snake.heading, Direction::Right);
        assert!(snake.input_queue.is_empty());
    }

    #[test]
    fn test_snake_swipe_reanchors_drag_origin() {
        let mut snake = GameSnake::new(0, false);
        snake.waiting_to_start = false;
        let rect = Rect::from_xywh(0.0, 0.0, 246.0, 246.0).unwrap();

        // Pointer down at (50, 50)
        assert!(snake.on_pointer(PointerAction::Down, (50.0, 50.0), &rect));
        assert_eq!(snake.drag_start, Some((50.0, 50.0)));

        // Move to (50, 77) -> delta Y = +27.0 (< 28.0 threshold) -> does NOT fire
        assert!(!snake.on_pointer(PointerAction::Motion, (50.0, 77.0), &rect));
        assert!(snake.input_queue.is_empty());
        assert_eq!(snake.drag_start, Some((50.0, 50.0)));

        // Move to (50, 78.5) -> delta Y = +28.5 (>= 28.0 threshold) -> fires Down turn
        assert!(snake.on_pointer(PointerAction::Motion, (50.0, 78.5), &rect));
        assert_eq!(snake.input_queue.back().copied(), Some(Direction::Down));
        // Re-anchored to (50, 78.5)
        assert_eq!(snake.drag_start, Some((50.0, 78.5)));

        // Subsequent move to (79.0, 78.5) -> delta X = +29.0 from re-anchored origin -> fires Right turn
        assert!(snake.on_pointer(PointerAction::Motion, (79.0, 78.5), &rect));
        assert_eq!(snake.input_queue.back().copied(), Some(Direction::Right));
        assert_eq!(snake.drag_start, Some((79.0, 78.5)));
    }

    #[test]
    fn test_snake_repeated_direction_ignored() {
        let mut snake = GameSnake::new(0, false);
        // Start game with Up
        assert!(snake.queue_turn(Direction::Up));
        assert!(!snake.waiting_to_start);
        assert_eq!(snake.input_queue.len(), 1);
        assert_eq!(snake.input_queue.back().copied(), Some(Direction::Up));

        // Queue Up again (synthetic repeat / rapid duplicate) -> rejected
        assert!(!snake.queue_turn(Direction::Up));
        assert_eq!(snake.input_queue.len(), 1);

        // Queue Down (instant reverse of Up) -> rejected
        assert!(!snake.queue_turn(Direction::Down));
        assert_eq!(snake.input_queue.len(), 1);

        // Queue Left -> accepted
        assert!(snake.queue_turn(Direction::Left));
        assert_eq!(snake.input_queue.len(), 2);

        // Queue Left again -> rejected
        assert!(!snake.queue_turn(Direction::Left));
        assert_eq!(snake.input_queue.len(), 2);
    }

    #[test]
    fn test_snake_catchup_rebases_when_lagged() {
        let mut snake = GameSnake::new(0, false);
        snake.waiting_to_start = false;

        let now = Instant::now();
        // Artificially simulate a severe 1000 ms stutter
        snake.last_due = Some(now - Duration::from_millis(1000));
        snake.next_due = Some(now - Duration::from_millis(850));
        let initial_head = snake.body.front().copied().unwrap();

        // Update advances at most 2 steps
        let schedule = snake.update(Duration::ZERO);
        assert!(matches!(schedule, Schedule::WakeAfter(_)));

        // Snake moved exactly 2 steps forward
        assert_eq!(snake.body.front().unwrap().col, initial_head.col + 2);

        // Schedule must be rebased so next_due is strictly in the future!
        assert!(snake.next_due.unwrap() > Instant::now());
    }
}
