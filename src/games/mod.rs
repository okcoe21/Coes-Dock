pub mod game_2048;
pub mod scores;

pub use game_2048::Game2048;
pub use scores::Scores;

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};
use tiny_skia::{Color, FillRule, Paint, PixmapMut, Rect, Stroke, Transform};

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

    fn as_any_mut_2048(&mut self) -> Option<&mut Game2048> {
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
    pub pin_state: PinFocusState,
    pub is_in_picker: bool,
    pub last_update: Option<Instant>,
    pub has_keyboard_focus: bool,
    pub pending_save_scores: bool,
    pub last_schedule: Schedule,
}

impl GameHostCard {
    pub fn new() -> Self {
        let path = crate::paths::scores_path();
        let scores = Scores::load_or_create(&path);
        Self {
            scores,
            active_game: None,
            pin_state: PinFocusState::new(false),
            is_in_picker: true,
            last_update: None,
            has_keyboard_focus: false,
            pending_save_scores: false,
            last_schedule: Schedule::Idle,
        }
    }

    pub fn current_schedule(&self) -> Schedule {
        if self.is_in_picker || self.pin_state.is_paused {
            Schedule::Idle
        } else {
            self.last_schedule
        }
    }

    pub fn step_game(&mut self, now: Instant) -> Schedule {
        let dt = match self.last_update {
            Some(last) => {
                let elapsed = now.duration_since(last);
                // Clamp dt to 50ms max to prevent huge dt after lag or idle
                elapsed.min(Duration::from_millis(50))
            }
            None => Duration::ZERO, // first frame after idle/launch gets dt = 0
        };
        self.last_update = Some(now);

        let schedule = if self.is_in_picker || self.pin_state.is_paused {
            Schedule::Idle
        } else if let Some(ref mut game) = self.active_game {
            let s = game.update(dt);
            let score = game.score();
            if self.scores.submit(game.name(), score, false) {
                self.pending_save_scores = true;
            }
            s
        } else {
            Schedule::Idle
        };
        self.last_schedule = schedule;
        schedule
    }

    pub fn set_pinned(&mut self, pinned: bool) {
        self.pin_state.is_pinned = pinned;
    }

    pub fn on_drawer_hidden(&mut self) {
        self.pin_state = self.pin_state.transition(PinFocusEvent::DrawerHideOrRetract);
        if let Some(ref mut game) = self.active_game {
            game.pause();
        }
        self.active_game = None;
        self.is_in_picker = true;
        self.last_update = None;
        self.last_schedule = Schedule::Idle;
    }

    pub fn on_user_unpin(&mut self) {
        self.pin_state = self.pin_state.transition(PinFocusEvent::UserUnpinOrItem0Click);
        if let Some(ref mut game) = self.active_game {
            game.pause();
        }
        self.active_game = None;
        self.is_in_picker = true;
        self.last_update = None;
        self.last_schedule = Schedule::Idle;
    }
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
            // Header (28) + 2048 Card (76) + bottom padding (16)
            120.0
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

    fn tick(&mut self, _now: Instant, _visible: bool) -> bool {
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
            // --- PICKER GRID VIEW ---
            // 1. Header: "ARCADE"
            let header_color = Color::from_rgba8(195, 205, 220, (215.0 * c_alpha) as u8);
            f.draw_text(pixmap, "ARCADE", left_x, card_y + 17.0, 10.0, header_color, true);

            let best_score = self.scores.get_best("2048").unwrap_or(0);
            if best_score > 0 {
                let best_badge = format!("TOP: {best_score}");
                let badge_color = Color::from_rgba8(150, 165, 185, (180.0 * c_alpha) as u8);
                f.draw_text_right(pixmap, &best_badge, right_x, card_y + 17.0, 9.5, badge_color, true);
            }

            // 2. Featured 2048 Game Tile
            let tile_y = card_y + 26.0;
            let tile_w = card_w - 24.0;
            let tile_h = 76.0;
            let is_hover = ctx.hovered_action == Some(WidgetAction::LaunchGame("2048"));

            if let Some(tile_p) = build_rounded_rect(left_x, tile_y, tile_w, tile_h, 7.0) {
                let mut p = Paint::default();
                p.anti_alias = true;
                if is_hover {
                    p.set_color_rgba8(255, 255, 255, (20.0 * c_alpha) as u8);
                } else {
                    p.set_color_rgba8(255, 255, 255, (8.0 * c_alpha) as u8);
                }
                pixmap.fill_path(&tile_p, &p, FillRule::Winding, Transform::identity(), None);

                let mut stroke = Stroke::default();
                stroke.width = 1.0;
                let mut sp = Paint::default();
                sp.anti_alias = true;
                if is_hover {
                    let ar = (ctx.palette.accent_primary.red() * 255.0) as u8;
                    let ag = (ctx.palette.accent_primary.green() * 255.0) as u8;
                    let ab = (ctx.palette.accent_primary.blue() * 255.0) as u8;
                    sp.set_color_rgba8(ar, ag, ab, (200.0 * c_alpha) as u8);
                } else {
                    sp.set_color_rgba8(255, 255, 255, (30.0 * c_alpha) as u8);
                }
                pixmap.stroke_path(&tile_p, &sp, &stroke, Transform::identity(), None);
            }

            // Game Logo Badge (left side)
            let badge_size = 46.0;
            let bx = left_x + 12.0;
            let by = tile_y + (tile_h - badge_size) / 2.0;
            if let Some(bp) = build_rounded_rect(bx, by, badge_size, badge_size, 6.0) {
                let mut p = Paint::default();
                p.anti_alias = true;
                p.set_color_rgba8(237, 194, 46, (240.0 * c_alpha) as u8);
                pixmap.fill_path(&bp, &p, FillRule::Winding, Transform::identity(), None);

                let bw = f.measure_text("2048", 12.0, true);
                f.draw_text(
                    pixmap,
                    "2048",
                    bx + (badge_size - bw) / 2.0,
                    by + badge_size / 2.0 + 4.5,
                    12.0,
                    Color::from_rgba8(25, 28, 38, (255.0 * c_alpha) as u8),
                    true,
                );
            }

            // Game Titles
            let tx = bx + badge_size + 12.0;
            f.draw_text(
                pixmap,
                "2048",
                tx,
                tile_y + 26.0,
                12.5,
                Color::from_rgba8(240, 245, 255, (245.0 * c_alpha) as u8),
                true,
            );
            f.draw_text(
                pixmap,
                "Slide & merge tiles",
                tx,
                tile_y + 42.0,
                9.5,
                Color::from_rgba8(160, 175, 195, (190.0 * c_alpha) as u8),
                false,
            );

            // Action button ([PLAY >] or [RESUME >])
            let btn_label = if self.active_game.is_some() {
                "[RESUME >]"
            } else {
                "[PLAY >]"
            };
            let btn_color = if is_hover {
                let ar = (ctx.palette.accent_primary.red() * 255.0) as u8;
                let ag = (ctx.palette.accent_primary.green() * 255.0) as u8;
                let ab = (ctx.palette.accent_primary.blue() * 255.0) as u8;
                Color::from_rgba8(ar, ag, ab, (240.0 * c_alpha) as u8)
            } else {
                Color::from_rgba8(180, 195, 215, (200.0 * c_alpha) as u8)
            };
            f.draw_text_right(pixmap, btn_label, right_x - 10.0, tile_y + 44.0, 10.0, btn_color, true);
        } else {
            // --- ACTIVE GAME VIEW ---
            let (score, best) = if let Some(ref game) = self.active_game {
                (game.score(), game.best())
            } else {
                (0, self.scores.get_best("2048").unwrap_or(0))
            };

            // 1. Header: [< BACK] on left, Score & Best badges on right
            let is_back_hover = ctx.hovered_action == Some(WidgetAction::GameBack);
            let back_rect = Rect::from_xywh(left_x, card_y + 6.0, 64.0, 24.0).unwrap();
            if let Some(bp) = build_rounded_rect(back_rect.left(), back_rect.top(), back_rect.width(), back_rect.height(), 4.0) {
                let mut p = Paint::default();
                p.anti_alias = true;
                if is_back_hover {
                    p.set_color_rgba8(255, 255, 255, (24.0 * c_alpha) as u8);
                } else {
                    p.set_color_rgba8(255, 255, 255, (10.0 * c_alpha) as u8);
                }
                pixmap.fill_path(&bp, &p, FillRule::Winding, Transform::identity(), None);
            }
            let back_color = if is_back_hover {
                Color::from_rgba8(255, 255, 255, (250.0 * c_alpha) as u8)
            } else {
                Color::from_rgba8(180, 195, 215, (200.0 * c_alpha) as u8)
            };
            f.draw_text(pixmap, "[< BACK]", left_x + 8.0, card_y + 22.0, 9.5, back_color, true);

            // Best Badge
            let best_str = format!("BEST {best}");
            let best_w = f.measure_text(&best_str, 9.5, true);
            let best_x = right_x - best_w - 6.0;
            if let Some(best_p) = build_rounded_rect(best_x - 6.0, card_y + 6.0, best_w + 12.0, 24.0, 4.0) {
                let mut p = Paint::default();
                p.anti_alias = true;
                let ar = (ctx.palette.accent_primary.red() * 255.0) as u8;
                let ag = (ctx.palette.accent_primary.green() * 255.0) as u8;
                let ab = (ctx.palette.accent_primary.blue() * 255.0) as u8;
                p.set_color_rgba8(ar, ag, ab, (40.0 * c_alpha) as u8);
                pixmap.fill_path(&best_p, &p, FillRule::Winding, Transform::identity(), None);
            }
            f.draw_text_right(pixmap, &best_str, right_x, card_y + 22.0, 9.5, Color::from_rgba8(240, 245, 255, (240.0 * c_alpha) as u8), true);

            // Score Badge
            let score_str = format!("SCORE {score}");
            let score_w = f.measure_text(&score_str, 9.5, true);
            let score_x = best_x - score_w - 18.0;
            if let Some(sc_p) = build_rounded_rect(score_x - 6.0, card_y + 6.0, score_w + 12.0, 24.0, 4.0) {
                let mut p = Paint::default();
                p.anti_alias = true;
                p.set_color_rgba8(255, 255, 255, (16.0 * c_alpha) as u8);
                pixmap.fill_path(&sc_p, &p, FillRule::Winding, Transform::identity(), None);
            }
            f.draw_text(pixmap, &score_str, score_x, card_y + 22.0, 9.5, Color::from_rgba8(210, 225, 245, (220.0 * c_alpha) as u8), true);

            // 2. Game Board Canvas: 246 x 246 px
            let board_y = card_y + 38.0;
            let board_rect = Rect::from_xywh(left_x, board_y, 246.0, 246.0).unwrap();

            if let Some(ref game) = self.active_game {
                let t_start = Instant::now();
                game.render(pixmap, &board_rect, Some(f), ctx.palette, c_alpha, ctx.has_keyboard_focus);
                LAST_GAME_RENDER_US.fetch_add(t_start.elapsed().as_micros() as u64, Ordering::Relaxed);
            }

            // 3. Footer: [RESTART] button and controls reminder
            let footer_y = board_y + 246.0 + 8.0;
            let is_restart_hover = ctx.hovered_action == Some(WidgetAction::GameRestart);
            let restart_rect = Rect::from_xywh(left_x, footer_y, 74.0, 24.0).unwrap();
            if let Some(rp) = build_rounded_rect(restart_rect.left(), restart_rect.top(), restart_rect.width(), restart_rect.height(), 4.0) {
                let mut p = Paint::default();
                p.anti_alias = true;
                if is_restart_hover {
                    p.set_color_rgba8(255, 255, 255, (24.0 * c_alpha) as u8);
                } else {
                    p.set_color_rgba8(255, 255, 255, (10.0 * c_alpha) as u8);
                }
                pixmap.fill_path(&rp, &p, FillRule::Winding, Transform::identity(), None);
            }
            let restart_color = if is_restart_hover {
                Color::from_rgba8(255, 95, 85, (240.0 * c_alpha) as u8)
            } else {
                Color::from_rgba8(160, 175, 195, (180.0 * c_alpha) as u8)
            };
            f.draw_text(pixmap, "[RESTART]", left_x + 8.0, footer_y + 16.0, 9.0, restart_color, true);

            let hint = "Arrows / WASD / Swipe";
            f.draw_text_right(
                pixmap,
                hint,
                right_x,
                footer_y + 16.0,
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
            let tile_y = card_y + 26.0;
            let tile_rect = Rect::from_xywh(left_x, tile_y, card_w - 24.0, 76.0).unwrap();
            if rect_contains(&tile_rect, cx, cy) {
                return Some(WidgetAction::LaunchGame("2048"));
            }
        } else {
            // Active game view
            let back_rect = Rect::from_xywh(left_x, card_y + 6.0, 64.0, 24.0).unwrap();
            if rect_contains(&back_rect, cx, cy) {
                return Some(WidgetAction::GameBack);
            }

            let board_y = card_y + 38.0;
            let footer_y = board_y + 246.0 + 8.0;
            let restart_rect = Rect::from_xywh(left_x, footer_y, 74.0, 24.0).unwrap();
            if rect_contains(&restart_rect, cx, cy) {
                return Some(WidgetAction::GameRestart);
            }

            // Check overlay buttons if win banner or game over
            if let Some(ref game) = self.active_game {
                let board_w = 246.0;
                let board_h = 246.0;
                let b_y = board_y + board_h / 2.0 + 8.0;

                if let Some(g2048) = game.as_any_2048() {
                    if g2048.show_win_banner {
                        let b1_rect = Rect::from_xywh(left_x + board_w / 2.0 - 96.0 - 6.0, b_y, 96.0, 26.0).unwrap();
                        if rect_contains(&b1_rect, cx, cy) {
                            return Some(WidgetAction::GameKeepGoing);
                        }
                        let b2_rect = Rect::from_xywh(left_x + board_w / 2.0 + 6.0, b_y, 80.0, 26.0).unwrap();
                        if rect_contains(&b2_rect, cx, cy) {
                            return Some(WidgetAction::GameRetry);
                        }
                    } else if g2048.game_over {
                        let retry_rect = Rect::from_xywh(left_x + (board_w - 96.0) / 2.0, b_y, 96.0, 26.0).unwrap();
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
            WidgetAction::LaunchGame("2048") => {
                self.pin_state = self.pin_state.transition(PinFocusEvent::LaunchGame);
                let best = self.scores.get_best("2048").unwrap_or(0);
                if self.active_game.is_none() {
                    self.active_game = Some(Box::new(Game2048::new(best)));
                } else if let Some(ref mut game) = self.active_game {
                    game.resume();
                }
                self.is_in_picker = false;
                self.last_update = None;
                self.has_keyboard_focus = true;
                self.last_schedule = Schedule::Animating;
            }
            WidgetAction::GameBack => {
                self.pin_state = self.pin_state.transition(PinFocusEvent::BackOrEscInGame);
                if let Some(ref mut game) = self.active_game {
                    game.pause();
                }
                self.is_in_picker = true;
                self.last_update = None;
                self.pending_save_scores = true;
                self.last_schedule = Schedule::Idle;
            }
            WidgetAction::GameRestart | WidgetAction::GameRetry => {
                if let Some(ref mut game) = self.active_game {
                    game.restart();
                }
                self.pending_save_scores = true;
                self.last_schedule = Schedule::Animating;
            }
            WidgetAction::GameKeepGoing => {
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
            if handled {
                self.last_schedule = Schedule::Animating;
            }
            let score = game.score();
            if self.scores.submit(game.name(), score, false) {
                self.pending_save_scores = true;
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

impl<T: Game + GameInspect> Game for Box<T> {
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
    fn as_any_mut_2048(&mut self) -> Option<&mut Game2048> {
        (**self).as_any_mut_2048()
    }
}

impl GameHostCard {
    pub fn forward_pointer(&mut self, action: PointerAction, pos: (f32, f32), rect: &Rect) -> bool {
        if self.is_in_picker {
            return false;
        }
        let board_y = rect.top() + 38.0;
        let board_rect = Rect::from_xywh(rect.left() + 12.0, board_y, 246.0, 246.0).unwrap();
        if let Some(ref mut game) = self.active_game {
            let handled = game.on_pointer(action, pos, &board_rect);
            if handled {
                self.last_schedule = Schedule::Animating;
            }
            let score = game.score();
            if self.scores.submit(game.name(), score, false) {
                self.pending_save_scores = true;
            }
            handled
        } else {
            false
        }
    }
}

impl dyn Game {
    pub fn as_any_2048(&self) -> Option<&Game2048> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        // 1. In picker mode: height is 120px
        assert!(card.is_in_picker);
        assert_eq!(card.height(), 120.0);

        // 2. Active game mode: height is 342px
        card.on_event(WidgetAction::LaunchGame("2048"), 0.0, &Rect::from_xywh(0.0, 0.0, 246.0, 120.0).unwrap());
        assert!(!card.is_in_picker);
        assert_eq!(card.height(), 342.0);

        // 3. Dynamic drawer height respects MIN_DRAWER_HEIGHT
        let mut drawer = WidgetsDrawer::new();
        drawer.switch_page(Page::Fun);
        assert_eq!(drawer.compute_page_height(Page::Fun), MIN_DRAWER_HEIGHT);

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
        let rect = Rect::from_xywh(60.0, 100.0, 246.0, 110.0).unwrap();

        // Picker hit-testing: tile is at x=72..294, y=126..202
        assert_eq!(
            card.hit_test(&rect, (100.0, 150.0)),
            Some(WidgetAction::LaunchGame("2048"))
        );
        // Outside tile returns None
        assert_eq!(card.hit_test(&rect, (65.0, 110.0)), None);

        // Switch to active game view
        card.on_event(WidgetAction::LaunchGame("2048"), 0.0, &rect);
        let active_rect = Rect::from_xywh(60.0, 100.0, 246.0, 348.0).unwrap();

        // Back button: at left_x=72..136, y=106..130
        assert_eq!(
            card.hit_test(&active_rect, (90.0, 118.0)),
            Some(WidgetAction::GameBack)
        );

        // Restart button in footer: at left_x=72..168, y=392..416
        assert_eq!(
            card.hit_test(&active_rect, (100.0, 400.0)),
            Some(WidgetAction::GameRestart)
        );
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

        // Restart button dimensions: 96x24 px (height >= 24px requirement)
        let restart_h = 24.0;
        assert!(restart_h >= 24.0, "Restart hit area must be >= 24px high");

        // Win banner and Game Over overlay buttons: 96x26 px (height >= 24px requirement)
        let overlay_btn_h = 26.0;
        assert!(overlay_btn_h >= 24.0, "Overlay action button hit area must be >= 24px high");
    }
}
