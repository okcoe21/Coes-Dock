use std::collections::VecDeque;
use std::time::Duration;

use smithay_client_toolkit::seat::keyboard::{KeyEvent, Keysym, Modifiers};
use tiny_skia::{Color, FillRule, Paint, PixmapMut, Rect, Stroke, Transform};

use crate::games::board::Rng64;
use crate::games::{Game, PointerAction, Schedule};
use crate::theme::NeobrutalistPalette;
use crate::widgets::draw::{build_rounded_rect, rect_contains, FontEngine};

pub const RUNNER_WIDTH: f32 = 246.0;
pub const RUNNER_HEIGHT: f32 = 246.0;
pub const GROUND_Y: f32 = 170.0;
pub const PLAYER_X: f32 = 32.0;
pub const PLAYER_W: f32 = 14.0;
pub const PLAYER_H: f32 = 18.0;
pub const PLAYER_GROUND_Y: f32 = GROUND_Y - PLAYER_H; // 152.0

pub const GRAVITY: f32 = 900.0;
pub const JUMP_V0: f32 = -262.0;
pub const FIXED_DT_SECS: f32 = 1.0 / 120.0;
pub const FIXED_DT: Duration = Duration::from_nanos(8_333_333); // 120 Hz
pub const DT_CLAMP: Duration = Duration::from_millis(50);
pub const MAX_STEPS_PER_UPDATE: usize = 6;

pub const MIN_SPEED: f32 = 100.0;
pub const MAX_SPEED: f32 = 220.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ObstacleType {
    Small,  // 12 x 14
    Tall,   // 12 x 24
    Double, // 26 x 14
}

impl ObstacleType {
    pub fn dimensions(&self) -> (f32, f32) {
        match self {
            ObstacleType::Small => (12.0, 14.0),
            ObstacleType::Tall => (12.0, 24.0),
            ObstacleType::Double => (26.0, 14.0),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Obstacle {
    pub x: f32,
    pub obs_type: ObstacleType,
}

impl Obstacle {
    pub fn rect(&self) -> (f32, f32, f32, f32) {
        let (w, h) = self.obs_type.dimensions();
        let y = GROUND_Y - h;
        (self.x, y, w, h)
    }

    pub fn hitbox(&self) -> (f32, f32, f32, f32) {
        let (x, y, w, h) = self.rect();
        // Forgiving hitbox shrink: 1.5px from left/right, 1.5px from top
        (x + 1.5, y + 1.5, w - 3.0, h - 1.5)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunnerState {
    Ready,
    Running,
    Paused,
    GameOver,
}

struct CachedBoardMask {
    pix_width: u32,
    pix_height: u32,
    board_rect: (f32, f32, f32, f32),
    mask: tiny_skia::Mask,
}

pub struct GameRunner {
    pub state: RunnerState,
    pub player_y: f32,
    pub player_vy: f32,
    pub is_grounded: bool,
    pub jump_queued: bool,
    pub distance_px: f32,
    pub obstacles: VecDeque<Obstacle>,
    pub next_spawn_x: f32,
    pub rng: Rng64,
    pub accumulator: Duration,
    pub score: u32,
    pub best: u32,
    pub is_paused: bool,
    board_mask: std::sync::Mutex<Option<CachedBoardMask>>,
}

impl GameRunner {
    pub fn new(best_score: Option<u32>) -> Self {
        Self {
            state: RunnerState::Ready,
            player_y: PLAYER_GROUND_Y,
            player_vy: 0.0,
            is_grounded: true,
            jump_queued: false,
            distance_px: 0.0,
            obstacles: VecDeque::new(),
            next_spawn_x: 280.0,
            rng: Rng64::from_entropy(),
            accumulator: Duration::ZERO,
            score: 0,
            best: best_score.unwrap_or(0),
            is_paused: false,
            board_mask: std::sync::Mutex::new(None),
        }
    }

    pub fn with_seed(best_score: Option<u32>, seed: u64) -> Self {
        let mut game = Self::new(best_score);
        game.rng = Rng64::new_seeded(seed);
        game
    }

    pub fn current_speed(&self) -> f32 {
        let meters = self.distance_px / 10.0;
        (MIN_SPEED + meters * 0.15).min(MAX_SPEED)
    }

    pub fn airtime_seconds() -> f32 {
        (2.0 * (-JUMP_V0)) / GRAVITY // 524 / 900 = ~0.5822s
    }

    pub fn min_gap_for_speed(speed: f32) -> f32 {
        speed * Self::airtime_seconds() + 40.0
    }

    pub fn player_hitbox(&self) -> (f32, f32, f32, f32) {
        // Forgiving hitbox shrink: 2.0px on sides, 1.5px top and bottom
        (PLAYER_X + 2.0, self.player_y + 1.5, PLAYER_W - 4.0, PLAYER_H - 3.0)
    }

    pub fn check_collision(&self) -> bool {
        let (px, py, pw, ph) = self.player_hitbox();
        let pr = px + pw;
        let pb = py + ph;

        for obs in &self.obstacles {
            let (ox, oy, ow, oh) = obs.hitbox();
            let or_ = ox + ow;
            let ob = oy + oh;

            // AABB Overlap check
            if px < or_ && pr > ox && py < ob && pb > oy {
                return true;
            }
        }
        false
    }

    pub fn step_physics(&mut self) {
        if self.state != RunnerState::Running {
            return;
        }

        let dt = FIXED_DT_SECS;
        let speed = self.current_speed();

        // 1. Process jump input
        if self.jump_queued {
            if self.is_grounded {
                self.player_vy = JUMP_V0;
                self.is_grounded = false;
            }
            self.jump_queued = false;
        }

        // 2. Vertical movement & gravity
        if !self.is_grounded {
            self.player_y += self.player_vy * dt;
            self.player_vy += GRAVITY * dt;

            if self.player_y >= PLAYER_GROUND_Y {
                self.player_y = PLAYER_GROUND_Y;
                self.player_vy = 0.0;
                self.is_grounded = true;
            }
        }

        // 3. Advance world and obstacles
        let dx = speed * dt;
        self.distance_px += dx;
        self.score = (self.distance_px / 10.0) as u32;
        if self.score > self.best {
            self.best = self.score;
        }

        for obs in self.obstacles.iter_mut() {
            obs.x -= dx;
        }
        self.next_spawn_x -= dx;

        // Despawn off-screen obstacles
        while let Some(front) = self.obstacles.front() {
            let (w, _) = front.obs_type.dimensions();
            if front.x + w < 0.0 {
                self.obstacles.pop_front();
            } else {
                break;
            }
        }

        // 4. Spawn new obstacles
        if self.next_spawn_x <= RUNNER_WIDTH {
            let roll = self.rng.next_u64() % 3;
            let obs_type = match roll {
                0 => ObstacleType::Small,
                1 => ObstacleType::Tall,
                _ => ObstacleType::Double,
            };

            let spawn_x = RUNNER_WIDTH + 10.0;
            self.obstacles.push_back(Obstacle {
                x: spawn_x,
                obs_type,
            });

            // Set next spawn gap guaranteeing ground landing buffer
            let min_gap = Self::min_gap_for_speed(speed);
            let rand_extra = (self.rng.next_u64() % 90) as f32; // 0..90px
            self.next_spawn_x = spawn_x + min_gap + rand_extra;
        }

        // 5. Collision detection
        if self.check_collision() && std::env::var_os("CURVED_SIDEBAR_RUNNER_INVINCIBLE").is_none() {
            self.state = RunnerState::GameOver;
        }
    }

    pub fn handle_action(&mut self) -> bool {
        if self.is_paused {
            return false;
        }

        match self.state {
            RunnerState::Ready => {
                // First input starts running without jumping
                self.state = RunnerState::Running;
                self.jump_queued = false;
                true
            }
            RunnerState::Running => {
                if self.is_grounded {
                    self.jump_queued = true;
                }
                true
            }
            RunnerState::GameOver => {
                self.restart();
                true
            }
            RunnerState::Paused => false,
        }
    }

    pub fn reset_game(&mut self) {
        self.state = RunnerState::Ready;
        self.player_y = PLAYER_GROUND_Y;
        self.player_vy = 0.0;
        self.is_grounded = true;
        self.jump_queued = false;
        self.distance_px = 0.0;
        self.score = 0;
        self.obstacles.clear();
        self.next_spawn_x = 280.0;
        self.accumulator = Duration::ZERO;
    }
}

impl Game for GameRunner {
    fn name(&self) -> &'static str {
        "Runner"
    }

    fn icon(&self) -> &'static str {
        "RUN"
    }

    fn ignores_key_repeat(&self) -> bool {
        true
    }

    fn as_any_runner(&self) -> Option<&GameRunner> {
        Some(self)
    }

    fn as_any_mut_runner(&mut self) -> Option<&mut GameRunner> {
        Some(self)
    }

    fn update(&mut self, dt: Duration) -> Schedule {
        if self.state != RunnerState::Running || self.is_paused {
            return Schedule::Idle;
        }

        let clamped = dt.min(DT_CLAMP);
        self.accumulator += clamped;

        let mut steps = 0;
        while self.accumulator >= FIXED_DT && steps < MAX_STEPS_PER_UPDATE {
            self.step_physics();
            self.accumulator -= FIXED_DT;
            steps += 1;
            if self.state != RunnerState::Running {
                break;
            }
        }

        if steps >= MAX_STEPS_PER_UPDATE {
            self.accumulator = Duration::ZERO;
        }

        if self.state == RunnerState::Running {
            Schedule::Animating
        } else {
            Schedule::Idle
        }
    }

    fn render(
        &self,
        pixmap: &mut PixmapMut,
        rect: &Rect,
        font: Option<&FontEngine>,
        palette: &NeobrutalistPalette,
        alpha: f32,
        _has_focus: bool,
    ) {
        let left = rect.left();
        let top = rect.top();
        let board_w = rect.width();
        let board_h = rect.height();

        let pix_w = pixmap.width();
        let pix_h = pixmap.height();

        let board_p = match build_rounded_rect(left, top, board_w, board_h, 8.0) {
            Some(p) => p,
            None => return,
        };

        // Cache or update board mask for clipping contents to board canvas
        let mut mask_lock = self.board_mask.lock().unwrap_or_else(|e| e.into_inner());
        let is_match = match mask_lock.as_ref() {
            Some(cached) => {
                cached.pix_width == pix_w
                    && cached.pix_height == pix_h
                    && (cached.board_rect.0 - left).abs() < 0.01
                    && (cached.board_rect.1 - top).abs() < 0.01
                    && (cached.board_rect.2 - board_w).abs() < 0.01
                    && (cached.board_rect.3 - board_h).abs() < 0.01
            }
            None => false,
        };

        if !is_match {
            let mut new_mask = match mask_lock.take() {
                Some(mut cached) if cached.pix_width == pix_w && cached.pix_height == pix_h => {
                    cached.mask.clear();
                    cached.mask
                }
                _ => match tiny_skia::Mask::new(pix_w, pix_h) {
                    Some(m) => m,
                    None => return,
                },
            };
            new_mask.fill_path(&board_p, FillRule::Winding, true, Transform::identity());
            *mask_lock = Some(CachedBoardMask {
                pix_width: pix_w,
                pix_height: pix_h,
                board_rect: (left, top, board_w, board_h),
                mask: new_mask,
            });
        }
        let mask = &mask_lock.as_ref().unwrap().mask;

        // 1. Board / Sky background fill
        let mut bg_paint = Paint::default();
        bg_paint.anti_alias = true;
        bg_paint.set_color_rgba8(20, 24, 34, (255.0 * alpha) as u8);
        pixmap.fill_path(&board_p, &bg_paint, FillRule::Winding, Transform::identity(), None);

        // 2. Ground strip (clipped to board mask)
        let ground_screen_y = top + GROUND_Y;
        if let Some(gp) = Rect::from_xywh(left, ground_screen_y, board_w, 2.0) {
            let mut gp_paint = Paint::default();
            gp_paint.anti_alias = true;
            gp_paint.set_color_rgba8(140, 160, 190, (200.0 * alpha) as u8);
            pixmap.fill_rect(gp, &gp_paint, Transform::identity(), Some(mask));
        }

        // 3. Obstacles (strictly clipped to board mask)
        for obs in &self.obstacles {
            let (w, h) = obs.obs_type.dimensions();
            let ox = left + obs.x;
            let oy = top + GROUND_Y - h;

            // Skip obstacles entirely outside visible board area
            if ox + w <= left || ox >= left + board_w {
                continue;
            }

            if let Some(op) = build_rounded_rect(ox, oy, w, h, 3.0) {
                let mut op_paint = Paint::default();
                op_paint.anti_alias = true;
                // Bright warning coral
                op_paint.set_color_rgba8(255, 75, 85, (240.0 * alpha) as u8);
                pixmap.fill_path(&op, &op_paint, FillRule::Winding, Transform::identity(), Some(mask));

                let mut stroke = Stroke::default();
                stroke.width = 1.0;
                let mut sp = Paint::default();
                sp.anti_alias = true;
                sp.set_color_rgba8(255, 255, 255, (100.0 * alpha) as u8);
                pixmap.stroke_path(&op, &sp, &stroke, Transform::identity(), Some(mask));
            }
        }

        // 4. Player avatar (clipped to board mask)
        let px = left + PLAYER_X;
        let py = top + self.player_y;
        if let Some(pp) = build_rounded_rect(px, py, PLAYER_W, PLAYER_H, 4.0) {
            let mut pp_paint = Paint::default();
            pp_paint.anti_alias = true;
            let ar = (palette.accent_primary.red() * 255.0) as u8;
            let ag = (palette.accent_primary.green() * 255.0) as u8;
            let ab = (palette.accent_primary.blue() * 255.0) as u8;
            pp_paint.set_color_rgba8(ar, ag, ab, (255.0 * alpha) as u8);
            pixmap.fill_path(&pp, &pp_paint, FillRule::Winding, Transform::identity(), Some(mask));

            // Eye highlight
            if let Some(eye_p) = build_rounded_rect(px + PLAYER_W - 4.5, py + 3.5, 2.5, 2.5, 1.0) {
                let mut ep = Paint::default();
                ep.anti_alias = true;
                ep.set_color_rgba8(20, 24, 34, (240.0 * alpha) as u8);
                pixmap.fill_path(&eye_p, &ep, FillRule::Winding, Transform::identity(), Some(mask));
            }
        }

        // 5. Board border stroke (crisply rendered on top of game contents)
        let mut border_paint = Paint::default();
        border_paint.anti_alias = true;
        border_paint.set_color_rgba8(255, 255, 255, (30.0 * alpha) as u8);
        let mut stroke = Stroke::default();
        stroke.width = 1.0;
        pixmap.stroke_path(&board_p, &border_paint, &stroke, Transform::identity(), None);

        // 5. Overlay text & prompts
        let Some(f) = font else { return };
        let cx = left + rect.width() / 2.0;

        match self.state {
            RunnerState::Ready => {
                f.draw_text_center(
                    pixmap,
                    "ONE-BUTTON RUNNER",
                    cx,
                    top + 48.0,
                    14.0,
                    Color::from_rgba8(240, 245, 255, (255.0 * alpha) as u8),
                    true,
                );
                f.draw_text_center(
                    pixmap,
                    "Press Space or Tap to Jump",
                    cx,
                    top + 70.0,
                    10.5,
                    Color::from_rgba8(180, 195, 215, (220.0 * alpha) as u8),
                    false,
                );
                f.draw_text_center(
                    pixmap,
                    "[ Press Space to Start ]",
                    cx,
                    top + 105.0,
                    11.0,
                    Color::from_rgba8(255, 255, 255, (255.0 * alpha) as u8),
                    true,
                );
            }
            RunnerState::Running => {
                let dist_str = format!("{} m", self.score);
                f.draw_text_right(
                    pixmap,
                    &dist_str,
                    left + rect.width() - 14.0,
                    top + 28.0,
                    13.0,
                    Color::from_rgba8(255, 255, 255, (240.0 * alpha) as u8),
                    true,
                );
            }
            RunnerState::GameOver => {
                f.draw_text_center(
                    pixmap,
                    "GAME OVER",
                    cx,
                    top + 48.0,
                    16.0,
                    Color::from_rgba8(255, 75, 85, (255.0 * alpha) as u8),
                    true,
                );
                let dist_str = format!("Distance: {} m", self.score);
                f.draw_text_center(
                    pixmap,
                    &dist_str,
                    cx,
                    top + 72.0,
                    12.0,
                    Color::from_rgba8(240, 245, 255, (255.0 * alpha) as u8),
                    true,
                );
                f.draw_text_center(
                    pixmap,
                    "[ Space or Tap to Retry ]",
                    cx,
                    top + 105.0,
                    11.0,
                    Color::from_rgba8(255, 255, 255, (240.0 * alpha) as u8),
                    true,
                );
            }
            RunnerState::Paused => {
                f.draw_text_center(
                    pixmap,
                    "PAUSED",
                    cx,
                    top + 65.0,
                    14.0,
                    Color::from_rgba8(240, 245, 255, (255.0 * alpha) as u8),
                    true,
                );
            }
        }
    }

    fn on_key(&mut self, event: &KeyEvent, _modifiers: &Modifiers) -> bool {
        match event.keysym {
            Keysym::space | Keysym::Up | Keysym::Return => self.handle_action(),
            Keysym::p | Keysym::P => {
                if self.state == RunnerState::Running {
                    self.pause();
                    true
                } else if self.state == RunnerState::Paused {
                    self.resume();
                    true
                } else {
                    false
                }
            }
            _ => false,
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
        if self.state == RunnerState::Running {
            self.state = RunnerState::Paused;
        }
    }

    fn resume(&mut self) {
        self.is_paused = false;
        if self.state == RunnerState::Paused {
            self.state = RunnerState::Running;
            self.accumulator = Duration::ZERO;
        }
    }

    fn score(&self) -> u32 {
        self.score
    }

    fn best(&self) -> u32 {
        self.best
    }

    fn restart(&mut self) {
        self.reset_game();
        self.state = RunnerState::Running;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_runner_apex_and_airtime_clearance() {
        // Test that apex height clears the tallest obstacle (24px) with margin > 14px
        let h_apex = (JUMP_V0 * JUMP_V0) / (2.0 * GRAVITY);
        assert!(h_apex > 38.0, "Apex height must be ~38.1px, got {h_apex}");
        assert!(h_apex - 24.0 >= 14.0, "Apex clearance above 24px obstacle must be >= 14px");

        let t_air = GameRunner::airtime_seconds();
        assert!(t_air > 0.58 && t_air < 0.59);
    }

    #[test]
    fn test_runner_jumpability_at_max_speed() {
        let t_air = GameRunner::airtime_seconds();
        let jump_dist_max = MAX_SPEED * t_air;
        // Widest obstacle is Double (26px)
        let (max_obs_w, _) = ObstacleType::Double.dimensions();
        assert!(jump_dist_max > max_obs_w + 100.0, "Jump distance must comfortably clear widest obstacle");

        let min_gap = GameRunner::min_gap_for_speed(MAX_SPEED);
        assert!(min_gap > jump_dist_max, "Minimum gap must be larger than jump distance to allow ground landing buffer");
    }

    #[test]
    fn test_runner_forgiving_hitbox_no_false_crash() {
        let mut game = GameRunner::new(None);
        game.state = RunnerState::Running;

        // Place obstacle slightly to the right of player, touching outer edge but not forgiving hitbox
        let obs = Obstacle {
            x: PLAYER_X + PLAYER_W + 0.5,
            obs_type: ObstacleType::Tall,
        };
        game.obstacles.push_back(obs);
        assert!(!game.check_collision(), "Forgiving hitbox must not trigger false crash on edge touch");

        // Now move obstacle into forgiving hitbox
        game.obstacles[0].x = PLAYER_X + 4.0;
        assert!(game.check_collision(), "Overlap inside forgiving hitbox must trigger collision");
    }

    #[test]
    fn test_runner_fixed_timestep_determinism() {
        let mut game1 = GameRunner::with_seed(None, 12345);
        let mut game2 = GameRunner::with_seed(None, 12345);

        game1.state = RunnerState::Running;
        game2.state = RunnerState::Running;

        // Run game1 with 16.6ms dt (60 Hz)
        for _ in 0..60 {
            game1.update(Duration::from_nanos(16_666_666));
        }

        // Run game2 with 33.3ms dt (30 Hz)
        for _ in 0..30 {
            game2.update(Duration::from_nanos(33_333_333));
        }

        // Because of the 120Hz fixed timestep accumulator, both should advance identically (within 1 step)
        let diff = (game1.distance_px - game2.distance_px).abs();
        assert!(diff < 5.0, "Fixed timestep physics must be deterministic across 30Hz and 60Hz: diff was {diff}");
    }

    #[test]
    fn test_runner_first_input_starts_without_jumping() {
        let mut game = GameRunner::new(None);
        assert_eq!(game.state, RunnerState::Ready);
        assert_eq!(game.player_y, PLAYER_GROUND_Y);

        // First action starts running
        assert!(game.handle_action());
        assert_eq!(game.state, RunnerState::Running);
        assert!(!game.jump_queued, "First input must start without jumping");

        // Next action queues a jump
        assert!(game.handle_action());
        assert!(game.jump_queued, "Subsequent input queues a jump");
    }

    #[test]
    fn test_runner_pause_and_resume_resets_dt() {
        let mut game = GameRunner::new(None);
        game.state = RunnerState::Running;
        game.pause();
        assert_eq!(game.state, RunnerState::Paused);
        assert_eq!(game.update(Duration::from_millis(16)), Schedule::Idle);

        game.resume();
        assert_eq!(game.state, RunnerState::Running);
        assert_eq!(game.accumulator, Duration::ZERO);
    }

    #[test]
    fn test_runner_pointer_clicks_across_full_board() {
        let mut game = GameRunner::new(None);
        let board = Rect::from_xywh(10.0, 20.0, 246.0, 246.0).unwrap();

        // 1. Click at ground level (y = 170 + 20 = 190, was previously ignored by 120px strip)
        assert_eq!(game.state, RunnerState::Ready);
        let handled = game.on_pointer(PointerAction::Down, (50.0, 190.0), &board);
        assert!(handled, "Click at ground level must start game");
        assert_eq!(game.state, RunnerState::Running);

        // 2. Click at player level (y = 152 + 20 = 172) while running should jump
        assert!(!game.jump_queued);
        let jump_handled = game.on_pointer(PointerAction::Down, (35.0, 172.0), &board);
        assert!(jump_handled, "Click at player level must queue jump");
        assert!(game.jump_queued);

        // 3. Click outside board should return false
        assert!(!game.on_pointer(PointerAction::Down, (50.0, 300.0), &board));
    }

    #[test]
    fn test_runner_obstacles_clipped_to_board_boundaries() {
        let mut game = GameRunner::new(None);
        game.state = RunnerState::Running;

        // Board rect: x in [20, 266], y in [20, 266]
        let board_left = 20.0;
        let board_top = 20.0;
        let board = Rect::from_xywh(board_left, board_top, 246.0, 246.0).unwrap();

        // 1. Right-side obstacle: partially entering from the right
        // obs.x = 236.0, Double obstacle width = 26.0.
        // Screen coords: ox = 20 + 236 = 256.0, ox + w = 282.0 (16px outside board.right() = 266.0).
        let obs_right = Obstacle {
            x: 236.0,
            obs_type: ObstacleType::Double,
        };

        // 2. Left-side obstacle: partially exiting to the left
        // obs.x = -15.0, Double obstacle width = 26.0.
        // Screen coords: ox = 20 - 15 = 5.0 (15px outside board.left() = 20.0), ox + w = 31.0.
        let obs_left = Obstacle {
            x: -15.0,
            obs_type: ObstacleType::Double,
        };

        game.obstacles.push_back(obs_left);
        game.obstacles.push_back(obs_right);

        // 300x300 pixmap giving margins outside the board
        let mut pixmap = tiny_skia::Pixmap::new(300, 300).unwrap();
        pixmap.fill(Color::TRANSPARENT);
        let palette = NeobrutalistPalette::default();

        let mut pm = pixmap.as_mut();
        game.render(&mut pm, &board, None, &palette, 1.0, true);

        // Verify zero pixels rendered outside board bounds on the left (x < 20)
        let pixels = pixmap.data();
        let stride = 300 * 4;

        // Ground/obstacle y range: GROUND_Y is 170.0, h=14.0, so y in 156..172 (screen y in 176..192)
        // Note: 1.0px card border stroke is centered at x=20.0 and x=266.0 (anti-aliased in x=19 and x=266).
        // Outside the card border stroke (x < 19 and x >= 268), pixels must remain completely transparent.
        for y in 170..195 {
            for x in 0..19 {
                let idx = y * stride + x * 4;
                let alpha = pixels[idx + 3];
                assert_eq!(
                    alpha, 0,
                    "Obstacle on left must not render outside board bounds at ({x}, {y}), got alpha {alpha}"
                );
            }
        }

        // Verify zero pixels rendered outside board bounds on the right (x >= 268)
        for y in 170..195 {
            for x in 268..300 {
                let idx = y * stride + x * 4;
                let alpha = pixels[idx + 3];
                assert_eq!(
                    alpha, 0,
                    "Obstacle on right must not render outside board bounds at ({x}, {y}), got alpha {alpha}"
                );
            }
        }

        // Verify obstacle IS rendered inside the board
        let mut inside_rendered = false;
        for y in 170..190 {
            for x in 250..265 {
                let idx = y * stride + x * 4;
                if pixels[idx + 3] > 0 {
                    inside_rendered = true;
                    break;
                }
            }
            if inside_rendered {
                break;
            }
        }
        assert!(inside_rendered, "Obstacle must be visible inside board boundaries");
    }
}
