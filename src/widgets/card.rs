use std::collections::HashMap;
use std::time::Instant;
use tiny_skia::{PixmapMut, Rect};

use crate::theme::NeobrutalistPalette;
use super::draw::FontEngine;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum Page {
    #[default]
    Controls,
    Stats,
    Tools,
    Fun,
}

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
    SwitchPage(Page),
    TogglePin,
}

#[derive(Clone, Copy, Debug)]
pub struct ButtonPressState {
    pub scale: f32,
    pub velocity: f32,
    pub phase: u8, // 1 = downstroke, 2 = upstroke bounce
    pub is_pointer_held: bool,
    pub frames_in_down: u32,
}

#[allow(dead_code)]
pub struct RenderCtx<'a> {
    pub palette: &'a NeobrutalistPalette,
    pub font: Option<&'a FontEngine>,
    pub alpha: f32,
    pub card_alpha: f32,
    pub card_slide: f32,
    pub hovered_action: Option<WidgetAction>,
    pub hover_opacities: &'a HashMap<WidgetAction, f32>,
    pub button_press_states: &'a HashMap<WidgetAction, ButtonPressState>,
    pub mask: Option<&'a tiny_skia::Mask>,
    pub clip_rect: Option<Rect>,
}

#[allow(dead_code)]
pub trait Card: Send {
    fn id(&self) -> &'static str;
    fn height(&self) -> f32;
    fn tick(&mut self, now: Instant, visible: bool) -> bool;
    fn step_animation(&mut self) -> bool;
    fn render(&self, pixmap: &mut PixmapMut, rect: &Rect, ctx: &RenderCtx);
    fn hit_test(&self, rect: &Rect, cursor_pos: (f32, f32)) -> Option<WidgetAction>;
    fn on_event(&mut self, action: WidgetAction, cursor_x: f32, rect: &Rect);
    fn release_press(&mut self);

    // Downcasting hooks for testing / inspection
    fn as_any_mut_media(&mut self) -> Option<&mut super::cards::media::MediaCard> {
        None
    }
    fn as_any_mut_sys(&mut self) -> Option<&mut super::cards::system_monitor::SystemMonitorCard> {
        None
    }
    fn as_any_mut_vol(&mut self) -> Option<&mut super::cards::volume::VolumeCard> {
        None
    }
}
