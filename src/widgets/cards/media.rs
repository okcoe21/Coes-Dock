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
        let mut m = Self {
            title: "No Media Playing".to_string(),
            artist: "System Audio".to_string(),
            status: "Idle".to_string(),
            player_name: String::new(),
            position_secs: 0.0,
            length_secs: 0.0,
            last_check: Instant::now() - Duration::from_secs(10),
        };
        m.update();
        m
    }

    pub fn update(&mut self) {
        if self.last_check.elapsed().as_millis() < 750 {
            return;
        }
        self.last_check = Instant::now();

        let output = std::process::Command::new("playerctl")
            .args([
                "metadata",
                "--format",
                "{{playerName}};;{{status}};;{{title}};;{{artist}};;{{position}};;{{mpris:length}}",
            ])
            .output();

        if let Ok(out) = output {
            if out.status.success() {
                let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
                let parts: Vec<&str> = text.split(";;").collect();
                if parts.len() >= 4 {
                    let p = parts[0].trim();
                    self.player_name = p.to_string();

                    let st = parts[1].trim();
                    self.status = if st.is_empty() {
                        "Idle".to_string()
                    } else {
                        st.to_string()
                    };

                    let t = parts[2].trim();
                    self.title = if t.is_empty() {
                        "Unknown Track".to_string()
                    } else {
                        t.to_string()
                    };

                    let a = parts[3].trim();
                    self.artist = if a.is_empty() {
                        "Unknown Artist".to_string()
                    } else {
                        a.to_string()
                    };

                    self.position_secs = 0.0;
                    self.length_secs = 0.0;

                    if parts.len() >= 5 {
                        let pos_us: f32 = parts[4].trim().parse().unwrap_or(0.0);
                        self.position_secs = pos_us / 1_000_000.0;
                    }
                    if parts.len() >= 6 {
                        let len_us: f32 = parts[5].trim().parse().unwrap_or(0.0);
                        self.length_secs = len_us / 1_000_000.0;
                    }
                    return;
                }
            }
        }

        self.status = "Idle".to_string();
        self.title = "No Media Playing".to_string();
        self.artist = "System Audio".to_string();
        self.player_name = String::new();
        self.position_secs = 0.0;
        self.length_secs = 0.0;
    }

    pub fn play_pause(&mut self) {
        let mut cmd = std::process::Command::new("playerctl");
        cmd.arg("play-pause");
        crate::spawn_detached(cmd);
        self.last_check = Instant::now() - Duration::from_millis(600);
    }

    pub fn next(&mut self) {
        let mut cmd = std::process::Command::new("playerctl");
        cmd.arg("next");
        crate::spawn_detached(cmd);
        self.last_check = Instant::now() - Duration::from_millis(600);
    }

    pub fn previous(&mut self) {
        let mut cmd = std::process::Command::new("playerctl");
        cmd.arg("previous");
        crate::spawn_detached(cmd);
        self.last_check = Instant::now() - Duration::from_millis(600);
    }

    pub fn seek(&mut self, pct: f32) {
        if self.length_secs > 0.0 {
            let target_sec = (pct * self.length_secs).max(0.0);
            self.position_secs = target_sec;
            let mut cmd = std::process::Command::new("playerctl");
            cmd.args(["position", &format!("{:.2}", target_sec)]);
            crate::spawn_detached(cmd);
        }
    }
}

impl Default for MediaState {
    fn default() -> Self {
        Self::new()
    }
}

pub struct MediaCard {
    pub media: MediaState,
    pub animated_media_prog: f32,
}

impl MediaCard {
    pub fn new() -> Self {
        Self {
            media: MediaState::new(),
            animated_media_prog: 0.0,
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

    fn tick(&mut self, _now: Instant, visible: bool) -> bool {
        if !visible {
            return false;
        }
        self.media.update();
        true
    }

    fn step_animation(&mut self) -> bool {
        let target_media = if self.media.length_secs > 0.0 {
            (self.media.position_secs / self.media.length_secs).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let media_diff = target_media - self.animated_media_prog;
        if media_diff.abs() > 0.004 {
            self.animated_media_prog += media_diff * 0.16;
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
        SliderBar::render_progress_bar(pixmap, left_x, track_bar_y, bar_w, 4.0, self.animated_media_prog, ctx.palette, c2_alpha, ctx.mask);

        if let Some(f) = ctx.font {
            let time_sub_color = Color::from_rgba8(200, 212, 228, (215.0 * c2_alpha) as u8);
            let elapsed_str = if is_idle && self.media.position_secs <= 0.0 {
                "00:00".to_string()
            } else {
                format_duration(self.media.position_secs)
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

        let media_bar_r = Rect::from_xywh(left_x, media_y + 53.0, bar_w, 14.0).unwrap();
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
            WidgetAction::MediaPrev => self.media.previous(),
            WidgetAction::MediaPlayPause => self.media.play_pause(),
            WidgetAction::MediaNext => self.media.next(),
            WidgetAction::MediaSeek => {
                let bar_x = rect.left() + 12.0;
                let bar_w = rect.width() - 24.0;
                let pct = ((cursor_x - bar_x) / bar_w).clamp(0.0, 1.0);
                self.media.seek(pct);
            }
            _ => {}
        }
    }

    fn release_press(&mut self) {}

    fn as_any_mut_media(&mut self) -> Option<&mut MediaCard> {
        Some(self)
    }
}
