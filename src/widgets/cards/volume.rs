use std::time::{Duration, Instant};
use tiny_skia::{Color, PixmapMut, Rect};

use crate::widgets::card::{Card, RenderCtx, WidgetAction};
use crate::widgets::draw::{
    draw_minus_icon, draw_plus_icon, rect_contains, render_button_frame, render_card_background,
    SliderBar,
};

pub struct VolumeState {
    pub volume: f32,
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

impl Default for VolumeState {
    fn default() -> Self {
        Self::new()
    }
}

pub struct VolumeCard {
    pub volume: VolumeState,
    pub animated_vol: f32,
}

impl VolumeCard {
    pub fn new() -> Self {
        Self {
            volume: VolumeState::new(),
            animated_vol: 0.5,
        }
    }
}

impl Default for VolumeCard {
    fn default() -> Self {
        Self::new()
    }
}

impl Card for VolumeCard {
    fn id(&self) -> &'static str {
        "volume"
    }

    fn height(&self) -> f32 {
        78.0
    }

    fn tick(&mut self, _now: Instant, visible: bool) -> bool {
        if !visible {
            return false;
        }
        self.volume.update();
        true
    }

    fn step_animation(&mut self) -> bool {
        let target_vol = if self.volume.muted { 0.0 } else { self.volume.volume.clamp(0.0, 1.0) };
        let vol_diff = target_vol - self.animated_vol;
        if vol_diff.abs() > 0.004 {
            self.animated_vol += vol_diff * 0.20;
            true
        } else {
            self.animated_vol = target_vol;
            false
        }
    }

    fn render(&self, pixmap: &mut PixmapMut, rect: &Rect, ctx: &RenderCtx) {
        let c4_alpha = ctx.card_alpha;
        let card_x = rect.left() + ctx.card_slide;
        let card_w = rect.width();
        let vol_y = rect.top();
        let vol_h = rect.height();
        let left_x = card_x + 12.0;
        let right_x = card_x + card_w - 12.0;
        let bar_w = card_w - 24.0;

        render_card_background(pixmap, card_x, vol_y, card_w, vol_h, c4_alpha, ctx.mask);

        if let Some(f) = ctx.font {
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

        // Interactive Volume Slider Bar
        let vol_bar_y = vol_y + 24.0;
        SliderBar::render_volume_bar(
            pixmap,
            left_x,
            vol_bar_y,
            bar_w,
            10.0,
            self.animated_vol,
            self.volume.volume,
            self.volume.muted,
            ctx.palette,
            c4_alpha,
            ctx.mask,
        );

        // 4 Symmetrically Balanced Buttons: [-], [MUTE], [MIC], [+]
        let btn_gap = 6.0;
        let v_btn_w = (card_w - 24.0 - 3.0 * btn_gap) / 4.0;
        let v_btn_h = 24.0;
        let v_btn_y = vol_y + 44.0;

        // Button 1: Volume step [-] button
        let dec_r = Rect::from_xywh(left_x, v_btn_y, v_btn_w, v_btn_h).unwrap();
        render_button_frame(pixmap, &dec_r, Some(WidgetAction::VolumeDec), ctx.palette, c4_alpha, false, ctx.hover_opacities, ctx.button_press_states, ctx.mask);
        let dec_scale = ctx.button_press_states.get(&WidgetAction::VolumeDec).map(|s| s.scale).unwrap_or(1.0);
        draw_minus_icon(pixmap, dec_r.left() + dec_r.width() / 2.0, dec_r.top() + dec_r.height() / 2.0, dec_scale, c4_alpha, ctx.mask);

        // Button 2: Speaker Mute / Unmute Toggle Button
        let mute_r = Rect::from_xywh(left_x + v_btn_w + btn_gap, v_btn_y, v_btn_w, v_btn_h).unwrap();
        render_button_frame(pixmap, &mute_r, Some(WidgetAction::VolumeMute), ctx.palette, c4_alpha, false, ctx.hover_opacities, ctx.button_press_states, ctx.mask);
        let mute_scale = ctx.button_press_states.get(&WidgetAction::VolumeMute).map(|s| s.scale).unwrap_or(1.0);
        if let Some(f) = ctx.font {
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

        // Button 3: Microphone Mute Toggle Button
        let mic_r = Rect::from_xywh(left_x + (v_btn_w + btn_gap) * 2.0, v_btn_y, v_btn_w, v_btn_h).unwrap();
        render_button_frame(pixmap, &mic_r, Some(WidgetAction::MicMute), ctx.palette, c4_alpha, false, ctx.hover_opacities, ctx.button_press_states, ctx.mask);
        let mic_scale = ctx.button_press_states.get(&WidgetAction::MicMute).map(|s| s.scale).unwrap_or(1.0);
        if let Some(f) = ctx.font {
            let mic_label = if self.volume.mic_muted { "MIC OFF" } else { "MIC ON" };
            let mic_color = if self.volume.mic_muted {
                Color::from_rgba8(245, 110, 110, (245.0 * c4_alpha) as u8)
            } else {
                let ar = (ctx.palette.accent_primary.red() * 255.0) as u8;
                let ag = (ctx.palette.accent_primary.green() * 255.0) as u8;
                let ab = (ctx.palette.accent_primary.blue() * 255.0) as u8;
                Color::from_rgba8(ar, ag, ab, (245.0 * c4_alpha) as u8)
            };
            let cx_mic = mic_r.left() + mic_r.width() / 2.0;
            let cy_mic = v_btn_y + 16.0;
            let draw_cx = cx_mic * mic_scale + (1.0 - mic_scale) * cx_mic;
            f.draw_text_center(pixmap, mic_label, draw_cx, cy_mic, 9.5 * mic_scale, mic_color, true);
        }

        // Button 4: Volume step [+] button
        let inc_r = Rect::from_xywh(left_x + (v_btn_w + btn_gap) * 3.0, v_btn_y, v_btn_w, v_btn_h).unwrap();
        render_button_frame(pixmap, &inc_r, Some(WidgetAction::VolumeInc), ctx.palette, c4_alpha, false, ctx.hover_opacities, ctx.button_press_states, ctx.mask);
        let inc_scale = ctx.button_press_states.get(&WidgetAction::VolumeInc).map(|s| s.scale).unwrap_or(1.0);
        draw_plus_icon(pixmap, inc_r.left() + inc_r.width() / 2.0, inc_r.top() + inc_r.height() / 2.0, inc_scale, c4_alpha, ctx.mask);
    }

    fn hit_test(&self, rect: &Rect, cursor_pos: (f32, f32)) -> Option<WidgetAction> {
        let (cx, cy) = cursor_pos;
        let card_x = rect.left();
        let card_w = rect.width();
        let vol_y = rect.top();
        let left_x = card_x + 12.0;
        let bar_w = card_w - 24.0;

        let vol_bar_r = Rect::from_xywh(left_x, vol_y + 22.0, bar_w, 14.0).unwrap();

        let btn_gap = 6.0;
        let v_btn_w = (card_w - 24.0 - 3.0 * btn_gap) / 4.0;
        let v_btn_h = 24.0;
        let v_btn_y = vol_y + 44.0;

        let dec_r = Rect::from_xywh(left_x, v_btn_y, v_btn_w, v_btn_h).unwrap();
        let mute_r = Rect::from_xywh(left_x + v_btn_w + btn_gap, v_btn_y, v_btn_w, v_btn_h).unwrap();
        let mic_r = Rect::from_xywh(left_x + (v_btn_w + btn_gap) * 2.0, v_btn_y, v_btn_w, v_btn_h).unwrap();
        let inc_r = Rect::from_xywh(left_x + (v_btn_w + btn_gap) * 3.0, v_btn_y, v_btn_w, v_btn_h).unwrap();

        if rect_contains(&vol_bar_r, cx, cy) {
            Some(WidgetAction::VolumeSeek)
        } else if rect_contains(&dec_r, cx, cy) {
            Some(WidgetAction::VolumeDec)
        } else if rect_contains(&mute_r, cx, cy) {
            Some(WidgetAction::VolumeMute)
        } else if rect_contains(&mic_r, cx, cy) {
            Some(WidgetAction::MicMute)
        } else if rect_contains(&inc_r, cx, cy) {
            Some(WidgetAction::VolumeInc)
        } else {
            None
        }
    }

    fn on_event(&mut self, action: WidgetAction, cursor_x: f32, rect: &Rect) {
        match action {
            WidgetAction::VolumeDec => self.volume.step_volume(-0.05),
            WidgetAction::VolumeInc => self.volume.step_volume(0.05),
            WidgetAction::VolumeMute => self.volume.toggle_mute(),
            WidgetAction::MicMute => self.volume.toggle_mic_mute(),
            WidgetAction::VolumeSeek => {
                let bar_x = rect.left() + 12.0;
                let bar_w = rect.width() - 24.0;
                let pct = ((cursor_x - bar_x) / bar_w).clamp(0.0, 1.0);
                self.volume.set_volume(pct);
            }
            _ => {}
        }
    }

    fn release_press(&mut self) {}

    fn as_any_mut_vol(&mut self) -> Option<&mut VolumeCard> {
        Some(self)
    }
}
