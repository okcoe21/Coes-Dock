use std::f32::consts::PI;
use std::time::{Duration, Instant};
use tiny_skia::{Color, FillRule, Paint, PathBuilder, PixmapMut, Rect, Stroke, Transform};

use smithay_client_toolkit::seat::keyboard::{KeyEvent, Keysym, Modifiers};

use crate::theme::NeobrutalistPalette;
use crate::widgets::draw::{build_rounded_rect, rect_contains, FontEngine};
use super::board::{
    compute_retry_button_rect, draw_board_frame, Rng64,
};
use super::{Game, PointerAction, Schedule};

const FLIP_DURATION: Duration = Duration::from_millis(150);
const MISMATCH_HOLD: Duration = Duration::from_millis(600);
const CARD_SIZE: f32 = 50.0;
const CARD_STEP: f32 = 59.0;
const GRID_MARGIN: f32 = 9.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardState {
    FaceDown,
    FlippingUp(Instant),
    FaceUp,
    FlippingDown(Instant),
    Matched,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Symbol {
    Circle,
    Triangle,
    Square,
    Star,
    Diamond,
    Cross,
    Hexagon,
    Ring,
}

impl Symbol {
    pub const ALL: [Symbol; 8] = [
        Symbol::Circle,
        Symbol::Triangle,
        Symbol::Square,
        Symbol::Star,
        Symbol::Diamond,
        Symbol::Cross,
        Symbol::Hexagon,
        Symbol::Ring,
    ];

    pub fn color(&self, palette: &NeobrutalistPalette) -> (u8, u8, u8) {
        match self {
            Symbol::Circle => (255, 95, 85),      // Coral Red
            Symbol::Triangle => (250, 190, 40),   // Warm Amber
            Symbol::Square => (75, 175, 255),     // Sky Blue
            Symbol::Star => (255, 215, 60),       // Bright Gold
            Symbol::Diamond => (180, 110, 255),   // Purple
            Symbol::Cross => (50, 215, 150),      // Mint Green
            Symbol::Hexagon => (255, 130, 200),   // Rose Pink
            Symbol::Ring => {
                let r = (palette.accent_primary.red() * 255.0) as u8;
                let g = (palette.accent_primary.green() * 255.0) as u8;
                let b = (palette.accent_primary.blue() * 255.0) as u8;
                (r, g, b)
            }
        }
    }
}

pub struct GameMemory {
    pub cards: [CardState; 16],
    pub symbols: [Symbol; 16],
    pub first_flip: Option<usize>,
    pub second_flip: Option<usize>,
    pub mismatch_until: Option<Instant>,
    pub moves: u32,
    pub best_moves: Option<u32>,
    pub matches_found: usize,
    pub cursor: (usize, usize), // (col, row) in 0..4
    pub timer_started: bool,
    pub timer_start: Option<Instant>,
    pub accumulated_time: Duration,
    pub is_paused: bool,
    pub pause_start: Option<Instant>,
    pub has_won: bool,
    pub rng: Rng64,
}

impl GameMemory {
    pub fn new(best_moves: Option<u32>) -> Self {
        let mut rng = Rng64::from_entropy();
        let symbols = Self::generate_shuffled_symbols(&mut rng);
        Self {
            cards: [CardState::FaceDown; 16],
            symbols,
            first_flip: None,
            second_flip: None,
            mismatch_until: None,
            moves: 0,
            best_moves,
            matches_found: 0,
            cursor: (0, 0),
            timer_started: false,
            timer_start: None,
            accumulated_time: Duration::ZERO,
            is_paused: false,
            pause_start: None,
            has_won: false,
            rng,
        }
    }

    pub fn with_seed(best_moves: Option<u32>, seed: u64) -> Self {
        let mut rng = Rng64::new_seeded(seed);
        let symbols = Self::generate_shuffled_symbols(&mut rng);
        Self {
            cards: [CardState::FaceDown; 16],
            symbols,
            first_flip: None,
            second_flip: None,
            mismatch_until: None,
            moves: 0,
            best_moves,
            matches_found: 0,
            cursor: (0, 0),
            timer_started: false,
            timer_start: None,
            accumulated_time: Duration::ZERO,
            is_paused: false,
            pause_start: None,
            has_won: false,
            rng,
        }
    }

    pub fn generate_shuffled_symbols(rng: &mut Rng64) -> [Symbol; 16] {
        let mut arr = [Symbol::Circle; 16];
        for i in 0..8 {
            arr[i * 2] = Symbol::ALL[i];
            arr[i * 2 + 1] = Symbol::ALL[i];
        }
        rng.shuffle(&mut arr);
        arr
    }

    pub fn elapsed_time(&self) -> Duration {
        if !self.timer_started {
            return Duration::ZERO;
        }
        let current_run = if self.has_won || self.is_paused {
            Duration::ZERO
        } else if let Some(start) = self.timer_start {
            start.elapsed()
        } else {
            Duration::ZERO
        };
        self.accumulated_time + current_run
    }

    pub fn is_input_locked(&self) -> bool {
        if self.mismatch_until.is_some() {
            return true;
        }
        for state in &self.cards {
            if matches!(state, CardState::FlippingUp(_) | CardState::FlippingDown(_)) {
                return true;
            }
        }
        false
    }

    pub fn card_rect(&self, board_rect: &Rect, col: usize, row: usize) -> Rect {
        let x = board_rect.left() + GRID_MARGIN + col as f32 * CARD_STEP;
        let y = board_rect.top() + GRID_MARGIN + row as f32 * CARD_STEP;
        Rect::from_xywh(x, y, CARD_SIZE, CARD_SIZE).unwrap()
    }

    pub fn flip_card(&mut self, idx: usize) -> bool {
        if self.is_paused || self.has_won || self.is_input_locked() {
            return false;
        }
        if idx >= 16 || self.cards[idx] != CardState::FaceDown {
            return false;
        }

        // Start timer on the first card flip
        if !self.timer_started {
            self.timer_started = true;
            self.timer_start = Some(Instant::now());
        }

        let now = Instant::now();
        self.cards[idx] = CardState::FlippingUp(now);

        if self.first_flip.is_none() {
            self.first_flip = Some(idx);
        } else if self.second_flip.is_none() {
            self.second_flip = Some(idx);
            self.moves += 1;
        }

        true
    }
    pub fn is_animating(&self) -> bool {
        self.cards.iter().any(|c| matches!(c, CardState::FlippingUp(_) | CardState::FlippingDown(_)))
            || self.mismatch_until.is_some()
    }

    pub fn elapsed_secs(&self) -> u64 {
        self.elapsed_time().as_secs().min(5999)
    }
}

impl Game for GameMemory {
    fn name(&self) -> &'static str {
        "Memory"
    }

    fn icon(&self) -> &'static str {
        "memory"
    }

    fn update(&mut self, _dt: Duration) -> Schedule {
        if self.is_paused {
            return Schedule::Idle;
        }

        let now = Instant::now();
        let mut any_animating = false;

        // 1. Advance card flip animations
        for i in 0..16 {
            match self.cards[i] {
                CardState::FlippingUp(start) => {
                    let elapsed = now.saturating_duration_since(start);
                    if elapsed >= FLIP_DURATION {
                        self.cards[i] = CardState::FaceUp;
                    } else {
                        any_animating = true;
                    }
                }
                CardState::FlippingDown(start) => {
                    let elapsed = now.saturating_duration_since(start);
                    if elapsed >= FLIP_DURATION {
                        self.cards[i] = CardState::FaceDown;
                    } else {
                        any_animating = true;
                    }
                }
                _ => {}
            }
        }

        // 2. Check if two cards have just finished flipping face up
        if let (Some(idx1), Some(idx2)) = (self.first_flip, self.second_flip) {
            if self.cards[idx1] == CardState::FaceUp && self.cards[idx2] == CardState::FaceUp {
                if self.symbols[idx1] == self.symbols[idx2] {
                    // Match!
                    self.cards[idx1] = CardState::Matched;
                    self.cards[idx2] = CardState::Matched;
                    self.first_flip = None;
                    self.second_flip = None;
                    self.matches_found += 1;
                    if self.matches_found == 8 {
                        self.has_won = true;
                        self.accumulated_time = self.elapsed_time();
                        self.timer_start = None;
                        if self.best_moves.map_or(true, |b| self.moves < b) {
                            self.best_moves = Some(self.moves);
                        }
                    }
                } else if self.mismatch_until.is_none() {
                    // Start mismatch delay
                    self.mismatch_until = Some(now + MISMATCH_HOLD);
                }
            }
        }

        // 3. Resolve mismatch delay
        if let Some(until) = self.mismatch_until {
            if now >= until {
                // Flip both back down
                if let (Some(idx1), Some(idx2)) = (self.first_flip, self.second_flip) {
                    self.cards[idx1] = CardState::FlippingDown(now);
                    self.cards[idx2] = CardState::FlippingDown(now);
                    self.first_flip = None;
                    self.second_flip = None;
                }
                self.mismatch_until = None;
                any_animating = true;
            }
        }

        // Check win condition
        if self.matches_found >= 8 && !self.has_won {
            self.has_won = true;
            self.accumulated_time = self.elapsed_time();
            self.timer_start = None;
            if self.best_moves.map_or(true, |b| self.moves < b) {
                self.best_moves = Some(self.moves);
            }
        }

        // 4. Compute soonest schedule
        if any_animating {
            return Schedule::Animating;
        }

        if self.has_won {
            return Schedule::Idle;
        }

        // Determine wake deadline: soonest of mismatch delay and next whole elapsed second
        let mut soonest_wake: Option<Duration> = None;

        if let Some(until) = self.mismatch_until {
            let rem = until.saturating_duration_since(now).max(Duration::from_millis(1));
            soonest_wake = Some(rem);
        }

        if self.timer_started {
            // Align wake to the next whole elapsed second boundary
            let elapsed = self.elapsed_time();
            let sub_nanos = elapsed.subsec_nanos();
            let rem_to_sec = Duration::from_nanos((1_000_000_000 - sub_nanos as u64).max(1));
            soonest_wake = match soonest_wake {
                Some(prev) => Some(prev.min(rem_to_sec)),
                None => Some(rem_to_sec),
            };
        }

        match soonest_wake {
            Some(d) => Schedule::WakeAfter(d.max(Duration::from_millis(1))),
            None => Schedule::Idle,
        }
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
        // 1. Board background frame
        draw_board_frame(pixmap, rect, alpha);

        let now = Instant::now();

        // 2. Render 4x4 cards
        for row in 0..4 {
            for col in 0..4 {
                let idx = row * 4 + col;
                let c_rect = self.card_rect(rect, col, row);
                let state = self.cards[idx];
                let is_cursor = has_focus && self.cursor == (col, row);

                // Compute flip scale and visual state
                let (scale_x, is_front) = match state {
                    CardState::FaceDown => (1.0, false),
                    CardState::FaceUp | CardState::Matched => (1.0, true),
                    CardState::FlippingUp(start) => {
                        let t = (now.saturating_duration_since(start).as_secs_f32() / FLIP_DURATION.as_secs_f32()).clamp(0.0, 1.0);
                        let s = (t * PI).cos().abs().max(0.05);
                        (s, t >= 0.5)
                    }
                    CardState::FlippingDown(start) => {
                        let t = (now.saturating_duration_since(start).as_secs_f32() / FLIP_DURATION.as_secs_f32()).clamp(0.0, 1.0);
                        let s = (t * PI).cos().abs().max(0.05);
                        (s, t < 0.5)
                    }
                };

                let card_cx = c_rect.left() + c_rect.width() / 2.0;
                let card_cy = c_rect.top() + c_rect.height() / 2.0;
                let draw_w = (c_rect.width() * scale_x).max(2.0);
                let draw_x = card_cx - draw_w / 2.0;

                if let Some(cp) = build_rounded_rect(draw_x, c_rect.top(), draw_w, c_rect.height(), 4.0) {
                    let mut p = Paint::default();
                    p.anti_alias = true;

                    if state == CardState::Matched {
                        // Matched card: dim subtle background
                        p.set_color_rgba8(30, 36, 48, (160.0 * alpha) as u8);
                    } else if is_front {
                        // Face up: bright clean card face
                        p.set_color_rgba8(42, 50, 68, (240.0 * alpha) as u8);
                    } else {
                        // Face down: dark textured card back
                        p.set_color_rgba8(28, 34, 46, (230.0 * alpha) as u8);
                    }
                    pixmap.fill_path(&cp, &p, FillRule::Winding, Transform::identity(), None);

                    // Card border
                    let mut stroke = Stroke::default();
                    stroke.width = if is_cursor { 2.0 } else { 1.0 };
                    let mut sp = Paint::default();
                    sp.anti_alias = true;

                    if is_cursor {
                        let ar = (palette.accent_primary.red() * 255.0) as u8;
                        let ag = (palette.accent_primary.green() * 255.0) as u8;
                        let ab = (palette.accent_primary.blue() * 255.0) as u8;
                        sp.set_color_rgba8(ar, ag, ab, (240.0 * alpha) as u8);
                    } else if state == CardState::Matched {
                        sp.set_color_rgba8(255, 255, 255, (20.0 * alpha) as u8);
                    } else {
                        sp.set_color_rgba8(255, 255, 255, (35.0 * alpha) as u8);
                    }
                    pixmap.stroke_path(&cp, &sp, &stroke, Transform::identity(), None);

                    // Draw symbol if front is showing
                    if is_front && scale_x > 0.15 {
                        let symbol = self.symbols[idx];
                        let (sr, sg, sb) = symbol.color(palette);
                        let sym_alpha = if state == CardState::Matched {
                            (120.0 * alpha) as u8
                        } else {
                            (245.0 * alpha) as u8
                        };

                        let sym_size = (15.0 * scale_x).max(2.0);
                        self.render_symbol(pixmap, symbol, card_cx, card_cy, sym_size, sr, sg, sb, sym_alpha);
                    } else if !is_front && scale_x > 0.3 {
                        // Draw decorative diamond on card back
                        let mut pb = PathBuilder::new();
                        let d = 8.0 * scale_x;
                        pb.move_to(card_cx, card_cy - d);
                        pb.line_to(card_cx + d, card_cy);
                        pb.line_to(card_cx, card_cy + d);
                        pb.line_to(card_cx - d, card_cy);
                        pb.close();
                        if let Some(dp) = pb.finish() {
                            let mut p = Paint::default();
                            p.anti_alias = true;
                            p.set_color_rgba8(255, 255, 255, (25.0 * alpha) as u8);
                            pixmap.fill_path(&dp, &p, FillRule::Winding, Transform::identity(), None);
                        }
                    }
                }
            }
        }

        // 3. Render Overlays (Win overlay)
        let f = match font {
            Some(engine) => engine,
            None => return,
        };

        let board_cx = rect.left() + rect.width() / 2.0;
        let board_cy = rect.top() + rect.height() / 2.0;

        if self.has_won {
            if let Some(op) = build_rounded_rect(rect.left() + 14.0, board_cy - 48.0, rect.width() - 28.0, 96.0, 6.0) {
                let mut p = Paint::default();
                p.anti_alias = true;
                p.set_color_rgba8(16, 20, 28, (235.0 * alpha) as u8);
                pixmap.fill_path(&op, &p, FillRule::Winding, Transform::identity(), None);

                let mut stroke = Stroke::default();
                stroke.width = 1.0;
                let mut sp = Paint::default();
                sp.anti_alias = true;
                sp.set_color_rgba8(110, 230, 140, (180.0 * alpha) as u8);
                pixmap.stroke_path(&op, &sp, &stroke, Transform::identity(), None);
            }

            let title = "ALL MATCHED!";
            let tw = f.measure_text(title, 13.5, true);
            f.draw_text(pixmap, title, board_cx - tw / 2.0, board_cy - 24.0, 13.5, Color::from_rgba8(110, 230, 140, (250.0 * alpha) as u8), true);

            let elapsed = self.elapsed_time();
            let total_secs = elapsed.as_secs().min(5999);
            let mins = (total_secs / 60).min(99);
            let secs = total_secs % 60;
            let time_str = format!("{:02}:{:02}", mins, secs);

            let stats_text = format!("Moves: {}   Time: {}", self.moves, time_str);
            let sw = f.measure_text(&stats_text, 10.0, false);
            f.draw_text(pixmap, &stats_text, board_cx - sw / 2.0, board_cy - 6.0, 10.0, Color::from_rgba8(220, 235, 255, (230.0 * alpha) as u8), false);

            let retry_r = compute_retry_button_rect(rect);
            if let Some(rp) = build_rounded_rect(retry_r.left(), retry_r.top(), retry_r.width(), retry_r.height(), 4.0) {
                let mut p = Paint::default();
                p.anti_alias = true;
                let ar = (palette.accent_primary.red() * 255.0) as u8;
                let ag = (palette.accent_primary.green() * 255.0) as u8;
                let ab = (palette.accent_primary.blue() * 255.0) as u8;
                p.set_color_rgba8(ar, ag, ab, (40.0 * alpha) as u8);
                pixmap.fill_path(&rp, &p, FillRule::Winding, Transform::identity(), None);

                let mut stroke = Stroke::default();
                stroke.width = 1.0;
                let mut sp = Paint::default();
                sp.anti_alias = true;
                sp.set_color_rgba8(ar, ag, ab, (180.0 * alpha) as u8);
                pixmap.stroke_path(&rp, &sp, &stroke, Transform::identity(), None);
            }
            let btn_label = "[PLAY AGAIN]";
            let bw = f.measure_text(btn_label, 9.5, true);
            f.draw_text(pixmap, btn_label, retry_r.left() + (retry_r.width() - bw) / 2.0, retry_r.top() + 17.0, 9.5, Color::from_rgba8(255, 255, 255, (240.0 * alpha) as u8), true);
        }
    }

    fn on_key(&mut self, event: &KeyEvent, _modifiers: &Modifiers) -> bool {
        match event.keysym {
            Keysym::Left | Keysym::a | Keysym::A => {
                self.cursor.0 = self.cursor.0.saturating_sub(1);
                true
            }
            Keysym::Right | Keysym::d | Keysym::D => {
                self.cursor.0 = (self.cursor.0 + 1).min(3);
                true
            }
            Keysym::Up | Keysym::w | Keysym::W => {
                self.cursor.1 = self.cursor.1.saturating_sub(1);
                true
            }
            Keysym::Down | Keysym::s | Keysym::S => {
                self.cursor.1 = (self.cursor.1 + 1).min(3);
                true
            }
            Keysym::Return | Keysym::KP_Enter | Keysym::space => {
                let idx = self.cursor.1 * 4 + self.cursor.0;
                self.flip_card(idx)
            }
            Keysym::r | Keysym::R => {
                self.restart();
                true
            }
            _ => false,
        }
    }

    fn on_pointer(&mut self, action: PointerAction, pos: (f32, f32), rect: &Rect) -> bool {
        if self.has_won {
            let retry_r = compute_retry_button_rect(rect);
            if action == PointerAction::Up && rect_contains(&retry_r, pos.0, pos.1) {
                self.restart();
                return true;
            }
        }

        if action == PointerAction::Up {
            if !rect_contains(rect, pos.0, pos.1) {
                return false;
            }
            for row in 0..4 {
                for col in 0..4 {
                    let c_rect = self.card_rect(rect, col, row);
                    if rect_contains(&c_rect, pos.0, pos.1) {
                        self.cursor = (col, row);
                        return self.flip_card(row * 4 + col);
                    }
                }
            }
        }
        false
    }

    fn pause(&mut self) {
        if !self.is_paused {
            self.is_paused = true;
            self.pause_start = Some(Instant::now());
            if let Some(start) = self.timer_start {
                self.accumulated_time += start.elapsed();
                self.timer_start = None;
            }
        }
    }

    fn resume(&mut self) {
        if self.is_paused {
            self.is_paused = false;
            self.pause_start = None;
            if self.timer_started && !self.has_won {
                self.timer_start = Some(Instant::now());
            }
        }
    }

    fn score(&self) -> u32 {
        self.moves
    }

    fn best(&self) -> u32 {
        self.best_moves.unwrap_or(0)
    }

    fn restart(&mut self) {
        self.cards = [CardState::FaceDown; 16];
        self.symbols = Self::generate_shuffled_symbols(&mut self.rng);
        self.first_flip = None;
        self.second_flip = None;
        self.mismatch_until = None;
        self.moves = 0;
        self.matches_found = 0;
        self.cursor = (0, 0);
        self.timer_started = false;
        self.timer_start = None;
        self.accumulated_time = Duration::ZERO;
        self.is_paused = false;
        self.pause_start = None;
        self.has_won = false;
    }

    fn as_any_memory(&self) -> Option<&GameMemory> {
        Some(self)
    }

    fn as_any_mut_memory(&mut self) -> Option<&mut GameMemory> {
        Some(self)
    }
}

impl GameMemory {
    fn render_symbol(
        &self,
        pixmap: &mut PixmapMut,
        symbol: Symbol,
        cx: f32,
        cy: f32,
        r: f32,
        cr: u8,
        cg: u8,
        cb: u8,
        alpha: u8,
    ) {
        let mut pb = PathBuilder::new();
        let mut is_stroke_only = false;

        match symbol {
            Symbol::Circle => {
                pb.push_circle(cx, cy, r);
            }
            Symbol::Triangle => {
                let h = r * 1.15;
                pb.move_to(cx, cy - h);
                pb.line_to(cx + r, cy + h * 0.7);
                pb.line_to(cx - r, cy + h * 0.7);
                pb.close();
            }
            Symbol::Square => {
                let s = r * 0.85;
                pb.move_to(cx - s, cy - s);
                pb.line_to(cx + s, cy - s);
                pb.line_to(cx + s, cy + s);
                pb.line_to(cx - s, cy + s);
                pb.close();
            }
            Symbol::Diamond => {
                let d = r * 1.1;
                pb.move_to(cx, cy - d);
                pb.line_to(cx + d * 0.8, cy);
                pb.line_to(cx, cy + d);
                pb.line_to(cx - d * 0.8, cy);
                pb.close();
            }
            Symbol::Star => {
                // 5-point star
                let outer = r * 1.15;
                let inner = outer * 0.45;
                for i in 0..10 {
                    let rad = (i as f32 * PI / 5.0) - PI / 2.0;
                    let rad_r = if i % 2 == 0 { outer } else { inner };
                    let px = cx + rad.cos() * rad_r;
                    let py = cy + rad.sin() * rad_r;
                    if i == 0 {
                        pb.move_to(px, py);
                    } else {
                        pb.line_to(px, py);
                    }
                }
                pb.close();
            }
            Symbol::Cross => {
                // Plus sign
                let w = r * 0.35;
                let l = r * 1.05;
                pb.move_to(cx - w, cy - l);
                pb.line_to(cx + w, cy - l);
                pb.line_to(cx + w, cy - w);
                pb.line_to(cx + l, cy - w);
                pb.line_to(cx + l, cy + w);
                pb.line_to(cx + w, cy + w);
                pb.line_to(cx + w, cy + l);
                pb.line_to(cx - w, cy + l);
                pb.line_to(cx - w, cy + w);
                pb.line_to(cx - l, cy + w);
                pb.line_to(cx - l, cy - w);
                pb.line_to(cx - w, cy - w);
                pb.close();
            }
            Symbol::Hexagon => {
                for i in 0..6 {
                    let rad = i as f32 * PI / 3.0;
                    let px = cx + rad.cos() * r;
                    let py = cy + rad.sin() * r;
                    if i == 0 {
                        pb.move_to(px, py);
                    } else {
                        pb.line_to(px, py);
                    }
                }
                pb.close();
            }
            Symbol::Ring => {
                pb.push_circle(cx, cy, r);
                is_stroke_only = true;
            }
        }

        if let Some(path) = pb.finish() {
            if is_stroke_only {
                let mut stroke = Stroke::default();
                stroke.width = 3.0;
                let mut p = Paint::default();
                p.anti_alias = true;
                p.set_color_rgba8(cr, cg, cb, alpha);
                pixmap.stroke_path(&path, &p, &stroke, Transform::identity(), None);
            } else {
                let mut p = Paint::default();
                p.anti_alias = true;
                p.set_color_rgba8(cr, cg, cb, alpha);
                pixmap.fill_path(&path, &p, FillRule::Winding, Transform::identity(), None);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_memory_deterministic_shuffle() {
        let mut rng1 = Rng64::new_seeded(12345);
        let mut rng2 = Rng64::new_seeded(12345);
        let s1 = GameMemory::generate_shuffled_symbols(&mut rng1);
        let s2 = GameMemory::generate_shuffled_symbols(&mut rng2);
        assert_eq!(s1, s2);

        // Assert each symbol appears exactly twice
        for sym in Symbol::ALL {
            let count = s1.iter().filter(|s| **s == sym).count();
            assert_eq!(count, 2, "Symbol {:?} must appear exactly twice", sym);
        }
    }

    #[test]
    fn test_memory_matching_and_mismatch_resolution() {
        let mut game = GameMemory::with_seed(None, 42);
        // Find matching pair
        let sym0 = game.symbols[0];
        let pair_idx = (1..16).find(|&i| game.symbols[i] == sym0).unwrap();

        // Flip card 0
        assert!(game.flip_card(0));
        assert_eq!(game.first_flip, Some(0));
        assert_eq!(game.second_flip, None);
        assert_eq!(game.moves, 0);

        // Advance card 0 flip animation
        game.cards[0] = CardState::FaceUp;

        // Flip matching pair
        assert!(game.flip_card(pair_idx));
        assert_eq!(game.first_flip, Some(0));
        assert_eq!(game.second_flip, Some(pair_idx));
        assert_eq!(game.moves, 1);

        // Advance second card flip
        game.cards[pair_idx] = CardState::FaceUp;

        // Next update resolves match immediately
        let _ = game.update(Duration::ZERO);
        assert_eq!(game.cards[0], CardState::Matched);
        assert_eq!(game.cards[pair_idx], CardState::Matched);
        assert_eq!(game.matches_found, 1);
        assert_eq!(game.first_flip, None);
        assert_eq!(game.second_flip, None);
    }

    #[test]
    fn test_memory_mismatch_holds_and_flips_down() {
        let mut game = GameMemory::with_seed(None, 42);
        // Find mismatched pair
        let sym0 = game.symbols[0];
        let mismatch_idx = (1..16).find(|&i| game.symbols[i] != sym0).unwrap();

        assert!(game.flip_card(0));
        game.cards[0] = CardState::FaceUp;
        assert!(game.flip_card(mismatch_idx));
        game.cards[mismatch_idx] = CardState::FaceUp;

        // Update triggers mismatch delay
        let s = game.update(Duration::ZERO);
        assert!(game.mismatch_until.is_some());
        assert!(matches!(s, Schedule::WakeAfter(_)));

        // Input is locked during mismatch
        assert!(game.is_input_locked());
        assert!(!game.flip_card(2));

        // Advance time past 600ms
        game.mismatch_until = Some(Instant::now() - Duration::from_millis(10));
        let s2 = game.update(Duration::ZERO);
        assert!(matches!(s2, Schedule::Animating));
        assert!(matches!(game.cards[0], CardState::FlippingDown(_)));
        assert!(matches!(game.cards[mismatch_idx], CardState::FlippingDown(_)));
    }

    #[test]
    fn test_memory_timer_pauses_on_pause() {
        let mut game = GameMemory::new(None);
        assert_eq!(game.elapsed_time(), Duration::ZERO);
        assert!(!game.timer_started);

        // First flip starts timer
        game.flip_card(0);
        assert!(game.timer_started);
        std::thread::sleep(Duration::from_millis(20));
        let elapsed_before = game.elapsed_time();
        assert!(elapsed_before >= Duration::from_millis(15));

        // Pause freezes timer
        game.pause();
        assert!(game.is_paused);
        let elapsed_paused = game.elapsed_time();
        std::thread::sleep(Duration::from_millis(30));
        assert_eq!(game.elapsed_time(), elapsed_paused);

        // Resume unpauses timer
        game.resume();
        assert!(!game.is_paused);
        std::thread::sleep(Duration::from_millis(20));
        assert!(game.elapsed_time() > elapsed_paused);
    }

    #[test]
    fn test_memory_win_detection_and_score() {
        let mut game = GameMemory::with_seed(None, 42);
        // Match all 8 pairs
        for sym in Symbol::ALL {
            let idxs: Vec<usize> = (0..16).filter(|&i| game.symbols[i] == sym).collect();
            game.cards[idxs[0]] = CardState::Matched;
            game.cards[idxs[1]] = CardState::Matched;
            game.matches_found += 1;
        }
        game.timer_started = true;
        game.moves = 12;

        let s = game.update(Duration::ZERO);
        // All matched -> has_won
        assert!(game.has_won);
        assert_eq!(s, Schedule::Idle);
        assert_eq!(game.best_moves, Some(12));
    }

    #[test]
    fn test_memory_schedule_combinations_and_whole_second_alignment() {
        let mut game = GameMemory::new(None);
        // At rest before first flip -> Idle
        assert_eq!(game.update(Duration::ZERO), Schedule::Idle);

        // During flip animation -> Animating
        game.flip_card(0);
        assert_eq!(game.update(Duration::ZERO), Schedule::Animating);

        // After flip finishes -> WakeAfter to next whole second boundary
        game.cards[0] = CardState::FaceUp;
        let s = game.update(Duration::ZERO);
        match s {
            Schedule::WakeAfter(rem) => {
                assert!(rem <= Duration::from_secs(1));
                assert!(rem > Duration::ZERO);
            }
            other => panic!("Expected WakeAfter, got {:?}", other),
        }
    }

    #[test]
    fn test_memory_timer_clamps_at_9959() {
        let mut game = GameMemory::new(None);
        game.timer_started = true;
        // Mock accumulated time to 7200 seconds (2 hours)
        game.accumulated_time = Duration::from_secs(7200);
        game.is_paused = true; // stops current run adding elapsed
        assert_eq!(game.elapsed_secs(), 5999, "Timer must clamp at 5999 seconds (99:59)");
    }

    #[test]
    fn test_memory_cursor_navigation_and_flip_keys() {
        let mut game = GameMemory::with_seed(None, 42);
        assert_eq!(game.cursor, (0, 0));

        let make_key = |keysym| KeyEvent {
            time: 0,
            raw_code: 0,
            keysym,
            utf8: None,
        };
        let mods = Modifiers::default();

        // Right -> (1, 0)
        assert!(game.on_key(&make_key(Keysym::Right), &mods));
        assert_eq!(game.cursor, (1, 0));

        // Down -> (1, 1)
        assert!(game.on_key(&make_key(Keysym::Down), &mods));
        assert_eq!(game.cursor, (1, 1));

        // Left -> (0, 1)
        assert!(game.on_key(&make_key(Keysym::Left), &mods));
        assert_eq!(game.cursor, (0, 1));

        // Up -> (0, 0)
        assert!(game.on_key(&make_key(Keysym::Up), &mods));
        assert_eq!(game.cursor, (0, 0));

        // Space flips card at (0, 0) -> index 0
        assert_eq!(game.cards[0], CardState::FaceDown);
        assert!(game.on_key(&make_key(Keysym::space), &mods));
        assert!(matches!(game.cards[0], CardState::FlippingUp(_)));

        // Once card 0 finishes flipping up, input unlocks
        game.cards[0] = CardState::FaceUp;
        assert!(!game.is_input_locked());

        // Move to (1, 0) and Enter flips card at index 1
        assert!(game.on_key(&make_key(Keysym::Right), &mods));
        assert!(game.on_key(&make_key(Keysym::Return), &mods));
        assert!(matches!(game.cards[1], CardState::FlippingUp(_)));
    }

    #[test]
    fn test_memory_timer_starts_on_first_flip_and_stops_on_win() {
        let mut game = GameMemory::with_seed(None, 42);
        assert!(!game.timer_started);
        assert_eq!(game.elapsed_time(), Duration::ZERO);

        // First flip starts the timer
        game.flip_card(0);
        assert!(game.timer_started);
        assert!(game.timer_start.is_some());

        // Simulate win
        for i in 0..16 {
            game.cards[i] = CardState::Matched;
        }
        game.matches_found = 8;
        game.update(Duration::ZERO);

        assert!(game.has_won);
        assert!(game.timer_start.is_none());
        let final_time = game.elapsed_time();
        std::thread::sleep(Duration::from_millis(10));
        assert_eq!(game.elapsed_time(), final_time, "Timer must stop advancing after win");
    }
}
