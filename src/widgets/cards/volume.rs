use std::time::{Duration, Instant};
use tiny_skia::{Color, PixmapMut, Rect};

use crate::services::VolumeStateData;
use crate::widgets::card::{Card, RenderCtx, WidgetAction};
use crate::widgets::draw::{
    build_rounded_rect, draw_minus_icon, draw_plus_icon, rect_contains, render_button_frame,
    render_card_background, SliderBar,
};

pub const MAX_VOLUME: f32 = 1.5;

#[derive(Clone, Debug, PartialEq)]
pub struct VolumeState {
    pub volume: f32,
    pub muted: bool,
    pub mic_muted: bool,
    pub last_check: Instant,
}

impl VolumeState {
    pub fn new() -> Self {
        Self {
            volume: 0.5,
            muted: false,
            mic_muted: false,
            last_check: Instant::now() - Duration::from_secs(10),
        }
    }
}

impl Default for VolumeState {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum VolumeAction {
    SetVolume(f32),
    ToggleMute,
    ToggleMicMute,
}

pub struct VolumeCard {
    pub volume: VolumeState,
    pub animated_vol: f32,
    pub mic_level: f32,
    pub animated_mic_level: f32,
    pub in_flight: bool,
    pub needs_fetch: bool,
    pub pending_action: Option<VolumeAction>,
    pub ignore_volume_until: Option<Instant>,
    pub ignore_mute_until: Option<Instant>,
    pub is_dragging: bool,
    pub held_button: Option<(WidgetAction, Instant)>,
}

impl VolumeCard {
    pub fn new() -> Self {
        Self {
            volume: VolumeState::new(),
            animated_vol: 0.5,
            mic_level: 0.0,
            animated_mic_level: 0.0,
            in_flight: false,
            needs_fetch: true,
            pending_action: None,
            ignore_volume_until: None,
            ignore_mute_until: None,
            is_dragging: false,
            held_button: None,
        }
    }

    pub fn update_volume(&mut self, data: VolumeStateData) {
        self.in_flight = false;
        let now = Instant::now();
        let ignore_vol = self.ignore_volume_until.map(|d| now < d).unwrap_or(false);
        let ignore_mute = self.ignore_mute_until.map(|d| now < d).unwrap_or(false);

        if !ignore_vol {
            self.volume.volume = data.volume;
        }
        if !ignore_mute {
            self.volume.muted = data.muted || self.volume.volume < 0.005;
            self.volume.mic_muted = data.mic_muted;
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

    fn tick(&mut self, now: Instant, visible: bool) -> bool {
        if !visible {
            self.held_button = None;
            return false;
        }
        let mut changed = false;
        if let Some((act, ref mut next_at)) = self.held_button {
            if now >= *next_at {
                *next_at = now + Duration::from_millis(75);
                let delta = match act {
                    WidgetAction::VolumeInc => 0.05,
                    WidgetAction::VolumeDec => -0.05,
                    _ => 0.0,
                };
                if delta != 0.0 {
                    let new_vol = (self.volume.volume + delta).clamp(0.0, MAX_VOLUME);
                    self.volume.volume = new_vol;
                    if new_vol < 0.005 {
                        self.volume.muted = true;
                    } else if self.volume.muted && delta > 0.0 {
                        self.volume.muted = false;
                    }
                    self.ignore_volume_until = Some(now + Duration::from_millis(400));
                    self.ignore_mute_until = Some(now + Duration::from_millis(400));
                    self.pending_action = Some(VolumeAction::SetVolume(new_vol));
                    changed = true;
                }
            }
        }
        if !self.in_flight && now.duration_since(self.volume.last_check).as_millis() >= 800 {
            self.needs_fetch = true;
            self.volume.last_check = now;
            changed = true;
        }
        changed
    }

    fn step_animation(&mut self) -> bool {
        let target_vol = if self.volume.muted {
            0.0
        } else {
            (self.volume.volume / MAX_VOLUME).clamp(0.0, 1.0)
        };
        let vol_diff = target_vol - self.animated_vol;
        let vol_changed = if vol_diff.abs() > 0.004 {
            self.animated_vol += vol_diff * 0.20;
            true
        } else {
            self.animated_vol = target_vol;
            false
        };

        let mic_diff = self.mic_level - self.animated_mic_level;
        let mic_changed = if mic_diff.abs() > 0.005 {
            self.animated_mic_level += mic_diff * 0.35;
            true
        } else {
            self.animated_mic_level = self.mic_level;
            false
        };

        vol_changed || mic_changed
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
        let vol_hover = ctx.hover_opacities.get(&WidgetAction::VolumeSeek).copied().unwrap_or(0.0);
        let vol_scale = ctx.button_press_states.get(&WidgetAction::VolumeSeek).map(|s| s.scale).unwrap_or(1.0);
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
            vol_hover,
            vol_scale,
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

        // Live Mic Meter Bar (rendered at bottom of mic button while unmuted and sampling)
        if !self.volume.mic_muted && (self.mic_level > 0.001 || self.animated_mic_level > 0.001) {
            let meter_track_y = v_btn_y + v_btn_h - 4.0;
            let meter_w = v_btn_w - 8.0;
            let meter_x = mic_r.left() + 4.0;
            if let Some(tp) = build_rounded_rect(meter_x, meter_track_y, meter_w, 2.0, 1.0) {
                let mut track_paint = tiny_skia::Paint::default();
                track_paint.anti_alias = true;
                track_paint.set_color_rgba8(255, 255, 255, (30.0 * c4_alpha) as u8);
                pixmap.fill_path(&tp, &track_paint, tiny_skia::FillRule::Winding, tiny_skia::Transform::identity(), ctx.mask);
            }
            let fill_w = (meter_w * self.animated_mic_level.clamp(0.0, 1.0)).max(0.0);
            if fill_w > 1.0 {
                if let Some(fp) = build_rounded_rect(meter_x, meter_track_y, fill_w, 2.0, 1.0) {
                    let mut fill_paint = tiny_skia::Paint::default();
                    fill_paint.anti_alias = true;
                    let ar = (ctx.palette.accent_primary.red() * 255.0) as u8;
                    let ag = (ctx.palette.accent_primary.green() * 255.0) as u8;
                    let ab = (ctx.palette.accent_primary.blue() * 255.0) as u8;
                    fill_paint.set_color_rgba8(ar, ag, ab, (240.0 * c4_alpha) as u8);
                    pixmap.fill_path(&fp, &fill_paint, tiny_skia::FillRule::Winding, tiny_skia::Transform::identity(), ctx.mask);
                }
            }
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

        let vol_bar_r = Rect::from_xywh(left_x, vol_y + 20.0, bar_w, 18.0).unwrap();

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
            WidgetAction::VolumeDec => {
                let new_vol = (self.volume.volume - 0.05).clamp(0.0, MAX_VOLUME);
                self.volume.volume = new_vol;
                if new_vol < 0.005 {
                    self.volume.muted = true;
                }
                self.ignore_volume_until = Some(Instant::now() + Duration::from_millis(400));
                self.ignore_mute_until = Some(Instant::now() + Duration::from_millis(400));
                self.pending_action = Some(VolumeAction::SetVolume(new_vol));
                self.held_button = Some((WidgetAction::VolumeDec, Instant::now() + Duration::from_millis(350)));
            }
            WidgetAction::VolumeInc => {
                let new_vol = (self.volume.volume + 0.05).clamp(0.0, MAX_VOLUME);
                self.volume.volume = new_vol;
                if self.volume.muted && new_vol >= 0.005 {
                    self.volume.muted = false;
                }
                self.ignore_volume_until = Some(Instant::now() + Duration::from_millis(400));
                self.ignore_mute_until = Some(Instant::now() + Duration::from_millis(400));
                self.pending_action = Some(VolumeAction::SetVolume(new_vol));
                self.held_button = Some((WidgetAction::VolumeInc, Instant::now() + Duration::from_millis(350)));
            }
            WidgetAction::VolumeMute => {
                self.volume.muted = !self.volume.muted;
                self.ignore_mute_until = Some(Instant::now() + Duration::from_millis(400));
                self.pending_action = Some(VolumeAction::ToggleMute);
            }
            WidgetAction::MicMute => {
                self.volume.mic_muted = !self.volume.mic_muted;
                self.ignore_mute_until = Some(Instant::now() + Duration::from_millis(400));
                self.pending_action = Some(VolumeAction::ToggleMicMute);
            }
            WidgetAction::VolumeSeek => {
                let bar_x = rect.left() + 12.0;
                let bar_w = rect.width() - 24.0;
                let pct = ((cursor_x - bar_x) / bar_w).clamp(0.0, 1.0);
                let vol = pct * MAX_VOLUME;
                self.volume.volume = vol;
                self.animated_vol = pct;
                self.is_dragging = true;
                if vol < 0.005 {
                    self.volume.muted = true;
                } else if self.volume.muted {
                    self.volume.muted = false;
                }
                self.ignore_volume_until = Some(Instant::now() + Duration::from_millis(400));
                self.ignore_mute_until = Some(Instant::now() + Duration::from_millis(400));
                self.pending_action = Some(VolumeAction::SetVolume(vol));
            }
            _ => {}
        }
    }

    fn release_press(&mut self) {
        self.held_button = None;
        if self.is_dragging {
            self.is_dragging = false;
            if self.volume.volume < 0.005 {
                self.volume.muted = true;
            }
            self.pending_action = Some(VolumeAction::SetVolume(self.volume.volume));
        }
    }

    fn as_any_mut_vol(&mut self) -> Option<&mut VolumeCard> {
        Some(self)
    }

    fn as_any_vol(&self) -> Option<&VolumeCard> {
        Some(self)
    }
}
