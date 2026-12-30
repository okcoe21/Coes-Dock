use std::collections::HashMap;
use std::time::Instant;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use smithay_client_toolkit::seat::keyboard::{KeyEvent, Modifiers};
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

impl Serialize for Page {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        match self {
            Page::Controls => serializer.serialize_str("controls"),
            Page::Stats => serializer.serialize_str("stats"),
            Page::Tools => serializer.serialize_str("tools"),
            Page::Fun => serializer.serialize_str("fun"),
        }
    }
}

impl<'de> Deserialize<'de> for Page {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let s = String::deserialize(deserializer)?;
        match s.to_lowercase().as_str() {
            "controls" => Ok(Page::Controls),
            "stats" => Ok(Page::Stats),
            "tools" => Ok(Page::Tools),
            "fun" => Ok(Page::Fun),
            _ => Ok(Page::Controls), // safe fallback to Controls
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PowerProfile {
    PowerSaver,
    Balanced,
    Performance,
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
    BrightnessSeek(usize),
    SetPowerProfile(PowerProfile),
    ToggleWifi,
    ToggleBluetooth,
    ToggleNightLight,
    ToggleAirplane,
    SetAudioSink(u32),
    QuickScreenshot,
    QuickSearch,
    QuickTerminal,
    QuickLock,
    QuickAction(usize),
    SwitchPage(Page),
    TogglePin,
    ToggleCpuCollapse,
    ClearAllNotifications,
    DismissNotification(u64),
    ClearClipboardHistory,
    CopyClipboardItem(usize),
    DismissClipboardItem(usize),
    ScrollClipboardUp,
    ScrollClipboardDown,
    FocusClipboardSearch,
    PomodoroToggle,
    PomodoroReset,
    PomodoroMode,
    ToggleSysTask(usize),
    SlideSysTask(usize),
    LaunchGame(&'static str),
    GameBack,
    GameRestart,
    GameKeepGoing,
    GameRetry,
    #[allow(dead_code)]
    FocusInput,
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
    pub is_pinned: bool,
    pub has_keyboard_focus: bool,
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

    fn on_key(&mut self, _event: &KeyEvent, _modifiers: &Modifiers) -> bool {
        false
    }
    fn is_focused(&self) -> bool {
        false
    }
    fn set_focused(&mut self, _focused: bool) {}
    fn paste_text(&mut self, _text: &str) -> bool {
        false
    }
    fn is_focusable(&self) -> bool {
        false
    }
    fn is_visible(&self) -> bool {
        self.height() > 0.0
    }

    fn text_inputs(&self) -> Vec<&crate::widgets::TextInput> {
        Vec::new()
    }

    fn has_focused_text_input(&self) -> bool {
        self.text_inputs().into_iter().any(|ti| ti.is_focused)
    }

    // Downcasting hooks for testing / inspection
    fn as_any_mut_clock(&mut self) -> Option<&mut super::cards::clock::ClockCard> {
        None
    }
    fn as_any_mut_quick(&mut self) -> Option<&mut super::cards::quick_actions::QuickActionsCard> {
        None
    }
    fn as_any_mut_media(&mut self) -> Option<&mut super::cards::media::MediaCard> {
        None
    }
    fn as_any_media(&self) -> Option<&super::cards::media::MediaCard> {
        None
    }
    fn as_any_mut_sys(&mut self) -> Option<&mut super::cards::system_monitor::SystemMonitorCard> {
        None
    }
    fn as_any_mut_vol(&mut self) -> Option<&mut super::cards::volume::VolumeCard> {
        None
    }
    fn as_any_vol(&self) -> Option<&super::cards::volume::VolumeCard> {
        None
    }
    fn as_any_mut_brightness(&mut self) -> Option<&mut super::cards::brightness::BrightnessCard> {
        None
    }
    fn as_any_mut_battery(&mut self) -> Option<&mut super::cards::battery::BatteryCard> {
        None
    }
    fn as_any_mut_power_profile(&mut self) -> Option<&mut super::cards::power_profile::PowerProfileCard> {
        None
    }
    fn as_any_mut_toggles(&mut self) -> Option<&mut super::cards::toggles::TogglesCard> {
        None
    }
    fn as_any_mut_output_switcher(&mut self) -> Option<&mut super::cards::output_switcher::OutputSwitcherCard> {
        None
    }
    fn as_any_mut_cpu(&mut self) -> Option<&mut super::cards::cpu::CpuCard> {
        None
    }
    fn as_any_mut_memory(&mut self) -> Option<&mut super::cards::memory::MemoryCard> {
        None
    }
    fn as_any_mut_disk(&mut self) -> Option<&mut super::cards::disk::DiskCard> {
        None
    }
    fn as_any_mut_temperature(&mut self) -> Option<&mut super::cards::temperature::TemperatureCard> {
        None
    }
    fn as_any_mut_gpu(&mut self) -> Option<&mut super::cards::gpu::GpuCard> {
        None
    }
    fn as_any_mut_network(&mut self) -> Option<&mut super::cards::network::NetworkStatsCard> {
        None
    }
    fn as_any_mut_weather(&mut self) -> Option<&mut super::cards::weather::WeatherCard> {
        None
    }
    fn as_any_mut_next_event(&mut self) -> Option<&mut super::cards::next_event::NextEventCard> {
        None
    }
    fn as_any_mut_notifications(&mut self) -> Option<&mut super::cards::notifications::NotificationCard> {
        None
    }
    fn as_any_mut_clipboard(&mut self) -> Option<&mut super::cards::clipboard::ClipboardCard> {
        None
    }
    fn as_any_mut_game_host(&mut self) -> Option<&mut crate::games::GameHostCard> {
        None
    }
    fn as_any_game_host(&self) -> Option<&crate::games::GameHostCard> {
        None
    }
}
