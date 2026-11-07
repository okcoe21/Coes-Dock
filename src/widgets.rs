use std::fs;
use std::time::{Duration, Instant};

use fontdue::{Font, FontSettings};
use tiny_skia::{
    Color, FillRule, Paint, PathBuilder, PixmapMut, PremultipliedColorU8, Rect, Stroke, Transform,
};

use crate::theme::NeobrutalistPalette;

#[inline]
pub fn rect_contains(r: &Rect, x: f32, y: f32) -> bool {
    x >= r.left() && x <= r.right() && y >= r.top() && y <= r.bottom()
}

pub fn build_rounded_rect(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<tiny_skia::Path> {
    let r = r.min(w / 2.0).min(h / 2.0).max(0.0);
    let mut pb = PathBuilder::new();
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.quad_to(x + w, y, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.quad_to(x + w, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.quad_to(x, y + h, x, y + h - r);
    pb.line_to(x, y + r);
    pb.quad_to(x, y, x + r, y);
    pb.close();
    pb.finish()
}

// Drawer geometry constants
pub const DRAWER_WIDTH: f32 = 270.0;
pub const DRAWER_HEIGHT: f32 = 404.0;
pub const CARD_RADIUS: f32 = 14.0;

// --- FONT ENGINE ---
pub struct FontEngine {
    pub regular: Font,
    pub bold: Font,
}

impl FontEngine {
    pub fn load() -> Option<Self> {
        let regular_candidates = [
            "/usr/share/fonts/noto/NotoSans-Regular.ttf",
            "/usr/share/fonts/TTF/JetBrainsMono-Regular.ttf",
            "/usr/share/fonts/TTF/JetBrainsMonoNerdFont-Regular.ttf",
            "/usr/share/fonts/liberation/LiberationSans-Regular.ttf",
        ];

        let bold_candidates = [
            "/usr/share/fonts/TTF/JetBrainsMono-Bold.ttf",
            "/usr/share/fonts/TTF/JetBrainsMonoNerdFont-Bold.ttf",
            "/usr/share/fonts/noto/NotoSans-Bold.ttf",
            "/usr/share/fonts/liberation/LiberationSans-Bold.ttf",
        ];

        let mut reg_bytes = None;
        for c in &regular_candidates {
            if let Ok(b) = fs::read(c) {
                reg_bytes = Some(b);
                break;
            }
        }

        let mut bold_bytes = None;
        for c in &bold_candidates {
            if let Ok(b) = fs::read(c) {
                bold_bytes = Some(b);
                break;
            }
        }

        let reg_data = reg_bytes?;
        let bold_data = bold_bytes.unwrap_or_else(|| reg_data.clone());

        let regular = Font::from_bytes(reg_data, FontSettings::default()).ok()?;
        let bold = Font::from_bytes(bold_data, FontSettings::default()).ok()?;

        Some(Self { regular, bold })
    }

    pub fn draw_text(
        &self,
        pixmap: &mut PixmapMut,
        text: &str,
        start_x: f32,
        baseline_y: f32,
        px_size: f32,
        color: Color,
        use_bold: bool,
    ) -> f32 {
        let font = if use_bold { &self.bold } else { &self.regular };
        let mut pen_x = start_x;
        let c_r = color.red();
        let c_g = color.green();
        let c_b = color.blue();
        let c_a = color.alpha();

        let pix_w = pixmap.width() as i32;
        let pix_h = pixmap.height() as i32;

        for ch in text.chars() {
            let (metrics, bitmap) = font.rasterize(ch, px_size);
            if metrics.width > 0 && metrics.height > 0 {
                let glyph_x0 = (pen_x + metrics.xmin as f32).round() as i32;
                let glyph_y0 =
                    (baseline_y - (metrics.ymin + metrics.height as i32) as f32).round() as i32;

                for gy in 0..metrics.height {
                    let py = glyph_y0 + gy as i32;
                    if py < 0 || py >= pix_h {
                        continue;
                    }
                    for gx in 0..metrics.width {
                        let px = glyph_x0 + gx as i32;
                        if px < 0 || px >= pix_w {
                            continue;
                        }

                        let a_byte = bitmap[gy * metrics.width + gx];
                        if a_byte == 0 {
                            continue;
                        }

                        let glyph_alpha = (a_byte as f32 / 255.0) * c_a;
                        let out_r = (c_r * glyph_alpha * 255.0) as u8;
                        let out_g = (c_g * glyph_alpha * 255.0) as u8;
                        let out_b = (c_b * glyph_alpha * 255.0) as u8;
                        let out_a = (glyph_alpha * 255.0) as u8;

                        let pixel = pixmap.pixels_mut()[(py * pix_w + px) as usize];
                        let bg_r = pixel.red();
                        let bg_g = pixel.green();
                        let bg_b = pixel.blue();
                        let bg_a = pixel.alpha();

                        let inv_a = 1.0 - glyph_alpha;
                        let final_r = out_r.saturating_add((bg_r as f32 * inv_a) as u8);
                        let final_g = out_g.saturating_add((bg_g as f32 * inv_a) as u8);
                        let final_b = out_b.saturating_add((bg_b as f32 * inv_a) as u8);
                        let final_a = out_a.saturating_add((bg_a as f32 * inv_a) as u8);

                        if let Some(color_u8) =
                            PremultipliedColorU8::from_rgba(final_r, final_g, final_b, final_a)
                        {
                            pixmap.pixels_mut()[(py * pix_w + px) as usize] = color_u8;
                        }
                    }
                }
            }
            pen_x += metrics.advance_width;
        }

        pen_x
    }
}

// --- SYSTEM RESOURCE MONITOR ---
pub struct SysStats {
    pub last_total: u64,
    pub last_idle: u64,
    pub cpu_pct: f32,
    pub ram_used_gb: f32,
    pub ram_total_gb: f32,
    pub ram_pct: f32,
    pub last_check: Instant,
}

impl SysStats {
    pub fn new() -> Self {
        let mut s = Self {
            last_total: 0,
            last_idle: 0,
            cpu_pct: 0.0,
            ram_used_gb: 0.0,
            ram_total_gb: 0.0,
            ram_pct: 0.0,
            last_check: Instant::now() - Duration::from_secs(10),
        };
        s.update();
        s
    }

    pub fn update(&mut self) {
        if self.last_check.elapsed().as_millis() < 750 {
            return;
        }
        self.last_check = Instant::now();

        // 1. CPU utilization from /proc/stat
        if let Ok(content) = fs::read_to_string("/proc/stat") {
            if let Some(line) = content.lines().next() {
                let parts: Vec<u64> = line
                    .split_whitespace()
                    .skip(1)
                    .filter_map(|s| s.parse().ok())
                    .collect();
                if parts.len() >= 4 {
                    let idle = parts[3] + parts.get(4).copied().unwrap_or(0);
                    let total: u64 = parts.iter().sum();
                    if self.last_total > 0 && total > self.last_total {
                        let total_delta = (total - self.last_total) as f32;
                        let idle_delta = (idle - self.last_idle) as f32;
                        let usage = ((total_delta - idle_delta) / total_delta) * 100.0;
                        self.cpu_pct = usage.clamp(0.0, 100.0);
                    }
                    self.last_total = total;
                    self.last_idle = idle;
                }
            }
        }

        // 2. RAM utilization from /proc/meminfo
        if let Ok(content) = fs::read_to_string("/proc/meminfo") {
            let mut total_kb = 0u64;
            let mut avail_kb = 0u64;
            for line in content.lines() {
                if line.starts_with("MemTotal:") {
                    total_kb = line
                        .split_whitespace()
                        .nth(1)
                        .and_then(|s| s.parse().ok())
                        .unwrap_or(0);
                } else if line.starts_with("MemAvailable:") {
                    avail_kb = line
                        .split_whitespace()
                        .nth(1)
                        .and_then(|s| s.parse().ok())
                        .unwrap_or(0);
                }
            }
            if total_kb > 0 {
                let used_kb = total_kb.saturating_sub(avail_kb);
                self.ram_total_gb = total_kb as f32 / (1024.0 * 1024.0);
                self.ram_used_gb = used_kb as f32 / (1024.0 * 1024.0);
                self.ram_pct = (used_kb as f32 / total_kb as f32 * 100.0).clamp(0.0, 100.0);
            }
        }
    }
}

// --- VOLUME CONTROLLER ---
pub struct VolumeState {
    pub volume: f32, // 0.0 .. 1.0
    pub muted: bool,
    pub last_check: Instant,
}

impl VolumeState {
    pub fn new() -> Self {
        let mut v = Self {
            volume: 0.5,
            muted: false,
            last_check: Instant::now() - Duration::from_secs(10),
        };
        v.update();
        v
    }

    pub fn update(&mut self) {
        if self.last_check.elapsed().as_millis() < 800 {
            return;
        }
        self.last_check = Instant::now();

        if let Ok(output) = std::process::Command::new("wpctl")
            .args(["get-volume", "@DEFAULT_AUDIO_SINK@"])
            .output()
        {
            if output.status.success() {
                let text = String::from_utf8_lossy(&output.stdout);
                self.muted = text.contains("[MUTED]");
                if let Some(vol_str) = text.split_whitespace().nth(1) {
                    if let Ok(vol) = vol_str.parse::<f32>() {
                        self.volume = vol.clamp(0.0, 1.5);
                    }
                }
            }
        }
    }

    pub fn set_volume(&mut self, vol: f32) {
        self.volume = vol.clamp(0.0, 1.0);
        let vol_str = format!("{:.2}", self.volume);
        let mut cmd = std::process::Command::new("wpctl");
        cmd.args(["set-volume", "@DEFAULT_AUDIO_SINK@", &vol_str]);
        crate::spawn_detached(cmd);
        self.last_check = Instant::now();
    }

    pub fn step_volume(&mut self, delta: f32) {
        let new_vol = (self.volume + delta).clamp(0.0, 1.0);
        self.set_volume(new_vol);
    }

    pub fn toggle_mute(&mut self) {
        self.muted = !self.muted;
        let mut cmd = std::process::Command::new("wpctl");
        cmd.args(["set-mute", "@DEFAULT_AUDIO_SINK@", "toggle"]);
        crate::spawn_detached(cmd);
        self.last_check = Instant::now();
    }
}

// --- MEDIA PLAYER MONITOR & CONTROLLER ---
pub struct MediaState {
    pub title: String,
    pub artist: String,
    pub status: String, // "Playing", "Paused", "Idle"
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
            position_secs: 0.0,
            length_secs: 0.0,
            last_check: Instant::now() - Duration::from_secs(10),
        };
        m.update();
        m
    }

    pub fn update(&mut self) {
        if self.last_check.elapsed().as_millis() < 800 {
            return;
        }
        self.last_check = Instant::now();

        let output = std::process::Command::new("playerctl")
            .args([
                "metadata",
                "--format",
                "{{status}}:::{{title}}:::{{artist}}:::{{position}}:::{{mpris:length}}",
            ])
            .output();

        if let Ok(out) = output {
            if out.status.success() {
                let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
                let parts: Vec<&str> = text.split(":::").collect();
                if parts.len() >= 3 {
                    let st = parts[0].trim();
                    self.status = if st.is_empty() {
                        "Idle".to_string()
                    } else {
                        st.to_string()
                    };
                    let t = parts[1].trim();
                    self.title = if t.is_empty() {
                        "Unknown Track".to_string()
                    } else {
                        t.to_string()
                    };
                    let a = parts[2].trim();
                    self.artist = if a.is_empty() {
                        "Unknown Artist".to_string()
                    } else {
                        a.to_string()
                    };

                    if parts.len() >= 5 {
                        let pos_us: f32 = parts[3].trim().parse().unwrap_or(0.0);
                        let len_us: f32 = parts[4].trim().parse().unwrap_or(0.0);
                        self.position_secs = pos_us / 1_000_000.0;
                        self.length_secs = len_us / 1_000_000.0;
                    }
                    return;
                }
            }
        }

        self.status = "Idle".to_string();
        self.title = "No Media Playing".to_string();
        self.artist = "System Audio".to_string();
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
}

// --- INTERACTIVE ACTIONS ---
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum WidgetAction {
    MediaPrev,
    MediaPlayPause,
    MediaNext,
    VolumeDec,
    VolumeInc,
    VolumeMute,
    VolumeSeek(f32),
}

// --- WIDGETS DRAWER STATE ---
pub struct WidgetsDrawer {
    pub progress: f32,
    pub target_progress: f32,
    pub velocity: f32,

    pub sys_stats: SysStats,
    pub volume: VolumeState,
    pub media: MediaState,

    pub hovered_action: Option<WidgetAction>,
    pub last_periodic_draw: Instant,
    pub last_second: u8,
}

impl WidgetsDrawer {
    pub fn new() -> Self {
        Self {
            progress: 0.0,
            target_progress: 0.0,
            velocity: 0.0,
            sys_stats: SysStats::new(),
            volume: VolumeState::new(),
            media: MediaState::new(),
            hovered_action: None,
            last_periodic_draw: Instant::now(),
            last_second: 0,
        }
    }

    pub fn step_animation(&mut self) -> bool {
        let diff = self.target_progress - self.progress;
        if diff.abs() > 0.002 || self.velocity.abs() > 0.002 {
            let (stiffness, damping) = if self.target_progress > 0.5 {
                (0.042, 0.78)
            } else {
                (0.038, 0.75)
            };
            self.velocity = (self.velocity + diff * stiffness) * damping;
            self.progress = (self.progress + self.velocity).clamp(0.0, 1.0);
            true
        } else {
            self.progress = self.target_progress;
            self.velocity = 0.0;
            false
        }
    }

    pub fn drawer_bounds(&self, tab_x: f32, tab_y: f32) -> Rect {
        let slide_offset = (1.0 - self.progress) * -24.0;
        let x = tab_x + 8.0 + slide_offset;
        let y = tab_y;
        Rect::from_xywh(x, y, DRAWER_WIDTH, DRAWER_HEIGHT).unwrap()
    }

    pub fn update_hover(
        &mut self,
        tab_x: f32,
        tab_y: f32,
        cursor_pos: Option<(f64, f64)>,
    ) -> bool {
        let old_hover = self.hovered_action;
        self.hovered_action = None;

        if let Some((cx, cy)) = cursor_pos {
            let cx = cx as f32;
            let cy = cy as f32;

            let bounds = self.drawer_bounds(tab_x, tab_y);
            if rect_contains(&bounds, cx, cy) {
                let card_x = bounds.left() + 10.0;
                let card_w = bounds.width() - 20.0;

                // Media controls hit-testing
                let media_y = bounds.top() + 92.0;
                let btn_cy = media_y + 76.0;

                let prev_r = Rect::from_xywh(card_x + 58.0, btn_cy - 13.0, 34.0, 26.0).unwrap();
                let play_r = Rect::from_xywh(card_x + 104.0, btn_cy - 14.0, 42.0, 28.0).unwrap();
                let next_r = Rect::from_xywh(card_x + 158.0, btn_cy - 13.0, 34.0, 26.0).unwrap();

                if rect_contains(&prev_r, cx, cy) {
                    self.hovered_action = Some(WidgetAction::MediaPrev);
                } else if rect_contains(&play_r, cx, cy) {
                    self.hovered_action = Some(WidgetAction::MediaPlayPause);
                } else if rect_contains(&next_r, cx, cy) {
                    self.hovered_action = Some(WidgetAction::MediaNext);
                }

                // Volume controls hit-testing
                let vol_y = bounds.top() + 310.0;
                let vol_bar_r =
                    Rect::from_xywh(card_x + 12.0, vol_y + 26.0, card_w - 24.0, 16.0).unwrap();
                let dec_r = Rect::from_xywh(card_x + 12.0, vol_y + 49.0, 36.0, 25.0).unwrap();
                let mute_r =
                    Rect::from_xywh(card_x + 54.0, vol_y + 49.0, card_w - 108.0, 25.0).unwrap();
                let inc_r =
                    Rect::from_xywh(card_x + card_w - 48.0, vol_y + 49.0, 36.0, 25.0).unwrap();

                if rect_contains(&vol_bar_r, cx, cy) {
                    let pct = ((cx - vol_bar_r.left()) / vol_bar_r.width()).clamp(0.0, 1.0);
                    self.hovered_action = Some(WidgetAction::VolumeSeek(pct));
                } else if rect_contains(&dec_r, cx, cy) {
                    self.hovered_action = Some(WidgetAction::VolumeDec);
                } else if rect_contains(&mute_r, cx, cy) {
                    self.hovered_action = Some(WidgetAction::VolumeMute);
                } else if rect_contains(&inc_r, cx, cy) {
                    self.hovered_action = Some(WidgetAction::VolumeInc);
                }
            }
        }

        old_hover != self.hovered_action
    }

    pub fn handle_click(&mut self, action: WidgetAction) {
        match action {
            WidgetAction::MediaPrev => self.media.previous(),
            WidgetAction::MediaPlayPause => self.media.play_pause(),
            WidgetAction::MediaNext => self.media.next(),
            WidgetAction::VolumeDec => self.volume.step_volume(-0.05),
            WidgetAction::VolumeInc => self.volume.step_volume(0.05),
            WidgetAction::VolumeMute => self.volume.toggle_mute(),
            WidgetAction::VolumeSeek(pct) => self.volume.set_volume(pct),
        }
    }

    pub fn render(
        &mut self,
        pixmap: &mut PixmapMut,
        tab_x: f32,
        tab_y: f32,
        palette: &NeobrutalistPalette,
        font: Option<&FontEngine>,
        dock_alpha: f32,
    ) {
        if self.progress < 0.01 {
            return;
        }

        // Periodic state updates
        self.sys_stats.update();
        self.volume.update();
        self.media.update();

        let alpha = (self.progress * dock_alpha).clamp(0.0, 1.0);
        let bounds = self.drawer_bounds(tab_x, tab_y);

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

        let card_x = bounds.left() + 10.0;
        let card_w = bounds.width() - 20.0;

        // --- CARD 1: CLOCK & DATE ---
        let clock_y = bounds.top() + 10.0;
        let clock_h = 74.0;
        self.render_card_background(pixmap, card_x, clock_y, card_w, clock_h, alpha);

        let (time_str, am_pm, date_str) = get_current_time_and_date();
        if let Some(f) = font {
            // Big modern 12-hour Clock text with seconds (e.g. 07:19:50)
            let time_color = Color::from_rgba8(255, 255, 255, (255.0 * alpha) as u8);
            let end_x = f.draw_text(
                pixmap,
                &time_str,
                card_x + 14.0,
                clock_y + 38.0,
                24.0,
                time_color,
                true,
            );

            // AM/PM badge pill next to time
            let pill_x = end_x + 8.0;
            let pill_y = clock_y + 21.0;
            let pill_w = 30.0;
            let pill_h = 18.0;
            if let Some(pp) = build_rounded_rect(pill_x, pill_y, pill_w, pill_h, 4.0) {
                let mut pill_paint = Paint::default();
                pill_paint.anti_alias = true;
                let ar = (palette.accent_primary.red() * 255.0) as u8;
                let ag = (palette.accent_primary.green() * 255.0) as u8;
                let ab = (palette.accent_primary.blue() * 255.0) as u8;
                pill_paint.set_color_rgba8(ar, ag, ab, (40.0 * alpha) as u8);
                pixmap.fill_path(&pp, &pill_paint, FillRule::Winding, Transform::identity(), None);

                let mut pill_border = Paint::default();
                pill_border.anti_alias = true;
                pill_border.set_color_rgba8(ar, ag, ab, (210.0 * alpha) as u8);
                let mut stroke = Stroke::default();
                stroke.width = 1.2;
                pixmap.stroke_path(&pp, &pill_border, &stroke, Transform::identity(), None);

                let am_pm_color = Color::from_rgba8(ar, ag, ab, (255.0 * alpha) as u8);
                f.draw_text(
                    pixmap,
                    am_pm,
                    pill_x + 5.5,
                    clock_y + 34.0,
                    10.5,
                    am_pm_color,
                    true,
                );
            }

            // Subtitle Date text
            let date_color = Color::from_rgba8(210, 218, 230, (200.0 * alpha) as u8);
            f.draw_text(
                pixmap,
                &date_str,
                card_x + 14.0,
                clock_y + 60.0,
                11.5,
                date_color,
                false,
            );
        }

        // --- CARD 2: NOW PLAYING MEDIA ---
        let media_y = bounds.top() + 92.0;
        let media_h = 106.0;
        self.render_card_background(pixmap, card_x, media_y, card_w, media_h, alpha);

        if let Some(f) = font {
            // Status tag
            let is_playing = self.media.status.eq_ignore_ascii_case("playing");
            let tag_text = if is_playing { "NOW PLAYING" } else { "MEDIA IDLE" };
            let tag_color = if is_playing {
                Color::from_rgba8(
                    (palette.accent_primary.red() * 255.0) as u8,
                    (palette.accent_primary.green() * 255.0) as u8,
                    (palette.accent_primary.blue() * 255.0) as u8,
                    (240.0 * alpha) as u8,
                )
            } else {
                Color::from_rgba8(160, 170, 185, (160.0 * alpha) as u8)
            };
            f.draw_text(pixmap, tag_text, card_x + 14.0, media_y + 20.0, 9.5, tag_color, true);

            // Title (truncated)
            let max_chars = 26;
            let display_title = if self.media.title.chars().count() > max_chars {
                let t: String = self.media.title.chars().take(max_chars - 3).collect();
                format!("{t}...")
            } else {
                self.media.title.clone()
            };
            let title_color = Color::from_rgba8(255, 255, 255, (245.0 * alpha) as u8);
            f.draw_text(
                pixmap,
                &display_title,
                card_x + 14.0,
                media_y + 38.0,
                12.5,
                title_color,
                true,
            );

            // Artist
            let max_artist = 30;
            let display_artist = if self.media.artist.chars().count() > max_artist {
                let a: String = self.media.artist.chars().take(max_artist - 3).collect();
                format!("{a}...")
            } else {
                self.media.artist.clone()
            };
            let artist_color = Color::from_rgba8(180, 190, 205, (180.0 * alpha) as u8);
            f.draw_text(
                pixmap,
                &display_artist,
                card_x + 14.0,
                media_y + 53.0,
                10.5,
                artist_color,
                false,
            );
        }

        // Media Controls row
        let btn_cy = media_y + 76.0;
        let prev_r = Rect::from_xywh(card_x + 58.0, btn_cy - 13.0, 34.0, 26.0).unwrap();
        let play_r = Rect::from_xywh(card_x + 104.0, btn_cy - 14.0, 42.0, 28.0).unwrap();
        let next_r = Rect::from_xywh(card_x + 158.0, btn_cy - 13.0, 34.0, 26.0).unwrap();

        // Prev button
        let prev_hover = self.hovered_action == Some(WidgetAction::MediaPrev);
        self.render_button_frame(pixmap, &prev_r, prev_hover, palette, alpha);
        self.draw_prev_icon(pixmap, prev_r.left() + prev_r.width() / 2.0, btn_cy, alpha);

        // Play / Pause button
        let play_hover = self.hovered_action == Some(WidgetAction::MediaPlayPause);
        let is_playing = self.media.status.eq_ignore_ascii_case("playing");
        self.render_button_frame(pixmap, &play_r, play_hover, palette, alpha);
        if is_playing {
            self.draw_pause_icon(pixmap, play_r.left() + play_r.width() / 2.0, btn_cy, alpha);
        } else {
            self.draw_play_icon(pixmap, play_r.left() + play_r.width() / 2.0, btn_cy, alpha);
        }

        // Next button
        let next_hover = self.hovered_action == Some(WidgetAction::MediaNext);
        self.render_button_frame(pixmap, &next_r, next_hover, palette, alpha);
        self.draw_next_icon(pixmap, next_r.left() + next_r.width() / 2.0, btn_cy, alpha);

        // --- CARD 3: SYSTEM MONITOR ---
        let sys_y = bounds.top() + 206.0;
        let sys_h = 96.0;
        self.render_card_background(pixmap, card_x, sys_y, card_w, sys_h, alpha);

        if let Some(f) = font {
            let header_color = Color::from_rgba8(160, 170, 185, (160.0 * alpha) as u8);
            f.draw_text(
                pixmap,
                "SYSTEM MONITOR",
                card_x + 14.0,
                sys_y + 20.0,
                9.5,
                header_color,
                true,
            );

            // CPU Label & Value
            let cpu_label_color = Color::from_rgba8(255, 255, 255, (230.0 * alpha) as u8);
            f.draw_text(pixmap, "CPU", card_x + 14.0, sys_y + 38.0, 11.0, cpu_label_color, true);
            let cpu_val = format!("{:.0}%", self.sys_stats.cpu_pct);
            f.draw_text(
                pixmap,
                &cpu_val,
                card_x + card_w - 46.0,
                sys_y + 38.0,
                11.0,
                cpu_label_color,
                false,
            );
        }

        // CPU Meter Bar
        let cpu_bar_x = card_x + 14.0;
        let cpu_bar_y = sys_y + 44.0;
        let bar_w = card_w - 28.0;
        self.render_progress_bar(
            pixmap,
            cpu_bar_x,
            cpu_bar_y,
            bar_w,
            6.0,
            self.sys_stats.cpu_pct / 100.0,
            palette,
            alpha,
        );

        if let Some(f) = font {
            // RAM Label & Value
            let ram_label_color = Color::from_rgba8(255, 255, 255, (230.0 * alpha) as u8);
            f.draw_text(pixmap, "RAM", card_x + 14.0, sys_y + 68.0, 11.0, ram_label_color, true);
            let ram_val = format!("{:.1} / {:.1} GB", self.sys_stats.ram_used_gb, self.sys_stats.ram_total_gb);
            f.draw_text(
                pixmap,
                &ram_val,
                card_x + card_w - 95.0,
                sys_y + 68.0,
                10.5,
                ram_label_color,
                false,
            );
        }

        // RAM Meter Bar
        let ram_bar_x = card_x + 14.0;
        let ram_bar_y = sys_y + 74.0;
        self.render_progress_bar(
            pixmap,
            ram_bar_x,
            ram_bar_y,
            bar_w,
            6.0,
            self.sys_stats.ram_pct / 100.0,
            palette,
            alpha,
        );

        // --- CARD 4: VOLUME CONTROL ---
        let vol_y = bounds.top() + 310.0;
        let vol_h = 84.0;
        self.render_card_background(pixmap, card_x, vol_y, card_w, vol_h, alpha);

        if let Some(f) = font {
            let header_color = Color::from_rgba8(160, 170, 185, (160.0 * alpha) as u8);
            f.draw_text(pixmap, "VOLUME", card_x + 14.0, vol_y + 20.0, 9.5, header_color, true);

            let vol_pct_str = if self.volume.muted {
                "MUTED".to_string()
            } else {
                format!("{:.0}%", self.volume.volume * 100.0)
            };
            let vol_color = if self.volume.muted {
                Color::from_rgba8(240, 120, 120, (230.0 * alpha) as u8)
            } else {
                Color::from_rgba8(255, 255, 255, (230.0 * alpha) as u8)
            };
            f.draw_text(
                pixmap,
                &vol_pct_str,
                card_x + card_w - 55.0,
                vol_y + 20.0,
                10.5,
                vol_color,
                true,
            );
        }

        // Interactive Volume Slider Bar
        let vol_bar_x = card_x + 14.0;
        let vol_bar_y = vol_y + 27.0;
        let vol_fill = if self.volume.muted { 0.0 } else { self.volume.volume.clamp(0.0, 1.0) };
        self.render_progress_bar(
            pixmap,
            vol_bar_x,
            vol_bar_y,
            bar_w,
            12.0,
            vol_fill,
            palette,
            alpha,
        );

        // Volume step [-] button
        let dec_r = Rect::from_xywh(card_x + 14.0, vol_y + 49.0, 36.0, 24.0).unwrap();
        let dec_hover = self.hovered_action == Some(WidgetAction::VolumeDec);
        self.render_button_frame(pixmap, &dec_r, dec_hover, palette, alpha);
        self.draw_minus_icon(pixmap, dec_r.left() + dec_r.width() / 2.0, dec_r.top() + dec_r.height() / 2.0, alpha);

        // Mute / Unmute Toggle Button
        let mute_r = Rect::from_xywh(card_x + 58.0, vol_y + 49.0, card_w - 116.0, 24.0).unwrap();
        let mute_hover = self.hovered_action == Some(WidgetAction::VolumeMute);
        self.render_button_frame(pixmap, &mute_r, mute_hover, palette, alpha);
        if let Some(f) = font {
            let mute_label = if self.volume.muted { "UNMUTE" } else { "MUTE" };
            let mute_color = if self.volume.muted {
                Color::from_rgba8(240, 140, 140, (230.0 * alpha) as u8)
            } else {
                Color::from_rgba8(220, 226, 235, (210.0 * alpha) as u8)
            };
            f.draw_text(pixmap, mute_label, card_x + 104.0, vol_y + 65.0, 10.5, mute_color, true);
        }

        // Volume step [+] button
        let inc_r = Rect::from_xywh(card_x + card_w - 50.0, vol_y + 49.0, 36.0, 24.0).unwrap();
        let inc_hover = self.hovered_action == Some(WidgetAction::VolumeInc);
        self.render_button_frame(pixmap, &inc_r, inc_hover, palette, alpha);
        self.draw_plus_icon(pixmap, inc_r.left() + inc_r.width() / 2.0, inc_r.top() + inc_r.height() / 2.0, alpha);
    }

    fn render_card_background(
        &self,
        pixmap: &mut PixmapMut,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        alpha: f32,
    ) {
        if let Some(cp) = build_rounded_rect(x, y, w, h, 10.0) {
            let mut bg_paint = Paint::default();
            bg_paint.anti_alias = true;
            bg_paint.set_color_rgba8(255, 255, 255, (14.0 * alpha) as u8);
            pixmap.fill_path(&cp, &bg_paint, FillRule::Winding, Transform::identity(), None);

            let mut border_paint = Paint::default();
            border_paint.anti_alias = true;
            border_paint.set_color_rgba8(255, 255, 255, (28.0 * alpha) as u8);
            let mut s = Stroke::default();
            s.width = 1.0;
            pixmap.stroke_path(&cp, &border_paint, &s, Transform::identity(), None);
        }
    }

    fn render_button_frame(
        &self,
        pixmap: &mut PixmapMut,
        rect: &Rect,
        hovered: bool,
        palette: &NeobrutalistPalette,
        alpha: f32,
    ) {
        if let Some(bp) = build_rounded_rect(rect.left(), rect.top(), rect.width(), rect.height(), 7.0) {
            let mut paint = Paint::default();
            paint.anti_alias = true;
            if hovered {
                paint.set_color_rgba8(255, 255, 255, (40.0 * alpha) as u8);
            } else {
                paint.set_color_rgba8(255, 255, 255, (18.0 * alpha) as u8);
            }
            pixmap.fill_path(&bp, &paint, FillRule::Winding, Transform::identity(), None);

            let mut border_paint = Paint::default();
            border_paint.anti_alias = true;
            if hovered {
                let ar = (palette.accent_primary.red() * 255.0) as u8;
                let ag = (palette.accent_primary.green() * 255.0) as u8;
                let ab = (palette.accent_primary.blue() * 255.0) as u8;
                border_paint.set_color_rgba8(ar, ag, ab, (220.0 * alpha) as u8);
            } else {
                border_paint.set_color_rgba8(255, 255, 255, (30.0 * alpha) as u8);
            }
            let mut s = Stroke::default();
            s.width = 1.0;
            pixmap.stroke_path(&bp, &border_paint, &s, Transform::identity(), None);
        }
    }

    fn render_progress_bar(
        &self,
        pixmap: &mut PixmapMut,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        fill_ratio: f32,
        palette: &NeobrutalistPalette,
        alpha: f32,
    ) {
        let r = h / 2.0;
        // Background track
        if let Some(tp) = build_rounded_rect(x, y, w, h, r) {
            let mut bg_paint = Paint::default();
            bg_paint.anti_alias = true;
            bg_paint.set_color_rgba8(255, 255, 255, (25.0 * alpha) as u8);
            pixmap.fill_path(&tp, &bg_paint, FillRule::Winding, Transform::identity(), None);
        }

        // Fill bar
        let fill_w = (w * fill_ratio.clamp(0.0, 1.0)).max(r * 2.0);
        if fill_ratio > 0.02 {
            if let Some(fp) = build_rounded_rect(x, y, fill_w, h, r) {
                let mut fill_paint = Paint::default();
                fill_paint.anti_alias = true;
                let ar = (palette.accent_primary.red() * 255.0) as u8;
                let ag = (palette.accent_primary.green() * 255.0) as u8;
                let ab = (palette.accent_primary.blue() * 255.0) as u8;
                fill_paint.set_color_rgba8(ar, ag, ab, (220.0 * alpha) as u8);
                pixmap.fill_path(&fp, &fill_paint, FillRule::Winding, Transform::identity(), None);
            }
        }
    }

    // --- VECTOR ICONS ---
    fn draw_play_icon(&self, pixmap: &mut PixmapMut, cx: f32, cy: f32, alpha: f32) {
        let mut pb = PathBuilder::new();
        pb.move_to(cx - 4.0, cy - 6.0);
        pb.line_to(cx + 6.0, cy);
        pb.line_to(cx - 4.0, cy + 6.0);
        pb.close();
        if let Some(p) = pb.finish() {
            let mut paint = Paint::default();
            paint.anti_alias = true;
            paint.set_color_rgba8(255, 255, 255, (240.0 * alpha) as u8);
            pixmap.fill_path(&p, &paint, FillRule::Winding, Transform::identity(), None);
        }
    }

    fn draw_pause_icon(&self, pixmap: &mut PixmapMut, cx: f32, cy: f32, alpha: f32) {
        let mut paint = Paint::default();
        paint.anti_alias = true;
        paint.set_color_rgba8(255, 255, 255, (240.0 * alpha) as u8);

        let bar1 = Rect::from_xywh(cx - 5.0, cy - 6.0, 3.2, 12.0).unwrap();
        let bar2 = Rect::from_xywh(cx + 1.8, cy - 6.0, 3.2, 12.0).unwrap();
        pixmap.fill_rect(bar1, &paint, Transform::identity(), None);
        pixmap.fill_rect(bar2, &paint, Transform::identity(), None);
    }

    fn draw_prev_icon(&self, pixmap: &mut PixmapMut, cx: f32, cy: f32, alpha: f32) {
        let mut paint = Paint::default();
        paint.anti_alias = true;
        paint.set_color_rgba8(240, 245, 255, (220.0 * alpha) as u8);

        // Left vertical bar
        let bar = Rect::from_xywh(cx - 6.0, cy - 5.0, 2.0, 10.0).unwrap();
        pixmap.fill_rect(bar, &paint, Transform::identity(), None);

        // Left-pointing triangle
        let mut pb = PathBuilder::new();
        pb.move_to(cx + 5.0, cy - 5.0);
        pb.line_to(cx - 3.0, cy);
        pb.line_to(cx + 5.0, cy + 5.0);
        pb.close();
        if let Some(p) = pb.finish() {
            pixmap.fill_path(&p, &paint, FillRule::Winding, Transform::identity(), None);
        }
    }

    fn draw_next_icon(&self, pixmap: &mut PixmapMut, cx: f32, cy: f32, alpha: f32) {
        let mut paint = Paint::default();
        paint.anti_alias = true;
        paint.set_color_rgba8(240, 245, 255, (220.0 * alpha) as u8);

        // Right-pointing triangle
        let mut pb = PathBuilder::new();
        pb.move_to(cx - 5.0, cy - 5.0);
        pb.line_to(cx + 3.0, cy);
        pb.line_to(cx - 5.0, cy + 5.0);
        pb.close();
        if let Some(p) = pb.finish() {
            pixmap.fill_path(&p, &paint, FillRule::Winding, Transform::identity(), None);
        }

        // Right vertical bar
        let bar = Rect::from_xywh(cx + 4.0, cy - 5.0, 2.0, 10.0).unwrap();
        pixmap.fill_rect(bar, &paint, Transform::identity(), None);
    }

    fn draw_minus_icon(&self, pixmap: &mut PixmapMut, cx: f32, cy: f32, alpha: f32) {
        let mut paint = Paint::default();
        paint.anti_alias = true;
        paint.set_color_rgba8(255, 255, 255, (220.0 * alpha) as u8);
        let bar = Rect::from_xywh(cx - 4.5, cy - 1.0, 9.0, 2.0).unwrap();
        pixmap.fill_rect(bar, &paint, Transform::identity(), None);
    }

    fn draw_plus_icon(&self, pixmap: &mut PixmapMut, cx: f32, cy: f32, alpha: f32) {
        let mut paint = Paint::default();
        paint.anti_alias = true;
        paint.set_color_rgba8(255, 255, 255, (220.0 * alpha) as u8);
        let h_bar = Rect::from_xywh(cx - 4.5, cy - 1.0, 9.0, 2.0).unwrap();
        let v_bar = Rect::from_xywh(cx - 1.0, cy - 4.5, 2.0, 9.0).unwrap();
        pixmap.fill_rect(h_bar, &paint, Transform::identity(), None);
        pixmap.fill_rect(v_bar, &paint, Transform::identity(), None);
    }
}

fn get_current_time_and_date() -> (String, &'static str, String) {
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    let now = unsafe { libc::time(std::ptr::null_mut()) };
    unsafe { libc::localtime_r(&now, &mut tm) };

    let is_pm = tm.tm_hour >= 12;
    let hour12 = match tm.tm_hour % 12 {
        0 => 12,
        h => h,
    };
    let am_pm = if is_pm { "PM" } else { "AM" };
    let time_str = format!("{:02}:{:02}:{:02}", hour12, tm.tm_min, tm.tm_sec);

    let days = [
        "Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday",
    ];
    let months = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let wday = (tm.tm_wday as usize).min(6);
    let mon = (tm.tm_mon as usize).min(11);
    let date_str = format!("{}, {} {:02}", days[wday], months[mon], tm.tm_mday);
    (time_str, am_pm, date_str)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_sys_stats_proc_reading() {
        let mut stats = SysStats::new();
        stats.update();
        println!("CPU Usage: {:.1}%, RAM: {:.2}/{:.2} GB ({:.1}%)",
            stats.cpu_pct, stats.ram_used_gb, stats.ram_total_gb, stats.ram_pct);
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
    fn test_widgets_drawer_spring_and_bounds() {
        let mut drawer = WidgetsDrawer::new();
        drawer.target_progress = 1.0;
        let bounds = drawer.drawer_bounds(52.0, 100.0);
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
}
