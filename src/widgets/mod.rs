pub mod card;
pub mod layout;
pub mod draw;
pub mod cards;

use std::collections::HashMap;
use std::time::Instant;
use tiny_skia::{FillRule, Paint, PixmapMut, Rect, Stroke, Transform};

use crate::theme::NeobrutalistPalette;

pub use card::{ButtonPressState, Card, RenderCtx, WidgetAction};
pub use layout::Layout;
pub use draw::{build_rounded_rect, rect_contains, FontEngine, CARD_RADIUS};
pub use cards::{ClockCard, QuickActionsCard, MediaCard, SystemMonitorCard, VolumeCard};

pub const DRAWER_WIDTH: f32 = 270.0;
pub const DRAWER_HEIGHT: f32 = 463.0;

pub struct WidgetsDrawer {
    pub progress: f32,
    pub target_progress: f32,
    pub velocity: f32,
    pub card_progress: Vec<f32>,
    pub card_velocity: Vec<f32>,
    pub hovered_action: Option<WidgetAction>,
    pub hover_opacities: HashMap<WidgetAction, f32>,
    pub button_press_states: HashMap<WidgetAction, ButtonPressState>,
    pub last_periodic_draw: Instant,
    pub cards: Vec<Box<dyn Card>>,
    pub cached_rects: Vec<Rect>,
}

impl WidgetsDrawer {
    pub fn new() -> Self {
        let cards: Vec<Box<dyn Card>> = vec![
            Box::new(ClockCard::new()),
            Box::new(QuickActionsCard::new()),
            Box::new(MediaCard::new()),
            Box::new(SystemMonitorCard::new()),
            Box::new(VolumeCard::new()),
        ];
        let n_cards = cards.len();
        Self {
            progress: 0.0,
            target_progress: 0.0,
            velocity: 0.0,
            card_progress: vec![0.0; n_cards],
            card_velocity: vec![0.0; n_cards],
            hovered_action: None,
            hover_opacities: HashMap::new(),
            button_press_states: HashMap::new(),
            last_periodic_draw: Instant::now(),
            cards,
            cached_rects: Vec::new(),
        }
    }

    pub fn release_press(&mut self) {
        for state in self.button_press_states.values_mut() {
            state.is_pointer_held = false;
            if state.frames_in_down >= 4 {
                state.phase = 2;
            }
        }
        for card in &mut self.cards {
            card.release_press();
        }
    }

    pub fn step_animation(&mut self) -> bool {
        let mut still_animating = false;

        // 1. Drawer outer spring with elastic overshoot
        let diff = self.target_progress - self.progress;
        if diff.abs() > 0.002 || self.velocity.abs() > 0.002 {
            let (stiffness, damping) = if self.target_progress > 0.5 {
                (0.040, 0.78)
            } else {
                (0.045, 0.76)
            };
            self.velocity = (self.velocity + diff * stiffness) * damping;
            self.progress += self.velocity;
            still_animating = true;
        } else {
            self.progress = self.target_progress;
            self.velocity = 0.0;
        }

        // 2. Staggered card cascading entrance springs
        let n_cards = self.cards.len();
        if self.card_progress.len() != n_cards {
            self.card_progress.resize(n_cards, 0.0);
            self.card_velocity.resize(n_cards, 0.0);
        }

        for i in 0..n_cards {
            let target = if self.target_progress > 0.5 {
                let trigger = i as f32 * 0.08;
                if self.progress >= trigger { 1.0 } else { 0.0 }
            } else {
                0.0
            };

            let c_diff = target - self.card_progress[i];
            if c_diff.abs() > 0.002 || self.card_velocity[i].abs() > 0.002 {
                let (c_stiff, c_damp) = if target > 0.5 {
                    (0.052 + i as f32 * 0.006, 0.76)
                } else {
                    (0.075, 0.76)
                };
                self.card_velocity[i] = (self.card_velocity[i] + c_diff * c_stiff) * c_damp;
                self.card_progress[i] = (self.card_progress[i] + self.card_velocity[i]).clamp(0.0, 1.05);
                still_animating = true;
            } else {
                self.card_progress[i] = target;
                self.card_velocity[i] = 0.0;
            }
        }

        // 3. Tactile button click spring bounce
        let mut to_remove = Vec::new();
        for (action, state) in self.button_press_states.iter_mut() {
            let target = if state.phase == 1 { 0.85 } else { 1.0 };
            let stiffness = if state.phase == 1 { 0.10 } else { 0.08 };
            let damping = if state.phase == 1 { 0.76 } else { 0.80 };

            let displacement = target - state.scale;
            state.velocity = (state.velocity + displacement * stiffness) * damping;
            state.scale += state.velocity;
            state.frames_in_down += 1;

            if state.phase == 1 {
                if (state.scale <= 0.87 && !state.is_pointer_held && state.frames_in_down >= 6)
                    || (!state.is_pointer_held && state.frames_in_down >= 10)
                {
                    state.phase = 2;
                }
            } else if state.phase == 2
                && (state.scale - 1.0).abs() < 0.005
                && state.velocity.abs() < 0.004
                && state.frames_in_down > 12
            {
                to_remove.push(*action);
            }
            still_animating = true;
        }
        for action in to_remove {
            self.button_press_states.remove(&action);
        }

        // 4. Smooth button hover fade transitions
        let all_actions = [
            WidgetAction::QuickScreenshot,
            WidgetAction::QuickSearch,
            WidgetAction::QuickTerminal,
            WidgetAction::QuickLock,
            WidgetAction::MediaPrev,
            WidgetAction::MediaPlayPause,
            WidgetAction::MediaNext,
            WidgetAction::VolumeDec,
            WidgetAction::VolumeMute,
            WidgetAction::MicMute,
            WidgetAction::VolumeInc,
        ];
        for act in all_actions {
            let target_hover = if self.hovered_action == Some(act) { 1.0 } else { 0.0 };
            let cur = self.hover_opacities.entry(act).or_insert(0.0);
            let h_diff = target_hover - *cur;
            if h_diff.abs() > 0.02 {
                *cur += h_diff * 0.22;
                still_animating = true;
            } else {
                *cur = target_hover;
            }
        }

        // 5. Card-internal animation steps (e.g. liquid gauges)
        for card in &mut self.cards {
            if card.step_animation() {
                still_animating = true;
            }
        }

        still_animating
    }

    pub fn drawer_bounds(&self, tab_x: f32, tab_y: f32, tab_height: f32) -> Rect {
        let slide_offset = (1.0 - self.progress) * -34.0;
        let x = tab_x + 8.0 + slide_offset;
        let dock_cy = tab_y + tab_height / 2.0;
        let y = (dock_cy - DRAWER_HEIGHT / 2.0).max(10.0);
        Rect::from_xywh(x, y, DRAWER_WIDTH, DRAWER_HEIGHT).unwrap()
    }

    pub fn update_hover(
        &mut self,
        tab_x: f32,
        tab_y: f32,
        tab_height: f32,
        cursor_pos: Option<(f64, f64)>,
    ) -> bool {
        let old_hover = self.hovered_action;
        self.hovered_action = None;

        if let Some((cx, cy)) = cursor_pos {
            let cx = cx as f32;
            let cy = cy as f32;

            let bounds = self.drawer_bounds(tab_x, tab_y, tab_height);
            if rect_contains(&bounds, cx, cy) {
                let rects = Layout::compute(&bounds, &self.cards);
                self.cached_rects = rects.clone();

                for (card, rect) in self.cards.iter().zip(&rects) {
                    if let Some(action) = card.hit_test(rect, (cx, cy)) {
                        self.hovered_action = Some(action);
                        break;
                    }
                }
            }
        }

        old_hover != self.hovered_action
    }

    pub fn handle_click(&mut self, action: WidgetAction, cursor_x: f32, tab_x: f32) {
        // Trigger tactile spring compression
        self.button_press_states.insert(
            action,
            ButtonPressState {
                scale: 1.0,
                velocity: -0.034,
                phase: 1,
                is_pointer_held: true,
                frames_in_down: 0,
            },
        );

        if self.cached_rects.len() != self.cards.len() {
            let fallback_bounds = Rect::from_xywh(tab_x + 8.0, 10.0, DRAWER_WIDTH, DRAWER_HEIGHT).unwrap();
            self.cached_rects = Layout::compute(&fallback_bounds, &self.cards);
        }

        for (card, rect) in self.cards.iter_mut().zip(&self.cached_rects) {
            card.on_event(action, cursor_x, rect);
        }
    }

    pub fn tick(&mut self, now: Instant, visible: bool) -> bool {
        if !visible || self.progress < 0.01 {
            return false;
        }
        let mut changed = false;
        for card in &mut self.cards {
            if card.tick(now, visible) {
                changed = true;
            }
        }
        changed
    }

    pub fn render(
        &mut self,
        pixmap: &mut PixmapMut,
        tab_x: f32,
        tab_y: f32,
        tab_height: f32,
        palette: &NeobrutalistPalette,
        font: Option<&FontEngine>,
        dock_alpha: f32,
    ) {
        if self.progress < 0.01 {
            return;
        }

        let alpha = (self.progress * dock_alpha).clamp(0.0, 1.0);
        let bounds = self.drawer_bounds(tab_x, tab_y, tab_height);

        // 1. OUTER DRAWER CONTAINER (Frosted acrylic glass with dynamic accent border)
        if let Some(panel_p) = build_rounded_rect(
            bounds.left(),
            bounds.top(),
            bounds.width(),
            bounds.height(),
            CARD_RADIUS,
        ) {
            let mut bg_paint = Paint::default();
            bg_paint.anti_alias = true;
            let bg_r = (palette.tab_bg.red() * 255.0) as u8;
            let bg_g = (palette.tab_bg.green() * 255.0) as u8;
            let bg_b = (palette.tab_bg.blue() * 255.0) as u8;
            bg_paint.set_color_rgba8(bg_r, bg_g, bg_b, (244.0 * alpha) as u8);
            pixmap.fill_path(&panel_p, &bg_paint, FillRule::Winding, Transform::identity(), None);

            // Subtle outer accent hairline border
            let mut border_paint = Paint::default();
            border_paint.anti_alias = true;
            let ar = (palette.accent_primary.red() * 255.0) as u8;
            let ag = (palette.accent_primary.green() * 255.0) as u8;
            let ab = (palette.accent_primary.blue() * 255.0) as u8;
            border_paint.set_color_rgba8(ar, ag, ab, (210.0 * alpha) as u8);
            let mut s = Stroke::default();
            s.width = 1.4;
            pixmap.stroke_path(&panel_p, &border_paint, &s, Transform::identity(), None);
        }

        // Layout pass
        let rects = Layout::compute(&bounds, &self.cards);
        self.cached_rects = rects.clone();

        for (i, card) in self.cards.iter().enumerate() {
            let c_prog = if i < self.card_progress.len() {
                self.card_progress[i]
            } else {
                1.0
            };

            if c_prog > 0.01 {
                let c_alpha = alpha * c_prog.clamp(0.0, 1.0);
                let c_slide = (1.0 - c_prog.min(1.0)) * -22.0;

                let ctx = RenderCtx {
                    palette,
                    font,
                    alpha,
                    card_alpha: c_alpha,
                    card_slide: c_slide,
                    hovered_action: self.hovered_action,
                    hover_opacities: &self.hover_opacities,
                    button_press_states: &self.button_press_states,
                };

                card.render(pixmap, &rects[i], &ctx);
            }
        }
    }
}

impl Default for WidgetsDrawer {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::time::Duration;
    use cards::clock::{MOCK_TIME, MOCK_UPTIME, get_current_time_and_date, get_system_uptime};
    use cards::media::format_duration;
    use cards::system_monitor::SysStats;

    #[test]
    fn test_sys_stats_proc_reading() {
        let mut stats = SysStats::new();
        stats.update();
        println!(
            "CPU Usage: {:.1}%, RAM: {:.2}/{:.2} GB ({:.1}%)",
            stats.cpu_pct, stats.ram_used_gb, stats.ram_total_gb, stats.ram_pct
        );
        assert!(stats.ram_total_gb > 0.0, "Total RAM should be greater than 0");
    }

    #[test]
    fn test_time_and_date_formatting() {
        let (time, am_pm, date) = get_current_time_and_date();
        assert_eq!(time.len(), 8, "Time should be formatted as HH:MM:SS");
        assert_eq!(time.matches(':').count(), 2, "Time should contain two ':'");
        assert!(am_pm == "AM" || am_pm == "PM", "am_pm should be AM or PM");
        assert!(!date.is_empty(), "Date string should not be empty");
    }

    #[test]
    fn test_uptime_reading() {
        let up = get_system_uptime();
        assert!(up.starts_with("up "), "Uptime should start with 'up '");
        assert!(up.contains('m'), "Uptime should contain minutes marker 'm'");
    }

    #[test]
    fn test_format_duration() {
        assert_eq!(format_duration(0.0), "00:00");
        assert_eq!(format_duration(65.0), "01:05");
        assert_eq!(format_duration(185.0), "03:05");
    }

    #[test]
    fn test_widgets_drawer_spring_and_bounds() {
        let mut drawer = WidgetsDrawer::new();
        drawer.target_progress = 1.0;
        let bounds = drawer.drawer_bounds(52.0, 100.0, 404.0);
        assert_eq!(bounds.width(), DRAWER_WIDTH);
        assert_eq!(bounds.height(), DRAWER_HEIGHT);

        let mut stepped = false;
        for _ in 0..60 {
            if drawer.step_animation() {
                stepped = true;
            }
        }
        assert!(stepped, "WidgetsDrawer spring animation should advance");
        assert!(drawer.progress > 0.5, "Progress should advance towards target");
    }

    #[test]
    fn test_golden_render() {
        if let Ok(mut guard) = MOCK_TIME.lock() {
            *guard = Some(("10:45:00".to_string(), "AM", "Monday, Nov 10".to_string()));
        }
        if let Ok(mut guard) = MOCK_UPTIME.lock() {
            *guard = Some("up 12h 30m".to_string());
        }

        let mut drawer = WidgetsDrawer::new();
        drawer.progress = 1.0;
        drawer.target_progress = 1.0;
        drawer.card_progress = vec![1.0; 5];

        let future = Instant::now() + Duration::from_secs(3600);

        // Populate media card mock state
        if let Some(media_card) = drawer.cards[2].as_any_mut_media() {
            media_card.animated_media_prog = 0.3504673;
            media_card.media.last_check = future;
            media_card.media.title = "Starboy".to_string();
            media_card.media.artist = "The Weeknd".to_string();
            media_card.media.status = "Playing".to_string();
            media_card.media.player_name = "Spotify".to_string();
            media_card.media.position_secs = 75.0;
            media_card.media.length_secs = 214.0;
        }

        // Populate system monitor mock state
        if let Some(sys_card) = drawer.cards[3].as_any_mut_sys() {
            sys_card.animated_cpu = 0.42;
            sys_card.animated_ram = 0.531;
            sys_card.sys_stats.last_check = future;
            sys_card.sys_stats.cpu_pct = 42.0;
            sys_card.sys_stats.ram_used_gb = 8.5;
            sys_card.sys_stats.ram_total_gb = 16.0;
            sys_card.sys_stats.ram_pct = 53.1;
        }

        // Populate volume mock state
        if let Some(vol_card) = drawer.cards[4].as_any_mut_vol() {
            vol_card.animated_vol = 0.70;
            vol_card.volume.last_check = future;
            vol_card.volume.volume = 0.70;
            vol_card.volume.muted = false;
            vol_card.volume.mic_muted = false;
        }

        let palette = NeobrutalistPalette::default();
        let font = FontEngine::load();

        let mut pixmap = tiny_skia::Pixmap::new(340, 600).expect("pixmap creation");
        pixmap.fill(tiny_skia::Color::TRANSPARENT);

        let mut pixmap_mut = pixmap.as_mut();
        drawer.render(
            &mut pixmap_mut,
            52.0,
            100.0,
            404.0,
            &palette,
            font.as_ref(),
            1.0,
        );

        let golden_path = "tests/golden/drawer_golden.png";
        let golden_pixmap = tiny_skia::Pixmap::load_png(golden_path).expect("load golden pixmap");
        let current_bytes = pixmap.data();
        let golden_bytes = golden_pixmap.data();
        assert_eq!(current_bytes.len(), golden_bytes.len(), "Image buffer sizes must match");

        let mut diff_count = 0;
        let mut first_diffs = Vec::new();
        for y in 0..600 {
            for x in 0..340 {
                let idx = (y * 340 + x) * 4;
                let ca = &current_bytes[idx..idx + 4];
                let ga = &golden_bytes[idx..idx + 4];
                if ca != ga {
                    diff_count += 1;
                    if first_diffs.len() < 10 {
                        first_diffs.push((x, y, ca.to_vec(), ga.to_vec()));
                    }
                }
            }
        }
        for (x, y, ca, ga) in &first_diffs {
            println!("Diff at ({x}, {y}): current={ca:?}, golden={ga:?}");
        }
        assert_eq!(diff_count, 0, "Current render diverges from golden image at {diff_count} pixels");

        // Clean up mock
        if let Ok(mut guard) = MOCK_TIME.lock() {
            *guard = None;
        }
        if let Ok(mut guard) = MOCK_UPTIME.lock() {
            *guard = None;
        }
    }
}
