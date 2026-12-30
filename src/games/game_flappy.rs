use std::collections::VecDeque;
use std::time::Duration;

use smithay_client_toolkit::seat::keyboard::{KeyEvent, Keysym, Modifiers};
use tiny_skia::{Color, FillRule, Paint, PathBuilder, PixmapMut, Rect, Stroke, Transform};

use crate::games::board::{self, Rng64};
use crate::games::{Game, PointerAction, Schedule};
use crate::theme::NeobrutalistPalette;
use crate::widgets::draw::{build_rounded_rect, rect_contains, FontEngine};

pub const FLAPPY_WIDTH: f32 = 246.0;
pub const FLAPPY_HEIGHT: f32 = 246.0;
pub const GROUND_Y: f32 = 214.0;
pub const GROUND_HEIGHT: f32 = FLAPPY_HEIGHT - GROUND_Y; // 32.0 px

pub const BIRD_X: f32 = 54.0;
pub const BIRD_RADIUS: f32 = 7.0;

pub const GRAVITY: f32 = 640.0;
pub const FLAP_VELOCITY: f32 = -185.0;
pub const MAX_FALL_VELOCITY: f32 = 320.0;

pub const PIPE_WIDTH: f32 = 30.0;
pub const PIPE_RIM_WIDTH: f32 = 34.0;
pub const PIPE_RIM_HEIGHT: f32 = 10.0;
pub const PIPE_GAP: f32 = 72.0;
pub const PIPE_SPEED: f32 = 82.0;
pub const PIPE_SPACING: f32 = 125.0;

pub const FIXED_DT_SECS: f32 = 1.0 / 120.0;
pub const FIXED_DT: Duration = Duration::from_nanos(8_333_333); // 120 Hz
pub const DT_CLAMP: Duration = Duration::from_millis(50);
pub const MAX_STEPS_PER_UPDATE: usize = 6;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PipePair {
    pub x: f32,
    pub gap_y: f32, // Top edge of the gap
    pub scored: bool,
}

impl PipePair {
    pub fn top_pipe_rect(&self) -> Rect {
        Rect::from_xywh(self.x, 0.0, PIPE_WIDTH, self.gap_y.max(1.0)).unwrap()
    }

    pub fn bottom_pipe_rect(&self) -> Rect {
        let y = self.gap_y + PIPE_GAP;
        let h = (GROUND_Y - y).max(1.0);
        Rect::from_xywh(self.x, y, PIPE_WIDTH, h).unwrap()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlappyState {
    Ready,
    Playing,
    GameOver,
}

struct CachedBoardMask {
    pix_width: u32,
    pix_height: u32,
    board_rect: (f32, f32, f32, f32),
    mask: tiny_skia::Mask,
}

pub struct GameFlappy {
    pub state: FlappyState,
    pub bird_y: f32,
    pub bird_vy: f32,
    pub bird_angle: f32,
    pub flap_anim_timer: f32,
    pub pipes: VecDeque<PipePair>,
    pub next_spawn_x: f32,
    pub flap_queued: bool,
    pub rng: Rng64,
    pub accumulator: Duration,
    pub ready_timer: f32,
    pub ground_scroll: f32,
    pub score: u32,
    pub best: u32,
    pub is_paused: bool,
    board_mask: std::sync::Mutex<Option<CachedBoardMask>>,
}

impl GameFlappy {
    pub fn new(best_score: Option<u32>) -> Self {
        Self {
            state: FlappyState::Ready,
            bird_y: 105.0,
            bird_vy: 0.0,
            bird_angle: 0.0,
            flap_anim_timer: 0.0,
            pipes: VecDeque::new(),
            next_spawn_x: 260.0,
            flap_queued: false,
            rng: Rng64::from_entropy(),
            accumulator: Duration::ZERO,
            ready_timer: 0.0,
            ground_scroll: 0.0,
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

    pub fn spawn_pipe(&mut self, x: f32) {
        // Gap y bounds: minimum 24px clearance from top and 24px from ground
        let min_gap_y = 24.0;
        let max_gap_y = GROUND_Y - PIPE_GAP - 24.0; // 214 - 72 - 24 = 118.0
        let range = (max_gap_y - min_gap_y) as usize;
        let offset = if range > 0 {
            self.rng.next_bounded(range) as f32
        } else {
            0.0
        };
        let gap_y = min_gap_y + offset;

        self.pipes.push_back(PipePair {
            x,
            gap_y,
            scored: false,
        });
    }

    pub fn check_collision(&self) -> bool {
        // 1. Ceiling collision
        if self.bird_y - BIRD_RADIUS <= 0.0 {
            return true;
        }

        // 2. Ground collision
        if self.bird_y + BIRD_RADIUS >= GROUND_Y {
            return true;
        }

        // 3. Pipe collisions (circle vs AABB with 1.5px forgiving inset)
        let bx = BIRD_X;
        let by = self.bird_y;
        let br = BIRD_RADIUS - 1.0;

        for pipe in &self.pipes {
            // Horizontal overlap check
            let px1 = pipe.x - 1.0;
            let px2 = pipe.x + PIPE_WIDTH + 1.0;

            if bx + br > px1 && bx - br < px2 {
                // Top pipe: y from 0 to gap_y
                if by - br < pipe.gap_y {
                    return true;
                }
                // Bottom pipe: y from gap_y + PIPE_GAP to GROUND_Y
                if by + br > pipe.gap_y + PIPE_GAP {
                    return true;
                }
            }
        }

        false
    }

    pub fn trigger_flap(&mut self) {
        match self.state {
            FlappyState::Ready => {
                self.state = FlappyState::Playing;
                self.bird_vy = FLAP_VELOCITY;
                self.bird_angle = -25.0;
                self.flap_anim_timer = 0.2;
                self.spawn_pipe(260.0);
                self.next_spawn_x = 260.0 + PIPE_SPACING;
            }
            FlappyState::Playing => {
                self.flap_queued = true;
            }
            FlappyState::GameOver => {
                self.reset_game();
            }
        }
    }

    pub fn reset_game(&mut self) {
        self.state = FlappyState::Ready;
        self.bird_y = 105.0;
        self.bird_vy = 0.0;
        self.bird_angle = 0.0;
        self.flap_anim_timer = 0.0;
        self.pipes.clear();
        self.next_spawn_x = 260.0;
        self.flap_queued = false;
        self.accumulator = Duration::ZERO;
        self.ready_timer = 0.0;
        self.score = 0;
    }

    pub fn step_physics(&mut self) {
        let dt = FIXED_DT_SECS;

        if self.state == FlappyState::Ready {
            self.ready_timer += dt;
            self.bird_y = 105.0 + (self.ready_timer * 4.5).sin() * 5.0;
            self.bird_angle = (self.ready_timer * 4.5).cos() * 4.0;
            self.ground_scroll = (self.ground_scroll + PIPE_SPEED * dt) % 18.0;
            return;
        }

        if self.state == FlappyState::GameOver {
            // Bird drops to ground
            if self.bird_y + BIRD_RADIUS < GROUND_Y {
                self.bird_vy = (self.bird_vy + GRAVITY * dt).min(MAX_FALL_VELOCITY);
                self.bird_y = (self.bird_y + self.bird_vy * dt).min(GROUND_Y - BIRD_RADIUS);
                self.bird_angle = (self.bird_angle + 300.0 * dt).min(75.0);
            }
            return;
        }

        // --- PLAYING STATE ---
        self.ground_scroll = (self.ground_scroll + PIPE_SPEED * dt) % 18.0;

        // 1. Process flap
        if self.flap_queued {
            self.bird_vy = FLAP_VELOCITY;
            self.bird_angle = -25.0;
            self.flap_anim_timer = 0.18;
            self.flap_queued = false;
        }

        if self.flap_anim_timer > 0.0 {
            self.flap_anim_timer = (self.flap_anim_timer - dt).max(0.0);
        }

        // 2. Gravity and vertical motion
        self.bird_vy = (self.bird_vy + GRAVITY * dt).min(MAX_FALL_VELOCITY);
        self.bird_y += self.bird_vy * dt;

        // Smooth rotation based on velocity
        if self.bird_vy > 40.0 {
            self.bird_angle = (self.bird_angle + 260.0 * dt).min(70.0);
        }

        // 3. Move pipes & spawn new pipes
        let dx = PIPE_SPEED * dt;
        for pipe in self.pipes.iter_mut() {
            pipe.x -= dx;

            // Score check: bird passed pipe center
            if !pipe.scored && pipe.x + PIPE_WIDTH < BIRD_X {
                pipe.scored = true;
                self.score += 1;
                if self.score > self.best {
                    self.best = self.score;
                }
            }
        }

        self.next_spawn_x -= dx;
        if self.next_spawn_x <= FLAPPY_WIDTH {
            self.spawn_pipe(FLAPPY_WIDTH + 10.0);
            self.next_spawn_x = FLAPPY_WIDTH + 10.0 + PIPE_SPACING;
        }

        // Cull offscreen pipes
        while let Some(front) = self.pipes.front() {
            if front.x + PIPE_WIDTH < -10.0 {
                self.pipes.pop_front();
            } else {
                break;
            }
        }

        // 4. Collision check
        if self.check_collision() {
            self.state = FlappyState::GameOver;
            self.bird_vy = 0.0;
        }
    }
}

impl Game for GameFlappy {
    fn name(&self) -> &'static str {
        "FlappyBird"
    }

    fn icon(&self) -> &'static str {
        "BIRD"
    }

    fn ignores_key_repeat(&self) -> bool {
        true
    }

    fn as_any_flappy(&self) -> Option<&GameFlappy> {
        Some(self)
    }

    fn as_any_mut_flappy(&mut self) -> Option<&mut GameFlappy> {
        Some(self)
    }

    fn update(&mut self, dt: Duration) -> Schedule {
        if self.is_paused {
            return Schedule::Idle;
        }

        let clamped_dt = dt.min(DT_CLAMP);
        self.accumulator += clamped_dt;

        let mut steps = 0;
        while self.accumulator >= FIXED_DT && steps < MAX_STEPS_PER_UPDATE {
            self.step_physics();
            self.accumulator -= FIXED_DT;
            steps += 1;
        }

        if steps >= MAX_STEPS_PER_UPDATE {
            self.accumulator = Duration::ZERO;
        }

        match self.state {
            FlappyState::Playing | FlappyState::Ready => Schedule::Animating,
            FlappyState::GameOver => {
                if self.bird_y + BIRD_RADIUS < GROUND_Y {
                    Schedule::Animating
                } else {
                    Schedule::Idle
                }
            }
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
        let f = match font {
            Some(f) => f,
            None => return,
        };

        // 1. Base board frame
        board::draw_board_frame(pixmap, rect, alpha);

        // 2. Create / reuse rounded clip mask for board bounds
        let pix_w = pixmap.width();
        let pix_h = pixmap.height();
        let board_bounds = (rect.left(), rect.top(), rect.width(), rect.height());

        let mut mask_lock = self.board_mask.lock().unwrap();
        let needs_new_mask = match *mask_lock {
            Some(ref cm) => {
                cm.pix_width != pix_w || cm.pix_height != pix_h || cm.board_rect != board_bounds
            }
            None => true,
        };

        if needs_new_mask {
            if let Some(mut mask) = tiny_skia::Mask::new(pix_w, pix_h) {
                if let Some(path) = build_rounded_rect(
                    rect.left(),
                    rect.top(),
                    rect.width(),
                    rect.height(),
                    8.0,
                ) {
                    mask.fill_path(&path, FillRule::Winding, false, Transform::identity());
                    *mask_lock = Some(CachedBoardMask {
                        pix_width: pix_w,
                        pix_height: pix_h,
                        board_rect: board_bounds,
                        mask,
                    });
                }
            }
        }

        let mask_guard = mask_lock;
        let clip_mask = mask_guard.as_ref().map(|cm| &cm.mask);

        let bx = rect.left();
        let by = rect.top();

        // 3. Sky background fill
        if let Some(sky_rect) = Rect::from_xywh(bx, by, FLAPPY_WIDTH, GROUND_Y) {
            let mut p = Paint::default();
            p.anti_alias = true;
            p.set_color_rgba8(20, 24, 34, (240.0 * alpha) as u8);
            pixmap.fill_rect(sky_rect, &p, Transform::identity(), clip_mask);

            // Subtle horizon tint
            if let Some(horizon) = Rect::from_xywh(bx, by + GROUND_Y - 45.0, FLAPPY_WIDTH, 45.0) {
                let mut hp = Paint::default();
                hp.anti_alias = true;
                hp.set_color_rgba8(32, 40, 56, (120.0 * alpha) as u8);
                pixmap.fill_rect(horizon, &hp, Transform::identity(), clip_mask);
            }
        }

        // 4. Render Pipes
        for pipe in &self.pipes {
            let px = bx + pipe.x;

            // Top pipe body
            let top_h = pipe.gap_y;
            if top_h > 0.0 {
                if let Some(tp) = Rect::from_xywh(px, by, PIPE_WIDTH, top_h) {
                    let mut p = Paint::default();
                    p.anti_alias = true;
                    p.set_color_rgba8(46, 175, 105, (245.0 * alpha) as u8);
                    pixmap.fill_rect(tp, &p, Transform::identity(), clip_mask);

                    // Highlight strip
                    if let Some(hl) = Rect::from_xywh(px + 3.0, by, 3.0, top_h) {
                        let mut hlp = Paint::default();
                        hlp.anti_alias = true;
                        hlp.set_color_rgba8(75, 215, 140, (180.0 * alpha) as u8);
                        pixmap.fill_rect(hl, &hlp, Transform::identity(), clip_mask);
                    }

                    // Top pipe rim / cap
                    let rim_x = px - (PIPE_RIM_WIDTH - PIPE_WIDTH) / 2.0;
                    let rim_y = by + (top_h - PIPE_RIM_HEIGHT).max(0.0);
                    if let Some(rp) = build_rounded_rect(rim_x, rim_y, PIPE_RIM_WIDTH, PIPE_RIM_HEIGHT, 3.0) {
                        let mut p = Paint::default();
                        p.anti_alias = true;
                        p.set_color_rgba8(40, 160, 95, (250.0 * alpha) as u8);
                        pixmap.fill_path(&rp, &p, FillRule::Winding, Transform::identity(), clip_mask);

                        let mut sp = Paint::default();
                        sp.anti_alias = true;
                        sp.set_color_rgba8(20, 80, 48, (200.0 * alpha) as u8);
                        let mut s = Stroke::default();
                        s.width = 1.0;
                        pixmap.stroke_path(&rp, &sp, &s, Transform::identity(), clip_mask);
                    }
                }
            }

            // Bottom pipe body
            let bot_y = pipe.gap_y + PIPE_GAP;
            let bot_h = (GROUND_Y - bot_y).max(0.0);
            if bot_h > 0.0 {
                if let Some(bp) = Rect::from_xywh(px, by + bot_y, PIPE_WIDTH, bot_h) {
                    let mut p = Paint::default();
                    p.anti_alias = true;
                    p.set_color_rgba8(46, 175, 105, (245.0 * alpha) as u8);
                    pixmap.fill_rect(bp, &p, Transform::identity(), clip_mask);

                    // Highlight strip
                    if let Some(hl) = Rect::from_xywh(px + 3.0, by + bot_y, 3.0, bot_h) {
                        let mut hlp = Paint::default();
                        hlp.anti_alias = true;
                        hlp.set_color_rgba8(75, 215, 140, (180.0 * alpha) as u8);
                        pixmap.fill_rect(hl, &hlp, Transform::identity(), clip_mask);
                    }

                    // Bottom pipe rim / cap
                    let rim_x = px - (PIPE_RIM_WIDTH - PIPE_WIDTH) / 2.0;
                    let rim_y = by + bot_y;
                    if let Some(rp) = build_rounded_rect(rim_x, rim_y, PIPE_RIM_WIDTH, PIPE_RIM_HEIGHT, 3.0) {
                        let mut p = Paint::default();
                        p.anti_alias = true;
                        p.set_color_rgba8(40, 160, 95, (250.0 * alpha) as u8);
                        pixmap.fill_path(&rp, &p, FillRule::Winding, Transform::identity(), clip_mask);

                        let mut sp = Paint::default();
                        sp.anti_alias = true;
                        sp.set_color_rgba8(20, 80, 48, (200.0 * alpha) as u8);
                        let mut s = Stroke::default();
                        s.width = 1.0;
                        pixmap.stroke_path(&rp, &sp, &s, Transform::identity(), clip_mask);
                    }
                }
            }
        }

        // 5. Render Ground & Grass surface
        let gy = by + GROUND_Y;
        if let Some(g_rect) = Rect::from_xywh(bx, gy, FLAPPY_WIDTH, GROUND_HEIGHT) {
            let mut p = Paint::default();
            p.anti_alias = true;
            p.set_color_rgba8(35, 30, 26, (250.0 * alpha) as u8);
            pixmap.fill_rect(g_rect, &p, Transform::identity(), clip_mask);

            // Grass top strip
            if let Some(grass) = Rect::from_xywh(bx, gy, FLAPPY_WIDTH, 4.0) {
                let mut gp = Paint::default();
                gp.anti_alias = true;
                gp.set_color_rgba8(76, 175, 80, (250.0 * alpha) as u8);
                pixmap.fill_rect(grass, &gp, Transform::identity(), clip_mask);
            }

            // Repeating decorative dirt blocks
            let block_w = 14.0;
            let offset_x = -self.ground_scroll;
            let mut cur_x = bx + offset_x;
            while cur_x < bx + FLAPPY_WIDTH + block_w {
                if let Some(dot) = Rect::from_xywh(cur_x, gy + 10.0, 6.0, 3.0) {
                    let mut dp = Paint::default();
                    dp.anti_alias = true;
                    dp.set_color_rgba8(55, 48, 42, (160.0 * alpha) as u8);
                    pixmap.fill_rect(dot, &dp, Transform::identity(), clip_mask);
                }
                cur_x += block_w;
            }
        }

        // 6. Render Bird (Procedural Vector Geometry with Rotation)
        let bird_cx = bx + BIRD_X;
        let bird_cy = by + self.bird_y;

        let rad = self.bird_angle.to_radians();
        let cos_a = rad.cos();
        let sin_a = rad.sin();
        let bird_xf = Transform::from_row(
            cos_a,
            sin_a,
            -sin_a,
            cos_a,
            bird_cx * (1.0 - cos_a) + bird_cy * sin_a,
            bird_cy * (1.0 - cos_a) - bird_cx * sin_a,
        );

        // Bird body (warm vibrant amber/yellow)
        let r = BIRD_RADIUS;
        let mut pb = PathBuilder::new();
        let c = 0.55228475 * r;
        pb.move_to(bird_cx, bird_cy - r);
        pb.cubic_to(bird_cx + c, bird_cy - r, bird_cx + r + 1.5, bird_cy - c, bird_cx + r + 1.5, bird_cy);
        pb.cubic_to(bird_cx + r + 1.5, bird_cy + c, bird_cx + c, bird_cy + r, bird_cx, bird_cy + r);
        pb.cubic_to(bird_cx - c - 1.0, bird_cy + r, bird_cx - r - 1.0, bird_cy + c, bird_cx - r - 1.0, bird_cy);
        pb.cubic_to(bird_cx - r - 1.0, bird_cy - c, bird_cx - c - 1.0, bird_cy - r, bird_cx, bird_cy - r);
        pb.close();
        if let Some(path) = pb.finish() {
            let mut p = Paint::default();
            p.anti_alias = true;
            p.set_color_rgba8(245, 185, 45, (250.0 * alpha) as u8);
            pixmap.fill_path(&path, &p, FillRule::Winding, bird_xf, clip_mask);

            let mut sp = Paint::default();
            sp.anti_alias = true;
            sp.set_color_rgba8(30, 20, 10, (220.0 * alpha) as u8);
            let mut s = Stroke::default();
            s.width = 1.2;
            pixmap.stroke_path(&path, &sp, &s, bird_xf, clip_mask);
        }

        // Bird eye
        let eye_x = bird_cx + 2.5;
        let eye_y = bird_cy - 2.5;
        let eye_r = 2.5;
        let mut epb = PathBuilder::new();
        let ec = 0.55228475 * eye_r;
        epb.move_to(eye_x, eye_y - eye_r);
        epb.cubic_to(eye_x + ec, eye_y - eye_r, eye_x + eye_r, eye_y - ec, eye_x + eye_r, eye_y);
        epb.cubic_to(eye_x + eye_r, eye_y + ec, eye_x + ec, eye_y + eye_r, eye_x, eye_y + eye_r);
        epb.cubic_to(eye_x - ec, eye_y + eye_r, eye_x - eye_r, eye_y + ec, eye_x - eye_r, eye_y);
        epb.cubic_to(eye_x - eye_r, eye_y - ec, eye_x - ec, eye_y - eye_r, eye_x, eye_y - eye_r);
        epb.close();
        if let Some(ep) = epb.finish() {
            let mut p = Paint::default();
            p.anti_alias = true;
            p.set_color_rgba8(255, 255, 255, (255.0 * alpha) as u8);
            pixmap.fill_path(&ep, &p, FillRule::Winding, bird_xf, clip_mask);

            // Pupil
            if let Some(pupil) = Rect::from_xywh(eye_x + 0.5, eye_y - 1.0, 1.6, 1.8) {
                let mut pup_p = Paint::default();
                pup_p.anti_alias = true;
                pup_p.set_color_rgba8(20, 20, 25, (255.0 * alpha) as u8);
                pixmap.fill_rect(pupil, &pup_p, bird_xf, clip_mask);
            }
        }

        // Bird beak (orange triangle pointing right)
        let mut bpb = PathBuilder::new();
        bpb.move_to(bird_cx + r + 0.5, bird_cy - 1.5);
        bpb.line_to(bird_cx + r + 5.5, bird_cy + 0.5);
        bpb.line_to(bird_cx + r + 0.5, bird_cy + 2.5);
        bpb.close();
        if let Some(beak) = bpb.finish() {
            let mut p = Paint::default();
            p.anti_alias = true;
            p.set_color_rgba8(235, 90, 40, (250.0 * alpha) as u8);
            pixmap.fill_path(&beak, &p, FillRule::Winding, bird_xf, clip_mask);
        }

        // Bird wing (animated flap)
        let wing_y_offset = if self.flap_anim_timer > 0.08 { -2.5 } else { 1.5 };
        let mut wpb = PathBuilder::new();
        wpb.move_to(bird_cx - 5.0, bird_cy + wing_y_offset);
        wpb.line_to(bird_cx + 0.5, bird_cy + wing_y_offset - 1.5);
        wpb.line_to(bird_cx - 1.5, bird_cy + wing_y_offset + 4.0);
        wpb.close();
        if let Some(wing) = wpb.finish() {
            let mut wp = Paint::default();
            wp.anti_alias = true;
            wp.set_color_rgba8(255, 240, 175, (240.0 * alpha) as u8);
            pixmap.fill_path(&wing, &wp, FillRule::Winding, bird_xf, clip_mask);
        }

        // 7. Prominent Score Display (Top Center)
        if self.state == FlappyState::Playing {
            let score_str = self.score.to_string();
            let score_w = f.measure_text(&score_str, 18.0, true);
            let sx = bx + (FLAPPY_WIDTH - score_w) / 2.0;
            let sy = by + 34.0;

            // Shadow
            f.draw_text(pixmap, &score_str, sx + 1.0, sy + 1.0, 18.0, Color::from_rgba8(10, 15, 20, (180.0 * alpha) as u8), true);
            // Core
            f.draw_text(pixmap, &score_str, sx, sy, 18.0, Color::from_rgba8(250, 250, 255, (250.0 * alpha) as u8), true);
        }

        // 8. Ready State Overlay Banner
        if self.state == FlappyState::Ready {
            let title = "FLAPPY BIRD";
            let tw = f.measure_text(title, 13.0, true);
            f.draw_text(
                pixmap,
                title,
                bx + (FLAPPY_WIDTH - tw) / 2.0,
                by + 48.0,
                13.0,
                Color::from_rgba8(245, 195, 65, (245.0 * alpha) as u8),
                true,
            );

            let hint = "[ Tap or Press Space to Flap ]";
            let hw = f.measure_text(hint, 9.5, true);
            f.draw_text(
                pixmap,
                hint,
                bx + (FLAPPY_WIDTH - hw) / 2.0,
                by + 72.0,
                9.5,
                Color::from_rgba8(190, 210, 235, (220.0 * alpha) as u8),
                true,
            );
        }

        // 9. Game Over Overlay Banner
        if self.state == FlappyState::GameOver {
            // Semi-transparent backdrop
            if let Some(over_rect) = Rect::from_xywh(bx, by, FLAPPY_WIDTH, FLAPPY_HEIGHT) {
                let mut op = Paint::default();
                op.anti_alias = true;
                op.set_color_rgba8(12, 14, 20, (190.0 * alpha) as u8);
                pixmap.fill_rect(over_rect, &op, Transform::identity(), clip_mask);
            }

            let over_title = "GAME OVER";
            let ow = f.measure_text(over_title, 14.0, true);
            f.draw_text(
                pixmap,
                over_title,
                bx + (FLAPPY_WIDTH - ow) / 2.0,
                by + 75.0,
                14.0,
                Color::from_rgba8(245, 90, 80, (250.0 * alpha) as u8),
                true,
            );

            let score_text = format!("Score: {}", self.score);
            let sw = f.measure_text(&score_text, 11.0, true);
            f.draw_text(
                pixmap,
                &score_text,
                bx + (FLAPPY_WIDTH - sw) / 2.0,
                by + 105.0,
                11.0,
                Color::from_rgba8(240, 245, 255, (240.0 * alpha) as u8),
                true,
            );

            let best_text = format!("Best: {}", self.best);
            let bw = f.measure_text(&best_text, 10.0, true);
            f.draw_text(
                pixmap,
                &best_text,
                bx + (FLAPPY_WIDTH - bw) / 2.0,
                by + 128.0,
                10.0,
                Color::from_rgba8(245, 195, 65, (230.0 * alpha) as u8),
                true,
            );

            let retry_text = "[ Space or Tap to Retry ]";
            let rw = f.measure_text(retry_text, 9.5, true);
            f.draw_text(
                pixmap,
                retry_text,
                bx + (FLAPPY_WIDTH - rw) / 2.0,
                by + 168.0,
                9.5,
                Color::from_rgba8(160, 185, 215, (220.0 * alpha) as u8),
                true,
            );
        }
    }

    fn on_key(&mut self, event: &KeyEvent, _modifiers: &Modifiers) -> bool {
        if self.is_paused {
            return false;
        }

        match event.keysym {
            Keysym::space | Keysym::Up | Keysym::w | Keysym::W | Keysym::Return => {
                self.trigger_flap();
                true
            }
            Keysym::r | Keysym::R => {
                self.reset_game();
                true
            }
            _ => false,
        }
    }

    fn on_pointer(&mut self, action: PointerAction, pos: (f32, f32), rect: &Rect) -> bool {
        if self.is_paused {
            return false;
        }

        let (x, y) = pos;
        if rect_contains(rect, x, y) && action == PointerAction::Down {
            self.trigger_flap();
            return true;
        }

        false
    }

    fn pause(&mut self) {
        self.is_paused = true;
    }

    fn resume(&mut self) {
        self.is_paused = false;
    }

    fn score(&self) -> u32 {
        self.score
    }

    fn best(&self) -> u32 {
        self.best
    }

    fn restart(&mut self) {
        self.reset_game();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_flappy_flap_and_gravity() {
        let mut game = GameFlappy::new(None);
        assert_eq!(game.state, FlappyState::Ready);

        // First flap starts game
        game.trigger_flap();
        assert_eq!(game.state, FlappyState::Playing);
        assert_eq!(game.bird_vy, FLAP_VELOCITY);

        // After physics step, velocity increases under gravity
        let initial_vy = game.bird_vy;
        game.step_physics();
        assert!(game.bird_vy > initial_vy, "Bird vy should increase under gravity");
    }

    #[test]
    fn test_flappy_pipe_generation_and_spacing() {
        let mut game = GameFlappy::with_seed(None, 42);
        game.trigger_flap();
        assert_eq!(game.pipes.len(), 1);

        let p1 = &game.pipes[0];
        assert!(p1.gap_y >= 24.0);
        assert!(p1.gap_y + PIPE_GAP <= GROUND_Y);
    }

    #[test]
    fn test_flappy_ground_collision() {
        let mut game = GameFlappy::new(None);
        game.trigger_flap();

        // Put bird on the ground
        game.bird_y = GROUND_Y + 5.0;
        assert!(game.check_collision());
    }

    #[test]
    fn test_flappy_ceiling_collision() {
        let mut game = GameFlappy::new(None);
        game.trigger_flap();

        game.bird_y = -2.0;
        assert!(game.check_collision());
    }

    #[test]
    fn test_flappy_pipe_collision_and_clearance() {
        let mut game = GameFlappy::new(None);
        game.trigger_flap();
        game.pipes.clear();

        // Add a pipe right at BIRD_X with gap from 80..152
        game.pipes.push_back(PipePair {
            x: BIRD_X,
            gap_y: 80.0,
            scored: false,
        });

        // Bird in gap center (116.0): safe!
        game.bird_y = 116.0;
        assert!(!game.check_collision());

        // Bird too high (hits top pipe)
        game.bird_y = 60.0;
        assert!(game.check_collision());

        // Bird too low (hits bottom pipe)
        game.bird_y = 165.0;
        assert!(game.check_collision());
    }

    #[test]
    fn test_flappy_scoring() {
        let mut game = GameFlappy::new(None);
        game.trigger_flap();
        game.pipes.clear();

        // Pipe just to the right of the bird
        game.pipes.push_back(PipePair {
            x: BIRD_X + 1.0,
            gap_y: 80.0,
            scored: false,
        });

        game.bird_y = 110.0;
        assert_eq!(game.score, 0);

        // Advance world so pipe passes bird
        let steps_to_pass = ((PIPE_WIDTH + 15.0) / (PIPE_SPEED * FIXED_DT_SECS)) as usize + 10;
        for _ in 0..steps_to_pass {
            game.bird_y = 110.0; // maintain safe altitude in gap center
            game.bird_vy = 0.0;
            game.step_physics();
        }

        assert_eq!(game.score, 1);
        assert_eq!(game.best, 1);
    }

    #[test]
    fn test_flappy_key_and_pointer_inputs() {
        let mut game = GameFlappy::new(None);
        let dummy_mods = Modifiers::default();

        let space_key = KeyEvent {
            time: 0,
            raw_code: 0,
            keysym: Keysym::space,
            utf8: None,
        };

        // Key flap transitions Ready to Playing
        assert!(game.on_key(&space_key, &dummy_mods));
        assert_eq!(game.state, FlappyState::Playing);

        // Pointer click flaps
        let rect = Rect::from_xywh(50.0, 50.0, 246.0, 246.0).unwrap();
        assert!(game.on_pointer(PointerAction::Down, (100.0, 100.0), &rect));
        assert!(game.flap_queued);
    }
}
