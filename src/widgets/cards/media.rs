use std::time::{Duration, Instant};
use tiny_skia::{Color, Paint, PixmapMut, Rect, Stroke, Transform};

use crate::widgets::card::{Card, RenderCtx, WidgetAction};
use crate::widgets::draw::{
    build_rounded_rect, draw_next_icon, draw_pause_icon, draw_play_icon, draw_prev_icon,
    rect_contains, render_button_frame, render_card_background, SliderBar,
};

pub fn format_duration(seconds: f32) -> String {
    let s = seconds.max(0.0) as u32;
    let m = s / 60;
    let rem_s = s % 60;
    format!("{:02}:{:02}", m, rem_s)
}

pub struct MediaState {
    pub title: String,
    pub artist: String,
    pub status: String,
    pub player_name: String,
    pub position_secs: f32,
    pub length_secs: f32,
    pub last_check: Instant,
}

impl MediaState {
    pub fn new() -> Self {
        Self {
            title: "No Media Playing".to_string(),
            artist: "System Audio".to_string(),
            status: "Idle".to_string(),
            player_name: String::new(),
            position_secs: 0.0,
            length_secs: 0.0,
            last_check: Instant::now() - Duration::from_secs(10),
        }
    }
}

impl Default for MediaState {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MediaAction {
    PlayPause,
    Next,
    Previous,
    Seek(f32),
}

pub struct MediaCard {
    pub media: MediaState,
    pub animated_media_prog: f32,
    pub in_flight: bool,
    pub needs_fetch: bool,
    pub pending_action: Option<MediaAction>,
    pub ignore_seek_until: Option<Instant>,
    pub last_seek_at: Option<Instant>,
    pub position_updated_at: Option<Instant>,
    pub is_dragging: bool,
    pub last_live_tick: Option<Instant>,
}

impl MediaCard {
    pub fn new() -> Self {
        Self {
            media: MediaState::new(),
            animated_media_prog: 0.0,
            in_flight: false,
            needs_fetch: true,
            pending_action: None,
            ignore_seek_until: None,
            last_seek_at: None,
            position_updated_at: None,
            is_dragging: false,
            last_live_tick: None,
        }
    }

    pub fn live_position_secs(&self, now: Instant) -> f32 {
        if self.is_dragging {
            if self.media.length_secs > 0.0 {
                (self.animated_media_prog * self.media.length_secs).clamp(0.0, self.media.length_secs)
            } else {
                self.media.position_secs
            }
        } else if self.media.status.eq_ignore_ascii_case("playing") {
            if let Some(updated_at) = self.position_updated_at {
                let elapsed = now.saturating_duration_since(updated_at).as_secs_f32();
                let extrapolated = self.media.position_secs + elapsed;
                if self.media.length_secs > 0.0 {
                    extrapolated.min(self.media.length_secs)
                } else {
                    extrapolated
                }
            } else {
                self.media.position_secs
            }
        } else {
            self.media.position_secs
        }
    }

    pub fn update_media(&mut self, data: crate::services::MediaStateData) {
        self.in_flight = false;
        let now = Instant::now();
        let ignore_seek = self.ignore_seek_until.map(|d| now < d).unwrap_or(false);

        self.media.title = data.title;
        self.media.artist = data.artist;
        self.media.player_name = data.player_name;
        self.media.length_secs = data.length_secs;

        if !ignore_seek {
            self.media.status = data.status;
            self.media.position_secs = data.position_secs;
            self.position_updated_at = Some(now);
            if !self.is_dragging && self.media.length_secs > 0.0 {
                self.animated_media_prog = (self.media.position_secs / self.media.length_secs).clamp(0.0, 1.0);
            }
        }
    }
}

impl Default for MediaCard {
    fn default() -> Self {
        Self::new()
    }
}

impl Card for MediaCard {
    fn id(&self) -> &'static str {
        "media"
    }

    fn height(&self) -> f32 {
        120.0
    }

    fn tick(&mut self, now: Instant, visible: bool) -> bool {
        if !visible {
            return false;
        }
        let mut needs_redraw = false;

        if !self.in_flight && now.duration_since(self.media.last_check).as_millis() >= 750 {
            self.needs_fetch = true;
            self.media.last_check = now;
            needs_redraw = true;
        }

        if self.media.status.eq_ignore_ascii_case("playing") {
            let should_tick = match self.last_live_tick {
                None => true,
                Some(last) => now.saturating_duration_since(last) >= Duration::from_millis(200),
            };
            if should_tick {
                self.last_live_tick = Some(now);
                if !self.is_dragging && self.media.length_secs > 0.0 {
                    let live_pos = self.live_position_secs(now);
                    self.animated_media_prog = (live_pos / self.media.length_secs).clamp(0.0, 1.0);
                }
                needs_redraw = true;
            }
        }

        needs_redraw
    }

    fn step_animation(&mut self) -> bool {
        let is_playing = self.media.status.eq_ignore_ascii_case("playing");
        let now = Instant::now();
        let target_media = if self.media.length_secs > 0.0 {
            let pos = if is_playing && !self.is_dragging {
                self.live_position_secs(now)
            } else {
                self.media.position_secs
            };
            (pos / self.media.length_secs).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let media_diff = target_media - self.animated_media_prog;
        if media_diff.abs() > 0.002 {
            self.animated_media_prog += media_diff * 0.25;
            true
        } else {
            self.animated_media_prog = target_media;
            false
        }
    }

    fn render(&self, pixmap: &mut PixmapMut, rect: &Rect, ctx: &RenderCtx) {
        let c2_alpha = ctx.card_alpha;
        let card_x = rect.left() + ctx.card_slide;
        let card_w = rect.width();
        let media_y = rect.top();
        let media_h = rect.height();
        let left_x = card_x + 12.0;
        let right_x = card_x + card_w - 12.0;
        let bar_w = card_w - 24.0;

        render_card_background(pixmap, card_x, media_y, card_w, media_h, c2_alpha, ctx.mask);

        let is_playing = self.media.status.eq_ignore_ascii_case("playing");
        let is_paused = self.media.status.eq_ignore_ascii_case("paused");
        let is_idle = !is_playing && !is_paused;

        if let Some(f) = ctx.font {
            // Status tag
            let (tag_text, tag_color) = if is_playing {
                ("NOW PLAYING", Color::from_rgba8(
                    (ctx.palette.accent_primary.red() * 255.0) as u8,
                    (ctx.palette.accent_primary.green() * 255.0) as u8,
                    (ctx.palette.accent_primary.blue() * 255.0) as u8,
                    (245.0 * c2_alpha) as u8,
                ))
            } else if is_paused {
                ("PAUSED", Color::from_rgba8(240, 195, 125, (230.0 * c2_alpha) as u8))
            } else {
                ("MEDIA IDLE", Color::from_rgba8(195, 205, 220, (210.0 * c2_alpha) as u8))
            };
            f.draw_text(pixmap, tag_text, left_x, media_y + 17.0, 9.5, tag_color, true);

            // Source / Player tag badge (e.g. [Spotify], [KDE Connect])
            if !self.media.player_name.is_empty() {
                let p_name = self.media.player_name.to_uppercase();
                let p_w = f.measure_text(&p_name, 8.5, true);
                let p_pill_w = p_w + 10.0;
                let p_pill_x = right_x - p_pill_w;
                let p_pill_y = media_y + 8.0;
                let p_pill_h = 15.0;

                if let Some(pp) = build_rounded_rect(p_pill_x, p_pill_y, p_pill_w, p_pill_h, 3.5) {
                    let mut pp_paint = Paint::default();
                    pp_paint.anti_alias = true;
                    pp_paint.set_color_rgba8(255, 255, 255, (25.0 * c2_alpha) as u8);
                    pixmap.fill_path(&pp, &pp_paint, tiny_skia::FillRule::Winding, Transform::identity(), ctx.mask);

                    let mut pp_border = Paint::default();
                    pp_border.anti_alias = true;
                    pp_border.set_color_rgba8(255, 255, 255, (60.0 * c2_alpha) as u8);
                    let mut s = Stroke::default();
                    s.width = 1.0;
                    pixmap.stroke_path(&pp, &pp_border, &s, Transform::identity(), ctx.mask);

                    let p_color = Color::from_rgba8(225, 232, 242, (220.0 * c2_alpha) as u8);
                    f.draw_text_center(pixmap, &p_name, p_pill_x + p_pill_w / 2.0, media_y + 19.0, 8.5, p_color, true);
                }
            }

            // Title (clean truncation to bar width)
            let max_chars = 28;
            let display_title = if self.media.title.chars().count() > max_chars {
                let t: String = self.media.title.chars().take(max_chars - 3).collect();
                format!("{t}...")
            } else {
                self.media.title.clone()
            };
            let title_color = Color::from_rgba8(255, 255, 255, (250.0 * c2_alpha) as u8);
            f.draw_text(pixmap, &display_title, left_x, media_y + 34.0, 12.0, title_color, true);

            // Artist / "System Audio"
            let max_artist = 32;
            let display_artist = if self.media.artist.chars().count() > max_artist {
                let a: String = self.media.artist.chars().take(max_artist - 3).collect();
                format!("{a}...")
            } else {
                self.media.artist.clone()
            };
            let artist_color = Color::from_rgba8(215, 224, 236, (225.0 * c2_alpha) as u8);
            f.draw_text(pixmap, &display_artist, left_x, media_y + 48.0, 10.5, artist_color, false);
        }

        // Track Progress Scrub Bar
        let track_bar_y = media_y + 57.0;
        let now = Instant::now();
        let live_secs = self.live_position_secs(now);
        let display_prog = if is_playing && !self.is_dragging && self.media.length_secs > 0.0 {
            (live_secs / self.media.length_secs).clamp(0.0, 1.0)
        } else {
            self.animated_media_prog
        };

        if is_idle {
            SliderBar::render_progress_bar(pixmap, left_x, track_bar_y, bar_w, 4.0, display_prog, ctx.palette, c2_alpha, ctx.mask);
        } else {
            let seek_hover = ctx.hover_opacities.get(&WidgetAction::MediaSeek).copied().unwrap_or(0.0);
            let seek_scale = ctx.button_press_states.get(&WidgetAction::MediaSeek).map(|s| s.scale).unwrap_or(1.0);
            SliderBar::render_slider(
                pixmap,
                left_x,
                track_bar_y,
                bar_w,
                4.5,
                display_prog,
                5.5,
                None,
                ctx.palette,
                c2_alpha,
                seek_hover,
                seek_scale,
                ctx.mask,
            );
        }

        if let Some(f) = ctx.font {
            let time_sub_color = Color::from_rgba8(200, 212, 228, (215.0 * c2_alpha) as u8);
            let elapsed_str = if is_idle && self.media.position_secs <= 0.0 {
                "00:00".to_string()
            } else {
                format_duration(live_secs)
            };
            f.draw_text(pixmap, &elapsed_str, left_x, media_y + 72.0, 9.5, time_sub_color, false);

            if self.media.length_secs > 0.0 {
                let dur_str = format_duration(self.media.length_secs);
                f.draw_text_right(pixmap, &dur_str, right_x, media_y + 72.0, 9.5, time_sub_color, false);
            } else {
                let idle_tag = if is_idle { "NO MEDIA" } else { "LIVE" };
                f.draw_text_right(pixmap, idle_tag, right_x, media_y + 72.0, 9.0, time_sub_color, false);
            }
        }

        // Media Controls row
        let cx_btn = card_x + card_w / 2.0;
        let btn_cy = media_y + 96.0;
        let prev_r = Rect::from_xywh(cx_btn - 56.0, btn_cy - 13.0, 34.0, 26.0).unwrap();
        let play_r = Rect::from_xywh(cx_btn - 20.0, btn_cy - 14.0, 40.0, 28.0).unwrap();
        let next_r = Rect::from_xywh(cx_btn + 22.0, btn_cy - 13.0, 34.0, 26.0).unwrap();

        let icon_alpha = if is_idle { c2_alpha * 0.35 } else { c2_alpha };

        // Prev button
        render_button_frame(pixmap, &prev_r, Some(WidgetAction::MediaPrev), ctx.palette, c2_alpha, is_idle, ctx.hover_opacities, ctx.button_press_states, ctx.mask);
        let prev_scale = ctx.button_press_states.get(&WidgetAction::MediaPrev).map(|s| s.scale).unwrap_or(1.0);
        draw_prev_icon(pixmap, prev_r.left() + prev_r.width() / 2.0, btn_cy, prev_scale, icon_alpha, ctx.mask);

        // Play / Pause button
        render_button_frame(pixmap, &play_r, Some(WidgetAction::MediaPlayPause), ctx.palette, c2_alpha, is_idle, ctx.hover_opacities, ctx.button_press_states, ctx.mask);
        let play_scale = ctx.button_press_states.get(&WidgetAction::MediaPlayPause).map(|s| s.scale).unwrap_or(1.0);
        if is_playing {
            draw_pause_icon(pixmap, play_r.left() + play_r.width() / 2.0, btn_cy, play_scale, icon_alpha, ctx.mask);
        } else {
            draw_play_icon(pixmap, play_r.left() + play_r.width() / 2.0, btn_cy, play_scale, icon_alpha, ctx.mask);
        }

        // Next button
        render_button_frame(pixmap, &next_r, Some(WidgetAction::MediaNext), ctx.palette, c2_alpha, is_idle, ctx.hover_opacities, ctx.button_press_states, ctx.mask);
        let next_scale = ctx.button_press_states.get(&WidgetAction::MediaNext).map(|s| s.scale).unwrap_or(1.0);
        draw_next_icon(pixmap, next_r.left() + next_r.width() / 2.0, btn_cy, next_scale, icon_alpha, ctx.mask);
    }

    fn hit_test(&self, rect: &Rect, cursor_pos: (f32, f32)) -> Option<WidgetAction> {
        let (cx, cy) = cursor_pos;
        let is_media_idle = !self.media.status.eq_ignore_ascii_case("playing")
            && !self.media.status.eq_ignore_ascii_case("paused");

        if is_media_idle {
            return None;
        }

        let card_x = rect.left();
        let card_w = rect.width();
        let media_y = rect.top();
        let left_x = card_x + 12.0;
        let bar_w = card_w - 24.0;

        let media_bar_r = Rect::from_xywh(left_x, media_y + 51.0, bar_w, 16.0).unwrap();
        let cx_btn = card_x + card_w / 2.0;
        let btn_cy = media_y + 96.0;
        let prev_r = Rect::from_xywh(cx_btn - 56.0, btn_cy - 13.0, 34.0, 26.0).unwrap();
        let play_r = Rect::from_xywh(cx_btn - 20.0, btn_cy - 14.0, 40.0, 28.0).unwrap();
        let next_r = Rect::from_xywh(cx_btn + 22.0, btn_cy - 13.0, 34.0, 26.0).unwrap();

        if rect_contains(&media_bar_r, cx, cy) {
            Some(WidgetAction::MediaSeek)
        } else if rect_contains(&prev_r, cx, cy) {
            Some(WidgetAction::MediaPrev)
        } else if rect_contains(&play_r, cx, cy) {
            Some(WidgetAction::MediaPlayPause)
        } else if rect_contains(&next_r, cx, cy) {
            Some(WidgetAction::MediaNext)
        } else {
            None
        }
    }

    fn on_event(&mut self, action: WidgetAction, cursor_x: f32, rect: &Rect) {
        match action {
            WidgetAction::MediaPrev => {
                self.pending_action = Some(MediaAction::Previous);
            }
            WidgetAction::MediaPlayPause => {
                let now = Instant::now();
                if self.media.status.eq_ignore_ascii_case("playing") {
                    self.media.position_secs = self.live_position_secs(now);
                    self.media.status = "Paused".to_string();
                    self.position_updated_at = None;
                } else {
                    self.media.status = "Playing".to_string();
                    self.position_updated_at = Some(now);
                }
                self.ignore_seek_until = Some(now + Duration::from_millis(400));
                self.pending_action = Some(MediaAction::PlayPause);
            }
            WidgetAction::MediaNext => {
                self.pending_action = Some(MediaAction::Next);
            }
            WidgetAction::MediaSeek => {
                let bar_x = rect.left() + 12.0;
                let bar_w = rect.width() - 24.0;
                let pct = ((cursor_x - bar_x) / bar_w).clamp(0.0, 1.0);
                if self.media.length_secs > 0.0 {
                    let target_sec = (pct * self.media.length_secs).max(0.0);
                    self.media.position_secs = target_sec;
                    self.animated_media_prog = pct;
                    self.ignore_seek_until = Some(Instant::now() + Duration::from_millis(400));
                    self.position_updated_at = Some(Instant::now());
                    self.is_dragging = true;

                    let now = Instant::now();
                    let should_send = match self.last_seek_at {
                        None => true,
                        Some(last) => now.duration_since(last) >= Duration::from_millis(50),
                    };
                    if should_send {
                        self.last_seek_at = Some(now);
                        self.pending_action = Some(MediaAction::Seek(target_sec));
                    }
                }
            }
            _ => {}
        }
    }

    fn release_press(&mut self) {
        if self.is_dragging {
            self.is_dragging = false;
            self.position_updated_at = Some(Instant::now());
            if self.media.length_secs > 0.0 {
                self.pending_action = Some(MediaAction::Seek(self.media.position_secs));
                self.last_seek_at = None;
            }
        }
    }

    fn as_any_mut_media(&mut self) -> Option<&mut MediaCard> {
        Some(self)
    }

    fn as_any_media(&self) -> Option<&MediaCard> {
        Some(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_media_card_live_progression_and_ticks() {
        let mut card = MediaCard::new();
        card.media.length_secs = 200.0;
        card.media.position_secs = 20.0;
        card.media.status = "Playing".to_string();

        let t0 = Instant::now();
        card.position_updated_at = Some(t0);

        // Advance 2.5 seconds
        let t1 = t0 + Duration::from_millis(2500);
        let pos = card.live_position_secs(t1);
        assert!((pos - 22.5).abs() < 0.05);

        // Clamping to length_secs
        let t_past = t0 + Duration::from_secs(300);
        assert_eq!(card.live_position_secs(t_past), 200.0);

        // When paused, position does not extrapolate
        card.media.status = "Paused".to_string();
        assert_eq!(card.live_position_secs(t1), 20.0);

        // Tick returns true for live playback redraw cadence
        card.media.status = "Playing".to_string();
        card.media.last_check = t0;
        card.last_live_tick = Some(t0);
        assert!(!card.tick(t0 + Duration::from_millis(100), true));
        assert!(card.tick(t0 + Duration::from_millis(250), true));
    }
}
