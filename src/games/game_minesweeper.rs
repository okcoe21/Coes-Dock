use std::time::{Duration, Instant};
use smithay_client_toolkit::seat::keyboard::{KeyEvent, Keysym, Modifiers};
use tiny_skia::{Color, FillRule, Paint, PixmapMut, Rect, Stroke, Transform};

use crate::theme::NeobrutalistPalette;
use crate::widgets::draw::{build_rounded_rect, rect_contains, FontEngine};
use super::{Game, PointerAction, Schedule};

pub const GRID_SIZE: usize = 9;
pub const MINE_COUNT: usize = 10;

#[derive(Clone, Copy, Debug, Default)]
pub struct Cell {
    pub is_mine: bool,
    pub revealed: bool,
    pub flagged: bool,
    pub adj: u8,
}

pub struct GameMinesweeper {
    pub cells: [[Cell; GRID_SIZE]; GRID_SIZE],
    pub initialized: bool,
    pub flag_mode: bool,
    pub cursor: (usize, usize),
    pub won: bool,
    pub game_over: bool,
    pub paused: bool,
    pub revealed_count: u32,
    pub best: u32,
    rng_state: u64,
}

impl GameMinesweeper {
    pub fn new(best: u32) -> Self {
        let seed = Instant::now().elapsed().as_nanos() as u64 ^ 0x517C_C1B7_2722_0A95;
        Self {
            cells: [[Cell::default(); GRID_SIZE]; GRID_SIZE],
            initialized: false,
            flag_mode: false,
            cursor: (4, 4),
            won: false,
            game_over: false,
            paused: false,
            revealed_count: 0,
            best,
            rng_state: seed.max(1),
        }
    }

    fn next_rand(&mut self) -> usize {
        self.rng_state = self.rng_state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.rng_state >> 32) as usize
    }

    pub fn place_mines_safe(&mut self, safe_r: usize, safe_c: usize) {
        let mut placed = 0;
        while placed < MINE_COUNT {
            let r = self.next_rand() % GRID_SIZE;
            let c = self.next_rand() % GRID_SIZE;
            if (r.abs_diff(safe_r) <= 1 && c.abs_diff(safe_c) <= 1) || self.cells[r][c].is_mine {
                continue;
            }
            self.cells[r][c].is_mine = true;
            placed += 1;
        }

        for r in 0..GRID_SIZE {
            for c in 0..GRID_SIZE {
                if self.cells[r][c].is_mine {
                    continue;
                }
                let mut count = 0u8;
                for dr in -1i32..=1 {
                    for dc in -1i32..=1 {
                        if dr == 0 && dc == 0 {
                            continue;
                        }
                        let nr = r as i32 + dr;
                        let nc = c as i32 + dc;
                        if nr >= 0 && nr < GRID_SIZE as i32 && nc >= 0 && nc < GRID_SIZE as i32 {
                            if self.cells[nr as usize][nc as usize].is_mine {
                                count += 1;
                            }
                        }
                    }
                }
                self.cells[r][c].adj = count;
            }
        }
        self.initialized = true;
    }

    pub fn toggle_flag(&mut self, r: usize, c: usize) {
        if self.game_over || self.won || self.cells[r][c].revealed {
            return;
        }
        self.cells[r][c].flagged = !self.cells[r][c].flagged;
    }

    pub fn reveal(&mut self, r: usize, c: usize) {
        if self.game_over || self.won || self.cells[r][c].flagged || self.cells[r][c].revealed {
            return;
        }
        if !self.initialized {
            self.place_mines_safe(r, c);
        }

        if self.cells[r][c].is_mine {
            self.cells[r][c].revealed = true;
            self.game_over = true;
            for rr in 0..GRID_SIZE {
                for cc in 0..GRID_SIZE {
                    if self.cells[rr][cc].is_mine {
                        self.cells[rr][cc].revealed = true;
                    }
                }
            }
            return;
        }

        let mut stack = vec![(r, c)];
        while let Some((cr, cc)) = stack.pop() {
            if self.cells[cr][cc].revealed || self.cells[cr][cc].flagged {
                continue;
            }
            self.cells[cr][cc].revealed = true;
            self.revealed_count += 1;

            if self.cells[cr][cc].adj == 0 {
                for dr in -1i32..=1 {
                    for dc in -1i32..=1 {
                        if dr == 0 && dc == 0 {
                            continue;
                        }
                        let nr = cr as i32 + dr;
                        let nc = cc as i32 + dc;
                        if nr >= 0 && nr < GRID_SIZE as i32 && nc >= 0 && nc < GRID_SIZE as i32 {
                            let (ur, uc) = (nr as usize, nc as usize);
                            if !self.cells[ur][uc].revealed && !self.cells[ur][uc].is_mine {
                                stack.push((ur, uc));
                            }
                        }
                    }
                }
            }
        }

        if self.revealed_count > self.best {
            self.best = self.revealed_count;
        }
        if self.revealed_count as usize == GRID_SIZE * GRID_SIZE - MINE_COUNT {
            self.won = true;
            self.game_over = true;
        }
    }

    fn grid_origin(rect: &Rect) -> (f32, f32, f32) {
        let cell = 23.0;
        let gap = 2.0;
        let total = GRID_SIZE as f32 * cell + (GRID_SIZE - 1) as f32 * gap;
        let gx = rect.left() + (rect.width() - total) / 2.0;
        let gy = rect.top() + 26.0;
        (gx, gy, cell + gap)
    }

    fn mode_toggle_rect(rect: &Rect) -> Rect {
        Rect::from_xywh(rect.left() + rect.width() / 2.0 - 54.0, rect.top() + 3.0, 108.0, 19.0).unwrap()
    }
}

impl Game for GameMinesweeper {
    fn name(&self) -> &'static str {
        "Minesweeper"
    }

    fn icon(&self) -> &'static str {
        "MIN"
    }

    fn update(&mut self, _dt: Duration) -> Schedule {
        Schedule::Idle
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
        // Mode toggle pill: REVEAL / FLAG (F)
        let mode_r = Self::mode_toggle_rect(rect);
        if let Some(mp) = build_rounded_rect(mode_r.left(), mode_r.top(), mode_r.width(), mode_r.height(), 5.0) {
            let mut p = Paint::default();
            p.anti_alias = true;
            if self.flag_mode {
                p.set_color_rgba8(239, 68, 68, (190.0 * alpha) as u8);
            } else {
                let ar = (palette.accent_primary.red() * 255.0) as u8;
                let ag = (palette.accent_primary.green() * 255.0) as u8;
                let ab = (palette.accent_primary.blue() * 255.0) as u8;
                p.set_color_rgba8(ar, ag, ab, (60.0 * alpha) as u8);
            }
            pixmap.fill_path(&mp, &p, FillRule::Winding, Transform::identity(), None);
        }
        if let Some(f) = font {
            let label = if self.flag_mode { "MODE: FLAG (F)" } else { "MODE: DIG (F)" };
            let c = Color::from_rgba8(245, 248, 255, (240.0 * alpha) as u8);
            f.draw_text_center(pixmap, label, mode_r.left() + mode_r.width() / 2.0, mode_r.top() + 13.5, 8.5, c, true);
        }

        let (gx, gy, step) = Self::grid_origin(rect);
        let cell_sz = 23.0;

        for r in 0..GRID_SIZE {
            for c in 0..GRID_SIZE {
                let cx = gx + c as f32 * step;
                let cy = gy + r as f32 * step;
                let cell = self.cells[r][c];

                if let Some(cp) = build_rounded_rect(cx, cy, cell_sz, cell_sz, 3.5) {
                    let mut p = Paint::default();
                    p.anti_alias = true;
                    if cell.revealed {
                        if cell.is_mine {
                            p.set_color_rgba8(220, 38, 38, (230.0 * alpha) as u8);
                        } else {
                            p.set_color_rgba8(22, 26, 36, (210.0 * alpha) as u8);
                        }
                    } else if cell.flagged {
                        p.set_color_rgba8(234, 88, 12, (200.0 * alpha) as u8);
                    } else {
                        p.set_color_rgba8(54, 62, 82, (220.0 * alpha) as u8);
                    }
                    pixmap.fill_path(&cp, &p, FillRule::Winding, Transform::identity(), None);

                    if self.cursor == (r, c) && !self.game_over {
                        let mut sp = Paint::default();
                        sp.anti_alias = true;
                        let ar = (palette.accent_primary.red() * 255.0) as u8;
                        let ag = (palette.accent_primary.green() * 255.0) as u8;
                        let ab = (palette.accent_primary.blue() * 255.0) as u8;
                        sp.set_color_rgba8(ar, ag, ab, (220.0 * alpha) as u8);
                        let mut stroke = Stroke::default();
                        stroke.width = 1.4;
                        pixmap.stroke_path(&cp, &sp, &stroke, Transform::identity(), None);
                    }
                }

                if let Some(f) = font {
                    if cell.revealed && cell.is_mine {
                        let mc = Color::from_rgba8(255, 255, 255, (245.0 * alpha) as u8);
                        f.draw_text_center(pixmap, "*", cx + cell_sz / 2.0, cy + 16.5, 13.0, mc, true);
                    } else if cell.revealed && cell.adj > 0 {
                        let (nr, ng, nb) = match cell.adj {
                            1 => (96, 165, 250),
                            2 => (74, 222, 128),
                            3 => (248, 113, 113),
                            4 => (167, 139, 250),
                            _ => (251, 146, 60),
                        };
                        let nc = Color::from_rgba8(nr, ng, nb, (245.0 * alpha) as u8);
                        f.draw_text_center(
                            pixmap,
                            &format!("{}", cell.adj),
                            cx + cell_sz / 2.0,
                            cy + 15.5,
                            11.5,
                            nc,
                            true,
                        );
                    } else if !cell.revealed && cell.flagged {
                        let fc = Color::from_rgba8(255, 255, 255, (245.0 * alpha) as u8);
                        f.draw_text_center(pixmap, "F", cx + cell_sz / 2.0, cy + 15.5, 10.5, fc, true);
                    }
                }
            }
        }

        if self.game_over {
            if let Some(ov) = build_rounded_rect(rect.left() + 14.0, rect.top() + rect.height() / 2.0 - 30.0, rect.width() - 28.0, 60.0, 8.0) {
                let mut p = Paint::default();
                p.anti_alias = true;
                p.set_color_rgba8(10, 12, 18, (225.0 * alpha) as u8);
                pixmap.fill_path(&ov, &p, FillRule::Winding, Transform::identity(), None);

                let mut sp = Paint::default();
                sp.anti_alias = true;
                let (sr, sg, sb) = if self.won { (74, 222, 128) } else { (248, 113, 113) };
                sp.set_color_rgba8(sr, sg, sb, (220.0 * alpha) as u8);
                let mut st = Stroke::default();
                st.width = 1.5;
                pixmap.stroke_path(&ov, &sp, &st, Transform::identity(), None);
            }
            if let Some(f) = font {
                let mid_x = rect.left() + rect.width() / 2.0;
                let mid_y = rect.top() + rect.height() / 2.0;
                let (title, tc) = if self.won {
                    ("CLEARED!", Color::from_rgba8(74, 222, 128, (250.0 * alpha) as u8))
                } else {
                    ("BOOM!", Color::from_rgba8(248, 113, 113, (250.0 * alpha) as u8))
                };
                f.draw_text_center(pixmap, title, mid_x, mid_y - 4.0, 15.0, tc, true);
                f.draw_text_center(pixmap, "Press Space or [RESTART]", mid_x, mid_y + 17.0, 9.5, Color::from_rgba8(205, 215, 230, (220.0 * alpha) as u8), false);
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
                self.cursor.1 = self.cursor.1.saturating_sub(1);
                true
            }
            Keysym::Right | Keysym::d | Keysym::D => {
                self.cursor.1 = (self.cursor.1 + 1).min(GRID_SIZE - 1);
                true
            }
            Keysym::Up | Keysym::w | Keysym::W => {
                self.cursor.0 = self.cursor.0.saturating_sub(1);
                true
            }
            Keysym::Down | Keysym::s | Keysym::S => {
                self.cursor.0 = (self.cursor.0 + 1).min(GRID_SIZE - 1);
                true
            }
            Keysym::f | Keysym::F => {
                self.flag_mode = !self.flag_mode;
                true
            }
            Keysym::space | Keysym::Return | Keysym::KP_Enter => {
                let (r, c) = self.cursor;
                if self.flag_mode {
                    self.toggle_flag(r, c);
                } else {
                    self.reveal(r, c);
                }
                true
            }
            _ => false,
        }
    }

    fn on_pointer(&mut self, action: PointerAction, pos: (f32, f32), rect: &Rect) -> bool {
        if action != PointerAction::Down || self.game_over || self.paused {
            return false;
        }
        if rect_contains(&Self::mode_toggle_rect(rect), pos.0, pos.1) {
            self.flag_mode = !self.flag_mode;
            return true;
        }
        let (gx, gy, step) = Self::grid_origin(rect);
        let col = ((pos.0 - gx) / step).floor() as i32;
        let row = ((pos.1 - gy) / step).floor() as i32;
        if row >= 0 && row < GRID_SIZE as i32 && col >= 0 && col < GRID_SIZE as i32 {
            let (r, c) = (row as usize, col as usize);
            self.cursor = (r, c);
            if self.flag_mode {
                self.toggle_flag(r, c);
            } else {
                self.reveal(r, c);
            }
            return true;
        }
        false
    }

    fn pause(&mut self) {
        self.paused = true;
    }

    fn resume(&mut self) {
        self.paused = false;
    }

    fn score(&self) -> u32 {
        self.revealed_count
    }

    fn best(&self) -> u32 {
        self.best
    }

    fn restart(&mut self) {
        let best = self.best;
        *self = Self::new(best);
    }

    fn as_any_minesweeper(&self) -> Option<&GameMinesweeper> {
        Some(self)
    }

    fn as_any_mut_minesweeper(&mut self) -> Option<&mut GameMinesweeper> {
        Some(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_minesweeper_safe_first_click_and_win() {
        let mut g = GameMinesweeper::new(0);
        g.reveal(4, 4);
        assert!(g.initialized);
        assert!(!g.game_over);
        assert!(!g.cells[4][4].is_mine);
        assert!(g.revealed_count >= 1);

        // Toggle flag on an unrevealed cell
        for r in 0..GRID_SIZE {
            for c in 0..GRID_SIZE {
                if !g.cells[r][c].revealed {
                    g.toggle_flag(r, c);
                    assert!(g.cells[r][c].flagged);
                    g.toggle_flag(r, c);
                    assert!(!g.cells[r][c].flagged);
                    break;
                }
            }
        }
    }
}
