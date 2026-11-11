use std::time::{Duration, Instant};
use tiny_skia::{Color, FillRule, Paint, PixmapMut, Rect, Stroke, Transform};

use smithay_client_toolkit::seat::keyboard::{KeyEvent, Keysym, Modifiers};

use crate::theme::NeobrutalistPalette;
use crate::widgets::draw::{build_rounded_rect, rect_contains, FontEngine};
use super::{Game, PointerAction, Schedule};

pub fn quadratic_ease_out(t: f32) -> f32 {
    let inv = 1.0 - t.clamp(0.0, 1.0);
    1.0 - inv * inv
}

pub struct Rng {
    state: u64,
}

impl Rng {
    pub fn new_seeded(seed: u64) -> Self {
        Self {
            state: if seed == 0 { 0x853c49e6748fea9b } else { seed },
        }
    }

    pub fn from_entropy() -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(1234567);
        let pid = std::process::id() as u64;
        Self::new_seeded(nanos ^ (pid << 32))
    }

    pub fn next_u64(&mut self) -> u64 {
        let mut x = self.state;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.state = x;
        x
    }

    pub fn next_bounded(&mut self, bound: usize) -> usize {
        if bound == 0 {
            return 0;
        }
        (self.next_u64() % (bound as u64)) as usize
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Up,
    Down,
    Left,
    Right,
}

#[derive(Clone, Copy, Debug)]
pub struct TileAnim {
    pub from_r: usize,
    pub from_c: usize,
    pub to_r: usize,
    pub to_c: usize,
    pub value: u32,
    pub is_merge_dest: bool,
}

pub struct Game2048 {
    pub grid: [[u32; 4]; 4],
    pub score: u32,
    pub best_score: u32,
    pub game_over: bool,
    pub has_won: bool,
    pub win_banner_dismissed: bool,
    pub show_win_banner: bool,
    pub is_paused: bool,
    pub rng: Rng,
    pub anim_start: Option<Instant>,
    pub anim_duration: Duration,
    pub animations: Vec<TileAnim>,
    pub new_tile_pos: Option<(usize, usize)>,
    pub drag_start: Option<(f32, f32)>,
    pub swipe_fired: bool,
}

impl Game2048 {
    pub fn new(best_score: u32) -> Self {
        let mut game = Self {
            grid: [[0; 4]; 4],
            score: 0,
            best_score,
            game_over: false,
            has_won: false,
            win_banner_dismissed: false,
            show_win_banner: false,
            is_paused: false,
            rng: Rng::from_entropy(),
            anim_start: None,
            anim_duration: Duration::from_millis(100),
            animations: Vec::new(),
            new_tile_pos: None,
            drag_start: None,
            swipe_fired: false,
        };
        game.spawn_random_tile();
        game.spawn_random_tile();
        game
    }

    pub fn new_with_rng(best_score: u32, rng: Rng) -> Self {
        let mut game = Self {
            grid: [[0; 4]; 4],
            score: 0,
            best_score,
            game_over: false,
            has_won: false,
            win_banner_dismissed: false,
            show_win_banner: false,
            is_paused: false,
            rng,
            anim_start: None,
            anim_duration: Duration::from_millis(100),
            animations: Vec::new(),
            new_tile_pos: None,
            drag_start: None,
            swipe_fired: false,
        };
        game.spawn_random_tile();
        game.spawn_random_tile();
        game
    }

    pub fn empty_cells(&self) -> Vec<(usize, usize)> {
        let mut cells = Vec::new();
        for r in 0..4 {
            for c in 0..4 {
                if self.grid[r][c] == 0 {
                    cells.push((r, c));
                }
            }
        }
        cells
    }

    pub fn spawn_random_tile(&mut self) -> Option<(usize, usize)> {
        let empty = self.empty_cells();
        if empty.is_empty() {
            return None;
        }
        let idx = self.rng.next_bounded(empty.len());
        let (r, c) = empty[idx];
        // 90% chance of 2, 10% chance of 4
        let val = if self.rng.next_bounded(10) == 0 { 4 } else { 2 };
        self.grid[r][c] = val;
        Some((r, c))
    }

    /// Finishes any active animation immediately.
    pub fn is_animating(&self) -> bool {
        self.anim_start.is_some() && !self.animations.is_empty()
    }

    pub fn finish_animation_instantly(&mut self) {
        if self.anim_start.is_some() {
            self.anim_start = None;
            self.animations.clear();
            self.new_tile_pos = None;
        }
    }

    /// Makes a move in the specified direction.
    /// Returns true if the board changed.
    pub fn make_move(&mut self, dir: Direction) -> bool {
        if self.game_over {
            return false;
        }

        // If an animation is in progress, finish it immediately before applying next move
        self.finish_animation_instantly();

        let (changed, score_inc, anims) = move_board(&self.grid, dir);
        if !changed {
            return false;
        }

        // Update score
        self.score += score_inc;
        if self.score > self.best_score {
            self.best_score = self.score;
        }

        // Apply new grid directly
        let new_grid = apply_move_grid(&self.grid, dir);
        self.grid = new_grid;

        // Check for 2048 win
        if !self.has_won && !self.win_banner_dismissed {
            for r in 0..4 {
                for c in 0..4 {
                    if self.grid[r][c] >= 2048 {
                        self.has_won = true;
                        self.show_win_banner = true;
                        break;
                    }
                }
            }
        }

        // Spawn new tile
        self.new_tile_pos = self.spawn_random_tile();

        // Check game over
        self.game_over = check_game_over(&self.grid);

        // Start visual 100ms slide/merge animation
        self.animations = anims;
        self.anim_start = Some(Instant::now());

        true
    }

    pub fn handle_swipe(&mut self, dx: f32, dy: f32) -> bool {
        if dx.abs() > dy.abs() {
            if dx > 0.0 {
                self.make_move(Direction::Right)
            } else {
                self.make_move(Direction::Left)
            }
        } else if dy > 0.0 {
            self.make_move(Direction::Down)
        } else {
            self.make_move(Direction::Up)
        }
    }

    pub fn dismiss_win_banner(&mut self) {
        self.show_win_banner = false;
        self.win_banner_dismissed = true;
    }
}

#[allow(clippy::needless_range_loop)]
pub fn move_board(
    grid: &[[u32; 4]; 4],
    dir: Direction,
) -> (bool, u32, Vec<TileAnim>) {
    let mut changed = false;
    let mut score_inc = 0;
    let mut anims = Vec::new();

    match dir {
        Direction::Left => {
            for r in 0..4 {
                let (ch, sc, mut row_anims) = slide_and_merge_line(
                    &[grid[r][0], grid[r][1], grid[r][2], grid[r][3]],
                    |from, to, val, is_merge| TileAnim {
                        from_r: r,
                        from_c: from,
                        to_r: r,
                        to_c: to,
                        value: val,
                        is_merge_dest: is_merge,
                    },
                );
                if ch {
                    changed = true;
                }
                score_inc += sc;
                anims.append(&mut row_anims);
            }
        }
        Direction::Right => {
            for r in 0..4 {
                let (ch, sc, mut row_anims) = slide_and_merge_line(
                    &[grid[r][3], grid[r][2], grid[r][1], grid[r][0]],
                    |from, to, val, is_merge| TileAnim {
                        from_r: r,
                        from_c: 3 - from,
                        to_r: r,
                        to_c: 3 - to,
                        value: val,
                        is_merge_dest: is_merge,
                    },
                );
                if ch {
                    changed = true;
                }
                score_inc += sc;
                anims.append(&mut row_anims);
            }
        }
        Direction::Up => {
            for c in 0..4 {
                let (ch, sc, mut col_anims) = slide_and_merge_line(
                    &[grid[0][c], grid[1][c], grid[2][c], grid[3][c]],
                    |from, to, val, is_merge| TileAnim {
                        from_r: from,
                        from_c: c,
                        to_r: to,
                        to_c: c,
                        value: val,
                        is_merge_dest: is_merge,
                    },
                );
                if ch {
                    changed = true;
                }
                score_inc += sc;
                anims.append(&mut col_anims);
            }
        }
        Direction::Down => {
            for c in 0..4 {
                let (ch, sc, mut col_anims) = slide_and_merge_line(
                    &[grid[3][c], grid[2][c], grid[1][c], grid[0][c]],
                    |from, to, val, is_merge| TileAnim {
                        from_r: 3 - from,
                        from_c: c,
                        to_r: 3 - to,
                        to_c: c,
                        value: val,
                        is_merge_dest: is_merge,
                    },
                );
                if ch {
                    changed = true;
                }
                score_inc += sc;
                anims.append(&mut col_anims);
            }
        }
    }

    (changed, score_inc, anims)
}

fn apply_move_grid(grid: &[[u32; 4]; 4], dir: Direction) -> [[u32; 4]; 4] {
    let mut out = [[0; 4]; 4];
    match dir {
        Direction::Left => {
            for r in 0..4 {
                let res = slide_and_merge_values([grid[r][0], grid[r][1], grid[r][2], grid[r][3]]);
                out[r] = res;
            }
        }
        Direction::Right => {
            for r in 0..4 {
                let res = slide_and_merge_values([grid[r][3], grid[r][2], grid[r][1], grid[r][0]]);
                out[r][3] = res[0];
                out[r][2] = res[1];
                out[r][1] = res[2];
                out[r][0] = res[3];
            }
        }
        Direction::Up => {
            for c in 0..4 {
                let res = slide_and_merge_values([grid[0][c], grid[1][c], grid[2][c], grid[3][c]]);
                out[0][c] = res[0];
                out[1][c] = res[1];
                out[2][c] = res[2];
                out[3][c] = res[3];
            }
        }
        Direction::Down => {
            for c in 0..4 {
                let res = slide_and_merge_values([grid[3][c], grid[2][c], grid[1][c], grid[0][c]]);
                out[3][c] = res[0];
                out[2][c] = res[1];
                out[1][c] = res[2];
                out[0][c] = res[3];
            }
        }
    }
    out
}

pub fn slide_and_merge_values(line: [u32; 4]) -> [u32; 4] {
    let mut non_zero = Vec::new();
    for &x in &line {
        if x != 0 {
            non_zero.push(x);
        }
    }

    let mut result = Vec::new();
    let mut i = 0;
    while i < non_zero.len() {
        if i + 1 < non_zero.len() && non_zero[i] == non_zero[i + 1] {
            result.push(non_zero[i] * 2);
            i += 2; // Each tile merges once per move!
        } else {
            result.push(non_zero[i]);
            i += 1;
        }
    }

    let mut out = [0; 4];
    for (idx, &val) in result.iter().enumerate() {
        if idx < 4 {
            out[idx] = val;
        }
    }
    out
}

fn slide_and_merge_line<F>(
    line: &[u32; 4],
    make_anim: F,
) -> (bool, u32, Vec<TileAnim>)
where
    F: Fn(usize, usize, u32, bool) -> TileAnim,
{
    let mut non_zero: Vec<(usize, u32)> = Vec::new();
    for (idx, &val) in line.iter().enumerate() {
        if val != 0 {
            non_zero.push((idx, val));
        }
    }

    let mut score_inc = 0;
    let mut anims = Vec::new();
    let mut target_idx = 0;
    let mut changed = false;

    let mut i = 0;
    while i < non_zero.len() {
        let (pos1, val1) = non_zero[i];
        if i + 1 < non_zero.len() && non_zero[i + 1].1 == val1 {
            let (pos2, _) = non_zero[i + 1];
            let merged_val = val1 * 2;
            score_inc += merged_val;
            changed = true;

            anims.push(make_anim(pos1, target_idx, val1, false));
            anims.push(make_anim(pos2, target_idx, val1, true));

            target_idx += 1;
            i += 2;
        } else {
            if pos1 != target_idx {
                changed = true;
            }
            anims.push(make_anim(pos1, target_idx, val1, false));
            target_idx += 1;
            i += 1;
        }
    }

    (changed, score_inc, anims)
}

#[allow(clippy::needless_range_loop)]
pub fn check_game_over(grid: &[[u32; 4]; 4]) -> bool {
    // If any cell is empty, game is not over
    for r in 0..4 {
        for c in 0..4 {
            if grid[r][c] == 0 {
                return false;
            }
        }
    }
    // Check horizontal neighbors
    for r in 0..4 {
        for c in 0..3 {
            if grid[r][c] == grid[r][c + 1] {
                return false;
            }
        }
    }
    // Check vertical neighbors
    for r in 0..3 {
        for c in 0..4 {
            if grid[r][c] == grid[r + 1][c] {
                return false;
            }
        }
    }
    true
}

impl Game for Game2048 {
    fn name(&self) -> &'static str {
        "2048"
    }

    fn icon(&self) -> &'static str {
        "2048"
    }

    fn update(&mut self, _dt: Duration) -> Schedule {
        if self.is_paused {
            return Schedule::Idle;
        }

        if std::env::var_os("CURVED_SIDEBAR_CONTINUOUS_ANIM").is_some() {
            return Schedule::Animating;
        }

        if let Some(start) = self.anim_start {
            let elapsed = start.elapsed();
            if elapsed < self.anim_duration {
                Schedule::Animating
            } else {
                self.anim_start = None;
                self.animations.clear();
                self.new_tile_pos = None;
                Schedule::Idle
            }
        } else {
            Schedule::Idle
        }
    }

    fn on_key(&mut self, event: &KeyEvent, _modifiers: &Modifiers) -> bool {
        if self.is_paused {
            return false;
        }

        // Restart with R
        if event.keysym == Keysym::r || event.keysym == Keysym::R {
            self.restart();
            return true;
        }

        // Directions
        let dir = match event.keysym {
            Keysym::Up | Keysym::w | Keysym::W => Some(Direction::Up),
            Keysym::Down | Keysym::s | Keysym::S => Some(Direction::Down),
            Keysym::Left | Keysym::a | Keysym::A => Some(Direction::Left),
            Keysym::Right | Keysym::d | Keysym::D => Some(Direction::Right),
            _ => None,
        };

        if let Some(d) = dir {
            self.make_move(d)
        } else {
            false
        }
    }

    fn on_pointer(&mut self, action: PointerAction, pos: (f32, f32), rect: &Rect) -> bool {
        if self.is_paused {
            return false;
        }

        match action {
            PointerAction::Down => {
                if rect_contains(rect, pos.0, pos.1) {
                    self.drag_start = Some(pos);
                    self.swipe_fired = false;
                }
                false
            }
            PointerAction::Motion => {
                if let Some(start) = self.drag_start {
                    if !self.swipe_fired {
                        let dx = pos.0 - start.0;
                        let dy = pos.1 - start.1;
                        if dx.abs() >= 28.0 || dy.abs() >= 28.0 {
                            self.swipe_fired = true;
                            return self.handle_swipe(dx, dy);
                        }
                    }
                }
                false
            }
            PointerAction::Up => {
                let handled = if let Some(start) = self.drag_start {
                    if !self.swipe_fired {
                        let dx = pos.0 - start.0;
                        let dy = pos.1 - start.1;
                        if dx.abs() >= 28.0 || dy.abs() >= 28.0 {
                            self.handle_swipe(dx, dy)
                        } else {
                            false
                        }
                    } else {
                        false
                    }
                } else {
                    false
                };
                self.drag_start = None;
                self.swipe_fired = false;
                handled
            }
            PointerAction::Cancel => {
                self.drag_start = None;
                self.swipe_fired = false;
                false
            }
        }
    }

    fn pause(&mut self) {
        self.is_paused = true;
        self.drag_start = None;
        self.swipe_fired = false;
    }

    fn resume(&mut self) {
        self.is_paused = false;
    }

    fn score(&self) -> u32 {
        self.score
    }

    fn best(&self) -> u32 {
        self.best_score
    }

    fn restart(&mut self) {
        self.grid = [[0; 4]; 4];
        self.score = 0;
        self.game_over = false;
        self.has_won = false;
        self.win_banner_dismissed = false;
        self.show_win_banner = false;
        self.anim_start = None;
        self.animations.clear();
        self.new_tile_pos = None;
        self.drag_start = None;
        self.swipe_fired = false;
        self.spawn_random_tile();
        self.spawn_random_tile();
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
        let board_x = rect.left();
        let board_y = rect.top();
        let board_w = rect.width();
        let board_h = rect.height();

        // 1. Board background container (246 x 246 px)
        if let Some(bg_p) = build_rounded_rect(board_x, board_y, board_w, board_h, 8.0) {
            let mut bg_paint = Paint::default();
            bg_paint.anti_alias = true;
            bg_paint.set_color_rgba8(22, 26, 36, (240.0 * alpha) as u8);
            pixmap.fill_path(&bg_p, &bg_paint, FillRule::Winding, Transform::identity(), None);

            let mut border = Paint::default();
            border.anti_alias = true;
            border.set_color_rgba8(50, 58, 76, (200.0 * alpha) as u8);
            let mut stroke = Stroke::default();
            stroke.width = 1.2;
            pixmap.stroke_path(&bg_p, &border, &stroke, Transform::identity(), None);
        }

        // Cell layout parameters: 4 rows x 4 cols, pad = 6.0, gap = 6.0, cell = 54.0
        let pad = 6.0;
        let gap = 6.0;
        let cell_size = 54.0;

        // 2. Draw empty cell backgrounds
        for r in 0..4 {
            for c in 0..4 {
                let cx = board_x + pad + c as f32 * (cell_size + gap);
                let cy = board_y + pad + r as f32 * (cell_size + gap);
                if let Some(cell_p) = build_rounded_rect(cx, cy, cell_size, cell_size, 6.0) {
                    let mut cell_paint = Paint::default();
                    cell_paint.anti_alias = true;
                    cell_paint.set_color_rgba8(35, 42, 56, (140.0 * alpha) as u8);
                    pixmap.fill_path(&cell_p, &cell_paint, FillRule::Winding, Transform::identity(), None);
                }
            }
        }

        let f = match font {
            Some(engine) => engine,
            None => return,
        };

        // 3. Draw active tiles
        // If animating, interpolate positions
        let anim_progress = if let Some(start) = self.anim_start {
            let elapsed = start.elapsed().as_secs_f32();
            (elapsed / self.anim_duration.as_secs_f32()).clamp(0.0, 1.0)
        } else {
            1.0
        };
        let t = quadratic_ease_out(anim_progress);

        if self.anim_start.is_some() && !self.animations.is_empty() {
            // Render animated sliding tiles
            for anim in &self.animations {
                let start_x = board_x + pad + anim.from_c as f32 * (cell_size + gap);
                let start_y = board_y + pad + anim.from_r as f32 * (cell_size + gap);
                let end_x = board_x + pad + anim.to_c as f32 * (cell_size + gap);
                let end_y = board_y + pad + anim.to_r as f32 * (cell_size + gap);

                let cur_x = (1.0 - t) * start_x + t * end_x;
                let cur_y = (1.0 - t) * start_y + t * end_y;

                render_single_tile(pixmap, cur_x, cur_y, cell_size, anim.value, f, alpha, 1.0);
            }
        } else {
            // Render static tiles
            for r in 0..4 {
                for c in 0..4 {
                    let val = self.grid[r][c];
                    if val != 0 {
                        let cx = board_x + pad + c as f32 * (cell_size + gap);
                        let cy = board_y + pad + r as f32 * (cell_size + gap);
                        render_single_tile(pixmap, cx, cy, cell_size, val, f, alpha, 1.0);
                    }
                }
            }
        }

        // 4. Focus fallback banner: if !has_focus, display "click to enable keys" hint
        if !has_focus && !self.game_over && !self.show_win_banner {
            let hint_y = board_y + board_h / 2.0 - 14.0;
            if let Some(banner_p) = build_rounded_rect(board_x + 16.0, hint_y, board_w - 32.0, 28.0, 5.0) {
                let mut p = Paint::default();
                p.anti_alias = true;
                p.set_color_rgba8(18, 22, 32, (230.0 * alpha) as u8);
                pixmap.fill_path(&banner_p, &p, FillRule::Winding, Transform::identity(), None);

                let mut stroke = Stroke::default();
                stroke.width = 1.0;
                let mut sp = Paint::default();
                sp.anti_alias = true;
                let ar = (palette.accent_primary.red() * 255.0) as u8;
                let ag = (palette.accent_primary.green() * 255.0) as u8;
                let ab = (palette.accent_primary.blue() * 255.0) as u8;
                sp.set_color_rgba8(ar, ag, ab, (220.0 * alpha) as u8);
                pixmap.stroke_path(&banner_p, &sp, &stroke, Transform::identity(), None);

                let hint = "click to enable keys";
                let text_w = f.measure_text(hint, 10.0, true);
                let text_x = board_x + (board_w - text_w) / 2.0;
                f.draw_text(
                    pixmap,
                    hint,
                    text_x,
                    hint_y + 18.0,
                    10.0,
                    Color::from_rgba8(230, 240, 255, (240.0 * alpha) as u8),
                    true,
                );
            }
        }

        // 5. Win banner (2048 reached)
        if self.show_win_banner {
            render_overlay_banner(
                pixmap,
                board_x,
                board_y,
                board_w,
                board_h,
                "YOU REACHED 2048!",
                "[KEEP GOING]",
                "[RETRY]",
                palette,
                f,
                alpha,
            );
        } else if self.game_over {
            // 6. Game Over overlay
            render_overlay_banner(
                pixmap,
                board_x,
                board_y,
                board_w,
                board_h,
                "GAME OVER",
                "[RETRY]",
                "",
                palette,
                f,
                alpha,
            );
        } else if !has_focus {
            // 7. Focus fallback hint
            render_focus_hint(pixmap, board_x, board_y, board_w, board_h, f, alpha);
        }
    }

    fn as_any_2048(&self) -> Option<&Game2048> {
        Some(self)
    }

    fn as_any_mut_2048(&mut self) -> Option<&mut Game2048> {
        Some(self)
    }
}

fn render_focus_hint(
    pixmap: &mut PixmapMut,
    x: f32,
    y: f32,
    w: f32,
    _h: f32,
    f: &FontEngine,
    alpha: f32,
) {
    let hint = "click to enable keys";
    let text_w = f.measure_text(hint, 11.0, false);
    let pill_w = text_w + 20.0;
    let pill_h = 24.0;
    let pill_x = x + (w - pill_w) / 2.0;
    let pill_y = y + 8.0;

    if let Some(pill_p) = build_rounded_rect(pill_x, pill_y, pill_w, pill_h, 6.0) {
        let mut p = Paint::default();
        p.anti_alias = true;
        p.set_color_rgba8(20, 24, 34, (230.0 * alpha) as u8);
        pixmap.fill_path(&pill_p, &p, FillRule::Winding, Transform::identity(), None);

        let mut stroke_paint = Paint::default();
        stroke_paint.anti_alias = true;
        stroke_paint.set_color_rgba8(100, 115, 145, (160.0 * alpha) as u8);
        let mut stroke = Stroke::default();
        stroke.width = 1.0;
        pixmap.stroke_path(&pill_p, &stroke_paint, &stroke, Transform::identity(), None);
    }

    f.draw_text(
        pixmap,
        hint,
        pill_x + 10.0,
        pill_y + 4.5,
        11.0,
        Color::from_rgba8(200, 210, 230, (230.0 * alpha) as u8),
        false,
    );
}

fn render_single_tile(
    pixmap: &mut PixmapMut,
    x: f32,
    y: f32,
    size: f32,
    value: u32,
    f: &FontEngine,
    alpha: f32,
    scale: f32,
) {
    let scaled_size = size * scale;
    let sx = x + (size - scaled_size) / 2.0;
    let sy = y + (size - scaled_size) / 2.0;

    let (bg_color, text_color) = tile_colors(value);

    if let Some(tile_p) = build_rounded_rect(sx, sy, scaled_size, scaled_size, 6.0 * scale) {
        let mut paint = Paint::default();
        paint.anti_alias = true;
        let (r, g, b) = bg_color;
        paint.set_color_rgba8(r, g, b, (255.0 * alpha) as u8);
        pixmap.fill_path(&tile_p, &paint, FillRule::Winding, Transform::identity(), None);
    }

    let val_str = value.to_string();
    let char_count = val_str.len();

    // Scale font size dynamically for 4+ digits
    let font_size = match char_count {
        1 | 2 => 20.0,
        3 => 17.0,
        4 => 13.5,
        5 => 11.0,
        _ => 9.5,
    };

    let text_w = f.measure_text(&val_str, font_size, true);
    let tx = sx + (scaled_size - text_w) / 2.0;
    let ty = sy + scaled_size / 2.0 + font_size * 0.36;

    let (tr, tg, tb) = text_color;
    f.draw_text(
        pixmap,
        &val_str,
        tx,
        ty,
        font_size,
        Color::from_rgba8(tr, tg, tb, (255.0 * alpha) as u8),
        true,
    );
}

fn tile_colors(val: u32) -> ((u8, u8, u8), (u8, u8, u8)) {
    match val {
        2 => ((238, 228, 218), (45, 50, 60)),
        4 => ((237, 224, 200), (45, 50, 60)),
        8 => ((242, 177, 121), (255, 255, 255)),
        16 => ((245, 149, 99), (255, 255, 255)),
        32 => ((246, 124, 95), (255, 255, 255)),
        64 => ((246, 94, 59), (255, 255, 255)),
        128 => ((237, 207, 114), (255, 255, 255)),
        256 => ((237, 204, 97), (255, 255, 255)),
        512 => ((237, 200, 80), (255, 255, 255)),
        1024 => ((237, 197, 63), (255, 255, 255)),
        2048 => ((237, 194, 46), (255, 255, 255)),
        4096 => ((180, 85, 220), (255, 255, 255)),
        8192 => ((140, 65, 200), (255, 255, 255)),
        _ => ((90, 50, 150), (255, 255, 255)),
    }
}

fn render_overlay_banner(
    pixmap: &mut PixmapMut,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    title: &str,
    btn1: &str,
    btn2: &str,
    palette: &NeobrutalistPalette,
    f: &FontEngine,
    alpha: f32,
) {
    // Backdrop
    if let Some(rect_p) = build_rounded_rect(x, y, w, h, 8.0) {
        let mut p = Paint::default();
        p.anti_alias = true;
        p.set_color_rgba8(16, 20, 28, (220.0 * alpha) as u8);
        pixmap.fill_path(&rect_p, &p, FillRule::Winding, Transform::identity(), None);
    }

    // Title
    let title_w = f.measure_text(title, 14.0, true);
    let tx = x + (w - title_w) / 2.0;
    let ty = y + h / 2.0 - 18.0;
    f.draw_text(
        pixmap,
        title,
        tx,
        ty,
        14.0,
        Color::from_rgba8(240, 245, 255, (255.0 * alpha) as u8),
        true,
    );

    // Button 1
    if !btn1.is_empty() {
        let b1_w = 96.0;
        let b1_h = 26.0;
        let b1_x = if btn2.is_empty() {
            x + (w - b1_w) / 2.0
        } else {
            x + w / 2.0 - b1_w - 6.0
        };
        let b1_y = y + h / 2.0 + 8.0;

        if let Some(b1_p) = build_rounded_rect(b1_x, b1_y, b1_w, b1_h, 5.0) {
            let mut bp = Paint::default();
            bp.anti_alias = true;
            let ar = (palette.accent_primary.red() * 255.0) as u8;
            let ag = (palette.accent_primary.green() * 255.0) as u8;
            let ab = (palette.accent_primary.blue() * 255.0) as u8;
            bp.set_color_rgba8(ar, ag, ab, (240.0 * alpha) as u8);
            pixmap.fill_path(&b1_p, &bp, FillRule::Winding, Transform::identity(), None);

            let txt_w = f.measure_text(btn1, 10.0, true);
            f.draw_text(
                pixmap,
                btn1,
                b1_x + (b1_w - txt_w) / 2.0,
                b1_y + 17.5,
                10.0,
                Color::from_rgba8(20, 25, 35, (255.0 * alpha) as u8),
                true,
            );
        }
    }

    // Button 2
    if !btn2.is_empty() {
        let b2_w = 80.0;
        let b2_h = 26.0;
        let b2_x = x + w / 2.0 + 6.0;
        let b2_y = y + h / 2.0 + 8.0;

        if let Some(b2_p) = build_rounded_rect(b2_x, b2_y, b2_w, b2_h, 5.0) {
            let mut bp = Paint::default();
            bp.anti_alias = true;
            bp.set_color_rgba8(60, 70, 90, (230.0 * alpha) as u8);
            pixmap.fill_path(&b2_p, &bp, FillRule::Winding, Transform::identity(), None);

            let txt_w = f.measure_text(btn2, 10.0, true);
            f.draw_text(
                pixmap,
                btn2,
                b2_x + (b2_w - txt_w) / 2.0,
                b2_y + 17.5,
                10.0,
                Color::from_rgba8(230, 240, 255, (255.0 * alpha) as u8),
                true,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_slide_and_merge_rules() {
        // [2, 2, 2, 2] -> [4, 4, 0, 0]
        assert_eq!(slide_and_merge_values([2, 2, 2, 2]), [4, 4, 0, 0]);

        // [2, 2, 4, 0] -> [4, 4, 0, 0]
        assert_eq!(slide_and_merge_values([2, 2, 4, 0]), [4, 4, 0, 0]);

        // [4, 4, 8, 0] -> [8, 8, 0, 0]
        assert_eq!(slide_and_merge_values([4, 4, 8, 0]), [8, 8, 0, 0]);

        // Merge once per tile per move
        assert_eq!(slide_and_merge_values([2, 0, 2, 4]), [4, 4, 0, 0]);
        assert_eq!(slide_and_merge_values([4, 2, 2, 0]), [4, 4, 0, 0]);
        assert_eq!(slide_and_merge_values([8, 8, 8, 8]), [16, 16, 0, 0]);
    }

    #[test]
    fn test_move_board_directions_and_score() {
        let grid = [
            [2, 2, 4, 8],
            [0, 0, 0, 0],
            [0, 0, 0, 0],
            [0, 0, 0, 0],
        ];

        let (changed, score, _) = move_board(&grid, Direction::Left);
        assert!(changed);
        assert_eq!(score, 4); // 2 + 2 merged into 4

        let new_grid = apply_move_grid(&grid, Direction::Left);
        assert_eq!(new_grid[0], [4, 4, 8, 0]);

        // If board cannot move in direction, changed is false
        let (ch_up, sc_up, _) = move_board(&grid, Direction::Up);
        assert!(!ch_up);
        assert_eq!(sc_up, 0);
    }

    #[test]
    fn test_game_over_detection() {
        // Full board, no equal neighbors -> game over
        let full_over = [
            [2, 4, 2, 4],
            [4, 2, 4, 2],
            [2, 4, 2, 4],
            [4, 2, 4, 2],
        ];
        assert!(check_game_over(&full_over));

        // Full board, but equal horizontal neighbor -> NOT game over
        let full_not_over_h = [
            [2, 2, 4, 8],
            [4, 2, 4, 2],
            [2, 4, 2, 4],
            [4, 2, 4, 2],
        ];
        assert!(!check_game_over(&full_not_over_h));

        // Full board, but equal vertical neighbor -> NOT game over
        let full_not_over_v = [
            [2, 4, 2, 4],
            [2, 8, 4, 2],
            [4, 2, 8, 4],
            [8, 4, 2, 8],
        ];
        assert!(!check_game_over(&full_not_over_v));

        // Empty cells present -> NOT game over
        let not_full = [
            [2, 4, 2, 4],
            [4, 0, 4, 2],
            [2, 4, 2, 4],
            [4, 2, 4, 2],
        ];
        assert!(!check_game_over(&not_full));
    }

    #[test]
    fn test_deterministic_rng_spawns() {
        let rng1 = Rng::new_seeded(42);
        let mut game1 = Game2048::new_with_rng(0, rng1);

        let rng2 = Rng::new_seeded(42);
        let mut game2 = Game2048::new_with_rng(0, rng2);

        assert_eq!(game1.grid, game2.grid);

        game1.make_move(Direction::Left);
        game2.make_move(Direction::Left);
        assert_eq!(game1.grid, game2.grid);
    }

    #[test]
    fn test_no_spawn_when_no_change() {
        let grid = [
            [2, 4, 8, 16],
            [0, 0, 0, 0],
            [0, 0, 0, 0],
            [0, 0, 0, 0],
        ];
        let rng = Rng::new_seeded(123);
        let mut game = Game2048::new_with_rng(0, rng);
        game.grid = grid;

        let moved = game.make_move(Direction::Left);
        assert!(!moved);
        assert_eq!(game.grid, grid); // Board did not change, no tile spawned
    }

    #[test]
    fn test_animation_interruption_no_dropped_inputs() {
        let mut game = Game2048::new_with_rng(0, Rng::new_seeded(99));
        game.grid = [
            [2, 2, 0, 0],
            [0, 0, 0, 0],
            [0, 0, 0, 0],
            [0, 0, 0, 0],
        ];

        // Move 1 starts animation
        assert!(game.make_move(Direction::Left));
        assert!(game.anim_start.is_some());

        // Move 2 arrives during 100ms animation
        assert!(game.make_move(Direction::Down));
        // Instantly finalized previous animation and executed move 2
        assert_eq!(game.grid[0][0], 0);
        assert!(game.grid[3][0] >= 4);
    }

    #[test]
    fn test_swipe_fires_exactly_once_per_gesture_and_cancel_resets() {
        let mut game = Game2048::new_with_rng(0, Rng::new_seeded(1234));
        game.grid = [
            [2, 2, 0, 0],
            [0, 0, 0, 0],
            [0, 0, 0, 0],
            [0, 0, 0, 0],
        ];

        let rect = Rect::from_xywh(10.0, 10.0, 246.0, 246.0).unwrap();

        // 1. Pointer Down
        assert!(!game.on_pointer(PointerAction::Down, (100.0, 100.0), &rect));
        assert_eq!(game.drag_start, Some((100.0, 100.0)));
        assert!(!game.swipe_fired);

        // 2. Motion past 28px threshold -> fires move exactly once
        let moved = game.on_pointer(PointerAction::Motion, (60.0, 100.0), &rect); // dx = -40px
        assert!(moved);
        assert!(game.swipe_fired);
        assert_eq!(game.grid[0][0], 4);

        // 3. Further Motion within the same gesture must NOT fire another move
        let moved_again = game.on_pointer(PointerAction::Motion, (30.0, 100.0), &rect);
        assert!(!moved_again);

        // 4. Pointer Up finishes the stroke
        assert!(!game.on_pointer(PointerAction::Up, (30.0, 100.0), &rect));
        assert!(!game.swipe_fired);
        assert_eq!(game.drag_start, None);

        // 5. Test PointerAction::Cancel resets in-progress gesture
        assert!(!game.on_pointer(PointerAction::Down, (100.0, 100.0), &rect));
        assert_eq!(game.drag_start, Some((100.0, 100.0)));
        assert!(!game.on_pointer(PointerAction::Cancel, (0.0, 0.0), &rect));
        assert_eq!(game.drag_start, None);
        assert!(!game.swipe_fired);

        // Motion after Cancel without Down does nothing
        assert!(!game.on_pointer(PointerAction::Motion, (50.0, 100.0), &rect));
    }

    #[test]
    fn test_win_banner_appears_once_and_keep_going_dismisses() {
        let mut game = Game2048::new_with_rng(0, Rng::new_seeded(777));
        game.grid = [
            [1024, 1024, 0, 0],
            [0, 0, 0, 0],
            [0, 0, 0, 0],
            [0, 0, 0, 0],
        ];

        assert!(!game.has_won);
        assert!(!game.show_win_banner);

        // Merge to reach 2048
        assert!(game.make_move(Direction::Left));
        assert!(game.has_won);
        assert!(game.show_win_banner);

        // Player clicks "Keep Going"
        game.dismiss_win_banner();
        assert!(!game.show_win_banner);
        assert!(game.win_banner_dismissed);

        // Subsequent moves must NOT re-trigger the win banner
        game.grid[1][0] = 2;
        game.grid[1][1] = 2;
        assert!(game.make_move(Direction::Left));
        assert!(!game.show_win_banner, "Win banner must not appear again after Keep Going");
    }
}
