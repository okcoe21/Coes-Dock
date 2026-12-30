use std::time::{Duration, Instant};
use smithay_client_toolkit::seat::keyboard::{KeyEvent, Keysym, Modifiers};
use tiny_skia::{Color, FillRule, PixmapMut, Paint, Rect, Stroke, Transform};

use crate::theme::NeobrutalistPalette;
use crate::widgets::draw::{build_rounded_rect, rect_contains, FontEngine};
use super::{Game, PointerAction, Schedule};

pub const COLS: usize = 10;
pub const ROWS: usize = 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tetromino {
    I,
    O,
    T,
    S,
    Z,
    J,
    L,
}

impl Tetromino {
    const ALL: [Tetromino; 7] = [
        Tetromino::I,
        Tetromino::O,
        Tetromino::T,
        Tetromino::S,
        Tetromino::Z,
        Tetromino::J,
        Tetromino::L,
    ];

    pub fn color(&self) -> (u8, u8, u8) {
        match self {
            Tetromino::I => (56, 189, 248),  // cyan
            Tetromino::O => (250, 204, 21),  // yellow
            Tetromino::T => (192, 132, 252), // purple
            Tetromino::S => (74, 222, 128),  // green
            Tetromino::Z => (248, 113, 113), // red
            Tetromino::J => (96, 165, 250),  // blue
            Tetromino::L => (251, 146, 60),  // orange
        }
    }

    pub fn cells(&self, rot: u8) -> [(i32, i32); 4] {
        let r = rot % 4;
        match self {
            Tetromino::I => match r {
                0 | 2 => [(0, 1), (1, 1), (2, 1), (3, 1)],
                _ => [(2, 0), (2, 1), (2, 2), (2, 3)],
            },
            Tetromino::O => [(1, 0), (2, 0), (1, 1), (2, 1)],
            Tetromino::T => match r {
                0 => [(1, 0), (0, 1), (1, 1), (2, 1)],
                1 => [(1, 0), (1, 1), (2, 1), (1, 2)],
                2 => [(0, 1), (1, 1), (2, 1), (1, 2)],
                _ => [(1, 0), (0, 1), (1, 1), (1, 2)],
            },
            Tetromino::S => match r {
                0 | 2 => [(1, 0), (2, 0), (0, 1), (1, 1)],
                _ => [(1, 0), (1, 1), (2, 1), (2, 2)],
            },
            Tetromino::Z => match r {
                0 | 2 => [(0, 0), (1, 0), (1, 1), (2, 1)],
                _ => [(2, 0), (1, 1), (2, 1), (1, 2)],
            },
            Tetromino::J => match r {
                0 => [(0, 0), (0, 1), (1, 1), (2, 1)],
                1 => [(1, 0), (2, 0), (1, 1), (1, 2)],
                2 => [(0, 1), (1, 1), (2, 1), (2, 2)],
                _ => [(1, 0), (1, 1), (0, 2), (1, 2)],
            },
            Tetromino::L => match r {
                0 => [(2, 0), (0, 1), (1, 1), (2, 1)],
                1 => [(1, 0), (1, 1), (1, 2), (2, 2)],
                2 => [(0, 1), (1, 1), (2, 1), (0, 2)],
                _ => [(0, 0), (1, 0), (1, 1), (1, 2)],
            },
        }
    }
}

pub struct GameTetris {
    pub grid: [[Option<(u8, u8, u8)>; COLS]; ROWS],
    pub active: Tetromino,
    pub next: Tetromino,
    pub active_x: i32,
    pub active_y: i32,
    pub active_rot: u8,
    pub score: u32,
    pub best: u32,
    pub lines: u32,
    pub game_over: bool,
    pub paused: bool,
    pub soft_drop_held: bool,
    pub drop_accum: Duration,
    rng_state: u64,
}

impl GameTetris {
    pub fn new(best: u32) -> Self {
        let seed = Instant::now().elapsed().as_nanos() as u64 ^ 0x9E37_79B9_7F4A_7C15;
        let mut g = Self {
            grid: [[None; COLS]; ROWS],
            active: Tetromino::T,
            next: Tetromino::I,
            active_x: 3,
            active_y: 0,
            active_rot: 0,
            score: 0,
            best,
            lines: 0,
            game_over: false,
            paused: false,
            soft_drop_held: false,
            drop_accum: Duration::ZERO,
            rng_state: seed.max(1),
        };
        g.active = g.rand_piece();
        g.next = g.rand_piece();
        g
    }

    fn rand_piece(&mut self) -> Tetromino {
        self.rng_state = self.rng_state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let idx = ((self.rng_state >> 33) as usize) % Tetromino::ALL.len();
        Tetromino::ALL[idx]
    }

    fn drop_interval(&self) -> Duration {
        if self.soft_drop_held {
            return Duration::from_millis(45);
        }
        let level = (self.lines / 10).min(12);
        let ms = (650 - level * 42).max(120) as u64;
        Duration::from_millis(ms)
    }

    pub fn fits(&self, piece: Tetromino, x: i32, y: i32, rot: u8) -> bool {
        for (dx, dy) in piece.cells(rot) {
            let nx = x + dx;
            let ny = y + dy;
            if nx < 0 || nx >= COLS as i32 || ny >= ROWS as i32 {
                return false;
            }
            if ny >= 0 && self.grid[ny as usize][nx as usize].is_some() {
                return false;
            }
        }
        true
    }

    pub fn move_by(&mut self, dx: i32, dy: i32) -> bool {
        if self.game_over || self.paused {
            return false;
        }
        if self.fits(self.active, self.active_x + dx, self.active_y + dy, self.active_rot) {
            self.active_x += dx;
            self.active_y += dy;
            true
        } else {
            false
        }
    }

    pub fn rotate(&mut self) -> bool {
        if self.game_over || self.paused {
            return false;
        }
        let next_rot = (self.active_rot + 1) % 4;
        for kick in [0, -1, 1, -2, 2] {
            if self.fits(self.active, self.active_x + kick, self.active_y, next_rot) {
                self.active_x += kick;
                self.active_rot = next_rot;
                return true;
            }
        }
        false
    }

    pub fn hard_drop(&mut self) {
        if self.game_over || self.paused {
            return;
        }
        let mut dropped = 0u32;
        while self.move_by(0, 1) {
            dropped += 1;
        }
        self.score += dropped * 2;
        self.lock_piece();
    }

    fn ghost_y(&self) -> i32 {
        let mut gy = self.active_y;
        while self.fits(self.active, self.active_x, gy + 1, self.active_rot) {
            gy += 1;
        }
        gy
    }

    fn lock_piece(&mut self) {
        let color = self.active.color();
        for (dx, dy) in self.active.cells(self.active_rot) {
            let nx = self.active_x + dx;
            let ny = self.active_y + dy;
            if ny >= 0 && ny < ROWS as i32 && nx >= 0 && nx < COLS as i32 {
                self.grid[ny as usize][nx as usize] = Some(color);
            }
        }

        // Clear full lines
        let mut cleared = 0u32;
        let mut new_grid = [[None; COLS]; ROWS];
        let mut dst = ROWS as i32 - 1;
        for r in (0..ROWS).rev() {
            if self.grid[r].iter().all(|c| c.is_some()) {
                cleared += 1;
            } else {
                new_grid[dst as usize] = self.grid[r];
                dst -= 1;
            }
        }
        self.grid = new_grid;

        if cleared > 0 {
            self.lines += cleared;
            let pts = match cleared {
                1 => 100,
                2 => 300,
                3 => 500,
                _ => 800,
            };
            self.score += pts;
        }
        if self.score > self.best {
            self.best = self.score;
        }

        self.active = self.next;
        self.next = self.rand_piece();
        self.active_x = 3;
        self.active_y = 0;
        self.active_rot = 0;
        self.drop_accum = Duration::ZERO;

        if !self.fits(self.active, self.active_x, self.active_y, self.active_rot) {
            self.game_over = true;
        }
    }
}

impl Game for GameTetris {
    fn name(&self) -> &'static str {
        "Tetris"
    }

    fn icon(&self) -> &'static str {
        "TET"
    }

    fn update(&mut self, dt: Duration) -> Schedule {
        if self.game_over || self.paused {
            return Schedule::Idle;
        }
        self.drop_accum += dt;
        let interval = self.drop_interval();
        if self.drop_accum >= interval {
            self.drop_accum -= interval;
            if !self.move_by(0, 1) {
                self.lock_piece();
            }
        }
        if self.game_over {
            Schedule::Idle
        } else {
            let rem = interval.saturating_sub(self.drop_accum);
            Schedule::WakeAfter(rem.max(Duration::from_millis(16)))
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
        let cell = 11.2;
        let grid_w = COLS as f32 * cell;
        let grid_h = ROWS as f32 * cell;
        let grid_x = rect.left() + 14.0;
        let grid_y = rect.top() + (rect.height() - grid_h) / 2.0;

        // Playfield background
        if let Some(bg_p) = build_rounded_rect(grid_x - 3.0, grid_y - 3.0, grid_w + 6.0, grid_h + 6.0, 5.0) {
            let mut p = Paint::default();
            p.anti_alias = true;
            p.set_color_rgba8(12, 14, 20, (220.0 * alpha) as u8);
            pixmap.fill_path(&bg_p, &p, FillRule::Winding, Transform::identity(), None);

            let mut sp = Paint::default();
            sp.anti_alias = true;
            let ar = (palette.accent_primary.red() * 255.0) as u8;
            let ag = (palette.accent_primary.green() * 255.0) as u8;
            let ab = (palette.accent_primary.blue() * 255.0) as u8;
            sp.set_color_rgba8(ar, ag, ab, (90.0 * alpha) as u8);
            let mut stroke = Stroke::default();
            stroke.width = 1.0;
            pixmap.stroke_path(&bg_p, &sp, &stroke, Transform::identity(), None);
        }

        // Grid cells
        for r in 0..ROWS {
            for c in 0..COLS {
                let cx = grid_x + c as f32 * cell + 0.8;
                let cy = grid_y + r as f32 * cell + 0.8;
                let sz = cell - 1.6;
                if let Some((cr, cg, cb)) = self.grid[r][c] {
                    if let Some(cp) = build_rounded_rect(cx, cy, sz, sz, 2.0) {
                        let mut p = Paint::default();
                        p.anti_alias = true;
                        p.set_color_rgba8(cr, cg, cb, (240.0 * alpha) as u8);
                        pixmap.fill_path(&cp, &p, FillRule::Winding, Transform::identity(), None);
                    }
                }
            }
        }

        // Ghost piece & active piece
        if !self.game_over {
            let (cr, cg, cb) = self.active.color();
            let gy = self.ghost_y();
            for (dx, dy) in self.active.cells(self.active_rot) {
                let nx = self.active_x + dx;
                let ny = gy + dy;
                if ny >= 0 && ny < ROWS as i32 && nx >= 0 && nx < COLS as i32 {
                    let cx = grid_x + nx as f32 * cell + 0.8;
                    let cy = grid_y + ny as f32 * cell + 0.8;
                    let sz = cell - 1.6;
                    if let Some(cp) = build_rounded_rect(cx, cy, sz, sz, 2.0) {
                        let mut p = Paint::default();
                        p.anti_alias = true;
                        p.set_color_rgba8(cr, cg, cb, (55.0 * alpha) as u8);
                        pixmap.fill_path(&cp, &p, FillRule::Winding, Transform::identity(), None);
                    }
                }
            }
            for (dx, dy) in self.active.cells(self.active_rot) {
                let nx = self.active_x + dx;
                let ny = self.active_y + dy;
                if ny >= 0 && ny < ROWS as i32 && nx >= 0 && nx < COLS as i32 {
                    let cx = grid_x + nx as f32 * cell + 0.8;
                    let cy = grid_y + ny as f32 * cell + 0.8;
                    let sz = cell - 1.6;
                    if let Some(cp) = build_rounded_rect(cx, cy, sz, sz, 2.0) {
                        let mut p = Paint::default();
                        p.anti_alias = true;
                        p.set_color_rgba8(cr, cg, cb, (245.0 * alpha) as u8);
                        pixmap.fill_path(&cp, &p, FillRule::Winding, Transform::identity(), None);
                    }
                }
            }
        }

        // Side panel: NEXT + LINES
        let side_x = grid_x + grid_w + 14.0;
        let side_w = (rect.right() - 10.0 - side_x).max(60.0);
        if let Some(f) = font {
            let lbl = Color::from_rgba8(148, 156, 172, (230.0 * alpha) as u8);
            let val = Color::from_rgba8(240, 245, 255, (245.0 * alpha) as u8);
            f.draw_text(pixmap, "NEXT", side_x, grid_y + 12.0, 9.0, lbl, true);
            f.draw_text(pixmap, "LINES", side_x, grid_y + 92.0, 9.0, lbl, true);
            f.draw_text(pixmap, &format!("{}", self.lines), side_x, grid_y + 109.0, 14.0, val, true);
            f.draw_text(pixmap, "LVL", side_x, grid_y + 136.0, 9.0, lbl, true);
            f.draw_text(pixmap, &format!("{}", self.lines / 10 + 1), side_x, grid_y + 153.0, 14.0, val, true);
        }

        // Next piece preview box
        if let Some(nb) = build_rounded_rect(side_x, grid_y + 20.0, side_w.min(72.0), 52.0, 5.0) {
            let mut p = Paint::default();
            p.anti_alias = true;
            p.set_color_rgba8(18, 22, 30, (200.0 * alpha) as u8);
            pixmap.fill_path(&nb, &p, FillRule::Winding, Transform::identity(), None);
        }
        let (nr, ng, nb_c) = self.next.color();
        for (dx, dy) in self.next.cells(0) {
            let cx = side_x + 12.0 + dx as f32 * 10.5;
            let cy = grid_y + 28.0 + dy as f32 * 10.5;
            if let Some(cp) = build_rounded_rect(cx, cy, 9.0, 9.0, 2.0) {
                let mut p = Paint::default();
                p.anti_alias = true;
                p.set_color_rgba8(nr, ng, nb_c, (240.0 * alpha) as u8);
                pixmap.fill_path(&cp, &p, FillRule::Winding, Transform::identity(), None);
            }
        }

        if self.game_over {
            if let Some(ov) = build_rounded_rect(rect.left() + 8.0, rect.top() + rect.height() / 2.0 - 34.0, rect.width() - 16.0, 68.0, 8.0) {
                let mut p = Paint::default();
                p.anti_alias = true;
                p.set_color_rgba8(10, 12, 18, (225.0 * alpha) as u8);
                pixmap.fill_path(&ov, &p, FillRule::Winding, Transform::identity(), None);

                let mut sp = Paint::default();
                sp.anti_alias = true;
                sp.set_color_rgba8(248, 113, 113, (220.0 * alpha) as u8);
                let mut st = Stroke::default();
                st.width = 1.5;
                pixmap.stroke_path(&ov, &sp, &st, Transform::identity(), None);
            }
            if let Some(f) = font {
                let mid_x = rect.left() + rect.width() / 2.0;
                let mid_y = rect.top() + rect.height() / 2.0;
                f.draw_text_center(pixmap, "GAME OVER", mid_x, mid_y - 4.0, 15.0, Color::from_rgba8(248, 113, 113, (250.0 * alpha) as u8), true);
                f.draw_text_center(pixmap, "Press Space or [RESTART]", mid_x, mid_y + 18.0, 9.5, Color::from_rgba8(205, 215, 230, (220.0 * alpha) as u8), false);
            }
        }
    }

    fn on_key(&mut self, event: &KeyEvent, _modifiers: &Modifiers) -> bool {
        if self.paused {
            return false;
        }
        if self.game_over {
            if matches!(event.keysym, Keysym::space | Keysym::Return | Keysym::KP_Enter) {
                self.restart();
                return true;
            }
            return false;
        }
        match event.keysym {
            Keysym::Left | Keysym::a | Keysym::A => {
                self.move_by(-1, 0);
                true
            }
            Keysym::Right | Keysym::d | Keysym::D => {
                self.move_by(1, 0);
                true
            }
            Keysym::Down | Keysym::s | Keysym::S => {
                self.soft_drop_held = true;
                self.drop_accum = Duration::ZERO;
                if !self.move_by(0, 1) {
                    self.lock_piece();
                } else {
                    self.score += 1;
                    if self.score > self.best {
                        self.best = self.score;
                    }
                }
                true
            }
            Keysym::Up | Keysym::w | Keysym::W => {
                self.rotate();
                true
            }
            Keysym::space => {
                self.hard_drop();
                true
            }
            _ => false,
        }
    }

    fn on_pointer(&mut self, action: PointerAction, pos: (f32, f32), rect: &Rect) -> bool {
        if action != PointerAction::Down || self.game_over || self.paused || !rect_contains(rect, pos.0, pos.1) {
            return false;
        }
        let rel_x = (pos.0 - rect.left()) / rect.width();
        let rel_y = (pos.1 - rect.top()) / rect.height();
        if rel_y < 0.28 {
            self.rotate();
        } else if rel_y > 0.78 {
            self.hard_drop();
        } else if rel_x < 0.45 {
            self.move_by(-1, 0);
        } else {
            self.move_by(1, 0);
        }
        true
    }

    fn pause(&mut self) {
        self.paused = true;
        self.soft_drop_held = false;
    }

    fn resume(&mut self) {
        self.paused = false;
        self.soft_drop_held = false;
    }

    fn ignores_key_repeat(&self) -> bool {
        self.soft_drop_held
    }

    fn score(&self) -> u32 {
        self.score
    }

    fn best(&self) -> u32 {
        self.best
    }

    fn restart(&mut self) {
        let best = self.best;
        *self = Self::new(best);
    }

    fn as_any_tetris(&self) -> Option<&GameTetris> {
        Some(self)
    }

    fn as_any_mut_tetris(&mut self) -> Option<&mut GameTetris> {
        Some(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_tetris_rotation_line_clear_and_hard_drop() {
        let mut g = GameTetris::new(0);
        g.active = Tetromino::I;
        g.active_x = 3;
        g.active_y = 0;
        g.active_rot = 0;
        assert!(g.rotate());
        assert_eq!(g.active_rot, 1);

        // Fill bottom row except column 0..4, then drop an I piece horizontally
        for c in 4..COLS {
            g.grid[ROWS - 1][c] = Some((200, 200, 200));
        }
        g.active = Tetromino::I;
        g.active_x = 0;
        g.active_y = 0;
        g.active_rot = 0;
        g.hard_drop();
        assert_eq!(g.lines, 1);
        assert!(g.score >= 100);
    }
}
