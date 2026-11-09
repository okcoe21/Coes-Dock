use std::collections::HashMap;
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
pub const DRAWER_HEIGHT: f32 = 463.0;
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

    pub fn measure_text(&self, text: &str, px_size: f32, use_bold: bool) -> f32 {
        let font = if use_bold { &self.bold } else { &self.regular };
        let mut width = 0.0;
        for ch in text.chars() {
            let (metrics, _) = font.rasterize(ch, px_size);
            width += metrics.advance_width;
        }
        width
    }

    pub fn draw_text_right(
        &self,
        pixmap: &mut PixmapMut,
        text: &str,
        right_x: f32,
        baseline_y: f32,
        px_size: f32,
        color: Color,
        use_bold: bool,
    ) -> f32 {
        let w = self.measure_text(text, px_size, use_bold);
        let start_x = right_x - w;
        self.draw_text(pixmap, text, start_x, baseline_y, px_size, color, use_bold)
    }

    pub fn draw_text_center(
        &self,
        pixmap: &mut PixmapMut,
        text: &str,
        center_x: f32,
        baseline_y: f32,
        px_size: f32,
        color: Color,
        use_bold: bool,
    ) -> f32 {
        let w = self.measure_text(text, px_size, use_bold);
        let start_x = center_x - w / 2.0;
        self.draw_text(pixmap, text, start_x, baseline_y, px_size, color, use_bold)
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

// --- VOLUME & MICROPHONE CONTROLLER ---
pub struct VolumeState {
    pub volume: f32, // 0.0 .. 1.0
    pub muted: bool,
    pub mic_muted: bool,
    pub last_check: Instant,
}

impl VolumeState {
    pub fn new() -> Self {
        let mut v = Self {
            volume: 0.5,
            muted: false,
            mic_muted: false,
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

        // Check sink volume & mute status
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

        // Check mic source mute status
        if let Ok(output) = std::process::Command::new("wpctl")
            .args(["get-volume", "@DEFAULT_AUDIO_SOURCE@"])
            .output()
        {
            if output.status.success() {
                let text = String::from_utf8_lossy(&output.stdout);
                self.mic_muted = text.contains("[MUTED]");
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

    pub fn toggle_mic_mute(&mut self) {
        self.mic_muted = !self.mic_muted;
        let mut cmd = std::process::Command::new("wpctl");
        cmd.args(["set-mute", "@DEFAULT_AUDIO_SOURCE@", "toggle"]);
        crate::spawn_detached(cmd);
        self.last_check = Instant::now();
    }
}

// --- MEDIA PLAYER MONITOR & CONTROLLER ---
pub struct MediaState {
    pub title: String,
    pub artist: String,
    pub status: String,      // "Playing", "Paused", "Idle"
    pub player_name: String, // "Spotify", "kdeconnect", etc.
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

// --- INTERACTIVE ACTIONS ---
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WidgetAction {
    MediaPrev,
    MediaPlayPause,
    MediaNext,
    MediaSeek,
    VolumeDec,
    VolumeInc,
    VolumeMute,
    MicMute,
    VolumeSeek,
    QuickScreenshot,
    QuickSearch,
    QuickTerminal,
    QuickLock,
}

// --- BUTTON TACTILE PRESS SPRING STATE ---
#[derive(Clone, Copy, Debug)]
pub struct ButtonPressState {
    pub scale: f32,
    pub velocity: f32,
    pub phase: u8, // 1 = downstroke, 2 = upstroke bounce
    pub is_pointer_held: bool,
    pub frames_in_down: u32,
}

// --- WIDGETS DRAWER STATE ---
pub struct WidgetsDrawer {
    pub progress: f32,
    pub target_progress: f32,
    pub velocity: f32,

    // Cascading card entrance progress
    pub card_progress: [f32; 5],
    pub card_velocity: [f32; 5],

    // Smooth meter bar glide animations
    pub animated_cpu: f32,
    pub animated_ram: f32,
    pub animated_vol: f32,
    pub animated_media_prog: f32,

    pub sys_stats: SysStats,
    pub volume: VolumeState,
    pub media: MediaState,

    pub hovered_action: Option<WidgetAction>,
    pub hover_opacities: HashMap<WidgetAction, f32>,
    pub button_press_states: HashMap<WidgetAction, ButtonPressState>,

    pub last_periodic_draw: Instant,
    pub last_second: u8,
}

impl WidgetsDrawer {
    pub fn new() -> Self {
        Self {
            progress: 0.0,
            target_progress: 0.0,
            velocity: 0.0,
            card_progress: [0.0; 5],
            card_velocity: [0.0; 5],
            animated_cpu: 0.0,
            animated_ram: 0.0,
            animated_vol: 0.5,
            animated_media_prog: 0.0,
            sys_stats: SysStats::new(),
            volume: VolumeState::new(),
            media: MediaState::new(),
            hovered_action: None,
            hover_opacities: HashMap::new(),
            button_press_states: HashMap::new(),
            last_periodic_draw: Instant::now(),
            last_second: 0,
        }
    }

    pub fn release_press(&mut self) {
        for state in self.button_press_states.values_mut() {
            state.is_pointer_held = false;
            if state.frames_in_down >= 4 {
                state.phase = 2;
            }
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
        for i in 0..5 {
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
            } else if state.phase == 2 {
                if (state.scale - 1.0).abs() < 0.005 && state.velocity.abs() < 0.004 && state.frames_in_down > 12 {
                    to_remove.push(*action);
                }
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

        // 5. Smooth meter bar glides
        let target_cpu = (self.sys_stats.cpu_pct / 100.0).clamp(0.0, 1.0);
        let cpu_diff = target_cpu - self.animated_cpu;
        if cpu_diff.abs() > 0.004 {
            self.animated_cpu += cpu_diff * 0.14;
            still_animating = true;
        } else {
            self.animated_cpu = target_cpu;
        }

        let target_ram = (self.sys_stats.ram_pct / 100.0).clamp(0.0, 1.0);
        let ram_diff = target_ram - self.animated_ram;
        if ram_diff.abs() > 0.004 {
            self.animated_ram += ram_diff * 0.14;
            still_animating = true;
        } else {
            self.animated_ram = target_ram;
        }

        let target_vol = if self.volume.muted { 0.0 } else { self.volume.volume.clamp(0.0, 1.0) };
        let vol_diff = target_vol - self.animated_vol;
        if vol_diff.abs() > 0.004 {
            self.animated_vol += vol_diff * 0.20;
            still_animating = true;
        } else {
            self.animated_vol = target_vol;
        }

        let target_media = if self.media.length_secs > 0.0 {
            (self.media.position_secs / self.media.length_secs).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let media_diff = target_media - self.animated_media_prog;
        if media_diff.abs() > 0.004 {
            self.animated_media_prog += media_diff * 0.16;
            still_animating = true;
        } else {
            self.animated_media_prog = target_media;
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
                let card_x = bounds.left() + 10.0;
                let card_w = bounds.width() - 20.0;

                let is_media_idle = !self.media.status.eq_ignore_ascii_case("playing")
                    && !self.media.status.eq_ignore_ascii_case("paused");

                // Card 2: Quick Action Toggles Strip
                let quick_y = bounds.top() + 84.0;
                let btn_gap = 6.0;
                let q_btn_w = (card_w - 24.0 - 3.0 * btn_gap) / 4.0;
                let q_btn_h = 28.0;
                let q_btn_y = quick_y + 24.0;

                let left_x = card_x + 12.0;
                let r_shot = Rect::from_xywh(left_x, q_btn_y, q_btn_w, q_btn_h).unwrap();
                let r_search = Rect::from_xywh(left_x + q_btn_w + btn_gap, q_btn_y, q_btn_w, q_btn_h).unwrap();
                let r_term = Rect::from_xywh(left_x + (q_btn_w + btn_gap) * 2.0, q_btn_y, q_btn_w, q_btn_h).unwrap();
                let r_lock = Rect::from_xywh(left_x + (q_btn_w + btn_gap) * 3.0, q_btn_y, q_btn_w, q_btn_h).unwrap();

                if rect_contains(&r_shot, cx, cy) {
                    self.hovered_action = Some(WidgetAction::QuickScreenshot);
                } else if rect_contains(&r_search, cx, cy) {
                    self.hovered_action = Some(WidgetAction::QuickSearch);
                } else if rect_contains(&r_term, cx, cy) {
                    self.hovered_action = Some(WidgetAction::QuickTerminal);
                } else if rect_contains(&r_lock, cx, cy) {
                    self.hovered_action = Some(WidgetAction::QuickLock);
                }

                // Card 3: Media controls & scrub bar
                let media_y = bounds.top() + 154.0;
                let bar_w = card_w - 24.0;
                let media_bar_r = Rect::from_xywh(left_x, media_y + 53.0, bar_w, 14.0).unwrap();

                let cx_btn = card_x + card_w / 2.0;
                let btn_cy = media_y + 96.0;
                let prev_r = Rect::from_xywh(cx_btn - 56.0, btn_cy - 13.0, 34.0, 26.0).unwrap();
                let play_r = Rect::from_xywh(cx_btn - 20.0, btn_cy - 14.0, 40.0, 28.0).unwrap();
                let next_r = Rect::from_xywh(cx_btn + 22.0, btn_cy - 13.0, 34.0, 26.0).unwrap();

                if !is_media_idle && rect_contains(&media_bar_r, cx, cy) {
                    self.hovered_action = Some(WidgetAction::MediaSeek);
                } else if !is_media_idle && rect_contains(&prev_r, cx, cy) {
                    self.hovered_action = Some(WidgetAction::MediaPrev);
                } else if !is_media_idle && rect_contains(&play_r, cx, cy) {
                    self.hovered_action = Some(WidgetAction::MediaPlayPause);
                } else if !is_media_idle && rect_contains(&next_r, cx, cy) {
                    self.hovered_action = Some(WidgetAction::MediaNext);
                }

                // Card 5: Volume controls & buttons
                let vol_y = bounds.top() + 375.0;
                let vol_bar_r = Rect::from_xywh(left_x, vol_y + 22.0, bar_w, 14.0).unwrap();

                let v_btn_w = (card_w - 24.0 - 3.0 * btn_gap) / 4.0;
                let v_btn_h = 24.0;
                let v_btn_y = vol_y + 44.0;

                let dec_r = Rect::from_xywh(left_x, v_btn_y, v_btn_w, v_btn_h).unwrap();
                let mute_r = Rect::from_xywh(left_x + v_btn_w + btn_gap, v_btn_y, v_btn_w, v_btn_h).unwrap();
                let mic_r = Rect::from_xywh(left_x + (v_btn_w + btn_gap) * 2.0, v_btn_y, v_btn_w, v_btn_h).unwrap();
                let inc_r = Rect::from_xywh(left_x + (v_btn_w + btn_gap) * 3.0, v_btn_y, v_btn_w, v_btn_h).unwrap();

                if rect_contains(&vol_bar_r, cx, cy) {
                    self.hovered_action = Some(WidgetAction::VolumeSeek);
                } else if rect_contains(&dec_r, cx, cy) {
                    self.hovered_action = Some(WidgetAction::VolumeDec);
                } else if rect_contains(&mute_r, cx, cy) {
                    self.hovered_action = Some(WidgetAction::VolumeMute);
                } else if rect_contains(&mic_r, cx, cy) {
                    self.hovered_action = Some(WidgetAction::MicMute);
                } else if rect_contains(&inc_r, cx, cy) {
                    self.hovered_action = Some(WidgetAction::VolumeInc);
                }
            }
        }

        old_hover != self.hovered_action
    }

    pub fn handle_click(&mut self, action: WidgetAction, cursor_x: f32, tab_x: f32) {
        let is_media_idle = !self.media.status.eq_ignore_ascii_case("playing")
            && !self.media.status.eq_ignore_ascii_case("paused");

        if is_media_idle {
            match action {
                WidgetAction::MediaPrev
                | WidgetAction::MediaPlayPause
                | WidgetAction::MediaNext
                | WidgetAction::MediaSeek => {
                    return;
                }
                _ => {}
            }
        }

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

        match action {
            WidgetAction::MediaPrev => self.media.previous(),
            WidgetAction::MediaPlayPause => self.media.play_pause(),
            WidgetAction::MediaNext => self.media.next(),
            WidgetAction::MediaSeek => {
                let bar_x = tab_x + 8.0 + 10.0 + 12.0;
                let bar_w = DRAWER_WIDTH - 20.0 - 24.0;
                let pct = ((cursor_x - bar_x) / bar_w).clamp(0.0, 1.0);
                self.media.seek(pct);
            }
            WidgetAction::VolumeDec => self.volume.step_volume(-0.05),
            WidgetAction::VolumeInc => self.volume.step_volume(0.05),
            WidgetAction::VolumeMute => self.volume.toggle_mute(),
            WidgetAction::MicMute => self.volume.toggle_mic_mute(),
            WidgetAction::VolumeSeek => {
                let bar_x = tab_x + 8.0 + 10.0 + 12.0;
                let bar_w = DRAWER_WIDTH - 20.0 - 24.0;
                let pct = ((cursor_x - bar_x) / bar_w).clamp(0.0, 1.0);
                self.volume.set_volume(pct);
            }
            WidgetAction::QuickScreenshot => {
                let mut cmd = std::process::Command::new("spectacle");
                cmd.arg("-r");
                crate::spawn_detached(cmd);
            }
            WidgetAction::QuickSearch => {
                let cmd = std::process::Command::new("krunner");
                crate::spawn_detached(cmd);
            }
            WidgetAction::QuickTerminal => {
                let cmd = std::process::Command::new("konsole");
                crate::spawn_detached(cmd);
            }
            WidgetAction::QuickLock => {
                let mut cmd = std::process::Command::new("loginctl");
                cmd.arg("lock-session");
                crate::spawn_detached(cmd);
            }
        }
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

        // Periodic state updates
        self.sys_stats.update();
        self.volume.update();
        self.media.update();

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

        let base_card_x = bounds.left() + 10.0;
        let card_w = bounds.width() - 20.0;
        let bar_w = card_w - 24.0;

        // --- CARD 1: CLOCK, DATE & UPTIME (Modern Split Header) ---
        let c0_prog = self.card_progress[0];
        if c0_prog > 0.01 {
            let c0_alpha = alpha * c0_prog.clamp(0.0, 1.0);
            let c0_slide = (1.0 - c0_prog.min(1.0)) * -22.0;
            let card_x = base_card_x + c0_slide;
            let left_x = card_x + 12.0;
            let right_x = card_x + card_w - 12.0;

            let clock_y = bounds.top() + 10.0;
            let clock_h = 66.0;
            self.render_card_background(pixmap, card_x, clock_y, card_w, clock_h, c0_alpha);

            let (time_str, am_pm, date_str) = get_current_time_and_date();
            let uptime_str = get_system_uptime();

            if let Some(f) = font {
                // Left: Big modern 12-hour Clock text with seconds
                let time_color = Color::from_rgba8(255, 255, 255, (255.0 * c0_alpha) as u8);
                let end_x = f.draw_text(
                    pixmap,
                    &time_str,
                    left_x,
                    clock_y + 33.0,
                    24.0,
                    time_color,
                    true,
                );

                // AM/PM badge pill aligned cleanly next to time digits
                let pill_x = end_x + 6.0;
                let pill_y = clock_y + 18.0;
                let pill_w = 28.0;
                let pill_h = 17.0;
                if let Some(pp) = build_rounded_rect(pill_x, pill_y, pill_w, pill_h, 4.0) {
                    let mut pill_paint = Paint::default();
                    pill_paint.anti_alias = true;
                    let ar = (palette.accent_primary.red() * 255.0) as u8;
                    let ag = (palette.accent_primary.green() * 255.0) as u8;
                    let ab = (palette.accent_primary.blue() * 255.0) as u8;
                    pill_paint.set_color_rgba8(ar, ag, ab, (40.0 * c0_alpha) as u8);
                    pixmap.fill_path(&pp, &pill_paint, FillRule::Winding, Transform::identity(), None);

                    let mut pill_border = Paint::default();
                    pill_border.anti_alias = true;
                    pill_border.set_color_rgba8(ar, ag, ab, (210.0 * c0_alpha) as u8);
                    let mut stroke = Stroke::default();
                    stroke.width = 1.2;
                    pixmap.stroke_path(&pp, &pill_border, &stroke, Transform::identity(), None);

                    let am_pm_color = Color::from_rgba8(ar, ag, ab, (255.0 * c0_alpha) as u8);
                    f.draw_text_center(
                        pixmap,
                        am_pm,
                        pill_x + pill_w / 2.0,
                        clock_y + 30.5,
                        9.5,
                        am_pm_color,
                        true,
                    );
                }

                // Top Right: Live Uptime pill badge
                let up_w = f.measure_text(&uptime_str, 9.5, true);
                let up_pill_w = up_w + 14.0;
                let up_pill_x = right_x - up_pill_w;
                let up_pill_y = clock_y + 17.0;
                let up_pill_h = 18.0;
                if let Some(up_p) = build_rounded_rect(up_pill_x, up_pill_y, up_pill_w, up_pill_h, 5.0) {
                    let mut up_paint = Paint::default();
                    up_paint.anti_alias = true;
                    let ar = (palette.accent_primary.red() * 255.0) as u8;
                    let ag = (palette.accent_primary.green() * 255.0) as u8;
                    let ab = (palette.accent_primary.blue() * 255.0) as u8;
                    up_paint.set_color_rgba8(ar, ag, ab, (30.0 * c0_alpha) as u8);
                    pixmap.fill_path(&up_p, &up_paint, FillRule::Winding, Transform::identity(), None);

                    let mut up_border = Paint::default();
                    up_border.anti_alias = true;
                    up_border.set_color_rgba8(ar, ag, ab, (180.0 * c0_alpha) as u8);
                    let mut stroke = Stroke::default();
                    stroke.width = 1.2;
                    pixmap.stroke_path(&up_p, &up_border, &stroke, Transform::identity(), None);

                    let up_color = Color::from_rgba8(ar, ag, ab, (240.0 * c0_alpha) as u8);
                    f.draw_text_center(
                        pixmap,
                        &uptime_str,
                        up_pill_x + up_pill_w / 2.0,
                        clock_y + 30.5,
                        9.5,
                        up_color,
                        true,
                    );
                }

                // Bottom Left: Subtitle Date text (bumped contrast)
                let date_color = Color::from_rgba8(218, 226, 238, (220.0 * c0_alpha) as u8);
                f.draw_text(
                    pixmap,
                    &date_str,
                    left_x,
                    clock_y + 54.0,
                    11.0,
                    date_color,
                    false,
                );

                // Bottom Right: System OS info (bumped contrast)
                let os_color = Color::from_rgba8(198, 210, 226, (215.0 * c0_alpha) as u8);
                f.draw_text_right(
                    pixmap,
                    "ARCH LINUX",
                    right_x,
                    clock_y + 54.0,
                    9.5,
                    os_color,
                    true,
                );
            }
        }

        // --- CARD 2: QUICK ACTION TOGGLES STRIP (with Dynamic Tooltip Header) ---
        let c1_prog = self.card_progress[1];
        if c1_prog > 0.01 {
            let c1_alpha = alpha * c1_prog.clamp(0.0, 1.0);
            let c1_slide = (1.0 - c1_prog.min(1.0)) * -22.0;
            let card_x = base_card_x + c1_slide;
            let left_x = card_x + 12.0;
            let right_x = card_x + card_w - 12.0;

            let quick_y = bounds.top() + 84.0;
            let quick_h = 62.0;
            self.render_card_background(pixmap, card_x, quick_y, card_w, quick_h, c1_alpha);

            let ar = (palette.accent_primary.red() * 255.0) as u8;
            let ag = (palette.accent_primary.green() * 255.0) as u8;
            let ab = (palette.accent_primary.blue() * 255.0) as u8;

            let (header_title, hint_text, is_hovered) = match self.hovered_action {
                Some(WidgetAction::QuickScreenshot) => ("QUICK ACTIONS • SCREENSHOT", "SPECTACLE", true),
                Some(WidgetAction::QuickSearch) => ("QUICK ACTIONS • SEARCH", "KRUNNER", true),
                Some(WidgetAction::QuickTerminal) => ("QUICK ACTIONS • TERMINAL", "KONSOLE", true),
                Some(WidgetAction::QuickLock) => ("QUICK ACTIONS • LOCK SESSION", "LOGINCTL", true),
                _ => ("QUICK ACTIONS", "SHORTCUTS", false),
            };

            if let Some(f) = font {
                let title_color = if is_hovered {
                    Color::from_rgba8(ar, ag, ab, (245.0 * c1_alpha) as u8)
                } else {
                    Color::from_rgba8(195, 205, 220, (215.0 * c1_alpha) as u8)
                };
                f.draw_text(pixmap, header_title, left_x, quick_y + 17.0, 9.5, title_color, true);

                let hint_color = if is_hovered {
                    Color::from_rgba8(ar, ag, ab, (220.0 * c1_alpha) as u8)
                } else {
                    Color::from_rgba8(170, 180, 195, (170.0 * c1_alpha) as u8)
                };
                f.draw_text_right(pixmap, hint_text, right_x, quick_y + 17.0, 9.0, hint_color, true);
            }

            let btn_gap = 6.0;
            let q_btn_w = (card_w - 24.0 - 3.0 * btn_gap) / 4.0;
            let q_btn_h = 28.0;
            let q_btn_y = quick_y + 24.0;

            // Button 1: Screenshot
            let r_shot = Rect::from_xywh(left_x, q_btn_y, q_btn_w, q_btn_h).unwrap();
            self.render_button_frame(pixmap, &r_shot, Some(WidgetAction::QuickScreenshot), palette, c1_alpha, false);
            let shot_scale = self.button_press_states.get(&WidgetAction::QuickScreenshot).map(|s| s.scale).unwrap_or(1.0);
            self.draw_camera_icon(pixmap, r_shot.left() + r_shot.width() / 2.0, q_btn_y + q_btn_h / 2.0, shot_scale, c1_alpha);

            // Button 2: Search / KRunner
            let r_search = Rect::from_xywh(left_x + q_btn_w + btn_gap, q_btn_y, q_btn_w, q_btn_h).unwrap();
            self.render_button_frame(pixmap, &r_search, Some(WidgetAction::QuickSearch), palette, c1_alpha, false);
            let search_scale = self.button_press_states.get(&WidgetAction::QuickSearch).map(|s| s.scale).unwrap_or(1.0);
            self.draw_search_icon(pixmap, r_search.left() + r_search.width() / 2.0, q_btn_y + q_btn_h / 2.0, search_scale, c1_alpha);

            // Button 3: Terminal
            let r_term = Rect::from_xywh(left_x + (q_btn_w + btn_gap) * 2.0, q_btn_y, q_btn_w, q_btn_h).unwrap();
            self.render_button_frame(pixmap, &r_term, Some(WidgetAction::QuickTerminal), palette, c1_alpha, false);
            let term_scale = self.button_press_states.get(&WidgetAction::QuickTerminal).map(|s| s.scale).unwrap_or(1.0);
            self.draw_terminal_icon(pixmap, r_term.left() + r_term.width() / 2.0, q_btn_y + q_btn_h / 2.0, term_scale, c1_alpha);

            // Button 4: Lock Session
            let r_lock = Rect::from_xywh(left_x + (q_btn_w + btn_gap) * 3.0, q_btn_y, q_btn_w, q_btn_h).unwrap();
            self.render_button_frame(pixmap, &r_lock, Some(WidgetAction::QuickLock), palette, c1_alpha, false);
            let lock_scale = self.button_press_states.get(&WidgetAction::QuickLock).map(|s| s.scale).unwrap_or(1.0);
            self.draw_lock_icon(pixmap, r_lock.left() + r_lock.width() / 2.0, q_btn_y + q_btn_h / 2.0, lock_scale, c1_alpha);
        }

        // --- CARD 3: NOW PLAYING MEDIA (with Progress Scrub Bar) ---
        let c2_prog = self.card_progress[2];
        if c2_prog > 0.01 {
            let c2_alpha = alpha * c2_prog.clamp(0.0, 1.0);
            let c2_slide = (1.0 - c2_prog.min(1.0)) * -22.0;
            let card_x = base_card_x + c2_slide;
            let left_x = card_x + 12.0;
            let right_x = card_x + card_w - 12.0;

            let media_y = bounds.top() + 154.0;
            let media_h = 120.0;
            self.render_card_background(pixmap, card_x, media_y, card_w, media_h, c2_alpha);

            let is_playing = self.media.status.eq_ignore_ascii_case("playing");
            let is_paused = self.media.status.eq_ignore_ascii_case("paused");
            let is_idle = !is_playing && !is_paused;

            if let Some(f) = font {
                // Status tag
                let (tag_text, tag_color) = if is_playing {
                    ("NOW PLAYING", Color::from_rgba8(
                        (palette.accent_primary.red() * 255.0) as u8,
                        (palette.accent_primary.green() * 255.0) as u8,
                        (palette.accent_primary.blue() * 255.0) as u8,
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
                        pixmap.fill_path(&pp, &pp_paint, FillRule::Winding, Transform::identity(), None);

                        let mut pp_border = Paint::default();
                        pp_border.anti_alias = true;
                        pp_border.set_color_rgba8(255, 255, 255, (60.0 * c2_alpha) as u8);
                        let mut s = Stroke::default();
                        s.width = 1.0;
                        pixmap.stroke_path(&pp, &pp_border, &s, Transform::identity(), None);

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

                // Artist / "System Audio" (bumped contrast)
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
            self.render_progress_bar(pixmap, left_x, track_bar_y, bar_w, 4.0, self.animated_media_prog, palette, c2_alpha);

            if let Some(f) = font {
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
            self.render_button_frame(pixmap, &prev_r, Some(WidgetAction::MediaPrev), palette, c2_alpha, is_idle);
            let prev_scale = self.button_press_states.get(&WidgetAction::MediaPrev).map(|s| s.scale).unwrap_or(1.0);
            self.draw_prev_icon(pixmap, prev_r.left() + prev_r.width() / 2.0, btn_cy, prev_scale, icon_alpha);

            // Play / Pause button
            self.render_button_frame(pixmap, &play_r, Some(WidgetAction::MediaPlayPause), palette, c2_alpha, is_idle);
            let play_scale = self.button_press_states.get(&WidgetAction::MediaPlayPause).map(|s| s.scale).unwrap_or(1.0);
            if is_playing {
                self.draw_pause_icon(pixmap, play_r.left() + play_r.width() / 2.0, btn_cy, play_scale, icon_alpha);
            } else {
                self.draw_play_icon(pixmap, play_r.left() + play_r.width() / 2.0, btn_cy, play_scale, icon_alpha);
            }

            // Next button
            self.render_button_frame(pixmap, &next_r, Some(WidgetAction::MediaNext), palette, c2_alpha, is_idle);
            let next_scale = self.button_press_states.get(&WidgetAction::MediaNext).map(|s| s.scale).unwrap_or(1.0);
            self.draw_next_icon(pixmap, next_r.left() + next_r.width() / 2.0, btn_cy, next_scale, icon_alpha);
        }

        // --- CARD 4: SYSTEM MONITOR ---
        let c3_prog = self.card_progress[3];
        if c3_prog > 0.01 {
            let c3_alpha = alpha * c3_prog.clamp(0.0, 1.0);
            let c3_slide = (1.0 - c3_prog.min(1.0)) * -22.0;
            let card_x = base_card_x + c3_slide;
            let left_x = card_x + 12.0;
            let right_x = card_x + card_w - 12.0;

            let sys_y = bounds.top() + 282.0;
            let sys_h = 85.0;
            self.render_card_background(pixmap, card_x, sys_y, card_w, sys_h, c3_alpha);

            if let Some(f) = font {
                let header_color = Color::from_rgba8(195, 205, 220, (215.0 * c3_alpha) as u8);
                f.draw_text(pixmap, "SYSTEM MONITOR", left_x, sys_y + 17.0, 9.5, header_color, true);

                // CPU Label & Exact Right-Aligned Value
                let cpu_label_color = Color::from_rgba8(255, 255, 255, (235.0 * c3_alpha) as u8);
                f.draw_text(pixmap, "CPU", left_x, sys_y + 33.0, 11.0, cpu_label_color, true);
                let cpu_val = format!("{:.0}%", self.sys_stats.cpu_pct);
                let val_color = Color::from_rgba8(225, 232, 242, (230.0 * c3_alpha) as u8);
                f.draw_text_right(pixmap, &cpu_val, right_x, sys_y + 33.0, 11.0, val_color, false);
            }

            // CPU Meter Bar (Load-responsive color shift, 7.5px height)
            let cpu_bar_y = sys_y + 39.0;
            self.render_load_bar(
                pixmap,
                left_x,
                cpu_bar_y,
                bar_w,
                7.5,
                self.animated_cpu,
                palette,
                c3_alpha,
            );

            if let Some(f) = font {
                // RAM Label & Exact Right-Aligned Value
                let ram_label_color = Color::from_rgba8(255, 255, 255, (235.0 * c3_alpha) as u8);
                f.draw_text(pixmap, "RAM", left_x, sys_y + 61.0, 11.0, ram_label_color, true);
                let ram_val = format!("{:.1} / {:.1} GB", self.sys_stats.ram_used_gb, self.sys_stats.ram_total_gb);
                let val_color = Color::from_rgba8(225, 232, 242, (230.0 * c3_alpha) as u8);
                f.draw_text_right(pixmap, &ram_val, right_x, sys_y + 61.0, 10.5, val_color, false);
            }

            // RAM Meter Bar (Load-responsive color shift, 7.5px height)
            let ram_bar_y = sys_y + 67.0;
            self.render_load_bar(
                pixmap,
                left_x,
                ram_bar_y,
                bar_w,
                7.5,
                self.animated_ram,
                palette,
                c3_alpha,
            );
        }

        // --- CARD 5: VOLUME & MICROPHONE CONTROL ---
        let c4_prog = self.card_progress[4];
        if c4_prog > 0.01 {
            let c4_alpha = alpha * c4_prog.clamp(0.0, 1.0);
            let c4_slide = (1.0 - c4_prog.min(1.0)) * -22.0;
            let card_x = base_card_x + c4_slide;
            let left_x = card_x + 12.0;
            let right_x = card_x + card_w - 12.0;

            let vol_y = bounds.top() + 375.0;
            let vol_h = 78.0;
            self.render_card_background(pixmap, card_x, vol_y, card_w, vol_h, c4_alpha);

            if let Some(f) = font {
                let header_color = Color::from_rgba8(195, 205, 220, (215.0 * c4_alpha) as u8);
                f.draw_text(pixmap, "VOLUME", left_x, vol_y + 17.0, 9.5, header_color, true);

                let vol_pct_str = if self.volume.muted {
                    "MUTED".to_string()
                } else {
                    format!("{:.0}%", self.volume.volume * 100.0)
                };
                let vol_color = if self.volume.muted {
                    Color::from_rgba8(245, 105, 105, (245.0 * c4_alpha) as u8)
                } else {
                    Color::from_rgba8(255, 255, 255, (235.0 * c4_alpha) as u8)
                };
                f.draw_text_right(pixmap, &vol_pct_str, right_x, vol_y + 17.0, 10.5, vol_color, true);
            }

            // Interactive Volume Slider Bar (Muted distinct styling with ghost level and coral warning outline)
            let vol_bar_y = vol_y + 24.0;
            self.render_volume_bar(
                pixmap,
                left_x,
                vol_bar_y,
                bar_w,
                10.0,
                self.animated_vol,
                self.volume.muted,
                palette,
                c4_alpha,
            );

            // 4 Symmetrically Balanced Buttons: [-], [MUTE], [MIC], [+]
            let btn_gap = 6.0;
            let v_btn_w = (card_w - 24.0 - 3.0 * btn_gap) / 4.0;
            let v_btn_h = 24.0;
            let v_btn_y = vol_y + 44.0;

            // Button 1: Volume step [-] button
            let dec_r = Rect::from_xywh(left_x, v_btn_y, v_btn_w, v_btn_h).unwrap();
            self.render_button_frame(pixmap, &dec_r, Some(WidgetAction::VolumeDec), palette, c4_alpha, false);
            let dec_scale = self.button_press_states.get(&WidgetAction::VolumeDec).map(|s| s.scale).unwrap_or(1.0);
            self.draw_minus_icon(pixmap, dec_r.left() + dec_r.width() / 2.0, dec_r.top() + dec_r.height() / 2.0, dec_scale, c4_alpha);

            // Button 2: Speaker Mute / Unmute Toggle Button (Mathematically Centered!)
            let mute_r = Rect::from_xywh(left_x + v_btn_w + btn_gap, v_btn_y, v_btn_w, v_btn_h).unwrap();
            self.render_button_frame(pixmap, &mute_r, Some(WidgetAction::VolumeMute), palette, c4_alpha, false);
            let mute_scale = self.button_press_states.get(&WidgetAction::VolumeMute).map(|s| s.scale).unwrap_or(1.0);
            if let Some(f) = font {
                let mute_label = if self.volume.muted { "UNMUTE" } else { "MUTE" };
                let mute_color = if self.volume.muted {
                    Color::from_rgba8(245, 110, 110, (245.0 * c4_alpha) as u8)
                } else {
                    Color::from_rgba8(225, 232, 242, (220.0 * c4_alpha) as u8)
                };
                let cx_mute = mute_r.left() + mute_r.width() / 2.0;
                let cy_mute = v_btn_y + 16.0;
                let draw_cx = cx_mute * mute_scale + (1.0 - mute_scale) * cx_mute;
                f.draw_text_center(pixmap, mute_label, draw_cx, cy_mute, 9.5 * mute_scale, mute_color, true);
            }

            // Button 3: Microphone Mute Toggle Button (Mathematically Centered!)
            let mic_r = Rect::from_xywh(left_x + (v_btn_w + btn_gap) * 2.0, v_btn_y, v_btn_w, v_btn_h).unwrap();
            self.render_button_frame(pixmap, &mic_r, Some(WidgetAction::MicMute), palette, c4_alpha, false);
            let mic_scale = self.button_press_states.get(&WidgetAction::MicMute).map(|s| s.scale).unwrap_or(1.0);
            if let Some(f) = font {
                let mic_label = if self.volume.mic_muted { "MIC OFF" } else { "MIC ON" };
                let mic_color = if self.volume.mic_muted {
                    Color::from_rgba8(245, 110, 110, (245.0 * c4_alpha) as u8)
                } else {
                    let ar = (palette.accent_primary.red() * 255.0) as u8;
                    let ag = (palette.accent_primary.green() * 255.0) as u8;
                    let ab = (palette.accent_primary.blue() * 255.0) as u8;
                    Color::from_rgba8(ar, ag, ab, (245.0 * c4_alpha) as u8)
                };
                let cx_mic = mic_r.left() + mic_r.width() / 2.0;
                let cy_mic = v_btn_y + 16.0;
                let draw_cx = cx_mic * mic_scale + (1.0 - mic_scale) * cx_mic;
                f.draw_text_center(pixmap, mic_label, draw_cx, cy_mic, 9.5 * mic_scale, mic_color, true);
            }

            // Button 4: Volume step [+] button
            let inc_r = Rect::from_xywh(left_x + (v_btn_w + btn_gap) * 3.0, v_btn_y, v_btn_w, v_btn_h).unwrap();
            self.render_button_frame(pixmap, &inc_r, Some(WidgetAction::VolumeInc), palette, c4_alpha, false);
            let inc_scale = self.button_press_states.get(&WidgetAction::VolumeInc).map(|s| s.scale).unwrap_or(1.0);
            self.draw_plus_icon(pixmap, inc_r.left() + inc_r.width() / 2.0, inc_r.top() + inc_r.height() / 2.0, inc_scale, c4_alpha);
        }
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
        if let Some(p) = build_rounded_rect(x, y, w, h, 10.0) {
            let mut paint = Paint::default();
            paint.anti_alias = true;
            paint.set_color_rgba8(255, 255, 255, (14.0 * alpha) as u8);
            pixmap.fill_path(&p, &paint, FillRule::Winding, Transform::identity(), None);

            let mut border = Paint::default();
            border.anti_alias = true;
            border.set_color_rgba8(255, 255, 255, (28.0 * alpha) as u8);
            let mut stroke = Stroke::default();
            stroke.width = 1.0;
            pixmap.stroke_path(&p, &border, &stroke, Transform::identity(), None);
        }
    }

    fn render_button_frame(
        &self,
        pixmap: &mut PixmapMut,
        r: &Rect,
        action: Option<WidgetAction>,
        palette: &NeobrutalistPalette,
        alpha: f32,
        disabled: bool,
    ) {
        if disabled {
            if let Some(p) = build_rounded_rect(r.left(), r.top(), r.width(), r.height(), 7.0) {
                let mut paint = Paint::default();
                paint.anti_alias = true;
                paint.set_color_rgba8(255, 255, 255, (8.0 * alpha) as u8);
                pixmap.fill_path(&p, &paint, FillRule::Winding, Transform::identity(), None);

                let mut border = Paint::default();
                border.anti_alias = true;
                border.set_color_rgba8(255, 255, 255, (18.0 * alpha) as u8);
                let mut stroke = Stroke::default();
                stroke.width = 1.0;
                pixmap.stroke_path(&p, &border, &stroke, Transform::identity(), None);
            }
            return;
        }

        let hover_amt = action
            .and_then(|a| self.hover_opacities.get(&a).copied())
            .unwrap_or(0.0);
        let press_scale = action
            .and_then(|a| self.button_press_states.get(&a).map(|s| s.scale))
            .unwrap_or(1.0);

        let cx = r.left() + r.width() / 2.0;
        let cy = r.top() + r.height() / 2.0;

        let transform = if (press_scale - 1.0).abs() > 0.002 {
            Transform::from_row(
                press_scale,
                0.0,
                0.0,
                press_scale,
                cx * (1.0 - press_scale),
                cy * (1.0 - press_scale),
            )
        } else {
            Transform::identity()
        };

        if let Some(p) = build_rounded_rect(r.left(), r.top(), r.width(), r.height(), 7.0) {
            let mut paint = Paint::default();
            paint.anti_alias = true;
            let fill_alpha = 18.0 + 34.0 * hover_amt;
            paint.set_color_rgba8(255, 255, 255, (fill_alpha * alpha) as u8);
            pixmap.fill_path(&p, &paint, FillRule::Winding, transform, None);

            let mut border = Paint::default();
            border.anti_alias = true;
            let ar = (palette.accent_primary.red() * 255.0) as u8;
            let ag = (palette.accent_primary.green() * 255.0) as u8;
            let ab = (palette.accent_primary.blue() * 255.0) as u8;

            let br = ((255.0 * (1.0 - hover_amt) + ar as f32 * hover_amt)) as u8;
            let bg = ((255.0 * (1.0 - hover_amt) + ag as f32 * hover_amt)) as u8;
            let bb = ((255.0 * (1.0 - hover_amt) + ab as f32 * hover_amt)) as u8;
            let b_alpha = 36.0 + 200.0 * hover_amt;
            border.set_color_rgba8(br, bg, bb, (b_alpha * alpha) as u8);

            let mut stroke = Stroke::default();
            stroke.width = 1.0 + 0.4 * hover_amt;
            pixmap.stroke_path(&p, &border, &stroke, transform, None);
        }
    }

    fn render_volume_bar(
        &self,
        pixmap: &mut PixmapMut,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        vol_pct: f32,
        muted: bool,
        palette: &NeobrutalistPalette,
        alpha: f32,
    ) {
        let radius = h / 2.0;

        // Background Track
        if let Some(tp) = build_rounded_rect(x, y, w, h, radius) {
            let mut track_paint = Paint::default();
            track_paint.anti_alias = true;
            if muted {
                track_paint.set_color_rgba8(48, 22, 24, (200.0 * alpha) as u8);
            } else {
                track_paint.set_color_rgba8(255, 255, 255, (22.0 * alpha) as u8);
            }
            pixmap.fill_path(&tp, &track_paint, FillRule::Winding, Transform::identity(), None);

            // Track outline: coral warning when muted
            let mut track_border = Paint::default();
            track_border.anti_alias = true;
            if muted {
                track_border.set_color_rgba8(235, 85, 85, (180.0 * alpha) as u8);
                let mut stroke = Stroke::default();
                stroke.width = 1.2;
                pixmap.stroke_path(&tp, &track_border, &stroke, Transform::identity(), None);
            }
        }

        if muted {
            // When muted, display the previous volume level ghosted in soft coral
            let ghost_pct = self.volume.volume.clamp(0.0, 1.0);
            let fill_w = (w * ghost_pct).max(radius * 2.0);
            if let Some(fp) = build_rounded_rect(x, y, fill_w, h, radius) {
                let mut ghost_paint = Paint::default();
                ghost_paint.anti_alias = true;
                ghost_paint.set_color_rgba8(235, 85, 85, (85.0 * alpha) as u8);
                pixmap.fill_path(&fp, &ghost_paint, FillRule::Winding, Transform::identity(), None);
            }
        } else {
            // Normal volume fill
            let fill_w = (w * vol_pct.clamp(0.0, 1.0)).max(radius * 2.0);
            if let Some(fp) = build_rounded_rect(x, y, fill_w, h, radius) {
                let mut fill_paint = Paint::default();
                fill_paint.anti_alias = true;
                let ar = (palette.accent_primary.red() * 255.0) as u8;
                let ag = (palette.accent_primary.green() * 255.0) as u8;
                let ab = (palette.accent_primary.blue() * 255.0) as u8;
                fill_paint.set_color_rgba8(ar, ag, ab, (235.0 * alpha) as u8);
                pixmap.fill_path(&fp, &fill_paint, FillRule::Winding, Transform::identity(), None);
            }
        }
    }

    fn render_load_bar(
        &self,
        pixmap: &mut PixmapMut,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        pct: f32,
        palette: &NeobrutalistPalette,
        alpha: f32,
    ) {
        let radius = h / 2.0;

        // Background Track
        if let Some(tp) = build_rounded_rect(x, y, w, h, radius) {
            let mut track_paint = Paint::default();
            track_paint.anti_alias = true;
            track_paint.set_color_rgba8(255, 255, 255, (22.0 * alpha) as u8);
            pixmap.fill_path(&tp, &track_paint, FillRule::Winding, Transform::identity(), None);
        }

        // Active Fill Bar with Dynamic Load-Responsive Color
        let fill_w = (w * pct.clamp(0.0, 1.0)).max(radius * 2.0);
        if let Some(fp) = build_rounded_rect(x, y, fill_w, h, radius) {
            let mut fill_paint = Paint::default();
            fill_paint.anti_alias = true;

            let ar = palette.accent_primary.red();
            let ag = palette.accent_primary.green();
            let ab = palette.accent_primary.blue();

            // Load color shifts smoothly:
            // <= 0.60: primary accent
            // 0.60..0.85: warm golden amber (242, 175, 55)
            // > 0.85: coral red (240, 75, 75)
            let (r, g, b) = if pct <= 0.60 {
                (ar, ag, ab)
            } else if pct <= 0.85 {
                let t = (pct - 0.60) / 0.25;
                let (target_r, target_g, target_b) = (242.0 / 255.0, 175.0 / 255.0, 55.0 / 255.0);
                (
                    ar + (target_r - ar) * t,
                    ag + (target_g - ag) * t,
                    ab + (target_b - ab) * t,
                )
            } else {
                let t = ((pct - 0.85) / 0.15).min(1.0);
                let (start_r, start_g, start_b) = (242.0 / 255.0, 175.0 / 255.0, 55.0 / 255.0);
                let (target_r, target_g, target_b) = (240.0 / 255.0, 75.0 / 255.0, 75.0 / 255.0);
                (
                    start_r + (target_r - start_r) * t,
                    start_g + (target_g - start_g) * t,
                    start_b + (target_b - start_b) * t,
                )
            };

            fill_paint.set_color_rgba8(
                (r * 255.0) as u8,
                (g * 255.0) as u8,
                (b * 255.0) as u8,
                (240.0 * alpha) as u8,
            );
            pixmap.fill_path(&fp, &fill_paint, FillRule::Winding, Transform::identity(), None);
        }
    }

    fn render_progress_bar(
        &self,
        pixmap: &mut PixmapMut,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        pct: f32,
        palette: &NeobrutalistPalette,
        alpha: f32,
    ) {
        let radius = h / 2.0;

        // Background Track
        if let Some(tp) = build_rounded_rect(x, y, w, h, radius) {
            let mut track_paint = Paint::default();
            track_paint.anti_alias = true;
            track_paint.set_color_rgba8(255, 255, 255, (22.0 * alpha) as u8);
            pixmap.fill_path(&tp, &track_paint, FillRule::Winding, Transform::identity(), None);
        }

        // Active Fill Bar
        let fill_w = (w * pct.clamp(0.0, 1.0)).max(radius * 2.0);
        if let Some(fp) = build_rounded_rect(x, y, fill_w, h, radius) {
            let mut fill_paint = Paint::default();
            fill_paint.anti_alias = true;
            let ar = (palette.accent_primary.red() * 255.0) as u8;
            let ag = (palette.accent_primary.green() * 255.0) as u8;
            let ab = (palette.accent_primary.blue() * 255.0) as u8;
            fill_paint.set_color_rgba8(ar, ag, ab, (235.0 * alpha) as u8);
            pixmap.fill_path(&fp, &fill_paint, FillRule::Winding, Transform::identity(), None);
        }
    }

    // --- VECTOR ICONS (STRICTLY NO EMOJIS) ---
    fn draw_camera_icon(&self, pixmap: &mut PixmapMut, cx: f32, cy: f32, scale: f32, alpha: f32) {
        let transform = if (scale - 1.0).abs() > 0.002 {
            Transform::from_row(scale, 0.0, 0.0, scale, cx * (1.0 - scale), cy * (1.0 - scale))
        } else {
            Transform::identity()
        };

        let mut paint = Paint::default();
        paint.anti_alias = true;
        paint.set_color_rgba8(255, 255, 255, (225.0 * alpha) as u8);
        let mut stroke = Stroke::default();
        stroke.width = 1.3;

        // Camera body
        if let Some(body) = build_rounded_rect(cx - 7.0, cy - 4.0, 14.0, 9.5, 2.0) {
            pixmap.stroke_path(&body, &paint, &stroke, transform, None);
        }
        // Top bump / flash
        let bump = Rect::from_xywh(cx - 4.0, cy - 6.0, 4.5, 2.0).unwrap();
        pixmap.fill_rect(bump, &paint, transform, None);
        // Center lens
        if let Some(lens) = build_rounded_rect(cx - 2.5, cy - 1.7, 5.0, 5.0, 2.5) {
            pixmap.stroke_path(&lens, &paint, &stroke, transform, None);
        }
    }

    fn draw_search_icon(&self, pixmap: &mut PixmapMut, cx: f32, cy: f32, scale: f32, alpha: f32) {
        let transform = if (scale - 1.0).abs() > 0.002 {
            Transform::from_row(scale, 0.0, 0.0, scale, cx * (1.0 - scale), cy * (1.0 - scale))
        } else {
            Transform::identity()
        };

        let mut paint = Paint::default();
        paint.anti_alias = true;
        paint.set_color_rgba8(255, 255, 255, (225.0 * alpha) as u8);
        let mut stroke = Stroke::default();
        stroke.width = 1.4;

        // Magnifier lens circle
        if let Some(lens) = build_rounded_rect(cx - 5.5, cy - 5.5, 8.5, 8.5, 4.25) {
            pixmap.stroke_path(&lens, &paint, &stroke, transform, None);
        }
        // Handle line
        let mut pb = PathBuilder::new();
        pb.move_to(cx + 1.5, cy + 1.5);
        pb.line_to(cx + 5.5, cy + 5.5);
        if let Some(p) = pb.finish() {
            let mut s = Stroke::default();
            s.width = 1.7;
            pixmap.stroke_path(&p, &paint, &s, transform, None);
        }
    }

    fn draw_terminal_icon(&self, pixmap: &mut PixmapMut, cx: f32, cy: f32, scale: f32, alpha: f32) {
        let transform = if (scale - 1.0).abs() > 0.002 {
            Transform::from_row(scale, 0.0, 0.0, scale, cx * (1.0 - scale), cy * (1.0 - scale))
        } else {
            Transform::identity()
        };

        let mut paint = Paint::default();
        paint.anti_alias = true;
        paint.set_color_rgba8(255, 255, 255, (225.0 * alpha) as u8);
        let mut stroke = Stroke::default();
        stroke.width = 1.5;

        // Prompt chevron `>`
        let mut pb = PathBuilder::new();
        pb.move_to(cx - 5.5, cy - 4.5);
        pb.line_to(cx - 1.5, cy - 1.0);
        pb.line_to(cx - 5.5, cy + 2.5);
        if let Some(p) = pb.finish() {
            pixmap.stroke_path(&p, &paint, &stroke, transform, None);
        }

        // Underscore cursor `_`
        let cursor = Rect::from_xywh(cx + 0.5, cy + 1.5, 5.0, 1.8).unwrap();
        pixmap.fill_rect(cursor, &paint, transform, None);
    }

    fn draw_lock_icon(&self, pixmap: &mut PixmapMut, cx: f32, cy: f32, scale: f32, alpha: f32) {
        let transform = if (scale - 1.0).abs() > 0.002 {
            Transform::from_row(scale, 0.0, 0.0, scale, cx * (1.0 - scale), cy * (1.0 - scale))
        } else {
            Transform::identity()
        };

        let mut paint = Paint::default();
        paint.anti_alias = true;
        paint.set_color_rgba8(255, 255, 255, (225.0 * alpha) as u8);

        // Padlock body
        if let Some(body) = build_rounded_rect(cx - 5.0, cy - 1.0, 10.0, 7.5, 1.8) {
            pixmap.fill_path(&body, &paint, FillRule::Winding, transform, None);
        }

        // Shackle arch
        let mut pb = PathBuilder::new();
        pb.move_to(cx - 3.2, cy - 1.0);
        pb.line_to(cx - 3.2, cy - 3.8);
        pb.cubic_to(cx - 3.2, cy - 6.2, cx + 3.2, cy - 6.2, cx + 3.2, cy - 3.8);
        pb.line_to(cx + 3.2, cy - 1.0);
        if let Some(p) = pb.finish() {
            let mut stroke = Stroke::default();
            stroke.width = 1.4;
            pixmap.stroke_path(&p, &paint, &stroke, transform, None);
        }
    }

    fn draw_play_icon(&self, pixmap: &mut PixmapMut, cx: f32, cy: f32, scale: f32, alpha: f32) {
        let transform = if (scale - 1.0).abs() > 0.002 {
            Transform::from_row(scale, 0.0, 0.0, scale, cx * (1.0 - scale), cy * (1.0 - scale))
        } else {
            Transform::identity()
        };

        let mut paint = Paint::default();
        paint.anti_alias = true;
        paint.set_color_rgba8(255, 255, 255, (240.0 * alpha) as u8);

        let mut pb = PathBuilder::new();
        pb.move_to(cx - 4.5, cy - 6.5);
        pb.line_to(cx + 6.5, cy);
        pb.line_to(cx - 4.5, cy + 6.5);
        pb.close();

        if let Some(p) = pb.finish() {
            pixmap.fill_path(&p, &paint, FillRule::Winding, transform, None);
        }
    }

    fn draw_pause_icon(&self, pixmap: &mut PixmapMut, cx: f32, cy: f32, scale: f32, alpha: f32) {
        let transform = if (scale - 1.0).abs() > 0.002 {
            Transform::from_row(scale, 0.0, 0.0, scale, cx * (1.0 - scale), cy * (1.0 - scale))
        } else {
            Transform::identity()
        };

        let mut paint = Paint::default();
        paint.anti_alias = true;
        paint.set_color_rgba8(255, 255, 255, (240.0 * alpha) as u8);

        let bar1 = Rect::from_xywh(cx - 5.5, cy - 6.5, 3.5, 13.0).unwrap();
        let bar2 = Rect::from_xywh(cx + 2.0, cy - 6.5, 3.5, 13.0).unwrap();
        pixmap.fill_rect(bar1, &paint, transform, None);
        pixmap.fill_rect(bar2, &paint, transform, None);
    }

    fn draw_prev_icon(&self, pixmap: &mut PixmapMut, cx: f32, cy: f32, scale: f32, alpha: f32) {
        let transform = if (scale - 1.0).abs() > 0.002 {
            Transform::from_row(scale, 0.0, 0.0, scale, cx * (1.0 - scale), cy * (1.0 - scale))
        } else {
            Transform::identity()
        };

        let mut paint = Paint::default();
        paint.anti_alias = true;
        paint.set_color_rgba8(255, 255, 255, (220.0 * alpha) as u8);

        let bar = Rect::from_xywh(cx - 6.5, cy - 5.5, 2.0, 11.0).unwrap();
        pixmap.fill_rect(bar, &paint, transform, None);

        let mut pb = PathBuilder::new();
        pb.move_to(cx + 5.5, cy - 5.5);
        pb.line_to(cx - 3.5, cy);
        pb.line_to(cx + 5.5, cy + 5.5);
        pb.close();

        if let Some(p) = pb.finish() {
            pixmap.fill_path(&p, &paint, FillRule::Winding, transform, None);
        }
    }

    fn draw_next_icon(&self, pixmap: &mut PixmapMut, cx: f32, cy: f32, scale: f32, alpha: f32) {
        let transform = if (scale - 1.0).abs() > 0.002 {
            Transform::from_row(scale, 0.0, 0.0, scale, cx * (1.0 - scale), cy * (1.0 - scale))
        } else {
            Transform::identity()
        };

        let mut paint = Paint::default();
        paint.anti_alias = true;
        paint.set_color_rgba8(255, 255, 255, (220.0 * alpha) as u8);

        let bar = Rect::from_xywh(cx + 4.5, cy - 5.5, 2.0, 11.0).unwrap();
        pixmap.fill_rect(bar, &paint, transform, None);

        let mut pb = PathBuilder::new();
        pb.move_to(cx - 5.5, cy - 5.5);
        pb.line_to(cx + 3.5, cy);
        pb.line_to(cx - 5.5, cy + 5.5);
        pb.close();

        if let Some(p) = pb.finish() {
            pixmap.fill_path(&p, &paint, FillRule::Winding, transform, None);
        }
    }

    fn draw_minus_icon(&self, pixmap: &mut PixmapMut, cx: f32, cy: f32, scale: f32, alpha: f32) {
        let transform = if (scale - 1.0).abs() > 0.002 {
            Transform::from_row(scale, 0.0, 0.0, scale, cx * (1.0 - scale), cy * (1.0 - scale))
        } else {
            Transform::identity()
        };

        let mut paint = Paint::default();
        paint.anti_alias = true;
        paint.set_color_rgba8(255, 255, 255, (220.0 * alpha) as u8);
        let bar = Rect::from_xywh(cx - 4.5, cy - 1.0, 9.0, 2.0).unwrap();
        pixmap.fill_rect(bar, &paint, transform, None);
    }

    fn draw_plus_icon(&self, pixmap: &mut PixmapMut, cx: f32, cy: f32, scale: f32, alpha: f32) {
        let transform = if (scale - 1.0).abs() > 0.002 {
            Transform::from_row(scale, 0.0, 0.0, scale, cx * (1.0 - scale), cy * (1.0 - scale))
        } else {
            Transform::identity()
        };

        let mut paint = Paint::default();
        paint.anti_alias = true;
        paint.set_color_rgba8(255, 255, 255, (220.0 * alpha) as u8);
        let h_bar = Rect::from_xywh(cx - 4.5, cy - 1.0, 9.0, 2.0).unwrap();
        let v_bar = Rect::from_xywh(cx - 1.0, cy - 4.5, 2.0, 9.0).unwrap();
        pixmap.fill_rect(h_bar, &paint, transform, None);
        pixmap.fill_rect(v_bar, &paint, transform, None);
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

fn get_system_uptime() -> String {
    if let Ok(content) = fs::read_to_string("/proc/uptime") {
        if let Some(first) = content.split_whitespace().next() {
            if let Ok(secs) = first.parse::<f64>() {
                let total_secs = secs as u64;
                let hours = total_secs / 3600;
                let mins = (total_secs % 3600) / 60;
                if hours > 0 {
                    return format!("up {}h {}m", hours, mins);
                } else {
                    return format!("up {}m", mins);
                }
            }
        }
    }
    "up 1m".to_string()
}

fn format_duration(seconds: f32) -> String {
    let s = seconds.max(0.0) as u32;
    let m = s / 60;
    let rem_s = s % 60;
    format!("{:02}:{:02}", m, rem_s)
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
}
