use std::time::{Duration, Instant};

use smithay_client_toolkit::seat::keyboard::{KeyEvent, Keysym, Modifiers};
use tiny_skia::{Color, FillRule, Paint, PathBuilder, PixmapMut, Rect, Stroke, Transform};

use crate::games::board::{self, BOARD_SIZE};
use crate::games::{Game, PointerAction, Schedule};
use crate::theme::NeobrutalistPalette;
use crate::widgets::draw::{build_rounded_rect, rect_contains, FontEngine};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Player {
    X, // Human
    O, // Computer (Minimax AI)
}

impl Player {
    pub fn opponent(&self) -> Self {
        match self {
            Player::X => Player::O,
            Player::O => Player::X,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GameStatus {
    Playing,
    Won(Player, [usize; 3]),
    Draw,
}

pub struct GameTicTacToe {
    pub board: [Option<Player>; 9],
    pub current_turn: Player,
    pub status: GameStatus,
    pub cursor: usize,
    pub score: u32,       // Human wins
    pub best: u32,        // Top human wins
    pub ai_wins: u32,     // Computer wins
    pub draws: u32,       // Draws count
    pub ai_thinking_timer: Option<Duration>,
    pub anim_progress: f32,
    pub is_paused: bool,
    pub last_render: Option<Instant>,
    pub hovered_cell: Option<usize>,
}

pub const WIN_LINES: [[usize; 3]; 8] = [
    [0, 1, 2], // Row 0
    [3, 4, 5], // Row 1
    [6, 7, 8], // Row 2
    [0, 3, 6], // Col 0
    [1, 4, 7], // Col 1
    [2, 5, 8], // Col 2
    [0, 4, 8], // Diagonal \
    [2, 4, 6], // Diagonal /
];

pub fn check_board_winner(board: &[Option<Player>; 9]) -> Option<(Player, [usize; 3])> {
    for &line in &WIN_LINES {
        if let Some(p) = board[line[0]] {
            if board[line[1]] == Some(p) && board[line[2]] == Some(p) {
                return Some((p, line));
            }
        }
    }
    None
}

pub fn is_board_full(board: &[Option<Player>; 9]) -> bool {
    board.iter().all(|c| c.is_some())
}

/// Unbeatable Minimax AI algorithm with depth penalty/bonus for quickest win / delayed loss.
pub fn minimax(board: &mut [Option<Player>; 9], depth: i32, is_maximizing: bool) -> i32 {
    if let Some((winner, _)) = check_board_winner(board) {
        return match winner {
            Player::O => 10 - depth,
            Player::X => depth - 10,
        };
    }
    if is_board_full(board) {
        return 0;
    }

    if is_maximizing {
        let mut best = i32::MIN;
        for i in 0..9 {
            if board[i].is_none() {
                board[i] = Some(Player::O);
                let val = minimax(board, depth + 1, false);
                board[i] = None;
                best = best.max(val);
            }
        }
        best
    } else {
        let mut best = i32::MAX;
        for i in 0..9 {
            if board[i].is_none() {
                board[i] = Some(Player::X);
                let val = minimax(board, depth + 1, true);
                board[i] = None;
                best = best.min(val);
            }
        }
        best
    }
}

pub fn find_best_move(board: &[Option<Player>; 9]) -> Option<usize> {
    let mut temp = *board;
    let mut best_val = i32::MIN;
    let mut best_move = None;

    for i in 0..9 {
        if temp[i].is_none() {
            temp[i] = Some(Player::O);
            let move_val = minimax(&mut temp, 0, false);
            temp[i] = None;
            if move_val > best_val {
                best_val = move_val;
                best_move = Some(i);
            }
        }
    }
    best_move
}

impl GameTicTacToe {
    pub fn new(best_score: Option<u32>) -> Self {
        Self {
            board: [None; 9],
            current_turn: Player::X,
            status: GameStatus::Playing,
            cursor: 4, // Start at center
            score: 0,
            best: best_score.unwrap_or(0),
            ai_wins: 0,
            draws: 0,
            ai_thinking_timer: None,
            anim_progress: 0.0,
            is_paused: false,
            last_render: None,
            hovered_cell: None,
        }
    }

    pub fn compute_cell_rect(board_rect: &Rect, index: usize) -> Rect {
        let grid_size = 198.0;
        let cell_size = 62.0;
        let gap = 6.0;

        let left_offset = board_rect.left() + (BOARD_SIZE - grid_size) / 2.0;
        let top_offset = board_rect.top() + 36.0;

        let col = index % 3;
        let row = index / 3;

        let x = left_offset + col as f32 * (cell_size + gap);
        let y = top_offset + row as f32 * (cell_size + gap);

        Rect::from_xywh(x, y, cell_size, cell_size).unwrap()
    }

    pub fn cell_at_pos(board_rect: &Rect, x: f32, y: f32) -> Option<usize> {
        for i in 0..9 {
            let rect = Self::compute_cell_rect(board_rect, i);
            if rect_contains(&rect, x, y) {
                return Some(i);
            }
        }
        None
    }

    pub fn make_human_move(&mut self, cell: usize) -> bool {
        if self.status != GameStatus::Playing || self.current_turn != Player::X {
            return false;
        }
        if cell >= 9 || self.board[cell].is_some() {
            return false;
        }

        self.board[cell] = Some(Player::X);

        if let Some((winner, line)) = check_board_winner(&self.board) {
            self.status = GameStatus::Won(winner, line);
            if winner == Player::X {
                self.score += 1;
                if self.score > self.best {
                    self.best = self.score;
                }
            }
            self.anim_progress = 0.0;
            return true;
        }

        if is_board_full(&self.board) {
            self.status = GameStatus::Draw;
            self.draws += 1;
            self.anim_progress = 0.0;
            return true;
        }

        self.current_turn = Player::O;
        // Natural visual delay for AI thinking
        self.ai_thinking_timer = Some(Duration::from_millis(140));
        true
    }

    pub fn trigger_ai_move(&mut self) -> bool {
        if self.status != GameStatus::Playing || self.current_turn != Player::O {
            return false;
        }

        if let Some(best_cell) = find_best_move(&self.board) {
            self.board[best_cell] = Some(Player::O);

            if let Some((winner, line)) = check_board_winner(&self.board) {
                self.status = GameStatus::Won(winner, line);
                if winner == Player::O {
                    self.ai_wins += 1;
                }
                self.anim_progress = 0.0;
            } else if is_board_full(&self.board) {
                self.status = GameStatus::Draw;
                self.draws += 1;
                self.anim_progress = 0.0;
            } else {
                self.current_turn = Player::X;
            }
            return true;
        }
        false
    }

    pub fn reset_round(&mut self) {
        self.board = [None; 9];
        self.current_turn = Player::X;
        self.status = GameStatus::Playing;
        self.ai_thinking_timer = None;
        self.anim_progress = 0.0;
    }
}

impl Game for GameTicTacToe {
    fn name(&self) -> &'static str {
        "TicTacToe"
    }

    fn icon(&self) -> &'static str {
        "X&O"
    }

    fn ignores_key_repeat(&self) -> bool {
        true
    }

    fn as_any_tictactoe(&self) -> Option<&GameTicTacToe> {
        Some(self)
    }

    fn as_any_mut_tictactoe(&mut self) -> Option<&mut GameTicTacToe> {
        Some(self)
    }

    fn update(&mut self, dt: Duration) -> Schedule {
        if self.is_paused {
            return Schedule::Idle;
        }

        // Animate winning strike or transition
        if self.status != GameStatus::Playing {
            if self.anim_progress < 1.0 {
                self.anim_progress = (self.anim_progress + dt.as_secs_f32() * 3.0).min(1.0);
                return Schedule::Animating;
            }
            return Schedule::Idle;
        }

        // Handle AI thinking timer
        if let Some(mut rem) = self.ai_thinking_timer.take() {
            if dt >= rem {
                self.trigger_ai_move();
                Schedule::Idle
            } else {
                rem -= dt;
                self.ai_thinking_timer = Some(rem);
                Schedule::WakeAfter(rem)
            }
        } else {
            Schedule::Idle
        }
    }

    fn render(
        &self,
        pixmap: &mut PixmapMut,
        rect: &Rect,
        font: Option<&FontEngine>,
        _palette: &NeobrutalistPalette,
        alpha: f32,
        has_focus: bool,
    ) {
        let f = match font {
            Some(f) => f,
            None => return,
        };

        // 1. Board frame & container background
        board::draw_board_frame(pixmap, rect, alpha);

        // 2. Status message in top area of the board
        let status_color = Color::from_rgba8(200, 215, 235, (220.0 * alpha) as u8);
        let status_str = match self.status {
            GameStatus::Playing => {
                if self.current_turn == Player::X {
                    "YOUR TURN (X)".to_string()
                } else {
                    "AI THINKING...".to_string()
                }
            }
            GameStatus::Won(Player::X, _) => "YOU WIN!".to_string(),
            GameStatus::Won(Player::O, _) => "COMPUTER WINS".to_string(),
            GameStatus::Draw => "DRAW - TIE GAME".to_string(),
        };

        let status_w = f.measure_text(&status_str, 10.0, true);
        let status_x = rect.left() + (BOARD_SIZE - status_w) / 2.0;
        let status_y = rect.top() + 24.0;
        f.draw_text(pixmap, &status_str, status_x, status_y, 10.0, status_color, true);

        // 3. Render 3x3 Grid Cells
        for i in 0..9 {
            let cell_rect = Self::compute_cell_rect(rect, i);
            let is_cursor = has_focus && self.status == GameStatus::Playing && self.cursor == i;
            let is_hovered = self.status == GameStatus::Playing && self.hovered_cell == Some(i);

            if let Some(cp) = build_rounded_rect(
                cell_rect.left(),
                cell_rect.top(),
                cell_rect.width(),
                cell_rect.height(),
                6.0,
            ) {
                // Background fill
                let mut p = Paint::default();
                p.anti_alias = true;
                let bg_alpha = if is_cursor || is_hovered {
                    28.0
                } else {
                    12.0
                };
                p.set_color_rgba8(255, 255, 255, (bg_alpha * alpha) as u8);
                pixmap.fill_path(&cp, &p, FillRule::Winding, Transform::identity(), None);

                // Cell border
                let mut stroke = Stroke::default();
                stroke.width = if is_cursor { 1.5 } else { 1.0 };
                let border_alpha = if is_cursor {
                    160.0
                } else if is_hovered {
                    100.0
                } else {
                    35.0
                };
                let mut sp = Paint::default();
                sp.anti_alias = true;
                sp.set_color_rgba8(220, 230, 245, (border_alpha * alpha) as u8);
                pixmap.stroke_path(&cp, &sp, &stroke, Transform::identity(), None);
            }

            // Draw 'X' or 'O' in cell
            let cx = cell_rect.left() + cell_rect.width() / 2.0;
            let cy = cell_rect.top() + cell_rect.height() / 2.0;

            match self.board[i] {
                Some(Player::X) => {
                    // Cross strokes (Coral / Neon Accent)
                    let d = 16.0;
                    let mut pb = PathBuilder::new();
                    pb.move_to(cx - d, cy - d);
                    pb.line_to(cx + d, cy + d);
                    pb.move_to(cx + d, cy - d);
                    pb.line_to(cx - d, cy + d);
                    if let Some(path) = pb.finish() {
                        let mut p = Paint::default();
                        p.anti_alias = true;
                        p.set_color_rgba8(240, 90, 80, (245.0 * alpha) as u8);
                        let mut s = Stroke::default();
                        s.width = 4.0;
                        pixmap.stroke_path(&path, &p, &s, Transform::identity(), None);
                    }
                }
                Some(Player::O) => {
                    // Circle stroke (Golden / Mint Accent)
                    let r = 16.0;
                    let mut pb = PathBuilder::new();
                    // Construct smooth Skia circle using cubic beziers
                    let c = 0.552284749831 * r;
                    pb.move_to(cx, cy - r);
                    pb.cubic_to(cx + c, cy - r, cx + r, cy - c, cx + r, cy);
                    pb.cubic_to(cx + r, cy + c, cx + c, cy + r, cx, cy + r);
                    pb.cubic_to(cx - c, cy + r, cx - r, cy + c, cx - r, cy);
                    pb.cubic_to(cx - r, cy - c, cx - c, cy - r, cx, cy - r);
                    pb.close();
                    if let Some(path) = pb.finish() {
                        let mut p = Paint::default();
                        p.anti_alias = true;
                        p.set_color_rgba8(245, 195, 65, (245.0 * alpha) as u8);
                        let mut s = Stroke::default();
                        s.width = 4.0;
                        pixmap.stroke_path(&path, &p, &s, Transform::identity(), None);
                    }
                }
                None => {}
            }
        }

        // 4. Winning Strike Line
        if let GameStatus::Won(winner, line) = self.status {
            let start_rect = Self::compute_cell_rect(rect, line[0]);
            let end_rect = Self::compute_cell_rect(rect, line[2]);

            let x1 = start_rect.left() + start_rect.width() / 2.0;
            let y1 = start_rect.top() + start_rect.height() / 2.0;
            let x2 = end_rect.left() + end_rect.width() / 2.0;
            let y2 = end_rect.top() + end_rect.height() / 2.0;

            let cur_x2 = x1 + (x2 - x1) * self.anim_progress;
            let cur_y2 = y1 + (y2 - y1) * self.anim_progress;

            let mut pb = PathBuilder::new();
            pb.move_to(x1, y1);
            pb.line_to(cur_x2, cur_y2);
            if let Some(path) = pb.finish() {
                let (r, g, b) = if winner == Player::X {
                    (255, 110, 100)
                } else {
                    (255, 210, 75)
                };

                // Outer glow stroke
                let mut gp = Paint::default();
                gp.anti_alias = true;
                gp.set_color_rgba8(r, g, b, (80.0 * alpha) as u8);
                let mut gs = Stroke::default();
                gs.width = 8.0;
                pixmap.stroke_path(&path, &gp, &gs, Transform::identity(), None);

                // Core stroke
                let mut lp = Paint::default();
                lp.anti_alias = true;
                lp.set_color_rgba8(r, g, b, (255.0 * alpha) as u8);
                let mut ls = Stroke::default();
                ls.width = 4.5;
                pixmap.stroke_path(&path, &lp, &ls, Transform::identity(), None);
            }
        }

        // 5. Game Over Prompt
        if self.status != GameStatus::Playing {
            let prompt_text = "[ Space or Tap to Play Again ]";
            let prompt_w = f.measure_text(prompt_text, 9.0, true);
            let prompt_x = rect.left() + (BOARD_SIZE - prompt_w) / 2.0;
            let prompt_y = rect.top() + BOARD_SIZE - 12.0;
            let prompt_color = Color::from_rgba8(160, 180, 205, (210.0 * alpha) as u8);
            f.draw_text(pixmap, prompt_text, prompt_x, prompt_y, 9.0, prompt_color, true);
        }
    }

    fn on_key(&mut self, event: &KeyEvent, _modifiers: &Modifiers) -> bool {
        if self.is_paused {
            return false;
        }

        // Space, Enter, or 'R' when finished restarts round
        if self.status != GameStatus::Playing {
            if event.keysym == Keysym::space
                || event.keysym == Keysym::Return
                || event.keysym == Keysym::r
                || event.keysym == Keysym::R
            {
                self.reset_round();
                return true;
            }
            return false;
        }

        // 'R' during game also restarts round
        if event.keysym == Keysym::r || event.keysym == Keysym::R {
            self.reset_round();
            return true;
        }

        // Number keys 1..=9 direct cell selection
        let num_cell = match event.keysym {
            Keysym::_1 | Keysym::KP_1 => Some(0),
            Keysym::_2 | Keysym::KP_2 => Some(1),
            Keysym::_3 | Keysym::KP_3 => Some(2),
            Keysym::_4 | Keysym::KP_4 => Some(3),
            Keysym::_5 | Keysym::KP_5 => Some(4),
            Keysym::_6 | Keysym::KP_6 => Some(5),
            Keysym::_7 | Keysym::KP_7 => Some(6),
            Keysym::_8 | Keysym::KP_8 => Some(7),
            Keysym::_9 | Keysym::KP_9 => Some(8),
            _ => None,
        };

        if let Some(cell) = num_cell {
            self.cursor = cell;
            return self.make_human_move(cell);
        }

        // Arrow navigation
        match event.keysym {
            Keysym::Up => {
                if self.cursor >= 3 {
                    self.cursor -= 3;
                    return true;
                }
            }
            Keysym::Down => {
                if self.cursor <= 5 {
                    self.cursor += 3;
                    return true;
                }
            }
            Keysym::Left => {
                if self.cursor % 3 > 0 {
                    self.cursor -= 1;
                    return true;
                }
            }
            Keysym::Right => {
                if self.cursor % 3 < 2 {
                    self.cursor += 1;
                    return true;
                }
            }
            Keysym::Return | Keysym::space => {
                return self.make_human_move(self.cursor);
            }
            _ => {}
        }

        false
    }

    fn on_pointer(&mut self, action: PointerAction, pos: (f32, f32), rect: &Rect) -> bool {
        if self.is_paused {
            return false;
        }

        let (x, y) = pos;
        let inside_board = rect_contains(rect, x, y);

        match action {
            PointerAction::Motion => {
                if inside_board {
                    let new_hover = Self::cell_at_pos(rect, x, y);
                    if new_hover != self.hovered_cell {
                        self.hovered_cell = new_hover;
                        return true;
                    }
                } else if self.hovered_cell.is_some() {
                    self.hovered_cell = None;
                    return true;
                }
            }
            PointerAction::Down => {
                if inside_board {
                    if self.status != GameStatus::Playing {
                        self.reset_round();
                        return true;
                    }
                    if let Some(cell) = Self::cell_at_pos(rect, x, y) {
                        self.cursor = cell;
                        return self.make_human_move(cell);
                    }
                }
            }
            PointerAction::Up | PointerAction::Cancel => {
                // Handled on down for immediate crisp response
            }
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
        self.reset_round();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_minimax_immediate_win() {
        // Computer (O) has 2 in a row and should take the winning cell 2
        let mut board = [None; 9];
        board[0] = Some(Player::O);
        board[1] = Some(Player::O);
        board[3] = Some(Player::X);
        board[4] = Some(Player::X);

        let best = find_best_move(&board);
        assert_eq!(best, Some(2));
    }

    #[test]
    fn test_minimax_blocks_human_win() {
        // Human (X) has 2 in a row at 0, 1. AI must block at 2.
        let mut board = [None; 9];
        board[0] = Some(Player::X);
        board[1] = Some(Player::X);
        board[4] = Some(Player::O);

        let best = find_best_move(&board);
        assert_eq!(best, Some(2));
    }

    #[test]
    fn test_minimax_blocks_diagonal_win() {
        // Human (X) has 0 and 4. AI must block at 8.
        let mut board = [None; 9];
        board[0] = Some(Player::X);
        board[4] = Some(Player::X);
        board[2] = Some(Player::O);

        let best = find_best_move(&board);
        assert_eq!(best, Some(8));
    }

    #[test]
    fn test_minimax_never_loses_against_random_play() {
        // Simulate multiple games where human makes random legal moves and AI plays minimax.
        // AI must never lose (status must be Won(Player::O) or Draw).
        for seed in 0..100 {
            let mut game = GameTicTacToe::new(None);
            let mut rng_state: u64 = seed as u64 + 101;

            while game.status == GameStatus::Playing {
                if game.current_turn == Player::X {
                    let mut empty_cells = Vec::new();
                    for i in 0..9 {
                        if game.board[i].is_none() {
                            empty_cells.push(i);
                        }
                    }
                    if empty_cells.is_empty() {
                        break;
                    }
                    rng_state = (rng_state.wrapping_mul(1664525).wrapping_add(1013904223)) & 0xFFFFFFFF;
                    let pick = empty_cells[(rng_state as usize) % empty_cells.len()];
                    game.make_human_move(pick);
                } else {
                    assert!(game.trigger_ai_move());
                }
            }

            assert_ne!(
                game.status,
                GameStatus::Won(Player::X, [0, 0, 0]),
                "AI must never lose against any move sequence!"
            );
            assert!(
                matches!(game.status, GameStatus::Won(Player::O, _) | GameStatus::Draw),
                "AI game must end in AI victory or Draw"
            );
        }
    }

    #[test]
    fn test_key_controls_and_numpad() {
        let mut game = GameTicTacToe::new(None);
        let dummy_mods = Modifiers::default();

        // Numpad 5 moves to center (cell 4) and places X
        let key_5 = KeyEvent {
            time: 0,
            raw_code: 0,
            keysym: Keysym::_5,
            utf8: None,
        };
        assert!(game.on_key(&key_5, &dummy_mods));
        assert_eq!(game.board[4], Some(Player::X));
        assert_eq!(game.current_turn, Player::O);
    }

    #[test]
    fn test_pointer_hit_cell() {
        let board_rect = Rect::from_xywh(50.0, 50.0, 246.0, 246.0).unwrap();
        let cell4_rect = GameTicTacToe::compute_cell_rect(&board_rect, 4);

        let cell = GameTicTacToe::cell_at_pos(
            &board_rect,
            cell4_rect.left() + 10.0,
            cell4_rect.top() + 10.0,
        );
        assert_eq!(cell, Some(4));
    }
}
