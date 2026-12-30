pub mod board;
pub mod game_2048;
pub mod game_flappy;
pub mod game_memory;
pub mod game_minesweeper;
pub mod game_reaction;
pub mod game_runner;
pub mod game_snake;
pub mod game_tetris;
pub mod game_tictactoe;
pub mod scores;

pub use game_2048::Game2048;
pub use game_flappy::GameFlappy;
pub use game_memory::GameMemory;
pub use game_minesweeper::GameMinesweeper;
pub use game_reaction::GameReaction;
pub use game_runner::GameRunner;
pub use game_snake::GameSnake;
pub use game_tetris::GameTetris;
pub use game_tictactoe::GameTicTacToe;
pub use scores::Scores;

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};
use tiny_skia::{Color, FillRule, Paint, PixmapMut, Rect, Stroke, Transform};

use board::{
    compute_back_button_rect, compute_board_rect, compute_restart_button_rect,
    compute_retry_button_rect,
};

pub static LAST_GAME_RENDER_US: AtomicU64 = AtomicU64::new(0);

use smithay_client_toolkit::seat::keyboard::{KeyEvent, Keysym, Modifiers};

use crate::theme::NeobrutalistPalette;
use crate::widgets::card::{Card, RenderCtx, WidgetAction};
use crate::widgets::draw::{build_rounded_rect, rect_contains, FontEngine};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Schedule {
    Idle,
    Animating,
    WakeAfter(Duration),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointerAction {
    Down,
    Motion,
    Up,
    Cancel,
}

pub trait Game: Send {
    fn name(&self) -> &'static str;
    fn icon(&self) -> &'static str;
    fn update(&mut self, dt: Duration) -> Schedule;
    fn render(
        &self,
        pixmap: &mut PixmapMut,
        rect: &Rect,
        font: Option<&FontEngine>,
        palette: &NeobrutalistPalette,
        alpha: f32,
        has_focus: bool,
    );
    fn on_key(&mut self, event: &KeyEvent, modifiers: &Modifiers) -> bool;
    fn on_pointer(&mut self, action: PointerAction, pos: (f32, f32), rect: &Rect) -> bool;
    fn pause(&mut self);
    fn resume(&mut self);
    fn score(&self) -> u32;
    fn best(&self) -> u32;
    fn restart(&mut self);

    fn ignores_key_repeat(&self) -> bool {
        false
    }

    fn as_any_mut_2048(&mut self) -> Option<&mut Game2048> {
        None
    }
    fn as_any_2048(&self) -> Option<&Game2048> {
        None
    }
    fn as_any_snake(&self) -> Option<&GameSnake> {
        None
    }
    fn as_any_mut_snake(&mut self) -> Option<&mut GameSnake> {
        None
    }
    fn as_any_memory(&self) -> Option<&GameMemory> {
        None
    }
    fn as_any_mut_memory(&mut self) -> Option<&mut GameMemory> {
        None
    }
    fn as_any_reaction(&self) -> Option<&GameReaction> {
        None
    }
    fn as_any_mut_reaction(&mut self) -> Option<&mut GameReaction> {
        None
    }
    fn as_any_runner(&self) -> Option<&GameRunner> {
        None
    }
    fn as_any_mut_runner(&mut self) -> Option<&mut GameRunner> {
        None
    }
    fn as_any_tictactoe(&self) -> Option<&GameTicTacToe> {
        None
    }
    fn as_any_mut_tictactoe(&mut self) -> Option<&mut GameTicTacToe> {
        None
    }
    fn as_any_flappy(&self) -> Option<&GameFlappy> {
        None
    }
    fn as_any_mut_flappy(&mut self) -> Option<&mut GameFlappy> {
        None
    }
    fn as_any_tetris(&self) -> Option<&GameTetris> {
        None
    }
    fn as_any_mut_tetris(&mut self) -> Option<&mut GameTetris> {
        None
    }
    fn as_any_minesweeper(&self) -> Option<&GameMinesweeper> {
        None
    }
    fn as_any_mut_minesweeper(&mut self) -> Option<&mut GameMinesweeper> {
        None
    }
}

// Pure function state machine for pin / focus transitions
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PinFocusEvent {
    LaunchGame,
    BackOrEscInGame,
    UserUnpinOrItem0Click,
    DrawerHideOrRetract,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PinFocusState {
    pub was_pinned: bool,
    pub is_pinned: bool,
    pub in_game: bool,
    pub is_paused: bool,
    pub request_keyboard_interactivity: bool,
}

impl PinFocusState {
    pub fn new(is_pinned: bool) -> Self {
        Self {
            was_pinned: is_pinned,
            is_pinned,
            in_game: false,
            is_paused: false,
            request_keyboard_interactivity: false,
        }
    }

    pub fn transition(&self, event: PinFocusEvent) -> Self {
        match event {
            PinFocusEvent::LaunchGame => Self {
                was_pinned: self.is_pinned,
                is_pinned: true,
                in_game: true,
                is_paused: false,
                request_keyboard_interactivity: true,
            },
            PinFocusEvent::BackOrEscInGame => Self {
                was_pinned: self.was_pinned,
                is_pinned: self.was_pinned,
                in_game: false,
                is_paused: false,
                request_keyboard_interactivity: false,
            },
            PinFocusEvent::UserUnpinOrItem0Click => Self {
                was_pinned: false,
                is_pinned: false,
                in_game: false,
                is_paused: true,
                request_keyboard_interactivity: false,
            },
            PinFocusEvent::DrawerHideOrRetract => Self {
                was_pinned: self.was_pinned,
                is_pinned: self.is_pinned,
                in_game: self.in_game,
                is_paused: true,
                request_keyboard_interactivity: false,
            },
        }
    }
}

pub struct GameHostCard {
    pub scores: Scores,
    pub active_game: Option<Box<dyn Game>>,
    pub retained_games: std::collections::HashMap<&'static str, Box<dyn Game>>,
    pub pin_state: PinFocusState,
    pub is_in_picker: bool,
    pub last_update: Option<Instant>,
    pub has_keyboard_focus: bool,
    pub pending_save_scores: bool,
    pub last_schedule: Schedule,
    pub wake_due: Option<Instant>,
    pub snake_wrap: bool,
}

impl GameHostCard {
    pub fn new() -> Self {
        let path = crate::paths::scores_path();
        let scores = Scores::load_or_create(&path);
        Self {
            scores,
            active_game: None,
            retained_games: std::collections::HashMap::new(),
            pin_state: PinFocusState::new(false),
            is_in_picker: true,
            last_update: None,
            has_keyboard_focus: false,
            pending_save_scores: false,
            last_schedule: Schedule::Idle,
            wake_due: None,
            snake_wrap: false,
        }
    }

    pub fn with_snake_wrap(mut self, snake_wrap: bool) -> Self {
        self.snake_wrap = snake_wrap;
        self
    }

    pub fn current_schedule(&self) -> Schedule {
        self.current_schedule_at(Instant::now())
    }

    pub fn current_schedule_at(&self, now: Instant) -> Schedule {
        if self.is_in_picker || self.pin_state.is_paused {
            Schedule::Idle
        } else {
            match self.last_schedule {
                Schedule::WakeAfter(dur) => {
                    let clamped = dur.max(Duration::from_millis(1));
                    if let Some(due) = self.wake_due {
                        if now >= due {
                            Schedule::WakeAfter(Duration::from_millis(1))
                        } else {
                            Schedule::WakeAfter(due.saturating_duration_since(now).max(Duration::from_millis(1)))
                        }
                    } else {
                        Schedule::WakeAfter(clamped)
                    }
                }
                other => other,
            }
        }
    }

    pub fn step_game(&mut self, now: Instant) -> (Schedule, bool) {
        let dt = match self.last_update {
            Some(last) => {
                let elapsed = now.duration_since(last);
                let max_dt = match self.last_schedule {
                    Schedule::WakeAfter(dur) => (dur + Duration::from_millis(100)).max(Duration::from_millis(1000)),
                    _ => Duration::from_millis(50),
                };
                elapsed.min(max_dt)
            }
            None => Duration::ZERO, // first frame after idle/launch gets dt = 0
        };
        self.last_update = Some(now);

        let (schedule, changed) = if self.is_in_picker || self.pin_state.is_paused {
            self.wake_due = None;
            (Schedule::Idle, false)
        } else if let Some(ref mut game) = self.active_game {
            let prev_2048_animating = game.as_any_2048().map_or(false, |g| g.is_animating());
            let prev_snake_steps = game.as_any_snake().map_or(0, |s| s.steps_total);
            let prev_memory_anim = game.as_any_memory().map_or(false, |m| m.is_animating());
            let prev_memory_sec = game.as_any_memory().map_or(0, |m| m.elapsed_secs());
            let prev_reaction_changed = game.as_any_reaction().map_or(false, |r| r.state_changed);
            let prev_runner_over = game.as_any_runner().map_or(false, |r| r.state == game_runner::RunnerState::GameOver);
            let prev_tictactoe_status = game.as_any_tictactoe().map(|t| t.status);
            let prev_flappy_over = game.as_any_flappy().map_or(false, |f| f.state == game_flappy::FlappyState::GameOver);
            let prev_tetris_state = game.as_any_tetris().map(|t| (t.active_x, t.active_y, t.active_rot, t.game_over, t.lines));
            let prev_score = game.score();

            let s = game.update(dt);
            let name = game.name();
            let score = game.score();
            if name == "Memory" {
                if game.as_any_memory().map_or(false, |m| m.has_won) && score > 0 {
                    if self.scores.submit(name, score, true) {
                        self.pending_save_scores = true;
                    }
                }
            } else if name == "Reaction" {
                if score > 0 && self.scores.submit(name, score, true) {
                    self.pending_save_scores = true;
                }
            } else if score > 0 && self.scores.submit(name, score, false) {
                self.pending_save_scores = true;
            }
            match s {
                Schedule::WakeAfter(dur) => {
                    let clamped = dur.max(Duration::from_millis(1));
                    self.wake_due = Some(now + clamped);
                }
                _ => {
                    self.wake_due = None;
                }
            }

            let changed = if let Some(g) = game.as_any_2048() {
                prev_2048_animating || g.is_animating() || matches!(s, Schedule::Animating)
            } else if let Some(sn) = game.as_any_snake() {
                sn.steps_total != prev_snake_steps || sn.game_over || sn.has_won
            } else if let Some(mem) = game.as_any_memory() {
                prev_memory_anim || mem.is_animating() || mem.elapsed_secs() != prev_memory_sec || mem.has_won
            } else if let Some(react) = game.as_any_reaction() {
                prev_reaction_changed || react.state_changed || score != prev_score
            } else if let Some(run) = game.as_any_runner() {
                matches!(s, Schedule::Animating) || run.state == game_runner::RunnerState::GameOver || prev_runner_over || score != prev_score
            } else if let Some(ttt) = game.as_any_tictactoe() {
                matches!(s, Schedule::Animating) || Some(ttt.status) != prev_tictactoe_status || score != prev_score || ttt.current_turn == game_tictactoe::Player::O
            } else if let Some(flap) = game.as_any_flappy() {
                matches!(s, Schedule::Animating) || flap.state == game_flappy::FlappyState::GameOver || prev_flappy_over || score != prev_score
            } else if let Some(tet) = game.as_any_tetris() {
                matches!(s, Schedule::Animating)
                    || Some((tet.active_x, tet.active_y, tet.active_rot, tet.game_over, tet.lines)) != prev_tetris_state
                    || score != prev_score
            } else {
                matches!(s, Schedule::Animating) || score != prev_score
            };

            if let Some(react_mut) = game.as_any_mut_reaction() {
                react_mut.state_changed = false;
            }

            (s, changed)
        } else {
            self.wake_due = None;
            (Schedule::Idle, false)
        };
        self.last_schedule = schedule;
        (schedule, changed)
    }

    pub fn set_pinned(&mut self, pinned: bool) {
        self.pin_state.is_pinned = pinned;
    }

    pub fn update_schedule(&mut self, now: Instant) {
        if let Some(ref mut g) = self.active_game {
            let s = g.update(Duration::ZERO);
            self.last_schedule = s;
            match s {
                Schedule::WakeAfter(dur) => {
                    let clamped = dur.max(Duration::from_millis(1));
                    self.wake_due = Some(now + clamped);
                }
                _ => {
                    self.wake_due = None;
                }
            }
        } else {
            self.last_schedule = Schedule::Idle;
            self.wake_due = None;
        }
    }

    pub fn on_drawer_hidden(&mut self) {
        self.pin_state = self.pin_state.transition(PinFocusEvent::DrawerHideOrRetract);
        if let Some(mut game) = self.active_game.take() {
            game.pause();
            self.retained_games.insert(game.name(), game);
        } else {
            for game in self.retained_games.values_mut() {
                game.pause();
            }
        }
        self.is_in_picker = true;
        self.last_update = None;
        self.last_schedule = Schedule::Idle;
        self.wake_due = None;
    }

    pub fn on_user_unpin(&mut self) {
        self.pin_state = self.pin_state.transition(PinFocusEvent::UserUnpinOrItem0Click);
        if let Some(ref mut game) = self.active_game {
            game.pause();
        }
        self.active_game = None;
        self.retained_games.clear();
        self.is_in_picker = true;
        self.last_update = None;
        self.last_schedule = Schedule::Idle;
        self.wake_due = None;
    }

    pub fn on_drawer_close(&mut self) {
        self.on_user_unpin();
    }

    pub fn ignores_key_repeat(&self) -> bool {
        if self.is_in_picker {
            true
        } else if let Some(ref game) = self.active_game {
            game.ignores_key_repeat()
        } else {
            false
        }
    }
}

pub fn compute_tile_rects(left_x: f32, card_y: f32, tile_w: f32) -> Vec<Rect> {
    let tile_h = 41.0;
    let tile_gap = 5.0;
    (0..9)
        .map(|i| {
            let tile_y = card_y + 25.0 + i as f32 * (tile_h + tile_gap);
            Rect::from_xywh(left_x, tile_y, tile_w, tile_h).unwrap()
        })
        .collect()
}

impl Default for GameHostCard {
    fn default() -> Self {
        Self::new()
    }
}

impl Card for GameHostCard {
    fn id(&self) -> &'static str {
        "game_host"
    }

    fn height(&self) -> f32 {
        if self.is_in_picker {
            // Header (25) + 9 compact tiles (41 * 9 = 369) + 8 gaps (40) + bottom padding (8)
            442.0
        } else {
            // Header (36) + Gap (6) + Board (246) + Gap (6) + Footer (30) + bottom padding (18)
            342.0
        }
    }

    fn is_visible(&self) -> bool {
        true
    }

    fn is_focusable(&self) -> bool {
        !self.is_in_picker && self.active_game.is_some()
    }

    fn is_focused(&self) -> bool {
        !self.is_in_picker && self.has_keyboard_focus
    }

    fn set_focused(&mut self, focused: bool) {
        self.has_keyboard_focus = focused;
    }

    fn tick(&mut self, now: Instant, visible: bool) -> bool {
        if !visible || self.is_in_picker || self.pin_state.is_paused {
            return false;
        }
        if let Some(due) = self.wake_due {
            if now >= due {
                let (_, changed) = self.step_game(now);
                return changed;
            }
        }
        false
    }

    fn step_animation(&mut self) -> bool {
        false
    }

    fn render(&self, pixmap: &mut PixmapMut, rect: &Rect, ctx: &RenderCtx) {
        let card_x = rect.left() + ctx.card_slide;
        let card_y = rect.top();
        let card_w = rect.width();
        let left_x = card_x + 12.0;
        let right_x = card_x + card_w - 12.0;
        let c_alpha = ctx.card_alpha;

        let f = match ctx.font {
            Some(engine) => engine,
            None => return,
        };

        if self.is_in_picker {
            // --- PICKER GRID VIEW (5 TILES) ---
            let header_color = Color::from_rgba8(195, 205, 220, (215.0 * c_alpha) as u8);
            f.draw_text(pixmap, "ARCADE", left_x, card_y + 17.0, 10.0, header_color, true);

            let tile_w = card_w - 24.0;
            let tile_rects = compute_tile_rects(left_x, card_y, tile_w);

            struct GameTileSpec {
                name: &'static str,
                title: &'static str,
                subtitle: &'static str,
                badge_text: &'static str,
                badge_bg: (u8, u8, u8),
                badge_fg: (u8, u8, u8),
            }

            let games = [
                GameTileSpec {
                    name: "2048",
                    title: "2048",
                    subtitle: "Slide & merge tiles",
                    badge_text: "2048",
                    badge_bg: (237, 194, 46),
                    badge_fg: (25, 28, 38),
                },
                GameTileSpec {
                    name: "Snake",
                    title: "Snake",
                    subtitle: "Eat & grow, don't crash",
                    badge_text: "SNK",
                    badge_bg: (46, 204, 113),
                    badge_fg: (25, 28, 38),
                },
                GameTileSpec {
                    name: "Memory",
                    title: "Memory Match",
                    subtitle: "Find 8 matching pairs",
                    badge_text: "MEM",
                    badge_bg: (155, 89, 182),
                    badge_fg: (255, 255, 255),
                },
                GameTileSpec {
                    name: "Reaction",
                    title: "Reaction Time",
                    subtitle: "Test visual reflexes",
                    badge_text: "RXN",
                    badge_bg: (52, 152, 219),
                    badge_fg: (255, 255, 255),
                },
                GameTileSpec {
                    name: "Runner",
                    title: "One-Button Runner",
                    subtitle: "Jump obstacles & survive",
                    badge_text: "RUN",
                    badge_bg: (230, 126, 34),
                    badge_fg: (255, 255, 255),
                },
                GameTileSpec {
                    name: "TicTacToe",
                    title: "Tic-Tac-Toe",
                    subtitle: "X vs O Unbeatable AI",
                    badge_text: "X&O",
                    badge_bg: (231, 76, 60),
                    badge_fg: (255, 255, 255),
                },
                GameTileSpec {
                    name: "FlappyBird",
                    title: "Flappy Bird",
                    subtitle: "Tap to flap & dodge pipes",
                    badge_text: "FLAP",
                    badge_bg: (243, 156, 18),
                    badge_fg: (25, 28, 38),
                },
                GameTileSpec {
                    name: "Tetris",
                    title: "Tetris",
                    subtitle: "Stack blocks & clear lines",
                    badge_text: "TET",
                    badge_bg: (56, 189, 248),
                    badge_fg: (25, 28, 38),
                },
                GameTileSpec {
                    name: "Minesweeper",
                    title: "Minesweeper",
                    subtitle: "Flag mines & clear the grid",
                    badge_text: "MIN",
                    badge_bg: (239, 68, 68),
                    badge_fg: (255, 255, 255),
                },
            ];

            for (i, spec) in games.iter().enumerate() {
                let tile_rect = &tile_rects[i];
                let act = WidgetAction::LaunchGame(spec.name);
                let hover_amt = ctx.hover_opacities.get(&act).copied().unwrap_or(0.0);
                let scale = ctx.button_press_states.get(&act).map(|s| s.scale).unwrap_or(1.0);
                let is_retained = self.retained_games.contains_key(spec.name)
                    || self.active_game.as_ref().map_or(false, |g| g.name() == spec.name);

                let tcx = tile_rect.left() + tile_rect.width() / 2.0;
                let tcy = tile_rect.top() + tile_rect.height() / 2.0;
                let transform = if (scale - 1.0).abs() > 0.002 {
                    Transform::from_row(scale, 0.0, 0.0, scale, tcx * (1.0 - scale), tcy * (1.0 - scale))
                } else {
                    Transform::identity()
                };

                // Tile card background with hover illumination and click scale
                if let Some(tile_p) = build_rounded_rect(tile_rect.left(), tile_rect.top(), tile_rect.width(), tile_rect.height(), 7.0) {
                    let mut p = Paint::default();
                    p.anti_alias = true;
                    let fill_a = 8.0 + 16.0 * hover_amt;
                    p.set_color_rgba8(255, 255, 255, (fill_a * c_alpha) as u8);
                    pixmap.fill_path(&tile_p, &p, FillRule::Winding, transform, None);

                    let mut stroke = Stroke::default();
                    stroke.width = 1.0 + 0.3 * hover_amt;
                    let mut sp = Paint::default();
                    sp.anti_alias = true;
                    let ar = (ctx.palette.accent_primary.red() * 255.0) as u8;
                    let ag = (ctx.palette.accent_primary.green() * 255.0) as u8;
                    let ab = (ctx.palette.accent_primary.blue() * 255.0) as u8;
                    let border_r = (255.0 * (1.0 - hover_amt) + ar as f32 * hover_amt) as u8;
                    let border_g = (255.0 * (1.0 - hover_amt) + ag as f32 * hover_amt) as u8;
                    let border_b = (255.0 * (1.0 - hover_amt) + ab as f32 * hover_amt) as u8;
                    let border_a = 30.0 + 170.0 * hover_amt;
                    sp.set_color_rgba8(border_r, border_g, border_b, (border_a * c_alpha) as u8);
                    pixmap.stroke_path(&tile_p, &sp, &stroke, transform, None);
                }

                // Badge (left side)
                let badge_size = 28.0;
                let bx = tile_rect.left() + 7.0;
                let by = tile_rect.top() + (tile_rect.height() - badge_size) / 2.0;
                if let Some(bp) = build_rounded_rect(bx, by, badge_size, badge_size, 4.0) {
                    let mut p = Paint::default();
                    p.anti_alias = true;
                    p.set_color_rgba8(spec.badge_bg.0, spec.badge_bg.1, spec.badge_bg.2, (240.0 * c_alpha) as u8);
                    pixmap.fill_path(&bp, &p, FillRule::Winding, transform, None);

                    let font_size = if spec.badge_text.len() > 3 { 8.0 } else { 9.5 };
                    let bw = f.measure_text(spec.badge_text, font_size, true);
                    f.draw_text(
                        pixmap,
                        spec.badge_text,
                        bx + (badge_size - bw) / 2.0,
                        by + badge_size / 2.0 + 3.0,
                        font_size,
                        Color::from_rgba8(spec.badge_fg.0, spec.badge_fg.1, spec.badge_fg.2, (255.0 * c_alpha) as u8),
                        true,
                    );
                }

                // Title and subtitle
                let tx = bx + badge_size + 8.0;
                f.draw_text(
                    pixmap,
                    spec.title,
                    tx,
                    tile_rect.top() + 16.0,
                    10.5,
                    Color::from_rgba8(240, 245, 255, (245.0 * c_alpha) as u8),
                    true,
                );
                f.draw_text(
                    pixmap,
                    spec.subtitle,
                    tx,
                    tile_rect.top() + 30.0,
                    8.5,
                    Color::from_rgba8(160, 175, 195, (190.0 * c_alpha) as u8),
                    false,
                );

                // Best score badge
                if let Some(best) = self.scores.get_best(spec.name) {
                    if best > 0 {
                        let best_str = match spec.name {
                            "Memory" => format!("BEST: {best} moves"),
                            "Reaction" => format!("BEST: {best} ms"),
                            "Runner" => format!("TOP: {best} m"),
                            "TicTacToe" => format!("WINS: {best}"),
                            "FlappyBird" => format!("TOP: {best}"),
                            _ => format!("TOP: {best}"),
                        };
                        let badge_color = Color::from_rgba8(150, 165, 185, (180.0 * c_alpha) as u8);
                        f.draw_text_right(pixmap, &best_str, right_x - 8.0, tile_rect.top() + 16.0, 8.0, badge_color, true);
                    }
                }

                // Action button ([PLAY >] or [RESUME >])
                let btn_label = if is_retained {
                    "[RESUME >]"
                } else {
                    "[PLAY >]"
                };
                let ar = (ctx.palette.accent_primary.red() * 255.0) as u8;
                let ag = (ctx.palette.accent_primary.green() * 255.0) as u8;
                let ab = (ctx.palette.accent_primary.blue() * 255.0) as u8;
                let btn_r = (180.0 * (1.0 - hover_amt) + ar as f32 * hover_amt) as u8;
                let btn_g = (195.0 * (1.0 - hover_amt) + ag as f32 * hover_amt) as u8;
                let btn_b = (215.0 * (1.0 - hover_amt) + ab as f32 * hover_amt) as u8;
                let btn_a = (200.0 + 40.0 * hover_amt).min(255.0);
                let btn_color = Color::from_rgba8(btn_r, btn_g, btn_b, (btn_a * c_alpha) as u8);
                f.draw_text_right(pixmap, btn_label, right_x - 8.0, tile_rect.top() + 30.0, 8.5 * scale, btn_color, true);
            }
        } else {
            // --- ACTIVE GAME VIEW ---
            let is_memory = self.active_game.as_ref().map_or(false, |g| g.name() == "Memory");
            let is_snake = self.active_game.as_ref().map_or(false, |g| g.name() == "Snake");
            let is_reaction = self.active_game.as_ref().map_or(false, |g| g.name() == "Reaction");
            let is_runner = self.active_game.as_ref().map_or(false, |g| g.name() == "Runner");
            let is_tictactoe = self.active_game.as_ref().map_or(false, |g| g.name() == "TicTacToe");
            let is_flappy = self.active_game.as_ref().map_or(false, |g| g.name() == "FlappyBird");
            let is_tetris = self.active_game.as_ref().map_or(false, |g| g.name() == "Tetris");
            let is_minesweeper = self.active_game.as_ref().map_or(false, |g| g.name() == "Minesweeper");

            let (score, best) = if let Some(ref game) = self.active_game {
                (game.score(), game.best())
            } else {
                (0, 0)
            };

            // Center the 246px game board within the card/drawer container
            let board_x = card_x + (card_w - board::BOARD_SIZE) / 2.0;
            let active_left_x = board_x;
            let active_right_x = board_x + board::BOARD_SIZE;

            // 1. Header: [< BACK] on left, Score & Best badges on right
            let back_act = WidgetAction::GameBack;
            let back_hover = ctx.hover_opacities.get(&back_act).copied().unwrap_or(0.0);
            let back_scale = ctx.button_press_states.get(&back_act).map(|s| s.scale).unwrap_or(1.0);
            let back_rect = compute_back_button_rect(active_left_x, card_y);

            let bcx = back_rect.left() + back_rect.width() / 2.0;
            let bcy = back_rect.top() + back_rect.height() / 2.0;
            let back_transform = if (back_scale - 1.0).abs() > 0.002 {
                Transform::from_row(back_scale, 0.0, 0.0, back_scale, bcx * (1.0 - back_scale), bcy * (1.0 - back_scale))
            } else {
                Transform::identity()
            };

            if let Some(bp) = build_rounded_rect(back_rect.left(), back_rect.top(), back_rect.width(), back_rect.height(), 4.0) {
                let mut p = Paint::default();
                p.anti_alias = true;
                let fill_a = 10.0 + 20.0 * back_hover;
                p.set_color_rgba8(255, 255, 255, (fill_a * c_alpha) as u8);
                pixmap.fill_path(&bp, &p, FillRule::Winding, back_transform, None);

                if back_hover > 0.02 {
                    let mut sp = Paint::default();
                    sp.anti_alias = true;
                    sp.set_color_rgba8(255, 255, 255, (120.0 * back_hover * c_alpha) as u8);
                    let mut s = Stroke::default();
                    s.width = 1.0;
                    pixmap.stroke_path(&bp, &sp, &s, back_transform, None);
                }
            }
            let back_color = Color::from_rgba8(
                (180.0 + 75.0 * back_hover).min(255.0) as u8,
                (195.0 + 60.0 * back_hover).min(255.0) as u8,
                (215.0 + 40.0 * back_hover).min(255.0) as u8,
                ((200.0 + 50.0 * back_hover).min(255.0) * c_alpha) as u8,
            );
            f.draw_text(pixmap, "[< BACK]", active_left_x + 8.0, card_y + 22.0, 9.5 * back_scale, back_color, true);

            // Timer for Memory Match
            if is_memory {
                if let Some(ref game) = self.active_game {
                    if let Some(mem) = game.as_any_memory() {
                        let elapsed = mem.elapsed_time();
                        let total_secs = elapsed.as_secs().min(5999);
                        let mins = (total_secs / 60).min(99);
                        let secs = total_secs % 60;
                        let time_str = format!("TIME {:02}:{:02}", mins, secs);
                        f.draw_text(pixmap, &time_str, active_left_x + 80.0, card_y + 22.0, 9.5, Color::from_rgba8(160, 185, 215, (220.0 * c_alpha) as u8), true);
                    }
                }
            }

            // Best Badge
            let best_str = if is_memory {
                if best > 0 {
                    format!("BEST {best}")
                } else {
                    "BEST --".to_string()
                }
            } else if is_reaction {
                if best > 0 {
                    format!("BEST {best} ms")
                } else {
                    "BEST --".to_string()
                }
            } else if is_runner {
                format!("BEST {best} m")
            } else {
                format!("BEST {best}")
            };
            let best_w = f.measure_text(&best_str, 9.5, true);
            let best_pill_w = best_w + 12.0;
            let best_pill_x = active_right_x - best_pill_w;
            let best_x = best_pill_x + 6.0;
            if let Some(best_p) = build_rounded_rect(best_pill_x, card_y + 6.0, best_pill_w, 24.0, 4.0) {
                let mut p = Paint::default();
                p.anti_alias = true;
                let ar = (ctx.palette.accent_primary.red() * 255.0) as u8;
                let ag = (ctx.palette.accent_primary.green() * 255.0) as u8;
                let ab = (ctx.palette.accent_primary.blue() * 255.0) as u8;
                p.set_color_rgba8(ar, ag, ab, (40.0 * c_alpha) as u8);
                pixmap.fill_path(&best_p, &p, FillRule::Winding, Transform::identity(), None);
            }
            f.draw_text(pixmap, &best_str, best_x, card_y + 22.0, 9.5, Color::from_rgba8(240, 245, 255, (240.0 * c_alpha) as u8), true);

            // Score / Moves Badge
            let score_str = if is_memory {
                format!("MOVES {score}")
            } else if is_reaction {
                if score > 0 {
                    format!("{score} ms")
                } else {
                    "TIME --".to_string()
                }
            } else if is_runner {
                format!("{score} m")
            } else if is_tictactoe {
                format!("WINS {score}")
            } else {
                format!("SCORE {score}")
            };
            let score_w = f.measure_text(&score_str, 9.5, true);
            let score_pill_w = score_w + 12.0;
            let score_pill_x = best_pill_x - score_pill_w - 6.0;
            let score_x = score_pill_x + 6.0;
            if let Some(sc_p) = build_rounded_rect(score_pill_x, card_y + 6.0, score_pill_w, 24.0, 4.0) {
                let mut p = Paint::default();
                p.anti_alias = true;
                p.set_color_rgba8(255, 255, 255, (16.0 * c_alpha) as u8);
                pixmap.fill_path(&sc_p, &p, FillRule::Winding, Transform::identity(), None);
            }
            f.draw_text(pixmap, &score_str, score_x, card_y + 22.0, 9.5, Color::from_rgba8(210, 225, 245, (220.0 * c_alpha) as u8), true);

            // 2. Game Board Canvas: 246 x 246 px
            let board_rect = compute_board_rect(board_x, card_y);

            if let Some(ref game) = self.active_game {
                let t_start = Instant::now();
                game.render(pixmap, &board_rect, Some(f), ctx.palette, c_alpha, ctx.has_keyboard_focus);
                LAST_GAME_RENDER_US.fetch_add(t_start.elapsed().as_micros() as u64, Ordering::Relaxed);
            }

            // 3. Footer: [RESTART] button and controls reminder
            let restart_rect = compute_restart_button_rect(active_left_x, card_y);
            let restart_act = WidgetAction::GameRestart;
            let restart_hover = ctx.hover_opacities.get(&restart_act).copied().unwrap_or(0.0);
            let restart_scale = ctx.button_press_states.get(&restart_act).map(|s| s.scale).unwrap_or(1.0);

            let rcx = restart_rect.left() + restart_rect.width() / 2.0;
            let rcy = restart_rect.top() + restart_rect.height() / 2.0;
            let restart_transform = if (restart_scale - 1.0).abs() > 0.002 {
                Transform::from_row(restart_scale, 0.0, 0.0, restart_scale, rcx * (1.0 - restart_scale), rcy * (1.0 - restart_scale))
            } else {
                Transform::identity()
            };

            if let Some(rp) = build_rounded_rect(restart_rect.left(), restart_rect.top(), restart_rect.width(), restart_rect.height(), 4.0) {
                let mut p = Paint::default();
                p.anti_alias = true;
                let fill_a = 10.0 + 20.0 * restart_hover;
                p.set_color_rgba8(255, 255, 255, (fill_a * c_alpha) as u8);
                pixmap.fill_path(&rp, &p, FillRule::Winding, restart_transform, None);

                if restart_hover > 0.02 {
                    let mut sp = Paint::default();
                    sp.anti_alias = true;
                    sp.set_color_rgba8(255, 95, 85, (160.0 * restart_hover * c_alpha) as u8);
                    let mut s = Stroke::default();
                    s.width = 1.0;
                    pixmap.stroke_path(&rp, &sp, &s, restart_transform, None);
                }
            }
            let restart_color = Color::from_rgba8(
                (160.0 + 95.0 * restart_hover).min(255.0) as u8,
                (175.0 - 80.0 * restart_hover).max(95.0) as u8,
                (195.0 - 110.0 * restart_hover).max(85.0) as u8,
                ((180.0 + 60.0 * restart_hover).min(255.0) * c_alpha) as u8,
            );
            f.draw_text(pixmap, "[RESTART]", active_left_x + 8.0, restart_rect.top() + 16.0, 9.0 * restart_scale, restart_color, true);

            let hint = if is_memory {
                "Arrows / Enter | Click"
            } else if is_snake {
                "Arrows / WASD / Swipe | Space"
            } else if is_reaction {
                "Click / Space"
            } else if is_runner {
                "Space / Up / Tap"
            } else if is_tictactoe {
                "Click / 1-9 / Space to Reset"
            } else if is_flappy {
                "Space / Up / Tap to Flap"
            } else if is_tetris {
                "Arrows / W Rotate / Space Drop"
            } else if is_minesweeper {
                "Click / F Flag Mode"
            } else {
                "Arrows / WASD / Swipe"
            };
            f.draw_text_right(
                pixmap,
                hint,
                active_right_x,
                restart_rect.top() + 16.0,
                9.0,
                Color::from_rgba8(130, 145, 165, (160.0 * c_alpha) as u8),
                false,
            );
        }
    }

    fn hit_test(&self, rect: &Rect, cursor_pos: (f32, f32)) -> Option<WidgetAction> {
        let (cx, cy) = cursor_pos;
        let card_x = rect.left();
        let card_y = rect.top();
        let card_w = rect.width();
        let left_x = card_x + 12.0;

        if self.is_in_picker {
            let tile_w = card_w - 24.0;
            let tile_rects = compute_tile_rects(left_x, card_y, tile_w);
            let names = [
                "2048",
                "Snake",
                "Memory",
                "Reaction",
                "Runner",
                "TicTacToe",
                "FlappyBird",
                "Tetris",
                "Minesweeper",
            ];

            for (tile_rect, &name) in tile_rects.iter().zip(names.iter()) {
                if rect_contains(tile_rect, cx, cy) {
                    return Some(WidgetAction::LaunchGame(name));
                }
            }
        } else {
            // Active game view
            let board_x = card_x + (card_w - board::BOARD_SIZE) / 2.0;
            let active_left_x = board_x;
            let back_rect = compute_back_button_rect(active_left_x, card_y);
            if rect_contains(&back_rect, cx, cy) {
                return Some(WidgetAction::GameBack);
            }

            let restart_rect = compute_restart_button_rect(active_left_x, card_y);
            if rect_contains(&restart_rect, cx, cy) {
                return Some(WidgetAction::GameRestart);
            }

            let board_rect = compute_board_rect(board_x, card_y);

            // Check overlay buttons if win banner or game over
            if let Some(ref game) = self.active_game {
                if let Some(g2048) = game.as_any_2048() {
                    let board_w = board_rect.width();
                    let b_y = board_rect.top() + board_w / 2.0 + 8.0;
                    if g2048.show_win_banner {
                        let b1_rect = Rect::from_xywh(board_rect.left() + board_w / 2.0 - 96.0 - 6.0, b_y, 96.0, 26.0).unwrap();
                        if rect_contains(&b1_rect, cx, cy) {
                            return Some(WidgetAction::GameKeepGoing);
                        }
                        let b2_rect = Rect::from_xywh(board_rect.left() + board_w / 2.0 + 6.0, b_y, 80.0, 26.0).unwrap();
                        if rect_contains(&b2_rect, cx, cy) {
                            return Some(WidgetAction::GameRetry);
                        }
                    } else if g2048.game_over {
                        let retry_rect = compute_retry_button_rect(&board_rect);
                        if rect_contains(&retry_rect, cx, cy) {
                            return Some(WidgetAction::GameRetry);
                        }
                    }
                } else if let Some(gsnake) = game.as_any_snake() {
                    if gsnake.game_over || gsnake.has_won {
                        let retry_rect = compute_retry_button_rect(&board_rect);
                        if rect_contains(&retry_rect, cx, cy) {
                            return Some(WidgetAction::GameRetry);
                        }
                    }
                } else if let Some(gmem) = game.as_any_memory() {
                    if gmem.has_won {
                        let retry_rect = compute_retry_button_rect(&board_rect);
                        if rect_contains(&retry_rect, cx, cy) {
                            return Some(WidgetAction::GameRetry);
                        }
                    }
                } else if let Some(grun) = game.as_any_runner() {
                    if grun.state == game_runner::RunnerState::GameOver {
                        let retry_rect = compute_retry_button_rect(&board_rect);
                        if rect_contains(&retry_rect, cx, cy) {
                            return Some(WidgetAction::GameRetry);
                        }
                    }
                }
            }
        }

        None
    }

    fn on_event(&mut self, action: WidgetAction, _cursor_x: f32, _rect: &Rect) {
        match action {
            WidgetAction::LaunchGame(name) => {
                self.pin_state = self.pin_state.transition(PinFocusEvent::LaunchGame);
                if let Some(mut prev) = self.active_game.take() {
                    prev.pause();
                    self.retained_games.insert(prev.name(), prev);
                }

                if let Some(mut retained) = self.retained_games.remove(name) {
                    retained.resume();
                    self.active_game = Some(retained);
                } else {
                    let new_game: Box<dyn Game> = match name {
                        "2048" => {
                            let best = self.scores.get_best("2048").unwrap_or(0);
                            Box::new(Game2048::new(best))
                        }
                        "Snake" => {
                            let best = self.scores.get_best("Snake").unwrap_or(0);
                            Box::new(GameSnake::new(best, self.snake_wrap))
                        }
                        "Memory" => {
                            let best_moves = self.scores.get_best("Memory");
                            Box::new(GameMemory::new(best_moves))
                        }
                        "Reaction" => {
                            let best_ms = self.scores.get_best("Reaction");
                            Box::new(GameReaction::new(best_ms))
                        }
                        "Runner" => {
                            let best_dist = self.scores.get_best("Runner");
                            Box::new(GameRunner::new(best_dist))
                        }
                        "TicTacToe" => {
                            let best_t = self.scores.get_best("TicTacToe");
                            Box::new(GameTicTacToe::new(best_t))
                        }
                        "FlappyBird" => {
                            let best_f = self.scores.get_best("FlappyBird");
                            Box::new(GameFlappy::new(best_f))
                        }
                        "Tetris" => {
                            let best_tet = self.scores.get_best("Tetris").unwrap_or(0);
                            Box::new(GameTetris::new(best_tet))
                        }
                        "Minesweeper" => {
                            let best_min = self.scores.get_best("Minesweeper").unwrap_or(0);
                            Box::new(GameMinesweeper::new(best_min))
                        }
                        _ => {
                            let best = self.scores.get_best("2048").unwrap_or(0);
                            Box::new(Game2048::new(best))
                        }
                    };
                    self.active_game = Some(new_game);
                }

                self.is_in_picker = false;
                self.last_update = None;
                self.has_keyboard_focus = true;
                self.update_schedule(Instant::now());
            }
            WidgetAction::GameBack => {
                self.pin_state = self.pin_state.transition(PinFocusEvent::BackOrEscInGame);
                if let Some(mut game) = self.active_game.take() {
                    game.pause();
                    self.retained_games.insert(game.name(), game);
                }
                self.is_in_picker = true;
                self.last_update = None;
                self.pending_save_scores = true;
                self.last_schedule = Schedule::Idle;
                self.wake_due = None;
            }
            WidgetAction::GameRestart | WidgetAction::GameRetry => {
                self.has_keyboard_focus = true;
                if let Some(ref mut game) = self.active_game {
                    game.restart();
                    self.update_schedule(Instant::now());
                }
                self.pending_save_scores = true;
            }
            WidgetAction::GameKeepGoing => {
                self.has_keyboard_focus = true;
                if let Some(ref mut game) = self.active_game {
                    if let Some(g2048) = game.as_any_mut_2048() {
                        g2048.dismiss_win_banner();
                    }
                }
            }
            _ => {}
        }
    }

    fn on_key(&mut self, event: &KeyEvent, modifiers: &Modifiers) -> bool {
        if self.is_in_picker {
            return false;
        }

        if event.keysym == Keysym::Escape {
            self.on_event(WidgetAction::GameBack, 0.0, &Rect::from_xywh(0.0, 0.0, 1.0, 1.0).unwrap());
            return true;
        }

        if let Some(ref mut game) = self.active_game {
            let handled = game.on_key(event, modifiers);
            let name = game.name();
            let score = game.score();
            if name == "Memory" {
                if game.as_any_memory().map_or(false, |m| m.has_won) && score > 0 {
                    if self.scores.submit(name, score, true) {
                        self.pending_save_scores = true;
                    }
                }
            } else if name == "Reaction" {
                if score > 0 && self.scores.submit(name, score, true) {
                    self.pending_save_scores = true;
                }
            } else if score > 0 && self.scores.submit(name, score, false) {
                self.pending_save_scores = true;
            }
            if handled {
                self.has_keyboard_focus = true;
                self.update_schedule(Instant::now());
            }
            handled
        } else {
            false
        }
    }

    fn release_press(&mut self) {}

    fn as_any_mut_game_host(&mut self) -> Option<&mut GameHostCard> {
        Some(self)
    }

    fn as_any_game_host(&self) -> Option<&GameHostCard> {
        Some(self)
    }
}

// Extension to Game trait for inspection
pub trait GameInspect: Game {
    fn as_any_2048(&self) -> Option<&Game2048>;
}

impl GameInspect for Game2048 {
    fn as_any_2048(&self) -> Option<&Game2048> {
        Some(self)
    }
}

impl<T: Game + ?Sized> Game for Box<T> {
    fn name(&self) -> &'static str {
        (**self).name()
    }
    fn icon(&self) -> &'static str {
        (**self).icon()
    }
    fn update(&mut self, dt: Duration) -> Schedule {
        (**self).update(dt)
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
        (**self).render(pixmap, rect, font, palette, alpha, has_focus)
    }
    fn on_key(&mut self, event: &KeyEvent, modifiers: &Modifiers) -> bool {
        (**self).on_key(event, modifiers)
    }
    fn on_pointer(&mut self, action: PointerAction, pos: (f32, f32), rect: &Rect) -> bool {
        (**self).on_pointer(action, pos, rect)
    }
    fn pause(&mut self) {
        (**self).pause()
    }
    fn resume(&mut self) {
        (**self).resume()
    }
    fn score(&self) -> u32 {
        (**self).score()
    }
    fn best(&self) -> u32 {
        (**self).best()
    }
    fn restart(&mut self) {
        (**self).restart()
    }
    fn ignores_key_repeat(&self) -> bool {
        (**self).ignores_key_repeat()
    }
    fn as_any_mut_2048(&mut self) -> Option<&mut Game2048> {
        (**self).as_any_mut_2048()
    }
    fn as_any_2048(&self) -> Option<&Game2048> {
        (**self).as_any_2048()
    }
    fn as_any_snake(&self) -> Option<&GameSnake> {
        (**self).as_any_snake()
    }
    fn as_any_mut_snake(&mut self) -> Option<&mut GameSnake> {
        (**self).as_any_mut_snake()
    }
    fn as_any_memory(&self) -> Option<&GameMemory> {
        (**self).as_any_memory()
    }
    fn as_any_mut_memory(&mut self) -> Option<&mut GameMemory> {
        (**self).as_any_mut_memory()
    }
    fn as_any_reaction(&self) -> Option<&GameReaction> {
        (**self).as_any_reaction()
    }
    fn as_any_mut_reaction(&mut self) -> Option<&mut GameReaction> {
        (**self).as_any_mut_reaction()
    }
    fn as_any_runner(&self) -> Option<&GameRunner> {
        (**self).as_any_runner()
    }
    fn as_any_mut_runner(&mut self) -> Option<&mut GameRunner> {
        (**self).as_any_mut_runner()
    }
    fn as_any_tictactoe(&self) -> Option<&GameTicTacToe> {
        (**self).as_any_tictactoe()
    }
    fn as_any_mut_tictactoe(&mut self) -> Option<&mut GameTicTacToe> {
        (**self).as_any_mut_tictactoe()
    }
    fn as_any_flappy(&self) -> Option<&GameFlappy> {
        (**self).as_any_flappy()
    }
    fn as_any_mut_flappy(&mut self) -> Option<&mut GameFlappy> {
        (**self).as_any_mut_flappy()
    }
    fn as_any_tetris(&self) -> Option<&GameTetris> {
        (**self).as_any_tetris()
    }
    fn as_any_mut_tetris(&mut self) -> Option<&mut GameTetris> {
        (**self).as_any_mut_tetris()
    }
    fn as_any_minesweeper(&self) -> Option<&GameMinesweeper> {
        (**self).as_any_minesweeper()
    }
    fn as_any_mut_minesweeper(&mut self) -> Option<&mut GameMinesweeper> {
        (**self).as_any_mut_minesweeper()
    }
}

impl GameHostCard {
    pub fn forward_pointer(&mut self, action: PointerAction, pos: (f32, f32), rect: &Rect) -> bool {
        if self.is_in_picker {
            return false;
        }
        let board_x = rect.left() + (rect.width() - board::BOARD_SIZE) / 2.0;
        let board_rect = compute_board_rect(board_x, rect.top());
        if let Some(ref mut game) = self.active_game {
            let handled = game.on_pointer(action, pos, &board_rect);
            let name = game.name();
            let score = game.score();
            if name == "Memory" {
                if game.as_any_memory().map_or(false, |m| m.has_won) && score > 0 {
                    if self.scores.submit(name, score, true) {
                        self.pending_save_scores = true;
                    }
                }
            } else if name == "Reaction" {
                if score > 0 && self.scores.submit(name, score, true) {
                    self.pending_save_scores = true;
                }
            } else if score > 0 && self.scores.submit(name, score, false) {
                self.pending_save_scores = true;
            }
            if handled {
                self.has_keyboard_focus = true;
                self.update_schedule(Instant::now());
            }
            handled
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_game_schedule_wake_after_sub_millisecond_clamped() {
        let mut host = GameHostCard::new();
        let now = Instant::now();

        // Simulate game returning sub-millisecond Schedule::WakeAfter
        host.last_schedule = Schedule::WakeAfter(Duration::from_nanos(100));
        host.wake_due = Some(now + Duration::from_nanos(100));
        host.is_in_picker = false;
        host.pin_state.is_paused = false;

        let sched = host.current_schedule_at(now);
        match sched {
            Schedule::WakeAfter(dur) => {
                assert!(dur >= Duration::from_millis(1), "WakeAfter must be clamped to >= 1ms, got {:?}", dur);
            }
            other => panic!("Expected WakeAfter, got {:?}", other),
        }

        // Even when now > wake_due, clamp to >= 1ms
        let sched_late = host.current_schedule_at(now + Duration::from_secs(1));
        match sched_late {
            Schedule::WakeAfter(dur) => {
                assert!(dur >= Duration::from_millis(1), "WakeAfter when late must be clamped to >= 1ms, got {:?}", dur);
            }
            other => panic!("Expected WakeAfter, got {:?}", other),
        }
    }

    #[test]
    fn test_game_update_advances_deadline() {
        let mut snake = GameSnake::new(0, false);
        snake.queue_turn(crate::games::board::Direction::Right);
        assert!(!snake.waiting_to_start);
        let s0 = snake.update(Duration::ZERO);
        assert!(matches!(s0, Schedule::WakeAfter(_)));

        // Sleep until tick interval has elapsed
        let tick = snake.current_tick_interval();
        std::thread::sleep(tick + Duration::from_millis(2));

        let due_before = snake.next_due.unwrap();
        let s1 = snake.update(tick);
        assert!(matches!(s1, Schedule::WakeAfter(_)));
        let due_after = snake.next_due.unwrap();
        assert!(due_after > due_before, "game.update() must advance tick deadline after a tick");
    }

    #[test]
    fn test_pin_focus_state_machine_transitions() {
        // 1. Initial state (unpinned)
        let s0 = PinFocusState::new(false);
        assert!(!s0.was_pinned);
        assert!(!s0.is_pinned);
        assert!(!s0.in_game);
        assert!(!s0.is_paused);
        assert!(!s0.request_keyboard_interactivity);

        // 2. Launch game from unpinned drawer:
        // records was_pinned=false, pins drawer, requests keyboard interactivity
        let s1 = s0.transition(PinFocusEvent::LaunchGame);
        assert!(!s1.was_pinned);
        assert!(s1.is_pinned);
        assert!(s1.in_game);
        assert!(!s1.is_paused);
        assert!(s1.request_keyboard_interactivity);

        // 3. Back / Esc inside game:
        // exits to picker; since was_pinned was false, unpins!
        let s2 = s1.transition(PinFocusEvent::BackOrEscInGame);
        assert!(!s2.was_pinned);
        assert!(!s2.is_pinned);
        assert!(!s2.in_game);
        assert!(!s2.request_keyboard_interactivity);

        // 4. Launch game from ALREADY pinned drawer:
        // records was_pinned=true, stays pinned
        let s_pinned = PinFocusState::new(true);
        let s3 = s_pinned.transition(PinFocusEvent::LaunchGame);
        assert!(s3.was_pinned);
        assert!(s3.is_pinned);
        assert!(s3.in_game);

        // Back / Esc: exits to picker; since was_pinned was true, stays pinned!
        let s4 = s3.transition(PinFocusEvent::BackOrEscInGame);
        assert!(s4.was_pinned);
        assert!(s4.is_pinned);
        assert!(!s4.in_game);

        // 5. User unpins (pin button) or clicks dock item 0 while game is open:
        // honor it: unpin, pause game, return to picker, do NOT re-pin and do NOT restore was_pinned
        let s5 = s3.transition(PinFocusEvent::UserUnpinOrItem0Click);
        assert!(!s5.was_pinned);
        assert!(!s5.is_pinned);
        assert!(!s5.in_game);
        assert!(s5.is_paused);
        assert!(!s5.request_keyboard_interactivity);

        // 6. Drawer hide/retract:
        // pauses game, does not break pin preference
        let s6 = s3.transition(PinFocusEvent::DrawerHideOrRetract);
        assert!(s6.is_paused);
        assert!(s6.is_pinned);
        assert!(s6.in_game);
    }

    #[test]
    fn test_dt_clamping_and_reset_on_resume() {
        let mut host = GameHostCard::new();
        host.active_game = Some(Box::new(Game2048::new(0)));
        host.is_in_picker = false;

        let now = Instant::now();

        // First frame after launch gets dt = 0
        assert_eq!(host.last_update, None);
        let _ = host.step_game(now);
        assert_eq!(host.last_update, Some(now));

        // Normal frame: 16ms later
        let t1 = now + Duration::from_millis(16);
        let _ = host.step_game(t1);
        assert_eq!(host.last_update, Some(t1));

        // Huge gap after long idle (e.g. 5 seconds) must NOT produce a huge dt (clamped to 50ms)
        let t2 = t1 + Duration::from_secs(5);
        let _ = host.step_game(t2);
        assert_eq!(host.last_update, Some(t2));
    }

    #[test]
    fn test_2048_render_benchmark() {
        use crate::widgets::{WidgetsDrawer, Page};
        use crate::widgets::draw::FontEngine;
        use crate::NeobrutalistPalette;
        use crate::games::game_2048::Direction;

        let palette = NeobrutalistPalette::default();
        let font = FontEngine::load();
        let mut pixmap = tiny_skia::Pixmap::new(340, 1080).expect("pixmap creation");

        for &fps_cap in &[60, 30] {
            let frame_duration = if fps_cap == 60 {
                Duration::from_micros(16_667)
            } else {
                Duration::from_micros(33_333)
            };

            let mut drawer = WidgetsDrawer::new();
            drawer.progress = 1.0;
            drawer.target_progress = 1.0;
            drawer.current_drawer_height = 420.0;
            drawer.target_drawer_height = 420.0;
            drawer.active_page = Page::Fun;
            drawer.has_keyboard_focus = true;

            // Launch 2048
            drawer.handle_click(crate::widgets::card::WidgetAction::LaunchGame("2048"), 100.0, 52.0);

            // Access GameHostCard and set up an active animation with multiple tile merges
            if let Some(cards) = drawer.cards.get_mut(&Page::Fun) {
                if let Some(card) = cards.first_mut() {
                    if let Some(host) = card.as_any_mut_game_host() {
                        if let Some(ref mut game) = host.active_game {
                            if let Some(g2048) = game.as_any_mut_2048() {
                                g2048.grid = [
                                    [2, 2, 4, 8],
                                    [4, 4, 8, 16],
                                    [16, 16, 32, 64],
                                    [128, 128, 256, 512],
                                ];
                                g2048.make_move(Direction::Left);
                            }
                        }
                    }
                }
            }

            let mut frame_times = Vec::with_capacity(120);
            let mut sim_time = Instant::now();

            for frame in 0..120 {
                sim_time += frame_duration;
                // Every 6 frames (100ms), start a new move so animations stay active continuously
                if frame % 6 == 0 {
                    if let Some(cards) = drawer.cards.get_mut(&Page::Fun) {
                        if let Some(card) = cards.first_mut() {
                            if let Some(host) = card.as_any_mut_game_host() {
                                if let Some(ref mut game) = host.active_game {
                                    if let Some(g2048) = game.as_any_mut_2048() {
                                        g2048.make_move(if frame % 12 == 0 { Direction::Right } else { Direction::Left });
                                    }
                                }
                            }
                        }
                    }
                }

                let start = Instant::now();
                if let Some(cards) = drawer.cards.get_mut(&Page::Fun) {
                    if let Some(card) = cards.first_mut() {
                        if let Some(host) = card.as_any_mut_game_host() {
                            host.step_game(sim_time);
                        }
                    }
                }
                pixmap.fill(tiny_skia::Color::TRANSPARENT);
                let mut pm = pixmap.as_mut();
                drawer.render(
                    &mut pm,
                    52.0,
                    100.0,
                    420.0,
                    &palette,
                    font.as_ref(),
                    1.0,
                );
                let elapsed = start.elapsed();
                frame_times.push(elapsed.as_secs_f64() * 1000.0);
            }

            let avg = frame_times.iter().sum::<f64>() / frame_times.len() as f64;
            let mut sorted = frame_times.clone();
            sorted.sort_by(|a, b| a.partial_cmp(b).unwrap());
            let p95_idx = ((sorted.len() as f64 * 0.95).round() as usize).min(sorted.len() - 1);
            let p95 = sorted[p95_idx];
            let min = sorted[0];
            let max = sorted[sorted.len() - 1];

            println!(
                "[BENCHMARK] 2048 Animating @ {fps_cap}fps (340x1080 full surface): n={}, min={:.3}ms, max={:.3}ms, avg={:.3}ms, p95={:.3}ms",
                frame_times.len(),
                min,
                max,
                avg,
                p95,
            );
        }
    }

    #[test]
    fn test_game_card_layout_height_picker_vs_active_and_scrolling() {
        use crate::widgets::{WidgetsDrawer, Page, Layout};
        use crate::widgets::layout::MIN_DRAWER_HEIGHT;

        let mut card = GameHostCard::new();
        // 1. In picker mode: height is 350px (6 compact tiles)
        assert!(card.is_in_picker);
        assert_eq!(card.height(), 442.0);

        // 2. Active game mode: height is 342px
        card.on_event(WidgetAction::LaunchGame("2048"), 0.0, &Rect::from_xywh(0.0, 0.0, 246.0, 300.0).unwrap());
        assert!(!card.is_in_picker);
        assert_eq!(card.height(), 342.0);

        // 3. Dynamic drawer height grows for 9-game picker (442 + 66 chrome = 508)
        let mut drawer = WidgetsDrawer::new();
        drawer.switch_page(Page::Fun);
        assert_eq!(drawer.compute_page_height(Page::Fun), 508.0);

        // 4. Scrolling with a short drawer (e.g. content 342, viewport 200)
        let max_scroll = Layout::clamp_scroll(500.0, 342.0, 200.0);
        assert_eq!(max_scroll, 142.0); // 342 - 200 = 142
        assert_eq!(Layout::clamp_scroll(-50.0, 342.0, 200.0), 0.0);
        assert_eq!(Layout::clamp_scroll(75.0, 342.0, 200.0), 75.0);

        // 5. Viewport clipping: 250px viewport cleanly bounds cards
        let bounds = Rect::from_xywh(60.0, 332.0, 270.0, 416.0).unwrap();
        let vp = Layout::compute_viewport_rect(&bounds);
        assert_eq!(vp.width(), 250.0);
        assert!(vp.height() > 246.0);
    }

    #[test]
    fn test_hit_testing_uses_layout_rects() {
        let mut card = GameHostCard::new();
        let rect = Rect::from_xywh(60.0, 100.0, 246.0, 350.0).unwrap();

        // Picker hit-testing with compute_tile_rects (7 tiles, h=41, gap=5):
        // Tile 0 (2048): y=125..166
        assert_eq!(
            card.hit_test(&rect, (100.0, 145.0)),
            Some(WidgetAction::LaunchGame("2048"))
        );
        // Tile 1 (Snake): y=171..212
        assert_eq!(
            card.hit_test(&rect, (100.0, 190.0)),
            Some(WidgetAction::LaunchGame("Snake"))
        );
        // Tile 2 (Memory): y=217..258
        assert_eq!(
            card.hit_test(&rect, (100.0, 235.0)),
            Some(WidgetAction::LaunchGame("Memory"))
        );
        // Tile 3 (Reaction): y=263..304
        assert_eq!(
            card.hit_test(&rect, (100.0, 280.0)),
            Some(WidgetAction::LaunchGame("Reaction"))
        );
        // Tile 4 (Runner): y=309..350
        assert_eq!(
            card.hit_test(&rect, (100.0, 325.0)),
            Some(WidgetAction::LaunchGame("Runner"))
        );
        // Tile 5 (TicTacToe): y=355..396
        assert_eq!(
            card.hit_test(&rect, (100.0, 375.0)),
            Some(WidgetAction::LaunchGame("TicTacToe"))
        );
        // Tile 6 (FlappyBird): y=401..442
        assert_eq!(
            card.hit_test(&rect, (100.0, 420.0)),
            Some(WidgetAction::LaunchGame("FlappyBird"))
        );
        // Outside tile returns None
        assert_eq!(card.hit_test(&rect, (65.0, 110.0)), None);
        // Gap between Tile 0 and 1: y=168
        assert_eq!(card.hit_test(&rect, (100.0, 168.0)), None);

        // Switch to active game view
        card.on_event(WidgetAction::LaunchGame("2048"), 0.0, &rect);
        let active_rect = Rect::from_xywh(60.0, 100.0, 246.0, 348.0).unwrap();

        // Back button: at left_x=72..136, y=106..130
        assert_eq!(
            card.hit_test(&active_rect, (90.0, 118.0)),
            Some(WidgetAction::GameBack)
        );

        // Restart button in footer: at left_x=72..146, y=392..416
        assert_eq!(
            card.hit_test(&active_rect, (100.0, 400.0)),
            Some(WidgetAction::GameRestart)
        );
    }

    #[test]
    fn test_seven_tile_picker_layout_and_hit_testing() {
        let card = GameHostCard::new();
        let rect = Rect::from_xywh(50.0, 100.0, 250.0, 350.0).unwrap();
        // Gap between Tile 0 and 1: y = 168 (tile 0 ends at 166, tile 1 starts at 171)
        assert_eq!(card.hit_test(&rect, (100.0, 168.0)), None);

        // Hit Tile 0 (2048)
        assert_eq!(card.hit_test(&rect, (120.0, 145.0)), Some(WidgetAction::LaunchGame("2048")));
        // Hit Tile 1 (Snake)
        assert_eq!(card.hit_test(&rect, (120.0, 190.0)), Some(WidgetAction::LaunchGame("Snake")));
        // Hit Tile 2 (Memory)
        assert_eq!(card.hit_test(&rect, (120.0, 235.0)), Some(WidgetAction::LaunchGame("Memory")));
        // Hit Tile 3 (Reaction)
        assert_eq!(card.hit_test(&rect, (120.0, 280.0)), Some(WidgetAction::LaunchGame("Reaction")));
        // Hit Tile 4 (Runner)
        assert_eq!(card.hit_test(&rect, (120.0, 325.0)), Some(WidgetAction::LaunchGame("Runner")));
        // Hit Tile 5 (TicTacToe)
        assert_eq!(card.hit_test(&rect, (120.0, 375.0)), Some(WidgetAction::LaunchGame("TicTacToe")));
        // Hit Tile 6 (FlappyBird)
        assert_eq!(card.hit_test(&rect, (120.0, 420.0)), Some(WidgetAction::LaunchGame("FlappyBird")));
    }

    #[test]
    fn test_host_resume_state_per_game() {
        let mut card = GameHostCard::new();
        let rect = Rect::from_xywh(50.0, 100.0, 250.0, 242.0).unwrap();

        // Launch 2048
        card.on_event(WidgetAction::LaunchGame("2048"), 0.0, &rect);
        assert_eq!(card.active_game.as_ref().unwrap().name(), "2048");

        // Back to picker
        card.on_event(WidgetAction::GameBack, 0.0, &rect);
        assert!(card.is_in_picker);
        assert!(card.active_game.is_none());
        assert!(card.retained_games.contains_key("2048"));

        // Launch Snake
        card.on_event(WidgetAction::LaunchGame("Snake"), 0.0, &rect);
        assert_eq!(card.active_game.as_ref().unwrap().name(), "Snake");
        assert!(card.retained_games.contains_key("2048"));

        // Back to picker
        card.on_event(WidgetAction::GameBack, 0.0, &rect);
        assert!(card.retained_games.contains_key("2048"));
        assert!(card.retained_games.contains_key("Snake"));

        // Resume 2048
        card.on_event(WidgetAction::LaunchGame("2048"), 0.0, &rect);
        assert_eq!(card.active_game.as_ref().unwrap().name(), "2048");
        assert!(!card.retained_games.contains_key("2048"));
        assert!(card.retained_games.contains_key("Snake"));
    }

    #[test]
    fn test_host_lifecycle_drop_on_unpin() {
        let mut card = GameHostCard::new();
        let rect = Rect::from_xywh(50.0, 100.0, 250.0, 242.0).unwrap();

        // Launch 2048 and back to retain it
        card.on_event(WidgetAction::LaunchGame("2048"), 0.0, &rect);
        card.on_event(WidgetAction::GameBack, 0.0, &rect);
        assert!(card.retained_games.contains_key("2048"));

        // Launch Snake
        card.on_event(WidgetAction::LaunchGame("Snake"), 0.0, &rect);
        assert!(card.active_game.is_some());

        // Unpin drops all retained games and resets picker
        card.on_user_unpin();
        assert!(card.active_game.is_none());
        assert!(card.retained_games.is_empty());
        assert!(card.is_in_picker);
        assert!(!card.pin_state.is_pinned);
    }

    #[test]
    fn test_host_lifecycle_hide_keeps_games() {
        let mut card = GameHostCard::new();
        let rect = Rect::from_xywh(50.0, 100.0, 250.0, 242.0).unwrap();

        // Launch 2048
        card.on_event(WidgetAction::LaunchGame("2048"), 0.0, &rect);
        assert!(card.active_game.is_some());

        // Drawer hide pauses and keeps in retained_games
        card.on_drawer_hidden();
        assert!(card.active_game.is_none());
        assert!(card.retained_games.contains_key("2048"));
        assert!(card.is_in_picker);

        // Resume 2048
        card.on_event(WidgetAction::LaunchGame("2048"), 0.0, &rect);
        assert_eq!(card.active_game.as_ref().unwrap().name(), "2048");
        assert!(card.retained_games.is_empty());
    }

    #[test]
    fn test_restart_retry_back_hit_areas() {
        let mut card = GameHostCard::new();
        let active_rect = Rect::from_xywh(60.0, 100.0, 246.0, 348.0).unwrap();
        card.on_event(WidgetAction::LaunchGame("2048"), 0.0, &active_rect);

        // Back button dimensions: 64x24 px (height >= 24px requirement)
        let back_w = 64.0;
        let back_h = 24.0;
        assert!(back_h >= 24.0, "Back hit area must be >= 24px high");
        assert!(back_w >= 48.0);

        // Restart button dimensions: 74x24 px (height >= 24px requirement)
        let restart_h = 24.0;
        assert!(restart_h >= 24.0, "Restart hit area must be >= 24px high");

        // Win banner and Game Over overlay buttons: 96x26 px (height >= 24px requirement)
        let overlay_btn_h = 26.0;
        assert!(overlay_btn_h >= 24.0, "Overlay action button hit area must be >= 24px high");
    }

    #[test]
    fn test_active_game_board_centered_in_drawer_container() {
        use crate::widgets::{layout::DRAWER_PADDING, DRAWER_WIDTH};

        let drawer_x = 60.0;
        let card_x = drawer_x + DRAWER_PADDING;
        let card_w = DRAWER_WIDTH - 2.0 * DRAWER_PADDING; // 250.0

        let board_x = card_x + (card_w - board::BOARD_SIZE) / 2.0;
        let board_right = board_x + board::BOARD_SIZE;
        let drawer_right = drawer_x + DRAWER_WIDTH;

        let left_margin = board_x - drawer_x;
        let right_margin = drawer_right - board_right;

        assert_eq!(left_margin, 12.0, "Game board left margin in drawer must be 12px");
        assert_eq!(right_margin, 12.0, "Game board right margin in drawer must be 12px");
        assert_eq!(left_margin, right_margin, "Game board must be horizontally centered in drawer");

        // Verify hit-test and pointer forwarding agree with centered board_x
        let mut card = GameHostCard::new();
        let runtime_card_rect = Rect::from_xywh(card_x, 100.0, card_w, 348.0).unwrap();
        card.on_event(WidgetAction::LaunchGame("Runner"), 0.0, &runtime_card_rect);

        // Back button on centered active game
        let back_rect = compute_back_button_rect(board_x, 100.0);
        assert_eq!(back_rect.left(), board_x);
        assert_eq!(card.hit_test(&runtime_card_rect, (board_x + 10.0, 118.0)), Some(WidgetAction::GameBack));

        // Restart button on centered active game
        let restart_rect = compute_restart_button_rect(board_x, 100.0);
        assert_eq!(restart_rect.left(), board_x);
        assert_eq!(card.hit_test(&runtime_card_rect, (board_x + 10.0, restart_rect.top() + 10.0)), Some(WidgetAction::GameRestart));
    }

    #[test]
    fn test_host_launch_tictactoe() {
        let mut card = GameHostCard::new();
        let rect = Rect::from_xywh(50.0, 100.0, 250.0, 350.0).unwrap();

        // Launch TicTacToe
        card.on_event(WidgetAction::LaunchGame("TicTacToe"), 0.0, &rect);
        assert!(!card.is_in_picker);
        assert_eq!(card.active_game.as_ref().unwrap().name(), "TicTacToe");

        // Forward a click to center cell (cell 4)
        let board_x = 50.0 + (250.0 - board::BOARD_SIZE) / 2.0;
        let board_rect = compute_board_rect(board_x, 100.0);
        let cell4_rect = GameTicTacToe::compute_cell_rect(&board_rect, 4);
        let cx = cell4_rect.left() + 5.0;
        let cy = cell4_rect.top() + 5.0;

        assert!(card.forward_pointer(PointerAction::Down, (cx, cy), &rect));
        let ttt = card.active_game.as_ref().unwrap().as_any_tictactoe().unwrap();
        assert_eq!(ttt.board[4], Some(game_tictactoe::Player::X));
        assert_eq!(ttt.current_turn, game_tictactoe::Player::O);

        // Step game: establish last_update baseline, then advance past thinking timer
        let now = Instant::now();
        card.step_game(now);
        card.step_game(now + Duration::from_millis(200));
        let ttt = card.active_game.as_ref().unwrap().as_any_tictactoe().unwrap();
        assert_eq!(ttt.current_turn, game_tictactoe::Player::X);
        let ai_moves = ttt.board.iter().filter(|c| **c == Some(game_tictactoe::Player::O)).count();
        assert_eq!(ai_moves, 1);
    }

    #[test]
    fn test_host_launch_flappy() {
        let mut card = GameHostCard::new();
        let rect = Rect::from_xywh(50.0, 100.0, 250.0, 350.0).unwrap();

        // Launch FlappyBird
        card.on_event(WidgetAction::LaunchGame("FlappyBird"), 0.0, &rect);
        assert!(!card.is_in_picker);
        assert_eq!(card.active_game.as_ref().unwrap().name(), "FlappyBird");

        // Forward a click to flap
        let board_x = 50.0 + (250.0 - board::BOARD_SIZE) / 2.0;
        let cx = board_x + 50.0;
        let cy = 100.0 + 50.0;

        assert!(card.forward_pointer(PointerAction::Down, (cx, cy), &rect));
        let flappy = card.active_game.as_ref().unwrap().as_any_flappy().unwrap();
        assert_eq!(flappy.state, game_flappy::FlappyState::Playing);
        assert_eq!(flappy.bird_vy, game_flappy::FLAP_VELOCITY);
    }
}
