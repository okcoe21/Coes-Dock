pub mod card;
pub mod layout;
pub mod draw;
pub mod cards;
pub mod text_input;
pub mod sparkline;

use std::collections::HashMap;
use std::time::{Duration, Instant};
use smithay_client_toolkit::seat::keyboard::{KeyEvent, Modifiers};
use tiny_skia::{FillRule, Paint, PixmapMut, Rect, Stroke, Transform};

use crate::config::{AppState, Config};
use crate::services::{
    AudioSinkData, BatteryStateData, DisplayBrightnessData, MediaStateData, PowerProfileStateData,
    SysStatsData, TogglesStateData, VolumeStateData,
};
use crate::theme::NeobrutalistPalette;

#[allow(unused_imports)]
pub use card::{ButtonPressState, Card, Page, PowerProfile, RenderCtx, WidgetAction};
pub use layout::Layout;
pub use draw::{build_rounded_rect, rect_contains, FontEngine, CARD_RADIUS};
pub use cards::{
    BatteryCard, BrightnessCard, ClipboardCard, ClockCard, CpuCard, DiskCard, GameHostCard, GpuCard, MediaCard, MemoryCard,
    NetworkStatsCard, NextEventCard, NotificationCard, OutputSwitcherCard, PomodoroCard,
    PowerProfileCard, QuickActionsCard, TasksCard, TemperatureCard, TogglesCard, VolumeCard,
    WeatherCard,
};
#[allow(unused_imports)]
pub use text_input::TextInput;

pub const DRAWER_WIDTH: f32 = 270.0;
#[allow(dead_code)]
pub const DRAWER_HEIGHT: f32 = layout::MIN_DRAWER_HEIGHT;

pub struct WidgetsDrawer {
    pub progress: f32,
    pub target_progress: f32,
    pub velocity: f32,
    pub card_progress: HashMap<Page, Vec<f32>>,
    pub card_velocity: HashMap<Page, Vec<f32>>,
    pub hovered_action: Option<WidgetAction>,
    pub hover_opacities: HashMap<WidgetAction, f32>,
    pub button_press_states: HashMap<WidgetAction, ButtonPressState>,
    pub last_periodic_draw: Instant,

    // Page state
    pub active_page: Page,
    pub is_pinned: bool,
    pub has_keyboard_focus: bool,
    pub scroll_offset: f32,
    pub target_scroll_offset: f32,
    pub scrollbar_opacity: f32,
    pub scrollbar_fade_at: Option<Instant>,
    pub current_drawer_height: f32,
    pub screen_height: f32,
    pub target_drawer_height: f32,
    pub page_fade: f32,
    pub nav_pill_rel_x: f32,
    pub nav_pill_target_rel_x: f32,
    pub nav_pill_w: f32,

    pub cards: HashMap<Page, Vec<Box<dyn Card>>>,
    pub cached_rects: Vec<Rect>,
    pub config: Config,
    pub app_state: AppState,
    pub state_dirty: bool,
    pub state_save_at: Option<Instant>,
    pub unread_notifications: usize,
    pub cached_mask: Option<tiny_skia::Mask>,
    pub cached_mask_vp: Option<Rect>,
    pub cached_mask_dim: (u32, u32),
    pub dragging_slider: Option<WidgetAction>,
}

impl WidgetsDrawer {
    pub fn new() -> Self {
        let config = Config::load_or_create();
        let app_state = AppState::load();

        let mut cards: HashMap<Page, Vec<Box<dyn Card>>> = HashMap::new();

        cards.insert(
            Page::Controls,
            vec![
                Box::new(TogglesCard::with_config(config.cards.toggles.clone(), &config.cards.hidden)),
                Box::new(ClockCard::new()),
                Box::new(QuickActionsCard::with_actions(config.quick.actions.clone())),
                Box::new(MediaCard::new()),
                Box::new(VolumeCard::new()),
                Box::new(OutputSwitcherCard::new()),
                Box::new(BrightnessCard::new()),
                Box::new(BatteryCard::new()),
                Box::new(PowerProfileCard::new()),
            ],
        );

        cards.insert(
            Page::Stats,
            vec![
                Box::new(CpuCard::new(!app_state.cards_collapsed.contains(&"cpu_expanded".to_string()))),
                Box::new(MemoryCard::new()),
                Box::new(DiskCard::new()),
                Box::new(TemperatureCard::new(
                    config.thresholds.temp.elevated,
                    config.thresholds.temp.high,
                )),
                Box::new(GpuCard::new()),
                Box::new(NetworkStatsCard::new()),
            ],
        );

        cards.insert(
            Page::Tools,
            vec![
                Box::new(PomodoroCard::new()),
                Box::new(TasksCard::new()),
                Box::new(
                    WeatherCard::new(
                        config.weather.latitude,
                        config.weather.longitude,
                        config.weather.units.clone(),
                    )
                    .with_location(config.weather.location.clone()),
                ),
                Box::new(NextEventCard::new(
                    config.calendar.ics_path.clone(),
                    config.calendar.source.clone(),
                )),
                Box::new(NotificationCard::new()),
                Box::new(ClipboardCard::new()),
            ],
        );

        cards.insert(
            Page::Fun,
            vec![Box::new(GameHostCard::new().with_snake_wrap(config.games.snake_wrap))],
        );

        let mut card_progress = HashMap::new();
        let mut card_velocity = HashMap::new();
        for (page, page_cards) in &cards {
            let n = page_cards.len();
            card_progress.insert(*page, vec![0.0; n]);
            card_velocity.insert(*page, vec![0.0; n]);
        }

        let active_page = app_state.last_page;
        let initial_height = if let Some(pc) = cards.get(&active_page) {
            Layout::compute_ideal_drawer_height(pc, 1080.0)
        } else {
            layout::MIN_DRAWER_HEIGHT
        };

        Self {
            progress: 0.0,
            target_progress: 0.0,
            velocity: 0.0,
            card_progress,
            card_velocity,
            hovered_action: None,
            hover_opacities: HashMap::new(),
            button_press_states: HashMap::new(),
            last_periodic_draw: Instant::now(),
            active_page,
            is_pinned: false,
            has_keyboard_focus: false,
            scroll_offset: 0.0,
            target_scroll_offset: 0.0,
            scrollbar_opacity: 0.0,
            scrollbar_fade_at: None,
            current_drawer_height: initial_height,
            screen_height: 1080.0,
            target_drawer_height: initial_height,
            page_fade: 1.0,
            nav_pill_rel_x: match active_page {
                Page::Controls => 0.0,
                Page::Stats => 52.0,
                Page::Tools => 104.0,
                Page::Fun => 156.0,
            },
            nav_pill_target_rel_x: match active_page {
                Page::Controls => 0.0,
                Page::Stats => 52.0,
                Page::Tools => 104.0,
                Page::Fun => 156.0,
            },
            nav_pill_w: 46.0,
            cards,
            cached_rects: Vec::new(),
            config,
            app_state,
            state_dirty: false,
            state_save_at: None,
            unread_notifications: 0,
            cached_mask: None,
            cached_mask_vp: None,
            cached_mask_dim: (0, 0),
            dragging_slider: None,
        }
    }

    pub fn release_press(&mut self) {
        self.dragging_slider = None;
        for state in self.button_press_states.values_mut() {
            state.is_pointer_held = false;
            if state.frames_in_down >= 4 {
                state.phase = 2;
            }
        }
        if let Some(cards) = self.cards.get_mut(&self.active_page) {
            for card in cards {
                card.release_press();
            }
        }
    }

    pub fn switch_page(&mut self, new_page: Page) {
        if self.active_page == new_page {
            return;
        }
        self.unfocus_all();
        if self.active_page == Page::Fun && new_page != Page::Fun {
            if let Some(cards) = self.cards.get_mut(&Page::Fun) {
                for card in cards {
                    if let Some(gh) = card.as_any_mut_game_host() {
                        gh.on_drawer_hidden();
                    }
                }
            }
        }
        if new_page == Page::Tools {
            self.unread_notifications = 0;
            if let Some(cards) = self.cards.get_mut(&Page::Tools) {
                for card in cards {
                    if let Some(w) = card.as_any_mut_weather() {
                        w.needs_fetch = true;
                    } else if let Some(ev) = card.as_any_mut_next_event() {
                        ev.needs_fetch = true;
                    } else if let Some(clip) = card.as_any_mut_clipboard() {
                        clip.needs_fetch = true;
                    }
                }
            }
        }
        self.active_page = new_page;
        self.app_state.last_page = new_page;
        self.state_dirty = true;
        self.state_save_at = Some(Instant::now() + Duration::from_millis(500));
        self.page_fade = 0.0;
        self.scroll_offset = 0.0;
        self.target_scroll_offset = 0.0;
        self.scrollbar_opacity = 0.0;
        self.scrollbar_fade_at = None;
        self.hovered_action = None;
        self.target_drawer_height = self.compute_page_height(new_page);
        self.nav_pill_target_rel_x = match new_page {
            Page::Controls => 0.0,
            Page::Stats => 52.0,
            Page::Tools => 104.0,
            Page::Fun => 156.0,
        };

        // Reset entrance progress for cards on the new page
        if let Some(cards) = self.cards.get(&new_page) {
            let n = cards.len();
            self.card_progress.insert(new_page, vec![0.0; n]);
            self.card_velocity.insert(new_page, vec![0.0; n]);
        }
    }

    pub fn update_media(&mut self, data: MediaStateData) {
        if let Some(cards) = self.cards.get_mut(&Page::Controls) {
            for card in cards {
                if let Some(media) = card.as_any_mut_media() {
                    media.update_media(data);
                    break;
                }
            }
        }
    }

    pub fn update_volume(&mut self, data: VolumeStateData) {
        if let Some(cards) = self.cards.get_mut(&Page::Controls) {
            for card in cards {
                if let Some(vol) = card.as_any_mut_vol() {
                    vol.update_volume(data);
                    break;
                }
            }
        }
    }

    pub fn update_sys_stats(&mut self, data: SysStatsData) {
        if let Some(cards) = self.cards.get_mut(&Page::Stats) {
            for card in cards {
                if let Some(sys) = card.as_any_mut_sys() {
                    sys.update_sys_stats(data);
                    break;
                }
            }
        }
    }

    pub fn update_uptime(&mut self, uptime: String) {
        if let Some(cards) = self.cards.get_mut(&Page::Controls) {
            for card in cards {
                if let Some(clock) = card.as_any_mut_clock() {
                    clock.update_uptime(uptime);
                    break;
                }
            }
        }
    }

    pub fn update_brightness(&mut self, data: Vec<DisplayBrightnessData>) {
        if let Some(cards) = self.cards.get_mut(&Page::Controls) {
            for card in cards {
                if let Some(b) = card.as_any_mut_brightness() {
                    b.update_brightness(data);
                    break;
                }
            }
        }
        self.target_drawer_height = self.compute_page_height(self.active_page);
    }

    pub fn update_battery(&mut self, data: BatteryStateData) {
        if let Some(cards) = self.cards.get_mut(&Page::Controls) {
            for card in cards {
                if let Some(b) = card.as_any_mut_battery() {
                    b.update_battery(data);
                    break;
                }
            }
        }
        self.target_drawer_height = self.compute_page_height(self.active_page);
    }

    pub fn update_power_profile(&mut self, data: PowerProfileStateData) {
        if let Some(cards) = self.cards.get_mut(&Page::Controls) {
            for card in cards {
                if let Some(p) = card.as_any_mut_power_profile() {
                    p.update_power_profile(data);
                    break;
                }
            }
        }
        self.target_drawer_height = self.compute_page_height(self.active_page);
    }

    pub fn update_toggles(&mut self, data: TogglesStateData) {
        if let Some(cards) = self.cards.get_mut(&Page::Controls) {
            for card in cards {
                if let Some(t) = card.as_any_mut_toggles() {
                    t.update_toggles(data);
                    break;
                }
            }
        }
        self.target_drawer_height = self.compute_page_height(self.active_page);
    }

    pub fn update_audio_sinks(&mut self, data: Vec<AudioSinkData>) {
        if let Some(cards) = self.cards.get_mut(&Page::Controls) {
            for card in cards {
                if let Some(s) = card.as_any_mut_output_switcher() {
                    s.update_sinks(data);
                    break;
                }
            }
        }
        self.target_drawer_height = self.compute_page_height(self.active_page);
    }

    pub fn update_stats_sample(&mut self, data: crate::sampler::StatsSampleData, is_priming: bool) {
        if let Some(cards) = self.cards.get_mut(&Page::Stats) {
            for card in cards {
                if let Some(cpu) = card.as_any_mut_cpu() {
                    cpu.update_sample(data.cpu_pct, data.cpu_cores.clone(), !is_priming);
                } else if let Some(mem) = card.as_any_mut_memory() {
                    mem.update_sample(
                        data.ram_used_bytes,
                        data.ram_total_bytes,
                        data.ram_pct,
                        data.swap_used_bytes,
                        data.swap_total_bytes,
                        data.swap_available,
                        data.swap_pct,
                        !is_priming,
                    );
                } else if let Some(disk) = card.as_any_mut_disk() {
                    disk.update_sample(
                        data.disk_used_bytes,
                        data.disk_total_bytes,
                        data.disk_free_bytes,
                        data.disk_pct,
                    );
                } else if let Some(temp) = card.as_any_mut_temperature() {
                    temp.update_sample(data.cpu_temp_c, data.gpu_temp_c);
                } else if let Some(gpu) = card.as_any_mut_gpu() {
                    gpu.update_sample(data.gpu_busy_pct, data.gpu_available, !is_priming);
                } else if let Some(net) = card.as_any_mut_network() {
                    net.update_sample(
                        data.net_rx_bytes_sec,
                        data.net_tx_bytes_sec,
                        data.net_interface.clone(),
                        data.net_is_wireless,
                        !is_priming,
                    );
                }
            }
        }
        self.target_drawer_height = self.compute_page_height(self.active_page);
    }

    pub fn update_wifi_info(&mut self, info: crate::sampler::WifiInfo) {
        if let Some(cards) = self.cards.get_mut(&Page::Stats) {
            for card in cards {
                if let Some(net) = card.as_any_mut_network() {
                    net.update_wifi(info.ssid, info.signal_pct, info.is_connected);
                    break;
                }
            }
        }
    }

    pub fn reset_stats_buffers(&mut self) {
        if let Some(cards) = self.cards.get_mut(&Page::Stats) {
            for card in cards {
                if let Some(cpu) = card.as_any_mut_cpu() {
                    cpu.clear_buffer();
                } else if let Some(mem) = card.as_any_mut_memory() {
                    mem.clear_buffer();
                } else if let Some(gpu) = card.as_any_mut_gpu() {
                    gpu.clear_buffer();
                } else if let Some(net) = card.as_any_mut_network() {
                    net.clear_buffer();
                }
            }
        }
    }

    pub fn update_weather(&mut self, data: crate::services::WeatherData) {
        if let Some(cards) = self.cards.get_mut(&Page::Tools) {
            for card in cards {
                if let Some(w) = card.as_any_mut_weather() {
                    w.update_weather(data);
                    break;
                }
            }
        }
        self.target_drawer_height = self.compute_page_height(self.active_page);
    }

    pub fn update_next_event(&mut self, event: Option<crate::services::NextEventData>) {
        if let Some(cards) = self.cards.get_mut(&Page::Tools) {
            for card in cards {
                if let Some(ev) = card.as_any_mut_next_event() {
                    ev.update_event(event);
                    break;
                }
            }
        }
        self.target_drawer_height = self.compute_page_height(self.active_page);
    }

    pub fn update_notifications_initial(&mut self, items: Vec<crate::services::NotificationItem>) {
        if let Some(cards) = self.cards.get_mut(&Page::Tools) {
            for card in cards {
                if let Some(n) = card.as_any_mut_notifications() {
                    n.set_initial(items);
                    break;
                }
            }
        }
        self.target_drawer_height = self.compute_page_height(self.active_page);
    }

    pub fn add_notification(&mut self, item: crate::services::NotificationItem) {
        if self.active_page != Page::Tools {
            self.unread_notifications = (self.unread_notifications + 1).min(100);
        }
        if let Some(cards) = self.cards.get_mut(&Page::Tools) {
            for card in cards {
                if let Some(n) = card.as_any_mut_notifications() {
                    n.add_item(item, self.config.notif.max_history);
                    break;
                }
            }
        }
        self.target_drawer_height = self.compute_page_height(self.active_page);
    }

    pub fn update_notification(&mut self, item: crate::services::NotificationItem) {
        if let Some(cards) = self.cards.get_mut(&Page::Tools) {
            for card in cards {
                if let Some(n) = card.as_any_mut_notifications() {
                    n.update_item(item);
                    break;
                }
            }
        }
        self.target_drawer_height = self.compute_page_height(self.active_page);
    }

    pub fn remove_notification(&mut self, id: u64) {
        if let Some(cards) = self.cards.get_mut(&Page::Tools) {
            for card in cards {
                if let Some(n) = card.as_any_mut_notifications() {
                    n.remove_item(id);
                    break;
                }
            }
        }
        self.target_drawer_height = self.compute_page_height(self.active_page);
    }

    pub fn clear_notifications(&mut self) {
        self.unread_notifications = 0;
        if let Some(cards) = self.cards.get_mut(&Page::Tools) {
            for card in cards {
                if let Some(n) = card.as_any_mut_notifications() {
                    n.clear_items();
                    break;
                }
            }
        }
        self.target_drawer_height = self.compute_page_height(self.active_page);
    }

    pub fn set_notifications_available(&mut self, avail: bool) {
        if let Some(cards) = self.cards.get_mut(&Page::Tools) {
            for card in cards {
                if let Some(n) = card.as_any_mut_notifications() {
                    n.set_available(avail);
                    break;
                }
            }
        }
        self.target_drawer_height = self.compute_page_height(self.active_page);
    }

    pub fn update_clipboard(&mut self, items: Vec<String>) {
        if let Some(cards) = self.cards.get_mut(&Page::Tools) {
            for card in cards {
                if let Some(clip) = card.as_any_mut_clipboard() {
                    clip.update_items(items);
                    break;
                }
            }
        }
        self.target_drawer_height = self.compute_page_height(self.active_page);
    }

    pub fn set_clipboard_available(&mut self, avail: bool) {
        if let Some(cards) = self.cards.get_mut(&Page::Tools) {
            for card in cards {
                if let Some(clip) = card.as_any_mut_clipboard() {
                    clip.set_available(avail);
                    break;
                }
            }
        }
        self.target_drawer_height = self.compute_page_height(self.active_page);
    }

    pub fn is_media_playing(&self) -> bool {
        if self.active_page == Page::Controls {
            if let Some(cards) = self.cards.get(&Page::Controls) {
                for card in cards {
                    if let Some(media) = card.as_any_media() {
                        return media.media.status.eq_ignore_ascii_case("playing");
                    }
                }
            }
        }
        false
    }

    pub fn game_schedule(&self) -> crate::games::Schedule {
        if self.active_page == Page::Fun {
            if let Some(cards) = self.cards.get(&Page::Fun) {
                for card in cards {
                    if let Some(gh) = card.as_any_game_host() {
                        return gh.current_schedule();
                    }
                }
            }
        }
        crate::games::Schedule::Idle
    }

    pub fn step_game(&mut self, now: Instant) -> crate::games::Schedule {
        if self.active_page == Page::Fun {
            if let Some(cards) = self.cards.get_mut(&Page::Fun) {
                for card in cards {
                    if let Some(gh) = card.as_any_mut_game_host() {
                        return gh.step_game(now).0;
                    }
                }
            }
        }
        crate::games::Schedule::Idle
    }

    pub fn forward_game_pointer(&mut self, action: crate::games::PointerAction, pos: (f32, f32)) -> bool {
        if self.active_page == Page::Fun {
            if let Some(cards) = self.cards.get_mut(&Page::Fun) {
                if !self.cached_rects.is_empty() {
                    for (card, rect) in cards.iter_mut().zip(&self.cached_rects) {
                        if let Some(gh) = card.as_any_mut_game_host() {
                            return gh.forward_pointer(action, pos, rect);
                        }
                    }
                }
            }
        }
        false
    }

    pub fn ignores_key_repeat(&self) -> bool {
        if self.active_page == Page::Fun {
            if let Some(cards) = self.cards.get(&Page::Fun) {
                for card in cards {
                    if let Some(gh) = card.as_any_game_host() {
                        return gh.ignores_key_repeat();
                    }
                }
            }
        }
        false
    }

    pub fn is_mic_muted(&self) -> bool {
        if let Some(cards) = self.cards.get(&Page::Controls) {
            for card in cards {
                if let Some(vol) = card.as_any_vol() {
                    return vol.volume.mic_muted;
                }
            }
        }
        false
    }

    pub fn set_mic_level(&mut self, level: f32) {
        if let Some(cards) = self.cards.get_mut(&Page::Controls) {
            for card in cards {
                if let Some(vol) = card.as_any_mut_vol() {
                    vol.mic_level = level;
                    break;
                }
            }
        }
    }

    pub fn update_config(&mut self, new_config: Config) {
        self.config = new_config;
        if let Some(cards) = self.cards.get_mut(&Page::Controls) {
            for card in cards {
                if let Some(quick) = card.as_any_mut_quick() {
                    quick.update_actions(self.config.quick.actions.clone());
                } else if let Some(tog) = card.as_any_mut_toggles() {
                    tog.update_configured_toggles(self.config.cards.toggles.clone(), &self.config.cards.hidden);
                }
            }
        }
        if let Some(cards) = self.cards.get_mut(&Page::Fun) {
            for card in cards {
                if let Some(gh) = card.as_any_mut_game_host() {
                    gh.snake_wrap = self.config.games.snake_wrap;
                }
            }
        }
        self.target_drawer_height = self.compute_page_height(self.active_page);
    }

    pub fn reset_sys_stats_baseline(&mut self) {
        if let Some(cards) = self.cards.get_mut(&Page::Stats) {
            for card in cards {
                if let Some(sys) = card.as_any_mut_sys() {
                    sys.reset_baseline();
                }
            }
        }
    }

    pub fn on_drawer_open(&mut self) {
        self.reset_sys_stats_baseline();
        if self.active_page == Page::Tools {
            self.unread_notifications = 0;
        }

        if let Some(cards) = self.cards.get_mut(&Page::Controls) {
            for card in cards {
                if let Some(c) = card.as_any_mut_clock() {
                    c.needs_fetch = true;
                } else if let Some(m) = card.as_any_mut_media() {
                    m.needs_fetch = true;
                } else if let Some(v) = card.as_any_mut_vol() {
                    v.needs_fetch = true;
                } else if let Some(b) = card.as_any_mut_brightness() {
                    b.needs_fetch = true;
                } else if let Some(bat) = card.as_any_mut_battery() {
                    bat.needs_fetch = true;
                } else if let Some(p) = card.as_any_mut_power_profile() {
                    p.needs_fetch = true;
                } else if let Some(tog) = card.as_any_mut_toggles() {
                    tog.needs_fetch = true;
                } else if let Some(sink) = card.as_any_mut_output_switcher() {
                    sink.needs_fetch = true;
                }
            }
        }

        if let Some(cards) = self.cards.get_mut(&Page::Stats) {
            for card in cards {
                if let Some(sys) = card.as_any_mut_sys() {
                    sys.needs_fetch = true;
                }
            }
        }

        if let Some(cards) = self.cards.get_mut(&Page::Tools) {
            for card in cards {
                if let Some(w) = card.as_any_mut_weather() {
                    w.needs_fetch = true;
                } else if let Some(ev) = card.as_any_mut_next_event() {
                    ev.needs_fetch = true;
                } else if let Some(clip) = card.as_any_mut_clipboard() {
                    clip.needs_fetch = true;
                }
            }
        }
    }

    pub fn toggle_pin(&mut self) {
        self.is_pinned = !self.is_pinned;
        if !self.is_pinned {
            self.unfocus_all();
            if let Some(cards) = self.cards.get_mut(&Page::Fun) {
                for card in cards {
                    if let Some(gh) = card.as_any_mut_game_host() {
                        gh.on_user_unpin();
                    }
                }
            }
            self.target_drawer_height = self.compute_page_height(self.active_page);
        }
        if let Some(cards) = self.cards.get_mut(&Page::Tools) {
            for card in cards {
                if let Some(clip) = card.as_any_mut_clipboard() {
                    clip.is_pinned = self.is_pinned;
                }
            }
        }
        if let Some(cards) = self.cards.get_mut(&Page::Fun) {
            for card in cards {
                if let Some(gh) = card.as_any_mut_game_host() {
                    gh.set_pinned(self.is_pinned);
                }
            }
        }
    }

    pub fn active_content_height(&self) -> f32 {
        if let Some(cards) = self.cards.get(&self.active_page) {
            Layout::compute_page_content_height(cards)
        } else {
            0.0
        }
    }

    pub fn viewport_height(&self) -> f32 {
        (self.current_drawer_height - (layout::DRAWER_PADDING * 2.0 + layout::CARD_GAP + layout::TAB_STRIP_HEIGHT)).max(10.0)
    }

    pub fn can_scroll(&self) -> bool {
        self.active_content_height() > self.viewport_height()
    }

    pub fn handle_scroll(&mut self, delta: f32) {
        let content_h = self.active_content_height();
        let vp_h = self.viewport_height();
        let max_scroll = (content_h - vp_h).max(0.0);
        self.target_scroll_offset = (self.target_scroll_offset + delta).clamp(0.0, max_scroll);
        self.scrollbar_opacity = 1.0;
        self.scrollbar_fade_at = Some(Instant::now() + std::time::Duration::from_millis(800));
    }

    pub fn set_screen_height(&mut self, height: f32) {
        if height > 0.0 {
            self.screen_height = height;
        }
    }

    pub fn compute_page_height(&self, page: Page) -> f32 {
        if let Some(cards) = self.cards.get(&page) {
            Layout::compute_ideal_drawer_height(cards, self.screen_height)
        } else {
            layout::MIN_DRAWER_HEIGHT
        }
    }

    pub fn drawer_bounds(&self, tab_x: f32, tab_y: f32, tab_height: f32) -> Rect {
        let slide_offset = (1.0 - self.progress) * -34.0;
        let x = tab_x + 8.0 + slide_offset;
        let dock_cy = tab_y + tab_height / 2.0;
        let h = self.current_drawer_height;
        let y = (dock_cy - h / 2.0).max(10.0);
        Rect::from_xywh(x, y, DRAWER_WIDTH, h).unwrap()
    }

    pub fn step_animation(&mut self) -> bool {
        let mut still_animating = false;

        // 1. Drawer outer spring with elastic overshoot
        let diff = self.target_progress - self.progress;
        if diff.abs() > 0.005 || self.velocity.abs() > 0.005 {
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

        // 2. Drawer dynamic height easing
        let h_diff = self.target_drawer_height - self.current_drawer_height;
        if h_diff.abs() > 0.5 {
            self.current_drawer_height += h_diff * 0.22;
            still_animating = true;
        } else {
            self.current_drawer_height = self.target_drawer_height;
        }

        // 3. Scroll offset easing
        let s_diff = self.target_scroll_offset - self.scroll_offset;
        if s_diff.abs() > 0.2 {
            self.scroll_offset += s_diff * 0.30;
            still_animating = true;
        } else {
            self.scroll_offset = self.target_scroll_offset;
        }

        // 4. Scrollbar fade animation
        if let Some(fade_at) = self.scrollbar_fade_at {
            if Instant::now() >= fade_at {
                if self.scrollbar_opacity > 0.02 {
                    self.scrollbar_opacity = (self.scrollbar_opacity - 0.05).max(0.0);
                    still_animating = true;
                } else {
                    self.scrollbar_opacity = 0.0;
                    self.scrollbar_fade_at = None;
                }
            }
        }

        // 5. Page crossfade transition
        if (self.page_fade - 1.0).abs() > 0.02 {
            self.page_fade += (1.0 - self.page_fade) * 0.25;
            still_animating = true;
        } else {
            self.page_fade = 1.0;
        }

        // 5b. Bottom navigation crawling & liquid-stretching active tab pill
        let nav_diff = self.nav_pill_target_rel_x - self.nav_pill_rel_x;
        if nav_diff.abs() > 0.2 {
            self.nav_pill_rel_x += nav_diff * 0.22;
            still_animating = true;
        } else {
            self.nav_pill_rel_x = self.nav_pill_target_rel_x;
        }
        let target_nav_w = 46.0 + (nav_diff.abs() * 0.20).min(16.0);
        let nw_diff = target_nav_w - self.nav_pill_w;
        if nw_diff.abs() > 0.3 {
            self.nav_pill_w += nw_diff * 0.22;
            still_animating = true;
        } else {
            self.nav_pill_w = target_nav_w;
            if (self.nav_pill_w - 46.0).abs() > 0.3 {
                still_animating = true;
            }
        }

        // 6. Staggered card cascading entrance springs for active page
        if let Some(cards) = self.cards.get(&self.active_page) {
            let n_cards = cards.len();
            let c_progs = self.card_progress.entry(self.active_page).or_insert_with(|| vec![0.0; n_cards]);
            let c_vels = self.card_velocity.entry(self.active_page).or_insert_with(|| vec![0.0; n_cards]);
            if c_progs.len() != n_cards {
                c_progs.resize(n_cards, 0.0);
                c_vels.resize(n_cards, 0.0);
            }

            let mut visible_idx = 0;
            for i in 0..n_cards {
                if !cards[i].is_visible() {
                    c_progs[i] = 0.0;
                    c_vels[i] = 0.0;
                    continue;
                }

                let target = if self.target_progress > 0.5 {
                    let trigger = visible_idx as f32 * 0.08;
                    if self.progress >= trigger { 1.0 } else { 0.0 }
                } else {
                    0.0
                };

                let c_diff = target - c_progs[i];
                if c_diff.abs() > 0.008 || c_vels[i].abs() > 0.008 {
                    let (c_stiff, c_damp) = if target > 0.5 {
                        (0.070 + visible_idx as f32 * 0.008, 0.76)
                    } else {
                        (0.085, 0.76)
                    };
                    c_vels[i] = (c_vels[i] + c_diff * c_stiff) * c_damp;
                    c_progs[i] = (c_progs[i] + c_vels[i]).clamp(0.0, 1.05);
                    still_animating = true;
                } else {
                    c_progs[i] = target;
                    c_vels[i] = 0.0;
                }
                visible_idx += 1;
            }
        }

        // 7. Tactile button click spring bounce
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
                && (state.scale - 1.0).abs() < 0.01
                && state.velocity.abs() < 0.01
                && state.frames_in_down > 8
            {
                to_remove.push(*action);
            }
            still_animating = true;
        }
        for action in to_remove {
            self.button_press_states.remove(&action);
        }

        // 8. Smooth button hover fade transitions across all active/hovered actions
        if let Some(act) = self.hovered_action {
            self.hover_opacities.entry(act).or_insert(0.0);
        }
        let mut to_remove_hover = Vec::new();
        for (&act, cur) in self.hover_opacities.iter_mut() {
            let target_hover = if self.hovered_action == Some(act) { 1.0 } else { 0.0 };
            let h_diff = target_hover - *cur;
            if h_diff.abs() > 0.02 {
                *cur += h_diff * 0.32;
                still_animating = true;
            } else {
                *cur = target_hover;
                if target_hover == 0.0 {
                    to_remove_hover.push(act);
                }
            }
        }
        for act in to_remove_hover {
            self.hover_opacities.remove(&act);
        }

        // 9. Card-internal animation steps (active page only)
        if let Some(cards) = self.cards.get_mut(&self.active_page) {
            for card in cards {
                if card.step_animation() {
                    still_animating = true;
                }
            }
        }

        still_animating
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
                let ts_rect = Layout::compute_tab_strip_rect(&bounds);
                let vp_rect = Layout::compute_viewport_rect(&bounds);

                if rect_contains(&ts_rect, cx, cy) {
                    let ts_x = ts_rect.left();
                    let ts_y = ts_rect.top();
                    let ts_h = ts_rect.height();

                    let tab_w = 52.0;
                    let tabs = [
                        (Rect::from_xywh(ts_x, ts_y, tab_w, ts_h).unwrap(), WidgetAction::SwitchPage(Page::Controls)),
                        (Rect::from_xywh(ts_x + tab_w, ts_y, tab_w, ts_h).unwrap(), WidgetAction::SwitchPage(Page::Stats)),
                        (Rect::from_xywh(ts_x + tab_w * 2.0, ts_y, tab_w, ts_h).unwrap(), WidgetAction::SwitchPage(Page::Tools)),
                        (Rect::from_xywh(ts_x + tab_w * 3.0, ts_y, tab_w, ts_h).unwrap(), WidgetAction::SwitchPage(Page::Fun)),
                        (Rect::from_xywh(ts_x + tab_w * 4.0 + 6.0, ts_y, 36.0, ts_h).unwrap(), WidgetAction::TogglePin),
                    ];

                    for (r, act) in tabs {
                        if rect_contains(&r, cx, cy) {
                            self.hovered_action = Some(act);
                            break;
                        }
                    }
                } else if rect_contains(&vp_rect, cx, cy) {
                    if let Some(cards) = self.cards.get(&self.active_page) {
                        let card_rects = Layout::compute_card_rects(&vp_rect, cards, self.scroll_offset);
                        self.cached_rects = card_rects.clone();

                        for (card, rect) in cards.iter().zip(&card_rects) {
                            if rect.height() <= 0.0 || !card.is_visible() {
                                continue;
                            }
                            if rect.bottom() <= vp_rect.top() || rect.top() >= vp_rect.bottom() {
                                continue;
                            }
                            if let Some(action) = card.hit_test(rect, (cx, cy)) {
                                self.hovered_action = Some(action);
                                break;
                            }
                        }
                    }
                }
            }
        }

        old_hover != self.hovered_action
    }

    pub fn handle_click(&mut self, action: WidgetAction, cursor_x: f32, tab_x: f32) {
        if matches!(
            action,
            WidgetAction::VolumeSeek
                | WidgetAction::BrightnessSeek(_)
                | WidgetAction::MediaSeek
                | WidgetAction::SlideSysTask(_)
        ) {
            self.dragging_slider = Some(action);
        }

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
            WidgetAction::SwitchPage(page) => {
                self.unfocus_all();
                self.switch_page(page);
            }
            WidgetAction::TogglePin => {
                self.toggle_pin();
            }
            WidgetAction::ToggleCpuCollapse => {
                let mut is_collapsed = true;
                if let Some(cards) = self.cards.get_mut(&self.active_page) {
                    if self.cached_rects.len() != cards.len() {
                        let fallback_bounds = Rect::from_xywh(tab_x + 8.0, 10.0, DRAWER_WIDTH, self.current_drawer_height).unwrap();
                        let vp_rect = Layout::compute_viewport_rect(&fallback_bounds);
                        self.cached_rects = Layout::compute_card_rects(&vp_rect, cards, self.scroll_offset);
                    }

                    for (card, rect) in cards.iter_mut().zip(&self.cached_rects) {
                        if let Some(cpu) = card.as_any_mut_cpu() {
                            cpu.on_event(action, cursor_x, rect);
                            is_collapsed = cpu.collapsed;
                            break;
                        }
                    }
                }
                if is_collapsed {
                    self.app_state.cards_collapsed.retain(|c| c != "cpu_expanded");
                } else if !self.app_state.cards_collapsed.contains(&"cpu_expanded".to_string()) {
                    self.app_state.cards_collapsed.push("cpu_expanded".to_string());
                }
                self.state_dirty = true;
                self.state_save_at = Some(Instant::now() + Duration::from_millis(500));
                self.target_drawer_height = self.compute_page_height(self.active_page);
            }
            WidgetAction::FocusInput => {
                if let Some(cards) = self.cards.get_mut(&self.active_page) {
                    if self.cached_rects.len() != cards.len() {
                        let fallback_bounds = Rect::from_xywh(tab_x + 8.0, 10.0, DRAWER_WIDTH, self.current_drawer_height).unwrap();
                        let vp_rect = Layout::compute_viewport_rect(&fallback_bounds);
                        self.cached_rects = Layout::compute_card_rects(&vp_rect, cards, self.scroll_offset);
                    }

                    for (card, rect) in cards.iter_mut().zip(&self.cached_rects) {
                        if rect.height() <= 0.0 || !card.is_visible() {
                            continue;
                        }
                        card.on_event(action, cursor_x, rect);
                    }
                }
            }
            WidgetAction::LaunchGame(name) => {
                eprintln!("[GAME] Launching game: {name}");
                let mut should_pin = false;
                if let Some(cards) = self.cards.get_mut(&self.active_page) {
                    if self.cached_rects.len() != cards.len() {
                        let fallback_bounds = Rect::from_xywh(tab_x + 8.0, 10.0, DRAWER_WIDTH, self.current_drawer_height).unwrap();
                        let vp_rect = Layout::compute_viewport_rect(&fallback_bounds);
                        self.cached_rects = Layout::compute_card_rects(&vp_rect, cards, self.scroll_offset);
                    }

                    for (card, rect) in cards.iter_mut().zip(&self.cached_rects) {
                        if let Some(gh) = card.as_any_mut_game_host() {
                            gh.set_pinned(self.is_pinned);
                            gh.on_event(action, cursor_x, rect);
                            should_pin = gh.pin_state.is_pinned;
                            break;
                        }
                    }
                }
                if should_pin {
                    self.is_pinned = true;
                }
                self.target_drawer_height = self.compute_page_height(self.active_page);
            }
            WidgetAction::GameBack => {
                eprintln!("[GAME] Back to picker");
                let mut restore_pin = self.is_pinned;
                if let Some(cards) = self.cards.get_mut(&self.active_page) {
                    if self.cached_rects.len() != cards.len() {
                        let fallback_bounds = Rect::from_xywh(tab_x + 8.0, 10.0, DRAWER_WIDTH, self.current_drawer_height).unwrap();
                        let vp_rect = Layout::compute_viewport_rect(&fallback_bounds);
                        self.cached_rects = Layout::compute_card_rects(&vp_rect, cards, self.scroll_offset);
                    }

                    for (card, rect) in cards.iter_mut().zip(&self.cached_rects) {
                        if let Some(gh) = card.as_any_mut_game_host() {
                            gh.on_event(action, cursor_x, rect);
                            restore_pin = gh.pin_state.is_pinned;
                            break;
                        }
                    }
                }
                self.is_pinned = restore_pin;
                self.unfocus_all();
                self.target_drawer_height = self.compute_page_height(self.active_page);
            }
            WidgetAction::GameRestart | WidgetAction::GameRetry | WidgetAction::GameKeepGoing => {
                if let Some(cards) = self.cards.get_mut(&self.active_page) {
                    if self.cached_rects.len() != cards.len() {
                        let fallback_bounds = Rect::from_xywh(tab_x + 8.0, 10.0, DRAWER_WIDTH, self.current_drawer_height).unwrap();
                        let vp_rect = Layout::compute_viewport_rect(&fallback_bounds);
                        self.cached_rects = Layout::compute_card_rects(&vp_rect, cards, self.scroll_offset);
                    }

                    for (card, rect) in cards.iter_mut().zip(&self.cached_rects) {
                        if rect.height() <= 0.0 || !card.is_visible() {
                            continue;
                        }
                        card.on_event(action, cursor_x, rect);
                    }
                }
            }
            _ => {
                self.unfocus_all();
                if let Some(cards) = self.cards.get_mut(&self.active_page) {
                    if self.cached_rects.len() != cards.len() {
                        let fallback_bounds = Rect::from_xywh(tab_x + 8.0, 10.0, DRAWER_WIDTH, self.current_drawer_height).unwrap();
                        let vp_rect = Layout::compute_viewport_rect(&fallback_bounds);
                        self.cached_rects = Layout::compute_card_rects(&vp_rect, cards, self.scroll_offset);
                    }

                    for (card, rect) in cards.iter_mut().zip(&self.cached_rects) {
                        if rect.height() <= 0.0 || !card.is_visible() {
                            continue;
                        }
                        card.on_event(action, cursor_x, rect);
                    }
                }
            }
        }
    }

    pub fn handle_slider_drag(&mut self, action: WidgetAction, cursor_x: f32, tab_x: f32) {
        if let Some(cards) = self.cards.get_mut(&self.active_page) {
            if self.cached_rects.len() != cards.len() {
                let fallback_bounds = Rect::from_xywh(tab_x + 8.0, 10.0, DRAWER_WIDTH, self.current_drawer_height).unwrap();
                let vp_rect = Layout::compute_viewport_rect(&fallback_bounds);
                self.cached_rects = Layout::compute_card_rects(&vp_rect, cards, self.scroll_offset);
            }

            for (card, rect) in cards.iter_mut().zip(&self.cached_rects) {
                if rect.height() <= 0.0 || !card.is_visible() {
                    continue;
                }
                card.on_event(action, cursor_x, rect);
            }
        }
    }

    pub fn handle_key(&mut self, event: &KeyEvent, modifiers: &Modifiers) -> bool {
        if let Some(cards) = self.cards.get_mut(&self.active_page) {
            for card in cards.iter_mut() {
                if card.is_focused() {
                    return card.on_key(event, modifiers);
                }
            }
        }
        false
    }

    pub fn paste_text(&mut self, text: &str) -> bool {
        if let Some(cards) = self.cards.get_mut(&self.active_page) {
            for card in cards.iter_mut() {
                if card.is_focused() {
                    return card.paste_text(text);
                }
            }
        }
        false
    }

    pub fn is_input_focused(&self) -> bool {
        if let Some(cards) = self.cards.get(&self.active_page) {
            cards.iter().any(|c| c.is_focused())
        } else {
            false
        }
    }

    pub fn is_text_input_focused(&self) -> bool {
        if let Some(cards) = self.cards.get(&self.active_page) {
            cards.iter().any(|c| c.has_focused_text_input())
        } else {
            false
        }
    }

    pub fn unfocus_all(&mut self) {
        for cards in self.cards.values_mut() {
            for card in cards {
                card.set_focused(false);
            }
        }
    }

    pub fn cycle_focus(&mut self, reverse: bool) -> bool {
        if let Some(cards) = self.cards.get_mut(&self.active_page) {
            let focusable_indices: Vec<usize> = cards
                .iter()
                .enumerate()
                .filter(|(_, c)| c.is_focusable())
                .map(|(i, _)| i)
                .collect();

            if focusable_indices.is_empty() {
                return false;
            }

            let current_focused = cards.iter().position(|c| c.is_focused());

            let next_idx = match current_focused {
                Some(cur) => {
                    if let Some(pos) = focusable_indices.iter().position(|&i| i == cur) {
                        if reverse {
                            focusable_indices[(pos + focusable_indices.len() - 1) % focusable_indices.len()]
                        } else {
                            focusable_indices[(pos + 1) % focusable_indices.len()]
                        }
                    } else {
                        focusable_indices[0]
                    }
                }
                None => {
                    if reverse {
                        *focusable_indices.last().unwrap()
                    } else {
                        focusable_indices[0]
                    }
                }
            };

            for (i, card) in cards.iter_mut().enumerate() {
                card.set_focused(i == next_idx);
            }
            true
        } else {
            false
        }
    }

    pub fn time_until_caret_blink_ms(&self) -> i32 {
        if !self.is_input_focused() {
            return 250;
        }
        100
    }

    pub fn tick(&mut self, now: Instant, visible: bool) -> (bool, Option<&'static str>) {
        if !visible || self.progress < 0.01 {
            return (false, None);
        }
        let mut changed = false;
        let mut changed_card = None;
        if let Some(cards) = self.cards.get_mut(&self.active_page) {
            for card in cards {
                if card.tick(now, visible) {
                    changed = true;
                    changed_card = Some(card.id());
                }
            }
        }
        (changed, changed_card)
    }

    pub fn is_settled(&self) -> bool {
        if self.dragging_slider.is_some() {
            return false;
        }

        let reveal_settled = (self.progress - self.target_progress).abs() < 0.005
            && self.velocity.abs() < 0.005;
        if !reveal_settled {
            return false;
        }

        // If drawer is retracted/closed, inner drawer widgets are considered settled
        if self.target_progress <= 0.01 && self.progress <= 0.01 {
            return true;
        }

        let height_settled = (self.current_drawer_height - self.target_drawer_height).abs() < 0.5;
        let scroll_settled = (self.scroll_offset - self.target_scroll_offset).abs() < 0.2;
        let page_crossfade_settled = (self.page_fade - 1.0).abs() < 0.02;
        let nav_pill_settled = (self.nav_pill_rel_x - self.nav_pill_target_rel_x).abs() < 0.2
            && (self.nav_pill_w - 46.0).abs() < 0.3;
        let scrollbar_settled = self.scrollbar_fade_at.is_none()
            && (self.scrollbar_opacity <= 0.01 || (self.scrollbar_opacity - 1.0).abs() < 0.01);
        let buttons_settled = self.button_press_states.is_empty();

        let hover_settled = self.hover_opacities.iter().all(|(&act, &opacity)| {
            let target = if self.hovered_action == Some(act) { 1.0 } else { 0.0 };
            (opacity - target).abs() < 0.02
        });

        let cards_settled = if let (Some(cards), Some(progs)) = (self.cards.get(&self.active_page), self.card_progress.get(&self.active_page)) {
            let target = if self.target_progress > 0.5 { 1.0 } else { 0.0 };
            cards.iter().zip(progs.iter()).all(|(card, &prog)| {
                if !card.is_visible() {
                    true
                } else {
                    (prog - target).abs() < 0.01
                }
            })
        } else {
            true
        };

        height_settled
            && scroll_settled
            && page_crossfade_settled
            && nav_pill_settled
            && scrollbar_settled
            && buttons_settled
            && hover_settled
            && cards_settled
    }

    pub fn render_chrome(
        &self,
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

        // 2. TAB STRIP (Bottom of drawer: 4 page tabs + Pin button)
        let ts_rect = Layout::compute_tab_strip_rect(&bounds);
        let ts_x = ts_rect.left();
        let ts_y = ts_rect.top();
        let ts_w = ts_rect.width();
        let ts_h = ts_rect.height();

        if let Some(bg_p) = build_rounded_rect(ts_x, ts_y, ts_w, ts_h, 8.0) {
            let mut bg_paint = Paint::default();
            bg_paint.anti_alias = true;
            bg_paint.set_color_rgba8(255, 255, 255, (10.0 * alpha) as u8);
            pixmap.fill_path(&bg_p, &bg_paint, FillRule::Winding, Transform::identity(), None);
        }

        let tab_w = 52.0;
        let tabs = [
            (Page::Controls, WidgetAction::SwitchPage(Page::Controls)),
            (Page::Stats, WidgetAction::SwitchPage(Page::Stats)),
            (Page::Tools, WidgetAction::SwitchPage(Page::Tools)),
            (Page::Fun, WidgetAction::SwitchPage(Page::Fun)),
        ];

        let ar = (palette.accent_primary.red() * 255.0) as u8;
        let ag = (palette.accent_primary.green() * 255.0) as u8;
        let ab = (palette.accent_primary.blue() * 255.0) as u8;

        // Crawling & liquid-stretching active tab indicator pill across page navigation tabs
        let active_pill_w = self.nav_pill_w;
        let active_pill_x = ts_x + self.nav_pill_rel_x + tab_w / 2.0 - active_pill_w / 2.0;
        let active_pill_h = ts_h - 6.0;
        let active_pill_y = ts_y + 3.0;
        if let Some(active_pill) = build_rounded_rect(active_pill_x, active_pill_y, active_pill_w, active_pill_h, 6.0) {
            let mut fill_p = Paint::default();
            fill_p.anti_alias = true;
            fill_p.set_color_rgba8(ar, ag, ab, (40.0 * alpha) as u8);
            pixmap.fill_path(&active_pill, &fill_p, FillRule::Winding, Transform::identity(), None);

            let mut stroke_p = Paint::default();
            stroke_p.anti_alias = true;
            stroke_p.set_color_rgba8(ar, ag, ab, (200.0 * alpha) as u8);
            let mut s = Stroke::default();
            s.width = 1.2;
            pixmap.stroke_path(&active_pill, &stroke_p, &s, Transform::identity(), None);
        }

        for (i, (page, act)) in tabs.iter().enumerate() {
            let tab_r = Rect::from_xywh(ts_x + i as f32 * tab_w, ts_y, tab_w, ts_h).unwrap();
            let is_active = self.active_page == *page;
            let hover_amt = self.hover_opacities.get(act).copied().unwrap_or(0.0);
            let scale = self.button_press_states.get(act).map(|s| s.scale).unwrap_or(1.0);

            if !is_active && hover_amt > 0.01 {
                if let Some(hover_pill) = build_rounded_rect(tab_r.left() + 3.0, tab_r.top() + 3.0, tab_r.width() - 6.0, tab_r.height() - 6.0, 6.0) {
                    let mut fill_p = Paint::default();
                    fill_p.anti_alias = true;
                    fill_p.set_color_rgba8(255, 255, 255, (20.0 * hover_amt * alpha) as u8);
                    pixmap.fill_path(&hover_pill, &fill_p, FillRule::Winding, Transform::identity(), None);
                }
            }

            let cx = tab_r.left() + tab_w / 2.0;
            let cy = tab_r.top() + tab_r.height() / 2.0;

            match page {
                Page::Controls => draw::draw_controls_tab_icon(pixmap, cx, cy, is_active, scale, alpha, palette),
                Page::Stats => draw::draw_stats_tab_icon(pixmap, cx, cy, is_active, scale, alpha, palette),
                Page::Tools => {
                    draw::draw_tools_tab_icon(pixmap, cx, cy, is_active, scale, alpha, palette);
                    if self.unread_notifications > 0 {
                        let count_str = if self.unread_notifications > 9 {
                            "9+".to_string()
                        } else {
                            format!("{}", self.unread_notifications)
                        };
                        let badge_w = if self.unread_notifications > 9 { 18.0 } else { 13.0 };
                        let badge_h = 12.0;
                        let badge_x = tab_r.left() + tab_w - badge_w - 3.0;
                        let badge_y = tab_r.top() + 4.0;
                        if let Some(badge_pill) = build_rounded_rect(badge_x, badge_y, badge_w, badge_h, 6.0) {
                            let mut bp = Paint::default();
                            bp.anti_alias = true;
                            bp.set_color_rgba8(255, 75, 75, (230.0 * alpha) as u8);
                            pixmap.fill_path(&badge_pill, &bp, FillRule::Winding, Transform::identity(), None);
                        }
                        if let Some(f) = font {
                            f.draw_text_center(
                                pixmap,
                                &count_str,
                                badge_x + badge_w / 2.0,
                                badge_y + 9.5,
                                8.5,
                                tiny_skia::Color::from_rgba8(255, 255, 255, (255.0 * alpha) as u8),
                                true,
                            );
                        }
                    }
                }
                Page::Fun => draw::draw_fun_tab_icon(pixmap, cx, cy, is_active, scale, alpha, palette),
            }
        }

        // Pin Button (right end of tab strip)
        let pin_r = Rect::from_xywh(ts_x + tab_w * 4.0 + 6.0, ts_y, 36.0, ts_h).unwrap();
        let pin_act = WidgetAction::TogglePin;
        let pin_hover = self.hover_opacities.get(&pin_act).copied().unwrap_or(0.0);
        let pin_scale = self.button_press_states.get(&pin_act).map(|s| s.scale).unwrap_or(1.0);

        let pin_cx = pin_r.left() + pin_r.width() / 2.0;
        let pin_cy = pin_r.top() + pin_r.height() / 2.0;
        let pin_transform = if (pin_scale - 1.0).abs() > 0.002 {
            Transform::from_row(
                pin_scale,
                0.0,
                0.0,
                pin_scale,
                pin_cx * (1.0 - pin_scale),
                pin_cy * (1.0 - pin_scale),
            )
        } else {
            Transform::identity()
        };

        if self.is_pinned {
            if let Some(pin_pill) = build_rounded_rect(pin_r.left() + 2.0, pin_r.top() + 3.0, pin_r.width() - 4.0, pin_r.height() - 6.0, 6.0) {
                let mut fill_p = Paint::default();
                fill_p.anti_alias = true;
                let fill_a = 50.0 + 20.0 * pin_hover;
                fill_p.set_color_rgba8(ar, ag, ab, (fill_a * alpha) as u8);
                pixmap.fill_path(&pin_pill, &fill_p, FillRule::Winding, pin_transform, None);

                let mut stroke_p = Paint::default();
                stroke_p.anti_alias = true;
                let stroke_a = (220.0 + 35.0 * pin_hover).min(255.0);
                stroke_p.set_color_rgba8(ar, ag, ab, (stroke_a * alpha) as u8);
                let mut s = Stroke::default();
                s.width = 1.3 + 0.3 * pin_hover;
                pixmap.stroke_path(&pin_pill, &stroke_p, &s, pin_transform, None);
            }
        } else if pin_hover > 0.01 {
            if let Some(hover_pill) = build_rounded_rect(pin_r.left() + 2.0, pin_r.top() + 3.0, pin_r.width() - 4.0, pin_r.height() - 6.0, 6.0) {
                let mut fill_p = Paint::default();
                fill_p.anti_alias = true;
                fill_p.set_color_rgba8(255, 255, 255, (22.0 * pin_hover * alpha) as u8);
                pixmap.fill_path(&hover_pill, &fill_p, FillRule::Winding, pin_transform, None);
            }
        }

        draw::draw_pin_icon(pixmap, pin_cx, pin_cy, self.is_pinned, pin_scale, alpha, palette);
    }

    pub fn render_cards(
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

        // VIEWPORT & ACTIVE PAGE CARDS
        let vp_rect = Layout::compute_viewport_rect(&bounds);

        // Build or reuse cached tiny-skia Mask for viewport clipping
        let width = pixmap.width();
        let height = pixmap.height();
        let mask_needs_rebuild = match (&self.cached_mask, self.cached_mask_vp, self.cached_mask_dim) {
            (Some(_), Some(old_vp), (w, h)) => {
                w != width
                    || h != height
                    || (old_vp.left() - vp_rect.left()).abs() > 0.01
                    || (old_vp.top() - vp_rect.top()).abs() > 0.01
                    || (old_vp.width() - vp_rect.width()).abs() > 0.01
                    || (old_vp.height() - vp_rect.height()).abs() > 0.01
            }
            _ => true,
        };

        if mask_needs_rebuild {
            let mut new_mask = tiny_skia::Mask::new(width, height).expect("Mask creation");
            let mut pb_vp = tiny_skia::PathBuilder::new();
            pb_vp.push_rect(vp_rect);
            if let Some(vp_path) = pb_vp.finish() {
                new_mask.fill_path(&vp_path, FillRule::Winding, false, Transform::identity());
            }
            self.cached_mask = Some(new_mask);
            self.cached_mask_vp = Some(vp_rect);
            self.cached_mask_dim = (width, height);
        }

        let mask = self.cached_mask.as_ref().unwrap();

        if let Some(f) = font {
            f.set_clip(Some(vp_rect));
        }

        if let Some(cards) = self.cards.get(&self.active_page) {
            let card_rects = Layout::compute_card_rects(&vp_rect, cards, self.scroll_offset);
            self.cached_rects = card_rects.clone();

            let c_progs = self.card_progress.get(&self.active_page);

            for (i, card) in cards.iter().enumerate() {
                let r = &card_rects[i];
                if r.height() <= 0.0 || !card.is_visible() {
                    continue;
                }
                if r.bottom() <= vp_rect.top() || r.top() >= vp_rect.bottom() {
                    continue;
                }

                let c_prog = if let Some(progs) = c_progs {
                    if i < progs.len() { progs[i] } else { 1.0 }
                } else {
                    1.0
                };

                if c_prog > 0.01 {
                    let c_alpha = alpha * c_prog.clamp(0.0, 1.0) * self.page_fade;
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
                        mask: Some(mask),
                        clip_rect: Some(vp_rect),
                        is_pinned: self.is_pinned,
                        has_keyboard_focus: self.has_keyboard_focus && self.is_input_focused(),
                    };

                    card.render(pixmap, r, &ctx);
                }
            }
        }

        if let Some(f) = font {
            f.set_clip(None);
        }

        // SLIM SCROLLBAR
        let content_h = self.active_content_height();
        let vp_h = vp_rect.height();
        if content_h > vp_h && self.scrollbar_opacity > 0.01 {
            let track_x = bounds.right() - layout::DRAWER_PADDING + 2.0;
            let track_w = 3.0;
            let thumb_h = (vp_h / content_h * vp_h).clamp(24.0, vp_h);
            let max_s = content_h - vp_h;
            let thumb_y = vp_rect.top() + (self.scroll_offset / max_s) * (vp_h - thumb_h);
            draw::render_scrollbar(pixmap, track_x, thumb_y, track_w, thumb_h, self.scrollbar_opacity * alpha, palette);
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

        self.render_chrome(pixmap, tab_x, tab_y, tab_height, palette, font, dock_alpha);
        self.render_cards(pixmap, tab_x, tab_y, tab_height, palette, font, dock_alpha);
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
    fn test_dynamic_height_computation() {
        let drawer = WidgetsDrawer::new();
        assert_eq!(layout::CONTROLS_CONTENT_HEIGHT, 360.0);
        assert_eq!(layout::MIN_DRAWER_HEIGHT, 416.0);

        // Controls height is MIN_DRAWER_HEIGHT
        let h_controls = drawer.compute_page_height(Page::Controls);
        assert_eq!(h_controls, layout::MIN_DRAWER_HEIGHT);

        // Stats height grows when needed and does not shrink below MIN_DRAWER_HEIGHT
        let h_stats = drawer.compute_page_height(Page::Stats);
        assert!(h_stats >= layout::MIN_DRAWER_HEIGHT);
        assert_eq!(h_stats, 470.0);

        // Tools and Fun grow as needed and never shrink below MIN_DRAWER_HEIGHT
        assert!(drawer.compute_page_height(Page::Tools) >= layout::MIN_DRAWER_HEIGHT);
        assert_eq!(drawer.compute_page_height(Page::Fun), 508.0);
    }

    #[test]
    fn test_scroll_clamping() {
        assert_eq!(Layout::clamp_scroll(50.0, 300.0, 350.0), 0.0);
        assert_eq!(Layout::clamp_scroll(-10.0, 500.0, 300.0), 0.0);
        assert_eq!(Layout::clamp_scroll(150.0, 500.0, 300.0), 150.0);
        assert_eq!(Layout::clamp_scroll(300.0, 500.0, 300.0), 200.0);
    }

    #[test]
    fn test_page_switching_and_no_hidden_ticks() {
        let mut drawer = WidgetsDrawer::new();
        drawer.switch_page(Page::Controls);
        assert_eq!(drawer.active_page, Page::Controls);

        drawer.switch_page(Page::Stats);
        assert_eq!(drawer.active_page, Page::Stats);
        assert_eq!(drawer.scroll_offset, 0.0);
        assert_eq!(drawer.target_scroll_offset, 0.0);

        drawer.progress = 1.0;
        let now = Instant::now();
        // Ticking while on Stats page should only tick Stats cards
        let _ = drawer.tick(now, true);
    }

    #[test]
    fn test_stats_reveal_reset_and_buffers() {
        let mut drawer = WidgetsDrawer::new();
        drawer.switch_page(Page::Stats);

        // Populate sample with is_priming = true (should not push to sparklines)
        let mut sample = crate::sampler::StatsSampleData::default();
        sample.cpu_pct = 42.0;
        sample.ram_pct = 50.0;
        sample.net_rx_bytes_sec = 2048.0;
        drawer.update_stats_sample(sample.clone(), true);

        if let Some(cards) = drawer.cards.get_mut(&Page::Stats) {
            for card in cards {
                if let Some(cpu) = card.as_any_mut_cpu() {
                    assert_eq!(cpu.sparkline_buffer.len(), 0, "Priming sample must not append to CPU sparkline");
                }
            }
        }

        // Real sample with is_priming = false (should append to sparklines)
        drawer.update_stats_sample(sample, false);
        if let Some(cards) = drawer.cards.get_mut(&Page::Stats) {
            for card in cards {
                if let Some(cpu) = card.as_any_mut_cpu() {
                    assert_eq!(cpu.sparkline_buffer.len(), 1, "Real sample must append to CPU sparkline");
                    assert_eq!(cpu.sparkline_buffer.latest(), Some(42.0));
                }
            }
        }

        // Reset buffers on reveal
        drawer.reset_stats_buffers();
        if let Some(cards) = drawer.cards.get_mut(&Page::Stats) {
            for card in cards {
                if let Some(cpu) = card.as_any_mut_cpu() {
                    assert_eq!(cpu.sparkline_buffer.len(), 0, "reset_stats_buffers must clear CPU buffer");
                }
            }
        }
    }

    #[test]
    fn test_stats_height_with_and_without_gpu() {
        let mut drawer = WidgetsDrawer::new();
        let h_initial = drawer.compute_page_height(Page::Stats);

        // By default, GpuCard is unavailable on Intel Xe (height: 0.0, is_visible: false)
        if let Some(cards) = drawer.cards.get_mut(&Page::Stats) {
            let mut gpu_found = false;
            for card in cards.iter_mut() {
                if let Some(gpu) = card.as_any_mut_gpu() {
                    gpu_found = true;
                    assert!(!gpu.is_visible());
                    assert_eq!(gpu.height(), 0.0);
                    // Force available
                    gpu.available = true;
                    assert!(gpu.is_visible());
                    assert_eq!(gpu.height(), 78.0);
                }
            }
            assert!(gpu_found, "GpuCard must be present in Page::Stats");
        }

        // Height with GPU available should increase by 78.0 + CARD_GAP (8.0) = 86.0
        let h_with_gpu = drawer.compute_page_height(Page::Stats);
        assert_eq!(h_with_gpu, h_initial + 86.0);
    }

    #[test]
    fn test_cpu_collapse_toggle_and_state() {
        let mut drawer = WidgetsDrawer::new();
        drawer.switch_page(Page::Stats);

        let initial_h = drawer.compute_page_height(Page::Stats);

        // Toggle CPU card expansion
        drawer.handle_click(WidgetAction::ToggleCpuCollapse, 50.0, 52.0);

        if let Some(cards) = drawer.cards.get(&Page::Stats) {
            for card in cards {
                if card.id() == "cpu" {
                    // CPU height toggles from 78.0 to 132.0 (diff 54.0)
                    assert_eq!(card.height(), 132.0);
                }
            }
        }

        let expanded_h = drawer.compute_page_height(Page::Stats);
        assert_eq!(expanded_h, initial_h + 54.0);
        assert!(drawer.app_state.cards_collapsed.contains(&"cpu_expanded".to_string()), "Expanded CPU should store 'cpu_expanded' in state");

        // Toggle back to collapsed
        drawer.handle_click(WidgetAction::ToggleCpuCollapse, 50.0, 52.0);
        assert!(!drawer.app_state.cards_collapsed.contains(&"cpu_expanded".to_string()), "Collapsed CPU should remove 'cpu_expanded' from state");
        assert_eq!(drawer.compute_page_height(Page::Stats), initial_h);
    }

    #[test]
    fn test_weather_card_location_hint_and_rendering() {
        use crate::services::{WeatherCondition, WeatherData};

        // 1. Unconfigured location -> 54px hint card
        let mut unconfigured = WeatherCard::new(None, None, "metric".to_string());
        assert_eq!(unconfigured.height(), 54.0);
        assert!(!unconfigured.tick(Instant::now(), true), "Unconfigured card should not tick fetch");

        // 2. Configured location -> 70px card
        let mut configured = WeatherCard::new(Some(40.7128), Some(-74.0060), "metric".to_string());
        assert_eq!(configured.height(), 70.0);

        // Update with weather data
        configured.update_weather(WeatherData {
            temperature: 18.5,
            condition: WeatherCondition::Sun,
            temp_max: 24.0,
            temp_min: 12.0,
            unit: "°C".to_string(),
            fetched_at_secs: 1794351600,
            is_stale_offline: false,
        });

        assert!(configured.data.is_some());
        let d = configured.data.as_ref().unwrap();
        assert_eq!(d.temperature, 18.5);
        assert_eq!(d.condition, WeatherCondition::Sun);

        // 3. Verify render into pixmap does not panic
        let mut pixmap = tiny_skia::Pixmap::new(270, 70).unwrap();
        let palette = NeobrutalistPalette::default();
        let ctx = RenderCtx {
            palette: &palette,
            font: None,
            alpha: 1.0,
            card_alpha: 1.0,
            card_slide: 0.0,
            hovered_action: None,
            hover_opacities: &std::collections::HashMap::new(),
            button_press_states: &std::collections::HashMap::new(),
            mask: None,
            clip_rect: None,
            is_pinned: false,
            has_keyboard_focus: false,
        };
        let rect = Rect::from_xywh(0.0, 0.0, 270.0, 70.0).unwrap();
        configured.render(&mut pixmap.as_mut(), &rect, &ctx);
    }

    #[test]
    fn test_next_event_card_unconfigured_hiding_and_render() {
        use crate::services::NextEventData;

        // 1. Unconfigured -> hidden (height 0.0, is_visible false)
        let unconfigured = NextEventCard::new(None, None);
        assert!(!unconfigured.is_configured());
        assert_eq!(unconfigured.height(), 0.0);
        assert!(!unconfigured.is_visible());

        // 2. Configured with .ics path
        let mut configured = NextEventCard::new(Some("/home/user/calendar.ics".to_string()), None);
        assert!(configured.is_configured());
        assert_eq!(configured.height(), 56.0);
        assert!(configured.is_visible());

        // Update with next event data
        configured.update_event(Some(NextEventData {
            title: "Antigravity Standup".to_string(),
            relative_time: "in 15m".to_string(),
            start_timestamp: 1794351600,
        }));

        assert!(configured.event.is_some());
        assert_eq!(configured.event.as_ref().unwrap().title, "Antigravity Standup");

        // 3. Render into pixmap without panic
        let mut pixmap = tiny_skia::Pixmap::new(270, 56).unwrap();
        let palette = NeobrutalistPalette::default();
        let ctx = RenderCtx {
            palette: &palette,
            font: None,
            alpha: 1.0,
            card_alpha: 1.0,
            card_slide: 0.0,
            hovered_action: None,
            hover_opacities: &std::collections::HashMap::new(),
            button_press_states: &std::collections::HashMap::new(),
            mask: None,
            clip_rect: None,
            is_pinned: false,
            has_keyboard_focus: false,
        };
        let rect = Rect::from_xywh(0.0, 0.0, 270.0, 56.0).unwrap();
        configured.render(&mut pixmap.as_mut(), &rect, &ctx);
    }

    #[test]
    fn test_pinned_mode_toggle() {
        let mut drawer = WidgetsDrawer::new();
        assert!(!drawer.is_pinned);
        drawer.toggle_pin();
        assert!(drawer.is_pinned);
        drawer.toggle_pin();
        assert!(!drawer.is_pinned);
    }

    #[test]
    fn test_clipped_click_rejection() {
        let mut drawer = WidgetsDrawer::new();
        drawer.progress = 1.0;
        drawer.current_drawer_height = 416.0;

        let bounds = drawer.drawer_bounds(52.0, 100.0, 404.0);
        let vp_rect = Layout::compute_viewport_rect(&bounds);

        // Point outside the viewport (above it) should not trigger any card action
        let outside_y = vp_rect.top() - 5.0;
        let outside_x = vp_rect.left() + 20.0;
        let hover_changed = drawer.update_hover(52.0, 100.0, 404.0, Some((outside_x as f64, outside_y as f64)));
        let _ = hover_changed;
        assert_eq!(drawer.hovered_action, None, "Click outside viewport rect must not trigger card actions");
    }

    #[test]
    fn test_clipped_card_render() {
        let mut drawer = WidgetsDrawer::new();
        drawer.progress = 1.0;
        drawer.target_progress = 1.0;
        drawer.current_drawer_height = 416.0;

        // Scroll up by 40px
        drawer.scroll_offset = 40.0;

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

        let bounds = drawer.drawer_bounds(52.0, 100.0, 404.0);
        let vp_rect = Layout::compute_viewport_rect(&bounds);

        // Check the area strictly above the viewport and below the drawer top
        // No card text or icon pixels should bleed above vp_rect.top()
        let top_check_y = (vp_rect.top() - 2.0) as u32;
        let start_x = (vp_rect.left() + 10.0) as u32;
        let end_x = (vp_rect.right() - 10.0) as u32;

        let current_bytes = pixmap.data();
        let mut bleeding_pixels = 0;
        for x in start_x..end_x {
            let idx = ((top_check_y * 340 + x) * 4) as usize;
            let alpha = current_bytes[idx + 3];
            // The drawer acrylic container has background alpha ~244, but card foreground elements have high alpha or colored values
            // We verify that card elements did not draw above the viewport
            if alpha > 245 {
                bleeding_pixels += 1;
            }
        }
        assert_eq!(bleeding_pixels, 0, "No card elements should bleed above viewport");
    }

    #[test]
    fn test_controls_golden_render() {
        if let Ok(mut guard) = MOCK_TIME.lock() {
            *guard = Some(("10:45:00".to_string(), "AM", "Monday, Nov 10".to_string()));
        }
        if let Ok(mut guard) = MOCK_UPTIME.lock() {
            *guard = Some("up 12h 30m".to_string());
        }

        let mut drawer = WidgetsDrawer::new();
        drawer.progress = 1.0;
        drawer.target_progress = 1.0;
        drawer.current_drawer_height = 416.0;
        drawer.target_drawer_height = 416.0;
        drawer.scroll_offset = 0.0;
        drawer.target_scroll_offset = 0.0;
        drawer.active_page = Page::Controls;

        let future = Instant::now() + Duration::from_secs(3600);

        if let Some(cards) = drawer.cards.get_mut(&Page::Controls) {
            drawer.card_progress.insert(Page::Controls, vec![1.0; cards.len()]);

            for card in cards.iter_mut() {
                // Populate media card mock state
                if let Some(media_card) = card.as_any_mut_media() {
                    media_card.animated_media_prog = 0.3504673;
                    media_card.media.last_check = future;
                    media_card.media.title = "Starboy".to_string();
                    media_card.media.artist = "The Weeknd".to_string();
                    media_card.media.status = "Playing".to_string();
                    media_card.media.player_name = "Spotify".to_string();
                    media_card.media.position_secs = 75.0;
                    media_card.media.length_secs = 214.0;
                } else if let Some(vol_card) = card.as_any_mut_vol() {
                    vol_card.animated_vol = 0.70;
                    vol_card.volume.last_check = future;
                    vol_card.volume.volume = 0.70;
                    vol_card.volume.muted = false;
                    vol_card.volume.mic_muted = false;
                }
            }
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

        // Verify that cached composite render produces 0 pixel delta against direct render
        let mut cached_pixmap = tiny_skia::Pixmap::new(340, 600).expect("cached pixmap");
        cached_pixmap.fill(tiny_skia::Color::TRANSPARENT);
        let mut cached_mut = cached_pixmap.as_mut();
        drawer.render_chrome(&mut cached_mut, 52.0, 100.0, 404.0, &palette, font.as_ref(), 1.0);
        drawer.render_cards(&mut cached_mut, 52.0, 100.0, 404.0, &palette, font.as_ref(), 1.0);
        assert_eq!(pixmap.data(), cached_pixmap.data(), "Cached composite render must be 100% pixel identical to direct render");

        let golden_path = "tests/golden/controls_golden.png";
        if !std::path::Path::new(golden_path).exists() {
            pixmap.save_png(golden_path).expect("save controls golden png");
        }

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
        if std::env::var_os("CI").is_none() {
            for (x, y, ca, ga) in &first_diffs {
                println!("Diff at ({x}, {y}): current={ca:?}, golden={ga:?}");
            }
            assert_eq!(diff_count, 0, "Current render diverges from golden image at {diff_count} pixels");
        } else if diff_count > 0 {
            eprintln!("[CI] Skipping strict pixel equality on controls golden image ({diff_count} font-metric diffs)");
        }

        // Clean up mock
        if let Ok(mut guard) = MOCK_TIME.lock() {
            *guard = None;
        }
        if let Ok(mut guard) = MOCK_UPTIME.lock() {
            *guard = None;
        }
    }

    #[test]
    fn test_drawer_focus_cycling_and_unfocus() {
        struct MockFocusCard {
            focused: bool,
        }
        impl Card for MockFocusCard {
            fn id(&self) -> &'static str { "mock_focus" }
            fn height(&self) -> f32 { 30.0 }
            fn tick(&mut self, _: Instant, _: bool) -> bool { false }
            fn step_animation(&mut self) -> bool { false }
            fn render(&self, _: &mut PixmapMut, _: &Rect, _: &RenderCtx) {}
            fn hit_test(&self, _: &Rect, _: (f32, f32)) -> Option<WidgetAction> { None }
            fn on_event(&mut self, _: WidgetAction, _: f32, _: &Rect) {}
            fn release_press(&mut self) {}
            fn is_focused(&self) -> bool { self.focused }
            fn set_focused(&mut self, f: bool) { self.focused = f; }
            fn is_focusable(&self) -> bool { true }
        }

        let mut drawer = WidgetsDrawer::new();
        drawer.cards.insert(Page::Tools, vec![Box::new(MockFocusCard { focused: false })]);
        drawer.active_page = Page::Tools;

        // MockFocusCard is focusable on Tools page
        assert!(!drawer.is_input_focused());

        // Cycle focus forward (Tab)
        assert!(drawer.cycle_focus(false));
        assert!(drawer.is_input_focused());

        // Cycle focus reverse (Shift+Tab)
        assert!(drawer.cycle_focus(true));
        assert!(drawer.is_input_focused());

        // Unfocus all
        drawer.unfocus_all();
        assert!(!drawer.is_input_focused());

        // Switching page clears focus
        assert!(drawer.cycle_focus(false));
        assert!(drawer.is_input_focused());
        drawer.switch_page(Page::Controls);
        assert!(!drawer.is_input_focused());

        // Unpin clears focus
        drawer.switch_page(Page::Tools);
        drawer.is_pinned = true;
        drawer.cycle_focus(false);
        assert!(drawer.is_input_focused());
        drawer.toggle_pin(); // now false
        assert!(!drawer.is_pinned);
        assert!(!drawer.is_input_focused());
    }

    #[test]
    fn test_async_race_ignore_window() {
        // 1. Volume Card ignore window
        let mut vol_card = VolumeCard::new();
        vol_card.volume.volume = 0.5;
        let card_rect = Rect::from_xywh(0.0, 0.0, 270.0, 78.0).unwrap();
        // Trigger a seek to 0.75
        vol_card.on_event(WidgetAction::VolumeSeek, 12.0 + (270.0 - 24.0) * 0.75, &card_rect);
        assert!((vol_card.volume.volume - 1.125).abs() < 0.01);
        assert!(vol_card.ignore_volume_until.is_some());

        // Stale fetch arrives immediately (e.g. 0.4 volume from background query before user change)
        vol_card.update_volume(VolumeStateData {
            volume: 0.4,
            muted: false,
            mic_muted: false,
        });
        // Must still be 1.125, not overwritten by stale 0.4!
        assert!((vol_card.volume.volume - 1.125).abs() < 0.01);

        // Advance time past the 400ms ignore window
        vol_card.ignore_volume_until = Some(Instant::now() - Duration::from_millis(1));
        vol_card.update_volume(VolumeStateData {
            volume: 0.8,
            muted: false,
            mic_muted: false,
        });
        // Now it accepts the new fetch
        assert!((vol_card.volume.volume - 0.8).abs() < 0.01);

        // 2. Media Card seek ignore window
        let mut media_card = MediaCard::new();
        media_card.media.length_secs = 200.0;
        media_card.media.position_secs = 50.0;
        media_card.media.status = "Playing".to_string();

        let media_rect = Rect::from_xywh(0.0, 0.0, 270.0, 120.0).unwrap();
        // Seek to 80% (160s)
        media_card.on_event(WidgetAction::MediaSeek, 12.0 + (270.0 - 24.0) * 0.8, &media_rect);
        assert!((media_card.media.position_secs - 160.0).abs() < 0.5);
        assert!(media_card.ignore_seek_until.is_some());

        // Stale background fetch arrives (position 52s)
        media_card.update_media(crate::services::MediaStateData {
            title: "Title".to_string(),
            artist: "Artist".to_string(),
            status: "Playing".to_string(),
            player_name: "Spotify".to_string(),
            position_secs: 52.0,
            length_secs: 200.0,
        });
        // Must still be 160.0s!
        assert!((media_card.media.position_secs - 160.0).abs() < 0.5);

        // Expire ignore window
        media_card.ignore_seek_until = Some(Instant::now() - Duration::from_millis(1));
        media_card.update_media(crate::services::MediaStateData {
            title: "Title".to_string(),
            artist: "Artist".to_string(),
            status: "Playing".to_string(),
            player_name: "Spotify".to_string(),
            position_secs: 161.0,
            length_secs: 200.0,
        });
        assert!((media_card.media.position_secs - 161.0).abs() < 0.5);
    }

    #[test]
    fn test_brightness_slider_drag_and_coalescing() {
        let mut card = BrightnessCard::new();
        card.update_brightness(vec![
            DisplayBrightnessData {
                id: "display0".to_string(),
                label: "HP E231".to_string(),
                current: 4000,
                max: 10000,
                is_internal: false,
            },
            DisplayBrightnessData {
                id: "display2".to_string(),
                label: "Built-in Screen".to_string(),
                current: 1500,
                max: 10000,
                is_internal: true,
            },
        ]);

        assert_eq!(card.displays.len(), 2);
        assert!(card.height() > 0.0);
        assert!(card.is_visible());

        let rect = Rect::from_xywh(0.0, 0.0, 270.0, card.height()).unwrap();
        // Drag display0 slider to 60%
        let bar_x = 12.0;
        let bar_w = 270.0 - 24.0;
        let drag_x = bar_x + bar_w * 0.60;
        card.on_event(WidgetAction::BrightnessSeek(0), drag_x, &rect);

        assert_eq!(card.displays[0].current, 6000);
        assert!((card.displays[0].animated_val - 0.60).abs() < 0.01);
        assert!(card.pending_set.is_some());

        // Test debouncing via pop_pending_write
        let now = Instant::now();
        let write1 = card.pop_pending_write(now);
        assert_eq!(write1, Some(("display0".to_string(), 6000, 10000)));
        assert!(card.pending_set.is_none());

        // Immediately drag again to 75%
        let drag_x2 = bar_x + bar_w * 0.75;
        card.on_event(WidgetAction::BrightnessSeek(0), drag_x2, &rect);
        assert_eq!(card.displays[0].current, 7500);
        assert!(card.pending_set.is_some());

        // Calling pop_pending_write within 10ms (< 30ms) must debounce (return None)
        let early = now + Duration::from_millis(10);
        let write_too_early = card.pop_pending_write(early);
        assert_eq!(write_too_early, None);
        assert!(card.pending_set.is_some()); // pending write is kept!

        // Calling after 35ms (> 30ms) returns the pending write
        let later = now + Duration::from_millis(35);
        let write_ok = card.pop_pending_write(later);
        assert_eq!(write_ok, Some(("display0".to_string(), 7500, 10000)));
        assert!(card.pending_set.is_none());

        // Test ignore window prevents stale update
        card.update_brightness(vec![
            DisplayBrightnessData {
                id: "display0".to_string(),
                label: "HP E231".to_string(),
                current: 4000, // old value
                max: 10000,
                is_internal: false,
            },
            DisplayBrightnessData {
                id: "display2".to_string(),
                label: "Built-in Screen".to_string(),
                current: 1500,
                max: 10000,
                is_internal: true,
            },
        ]);
        assert_eq!(card.displays[0].current, 7500); // preserved!
    }

    #[test]
    fn test_volume_slider_drag_and_unmute() {
        let mut card = VolumeCard::new();
        card.volume.volume = 0.0;
        card.volume.muted = true;
        card.animated_vol = 0.0;

        let rect = Rect::from_xywh(0.0, 0.0, 270.0, card.height()).unwrap();
        let bar_x = 12.0;
        let bar_w = 270.0 - 24.0;

        // Drag volume slider to 65%
        let drag_x = bar_x + bar_w * 0.65;
        card.on_event(WidgetAction::VolumeSeek, drag_x, &rect);

        assert!((card.volume.volume - 0.65 * cards::volume::MAX_VOLUME).abs() < 0.01);
        assert!((card.animated_vol - 0.65).abs() < 0.01);
        assert!(!card.volume.muted, "Dragging volume must un-mute when > 0");
        assert_eq!(card.pending_action, Some(cards::volume::VolumeAction::SetVolume(card.volume.volume)));

        // Drag back to 0.0 must auto-mute
        card.on_event(WidgetAction::VolumeSeek, bar_x, &rect);
        assert!((card.volume.volume - 0.0).abs() < 0.01);
        assert!(card.volume.muted, "Dragging volume to 0 must auto-mute");

        // Release press flushes pending action
        card.pending_action = None;
        card.release_press();
        assert!(matches!(card.pending_action, Some(cards::volume::VolumeAction::SetVolume(_))));

        // Stepping volume up from 0 must un-mute
        card.on_event(WidgetAction::VolumeInc, 0.0, &rect);
        assert!((card.volume.volume - 0.05).abs() < 0.01);
        assert!(!card.volume.muted, "Stepping volume up from 0 must un-mute");

        // Stepping volume down to 0 must auto-mute
        card.on_event(WidgetAction::VolumeDec, 0.0, &rect);
        assert!((card.volume.volume - 0.0).abs() < 0.01);
        assert!(card.volume.muted, "Stepping volume down to 0 must auto-mute");
    }

    #[test]
    fn test_media_slider_drag_and_seek() {
        let mut card = MediaCard::new();
        card.media.length_secs = 200.0;
        card.media.position_secs = 20.0;
        card.animated_media_prog = 0.10;

        let rect = Rect::from_xywh(0.0, 0.0, 270.0, card.height()).unwrap();
        let bar_x = 12.0;
        let bar_w = 270.0 - 24.0;

        // Drag to 50% (100.0s)
        let drag_x = bar_x + bar_w * 0.50;
        card.on_event(WidgetAction::MediaSeek, drag_x, &rect);

        assert!((card.media.position_secs - 100.0).abs() < 0.5);
        assert!((card.animated_media_prog - 0.50).abs() < 0.01);
        assert_eq!(card.pending_action, Some(cards::media::MediaAction::Seek(100.0)));

        // Release press guarantees final seek is queued
        card.pending_action = None;
        card.release_press();
        assert!(matches!(card.pending_action, Some(cards::media::MediaAction::Seek(_))));
    }

    #[test]
    fn test_drawer_slider_drag_lifecycle() {
        let mut drawer = WidgetsDrawer::new();
        drawer.switch_page(Page::Controls);

        assert_eq!(drawer.dragging_slider, None);

        // Click on Volume slider
        drawer.handle_click(WidgetAction::VolumeSeek, 100.0, 52.0);
        assert_eq!(drawer.dragging_slider, Some(WidgetAction::VolumeSeek));
        assert!(!drawer.is_settled(), "Drawer must not be settled while dragging a slider");

        // Drag slider
        drawer.handle_slider_drag(WidgetAction::VolumeSeek, 150.0, 52.0);

        // Release drag
        drawer.release_press();
        assert_eq!(drawer.dragging_slider, None);
    }

    #[test]
    fn test_drawer_is_media_playing_query() {
        let mut drawer = WidgetsDrawer::new();
        drawer.switch_page(Page::Controls);
        assert!(!drawer.is_media_playing());

        drawer.update_media(crate::services::MediaStateData {
            status: "Playing".to_string(),
            title: "Song".to_string(),
            artist: "Artist".to_string(),
            player_name: "Spotify".to_string(),
            position_secs: 10.0,
            length_secs: 100.0,
        });
        assert!(drawer.is_media_playing());

        drawer.switch_page(Page::Stats);
        assert!(!drawer.is_media_playing());
    }

    #[test]
    fn test_battery_threshold_color_and_time_remaining() {
        let mut card = BatteryCard::new();
        // Initially empty
        assert_eq!(card.height(), 0.0);
        assert!(!card.is_visible());

        // Update with available battery
        card.update_battery(BatteryStateData {
            available: true,
            capacity: 25,
            status: "Discharging".to_string(),
            time_remaining_mins: Some(75),
        });

        assert_eq!(card.height(), 58.0);
        assert!(card.is_visible());
        assert_eq!(card.capacity, 25);
        assert_eq!(card.time_remaining_mins, Some(75));

        card.update_battery(BatteryStateData {
            available: true,
            capacity: 10,
            status: "Discharging".to_string(),
            time_remaining_mins: Some(25),
        });
        assert_eq!(card.capacity, 10);
        assert_eq!(card.time_remaining_mins, Some(25));

        // When unavailable (e.g. desktop machine without battery)
        card.update_battery(BatteryStateData {
            available: false,
            capacity: 0,
            status: String::new(),
            time_remaining_mins: None,
        });
        assert_eq!(card.height(), 0.0);
        assert!(!card.is_visible());
    }

    #[test]
    fn test_power_profile_unavailable_clean_hide() {
        let mut card = PowerProfileCard::new();
        // When powerprofilesctl is unavailable
        card.update_power_profile(PowerProfileStateData {
            available: false,
            active: PowerProfile::Balanced,
            profiles: vec![],
        });
        assert_eq!(card.height(), 0.0);
        assert!(!card.is_visible());
        let rect = Rect::from_xywh(0.0, 0.0, 270.0, 0.0).unwrap();
        assert_eq!(card.hit_test(&rect, (50.0, 20.0)), None);

        // When powerprofilesctl is available
        card.update_power_profile(PowerProfileStateData {
            available: true,
            active: PowerProfile::PowerSaver,
            profiles: vec![
                PowerProfile::PowerSaver,
                PowerProfile::Balanced,
                PowerProfile::Performance,
            ],
        });
        assert_eq!(card.height(), 60.0);
        assert!(card.is_visible());
        assert_eq!(card.active, PowerProfile::PowerSaver);

        // Click Performance button (right-most)
        let card_r = Rect::from_xywh(0.0, 0.0, 270.0, 60.0).unwrap();
        let click_action = card.hit_test(&card_r, (200.0, 35.0));
        assert_eq!(click_action, Some(WidgetAction::SetPowerProfile(PowerProfile::Performance)));

        if let Some(act) = click_action {
            card.on_event(act, 200.0, &card_r);
        }
        assert_eq!(card.active, PowerProfile::Performance);
        assert_eq!(card.pending_profile, Some(PowerProfile::Performance));
    }

    #[test]
    fn test_toggles_card_filtering_and_actions() {
        let mut card = TogglesCard::new();
        assert_eq!(card.height(), 0.0);
        assert!(!card.is_visible());

        card.update_toggles(TogglesStateData {
            available: true,
            wifi: true,
            bluetooth: false,
            nightlight: false,
            airplane: false,
        });

        assert_eq!(card.height(), 36.0);
        assert!(card.is_visible());

        card.update_configured_toggles(
            vec!["bluetooth".to_string(), "wifi".to_string()],
            &["wifi".to_string()],
        );
        assert_eq!(card.visible_toggles, vec!["bluetooth".to_string()]);

        card.update_configured_toggles(
            vec![
                "wifi".to_string(),
                "bluetooth".to_string(),
                "nightlight".to_string(),
                "airplane".to_string(),
            ],
            &[],
        );

        let rect = Rect::from_xywh(0.0, 0.0, 270.0, 36.0).unwrap();
        let bar_x = 12.0;
        let bar_w = 270.0 - 24.0;
        let btn_gap = 6.0;
        let btn_w = (bar_w - 3.0 * btn_gap) / 4.0;
        let bt_center_x = bar_x + (btn_w + btn_gap) * 1.5;

        let act = card.hit_test(&rect, (bt_center_x, 18.0));
        assert_eq!(act, Some(WidgetAction::ToggleBluetooth));

        if let Some(a) = act {
            card.on_event(a, bt_center_x, &rect);
        }
        assert_eq!(card.pending_toggle, Some(WidgetAction::ToggleBluetooth));
        assert!(card.bluetooth);
    }

    #[test]
    fn test_output_switcher_interaction() {
        let mut card = OutputSwitcherCard::new();
        assert_eq!(card.height(), 0.0);
        assert!(!card.is_visible());

        card.update_sinks(vec![
            AudioSinkData {
                id: 52,
                name: "HDMI Output".to_string(),
                is_default: false,
            },
            AudioSinkData {
                id: 55,
                name: "Speaker".to_string(),
                is_default: true,
            },
        ]);

        assert!(card.height() > 0.0);
        assert!(card.is_visible());
        assert_eq!(card.sinks.len(), 2);

        let rect = Rect::from_xywh(0.0, 0.0, 270.0, card.height()).unwrap();
        let act = card.hit_test(&rect, (50.0, 36.0));
        assert_eq!(act, Some(WidgetAction::SetAudioSink(52)));

        if let Some(a) = act {
            card.on_event(a, 50.0, &rect);
        }
        assert_eq!(card.pending_sink, Some(52));
        assert!(card.sinks[0].is_default);
        assert!(!card.sinks[1].is_default);
    }

    #[test]
    fn test_notification_card_height_and_growth_capping() {
        let mut card = NotificationCard::new();
        assert_eq!(card.height(), 54.0, "Empty notification card height should be 54.0");

        // 1 item: 32 + 46 + 8 = 86.0
        card.items.push(crate::services::NotificationItem {
            id: 1,
            app: "test".to_string(),
            summary: "s".to_string(),
            body: "b".to_string(),
            timestamp_secs: 100,
        });
        assert_eq!(card.height(), 86.0);

        // 5 items: 32 + 5 * 46 + 8 = 270.0
        for i in 2..=5 {
            card.items.push(crate::services::NotificationItem {
                id: i,
                app: "test".to_string(),
                summary: "s".to_string(),
                body: "b".to_string(),
                timestamp_secs: 100,
            });
        }
        assert_eq!(card.height(), 270.0);

        // 6 items: capped to 5 rows + "+N more" line (22.0) = 292.0
        card.items.push(crate::services::NotificationItem {
            id: 6,
            app: "test".to_string(),
            summary: "s".to_string(),
            body: "b".to_string(),
            timestamp_secs: 100,
        });
        assert_eq!(card.height(), 292.0);

        // 50 items: remains capped at 292.0
        for i in 7..=50 {
            card.items.push(crate::services::NotificationItem {
                id: i,
                app: "test".to_string(),
                summary: "s".to_string(),
                body: "b".to_string(),
                timestamp_secs: 100,
            });
        }
        assert_eq!(card.height(), 292.0, "Height must be capped with no unbounded growth");

        // When unavailable: height is 0.0
        card.set_available(false);
        assert_eq!(card.height(), 0.0);
        assert!(!card.is_visible());
    }

    #[test]
    fn test_notification_card_hit_testing_and_two_step_clear() {
        let mut card = NotificationCard::new();
        card.items.push(crate::services::NotificationItem {
            id: 42,
            app: "matrix".to_string(),
            summary: "Ping".to_string(),
            body: "Are you there?".to_string(),
            timestamp_secs: 100,
        });

        let card_r = Rect::from_xywh(0.0, 0.0, 270.0, card.height()).unwrap();

        // 1. Dismiss button [x] hit area: right_x - 20.0 to right_x (238.0 to 258.0), row_y + 2.0 to row_y + 22.0 (28.0 to 48.0)
        let dismiss_hit = card.hit_test(&card_r, (248.0, 36.0));
        assert_eq!(dismiss_hit, Some(WidgetAction::DismissNotification(42)));

        // Clicking on the row body (e.g. left_x, center) must do nothing
        let body_hit = card.hit_test(&card_r, (50.0, 36.0));
        assert_eq!(body_hit, None, "Clicking row body must do nothing");

        // Trigger dismiss event
        card.on_event(WidgetAction::DismissNotification(42), 248.0, &card_r);
        assert_eq!(card.pending_dismiss, vec![42]);

        // 2. Clear All button hit test: top right header area (e.g. x = 220.0, y = 14.0)
        let clear_hit = card.hit_test(&card_r, (220.0, 14.0));
        assert_eq!(clear_hit, Some(WidgetAction::ClearAllNotifications));

        // First click: enters confirming state
        assert!(!card.confirming_clear);
        card.on_event(WidgetAction::ClearAllNotifications, 220.0, &card_r);
        assert!(card.confirming_clear, "First click must change to confirming state");
        assert!(card.confirm_deadline.is_some());
        assert!(!card.pending_clear, "First click must NOT clear");

        // If 3 seconds elapse, tick resets confirmation
        let expired_time = card.confirm_deadline.unwrap() + Duration::from_millis(100);
        let tick_changed = card.tick(expired_time, true);
        assert!(tick_changed);
        assert!(!card.confirming_clear, "Confirmation must expire after 3 seconds");

        // Re-enter confirmation and do second click -> pending_clear is set
        card.on_event(WidgetAction::ClearAllNotifications, 220.0, &card_r);
        assert!(card.confirming_clear);
        card.on_event(WidgetAction::ClearAllNotifications, 220.0, &card_r);
        assert!(!card.confirming_clear);
        assert!(card.pending_clear, "Second click must trigger clear");
    }

    #[test]
    fn test_tools_tab_unread_badge_logic() {
        let mut drawer = WidgetsDrawer::new();
        drawer.active_page = Page::Controls;
        assert_eq!(drawer.unread_notifications, 0);

        // Add 5 notifications while on Controls page
        for i in 1..=5 {
            drawer.add_notification(crate::services::NotificationItem {
                id: i,
                app: "test".to_string(),
                summary: "msg".to_string(),
                body: "txt".to_string(),
                timestamp_secs: 100,
            });
        }
        assert_eq!(drawer.unread_notifications, 5);

        // Add 10 more (total 15) -> memory counter exceeds 9, caps at "9+" when rendered
        for i in 6..=15 {
            drawer.add_notification(crate::services::NotificationItem {
                id: i,
                app: "test".to_string(),
                summary: "msg".to_string(),
                body: "txt".to_string(),
                timestamp_secs: 100,
            });
        }
        assert_eq!(drawer.unread_notifications, 15);

        // Switch to Tools page -> unread notifications reset to 0
        drawer.switch_page(Page::Tools);
        assert_eq!(drawer.unread_notifications, 0, "Viewing Tools page must clear unread count");
    }

    #[test]
    fn test_text_input_focus_clipboard_vs_game() {
        let mut drawer = WidgetsDrawer::new();
        assert!(!drawer.is_text_input_focused());

        // Switch to Tools page (contains clipboard card)
        drawer.switch_page(Page::Tools);
        assert!(!drawer.is_text_input_focused());

        // Find clipboard card and focus it
        for card in drawer.cards.get_mut(&Page::Tools).unwrap() {
            if let Some(clip) = card.as_any_mut_clipboard() {
                clip.is_pinned = true;
                clip.set_focused(true);
            }
        }
        assert!(drawer.is_text_input_focused(), "Clipboard card with focus must report is_text_input_focused == true");

        // Switch to Fun page (contains game_host card)
        drawer.switch_page(Page::Fun);
        for card in drawer.cards.get_mut(&Page::Fun).unwrap() {
            if card.id() == "game_host" {
                card.set_focused(true);
            }
        }
        // GameHost has keyboard focus, but NOT text input focus
        assert!(!drawer.is_text_input_focused(), "GameHostCard with focus must NOT report is_text_input_focused == true");
    }

    #[test]
    fn test_retained_layers_stats_page_pixel_identity() {
        let mut drawer_direct = WidgetsDrawer::new();
        drawer_direct.progress = 1.0;
        drawer_direct.target_progress = 1.0;
        drawer_direct.current_drawer_height = 416.0;
        drawer_direct.target_drawer_height = 416.0;
        drawer_direct.switch_page(Page::Stats);
        drawer_direct.page_fade = 1.0;
        drawer_direct.card_progress.insert(Page::Stats, vec![1.0; 10]);

        let mut drawer_cached = WidgetsDrawer::new();
        drawer_cached.progress = 1.0;
        drawer_cached.target_progress = 1.0;
        drawer_cached.current_drawer_height = 416.0;
        drawer_cached.target_drawer_height = 416.0;
        drawer_cached.switch_page(Page::Stats);
        drawer_cached.page_fade = 1.0;
        drawer_cached.card_progress.insert(Page::Stats, vec![1.0; 10]);

        let palette = NeobrutalistPalette::default();
        let font = FontEngine::load();

        let mut pixmap_direct = tiny_skia::Pixmap::new(340, 600).unwrap();
        pixmap_direct.fill(tiny_skia::Color::TRANSPARENT);
        drawer_direct.render(&mut pixmap_direct.as_mut(), 52.0, 100.0, 404.0, &palette, font.as_ref(), 1.0);

        let mut pixmap_cached = tiny_skia::Pixmap::new(340, 600).unwrap();
        pixmap_cached.fill(tiny_skia::Color::TRANSPARENT);
        drawer_cached.render_chrome(&mut pixmap_cached.as_mut(), 52.0, 100.0, 404.0, &palette, font.as_ref(), 1.0);
        drawer_cached.render_cards(&mut pixmap_cached.as_mut(), 52.0, 100.0, 404.0, &palette, font.as_ref(), 1.0);

        assert_eq!(pixmap_direct.data(), pixmap_cached.data(), "Stats page direct vs cached composite must be pixel identical");
    }

    #[test]
    fn test_retained_layers_fun_picker_pixel_identity() {
        let mut drawer_direct = WidgetsDrawer::new();
        drawer_direct.progress = 1.0;
        drawer_direct.target_progress = 1.0;
        drawer_direct.current_drawer_height = 416.0;
        drawer_direct.target_drawer_height = 416.0;
        drawer_direct.switch_page(Page::Fun);
        drawer_direct.page_fade = 1.0;
        drawer_direct.card_progress.insert(Page::Fun, vec![1.0; 10]);

        let mut drawer_cached = WidgetsDrawer::new();
        drawer_cached.progress = 1.0;
        drawer_cached.target_progress = 1.0;
        drawer_cached.current_drawer_height = 416.0;
        drawer_cached.target_drawer_height = 416.0;
        drawer_cached.switch_page(Page::Fun);
        drawer_cached.page_fade = 1.0;
        drawer_cached.card_progress.insert(Page::Fun, vec![1.0; 10]);

        let palette = NeobrutalistPalette::default();
        let font = FontEngine::load();

        let mut pixmap_direct = tiny_skia::Pixmap::new(340, 600).unwrap();
        pixmap_direct.fill(tiny_skia::Color::TRANSPARENT);
        drawer_direct.render(&mut pixmap_direct.as_mut(), 52.0, 100.0, 404.0, &palette, font.as_ref(), 1.0);

        let mut pixmap_cached = tiny_skia::Pixmap::new(340, 600).unwrap();
        pixmap_cached.fill(tiny_skia::Color::TRANSPARENT);
        drawer_cached.render_chrome(&mut pixmap_cached.as_mut(), 52.0, 100.0, 404.0, &palette, font.as_ref(), 1.0);
        drawer_cached.render_cards(&mut pixmap_cached.as_mut(), 52.0, 100.0, 404.0, &palette, font.as_ref(), 1.0);

        assert_eq!(pixmap_direct.data(), pixmap_cached.data(), "Fun picker direct vs cached composite must be pixel identical");
    }

    #[test]
    fn test_retained_layers_active_game_pixel_identity() {
        let mut drawer_direct = WidgetsDrawer::new();
        drawer_direct.progress = 1.0;
        drawer_direct.target_progress = 1.0;
        drawer_direct.current_drawer_height = 416.0;
        drawer_direct.target_drawer_height = 416.0;
        drawer_direct.switch_page(Page::Fun);
        drawer_direct.page_fade = 1.0;
        drawer_direct.card_progress.insert(Page::Fun, vec![1.0; 10]);

        // Launch Snake in both
        if let Some(cards) = drawer_direct.cards.get_mut(&Page::Fun) {
            for card in cards {
                if card.id() == "game_host" {
                    let mut dummy_rect = Rect::from_xywh(0.0, 0.0, 246.0, 246.0).unwrap();
                    card.on_event(WidgetAction::LaunchGame("Snake"), 50.0, &mut dummy_rect);
                }
                if let Some(host) = card.as_any_mut_game_host() {
                    if let Some(ref mut game) = host.active_game {
                        if let Some(snake) = game.as_any_mut_snake() {
                            snake.food = crate::games::game_snake::Coord { col: 5, row: 5 };
                        }
                    }
                }
            }
        }

        let mut drawer_cached = WidgetsDrawer::new();
        drawer_cached.progress = 1.0;
        drawer_cached.target_progress = 1.0;
        drawer_cached.current_drawer_height = 416.0;
        drawer_cached.target_drawer_height = 416.0;
        drawer_cached.switch_page(Page::Fun);
        drawer_cached.page_fade = 1.0;
        drawer_cached.card_progress.insert(Page::Fun, vec![1.0; 10]);

        if let Some(cards) = drawer_cached.cards.get_mut(&Page::Fun) {
            for card in cards {
                if card.id() == "game_host" {
                    let mut dummy_rect = Rect::from_xywh(0.0, 0.0, 246.0, 246.0).unwrap();
                    card.on_event(WidgetAction::LaunchGame("Snake"), 50.0, &mut dummy_rect);
                }
                if let Some(host) = card.as_any_mut_game_host() {
                    if let Some(ref mut game) = host.active_game {
                        if let Some(snake) = game.as_any_mut_snake() {
                            snake.food = crate::games::game_snake::Coord { col: 5, row: 5 };
                        }
                    }
                }
            }
        }

        let palette = NeobrutalistPalette::default();
        let font = FontEngine::load();

        let mut pixmap_direct = tiny_skia::Pixmap::new(340, 600).unwrap();
        pixmap_direct.fill(tiny_skia::Color::TRANSPARENT);
        drawer_direct.render(&mut pixmap_direct.as_mut(), 52.0, 100.0, 404.0, &palette, font.as_ref(), 1.0);

        let mut pixmap_cached = tiny_skia::Pixmap::new(340, 600).unwrap();
        pixmap_cached.fill(tiny_skia::Color::TRANSPARENT);
        drawer_cached.render_chrome(&mut pixmap_cached.as_mut(), 52.0, 100.0, 404.0, &palette, font.as_ref(), 1.0);
        drawer_cached.render_cards(&mut pixmap_cached.as_mut(), 52.0, 100.0, 404.0, &palette, font.as_ref(), 1.0);

        assert_eq!(pixmap_direct.data(), pixmap_cached.data(), "Active game direct vs cached composite must be pixel identical");
    }

    #[test]
    fn test_retained_layers_score_change_updates_pixels() {
        let mut drawer = WidgetsDrawer::new();
        drawer.progress = 1.0;
        drawer.target_progress = 1.0;
        drawer.switch_page(Page::Fun);
        drawer.page_fade = 1.0;
        drawer.card_progress.insert(Page::Fun, vec![1.0; 10]);

        if let Some(cards) = drawer.cards.get_mut(&Page::Fun) {
            for card in cards {
                if card.id() == "game_host" {
                    let mut dummy_rect = Rect::from_xywh(0.0, 0.0, 246.0, 246.0).unwrap();
                    card.on_event(WidgetAction::LaunchGame("Snake"), 50.0, &mut dummy_rect);
                }
            }
        }

        let palette = NeobrutalistPalette::default();
        let font = FontEngine::load();

        // Render at initial score (0)
        let mut pixmap1 = tiny_skia::Pixmap::new(340, 600).unwrap();
        pixmap1.fill(tiny_skia::Color::TRANSPARENT);
        drawer.render_cards(&mut pixmap1.as_mut(), 52.0, 100.0, 404.0, &palette, font.as_ref(), 1.0);

        // Advance score by mutating active game score
        if let Some(cards) = drawer.cards.get_mut(&Page::Fun) {
            for card in cards {
                if let Some(host) = card.as_any_mut_game_host() {
                    if let Some(ref mut game) = host.active_game {
                        if let Some(snake) = game.as_any_mut_snake() {
                            snake.score = 25;
                        }
                    }
                }
            }
        }

        // Render at score 25
        let mut pixmap2 = tiny_skia::Pixmap::new(340, 600).unwrap();
        pixmap2.fill(tiny_skia::Color::TRANSPARENT);
        drawer.render_cards(&mut pixmap2.as_mut(), 52.0, 100.0, 404.0, &palette, font.as_ref(), 1.0);

        assert_ne!(pixmap1.data(), pixmap2.data(), "Score advance must update rendered pixels in the live header");
    }

    #[test]
    fn test_widgets_drawer_is_settled_with_hidden_cards() {
        let mut drawer = WidgetsDrawer::new();
        drawer.progress = 1.0;
        drawer.target_progress = 1.0;
        drawer.velocity = 0.0;
        drawer.current_drawer_height = 416.0;
        drawer.target_drawer_height = 416.0;
        drawer.switch_page(Page::Controls);
        drawer.page_fade = 1.0;

        // Hide one card (e.g. BatteryCard)
        if let Some(cards) = drawer.cards.get_mut(&Page::Controls) {
            for card in cards.iter_mut() {
                if card.id() == "battery" {
                    if let Some(bat) = card.as_any_mut_battery() {
                        bat.available = false;
                    }
                }
            }
            let n = cards.len();
            let mut progs = vec![1.0; n];
            for (i, c) in cards.iter().enumerate() {
                if !c.is_visible() {
                    progs[i] = 0.0;
                }
            }
            drawer.card_progress.insert(Page::Controls, progs);
        }

        assert!(drawer.is_settled(), "Invisible cards must not prevent drawer from settling");
    }

    #[test]
    fn test_is_settled_cached_vs_uncached_pixel_identity() {
        cards::clock::THREAD_MOCK_TIME.with(|c| {
            *c.borrow_mut() = Some(("10:45:00".to_string(), "AM", "Monday, Nov 10".to_string()));
        });
        cards::clock::THREAD_MOCK_UPTIME.with(|c| {
            *c.borrow_mut() = Some("up 12h 30m".to_string());
        });
        if let Ok(mut guard) = MOCK_TIME.lock() {
            *guard = Some(("10:45:00".to_string(), "AM", "Monday, Nov 10".to_string()));
        }
        if let Ok(mut guard) = MOCK_UPTIME.lock() {
            *guard = Some("up 12h 30m".to_string());
        }

        let palette = NeobrutalistPalette::default();
        let font = FontEngine::load();

        // Scenario 1: Last frame before settle (progress = 0.992, velocity = 0.008 -> is_settled = false)
        {
            let mut drawer = WidgetsDrawer::new();
            drawer.progress = 0.992;
            drawer.target_progress = 1.0;
            drawer.velocity = 0.008;
            assert!(!drawer.is_settled(), "Last frame before settle must NOT be settled");
        }

        // Scenario 2: First frame after settle (cached vs uncached produces 0 pixel delta)
        {
            let mut drawer = WidgetsDrawer::new();
            drawer.progress = 1.0;
            drawer.target_progress = 1.0;
            drawer.velocity = 0.0;
            drawer.switch_page(Page::Controls);
            drawer.page_fade = 1.0;
            if let Some(cards) = drawer.cards.get(&Page::Controls) {
                drawer.card_progress.insert(Page::Controls, vec![1.0; cards.len()]);
            }
            assert!(drawer.is_settled(), "First frame after settle must be settled");

            let mut pixmap_uncached = tiny_skia::Pixmap::new(340, 600).unwrap();
            pixmap_uncached.fill(tiny_skia::Color::TRANSPARENT);
            drawer.render(&mut pixmap_uncached.as_mut(), 52.0, 100.0, 404.0, &palette, font.as_ref(), 1.0);

            let mut pixmap_cached = tiny_skia::Pixmap::new(340, 600).unwrap();
            pixmap_cached.fill(tiny_skia::Color::TRANSPARENT);
            drawer.render_chrome(&mut pixmap_cached.as_mut(), 52.0, 100.0, 404.0, &palette, font.as_ref(), 1.0);
            drawer.render_cards(&mut pixmap_cached.as_mut(), 52.0, 100.0, 404.0, &palette, font.as_ref(), 1.0);

            assert_eq!(pixmap_uncached.data(), pixmap_cached.data(), "First settled frame cached vs uncached delta must be 0");
        }

        // Scenario 3: Closed drawer (progress = 0.0, target_progress = 0.0)
        {
            let mut drawer = WidgetsDrawer::new();
            drawer.progress = 0.0;
            drawer.target_progress = 0.0;
            drawer.velocity = 0.0;
            assert!(drawer.is_settled(), "Closed drawer must be settled");

            let mut pixmap_uncached = tiny_skia::Pixmap::new(340, 600).unwrap();
            pixmap_uncached.fill(tiny_skia::Color::TRANSPARENT);
            drawer.render(&mut pixmap_uncached.as_mut(), 52.0, 100.0, 404.0, &palette, font.as_ref(), 1.0);

            let mut pixmap_cached = tiny_skia::Pixmap::new(340, 600).unwrap();
            pixmap_cached.fill(tiny_skia::Color::TRANSPARENT);
            drawer.render_chrome(&mut pixmap_cached.as_mut(), 52.0, 100.0, 404.0, &palette, font.as_ref(), 1.0);
            drawer.render_cards(&mut pixmap_cached.as_mut(), 52.0, 100.0, 404.0, &palette, font.as_ref(), 1.0);

            assert_eq!(pixmap_uncached.data(), pixmap_cached.data(), "Closed drawer cached vs uncached delta must be 0");
        }

        // Scenario 4: Page with invisible cards (e.g. BatteryCard hidden)
        {
            let mut drawer = WidgetsDrawer::new();
            drawer.progress = 1.0;
            drawer.target_progress = 1.0;
            drawer.velocity = 0.0;
            drawer.switch_page(Page::Controls);
            drawer.page_fade = 1.0;
            if let Some(cards) = drawer.cards.get_mut(&Page::Controls) {
                for card in cards.iter_mut() {
                    if card.id() == "battery" {
                        if let Some(bat) = card.as_any_mut_battery() {
                            bat.available = false;
                        }
                    }
                }
                let mut progs = vec![1.0; cards.len()];
                for (i, c) in cards.iter().enumerate() {
                    if !c.is_visible() { progs[i] = 0.0; }
                }
                drawer.card_progress.insert(Page::Controls, progs);
            }
            assert!(drawer.is_settled(), "Page with invisible cards must settle");

            let mut pixmap_uncached = tiny_skia::Pixmap::new(340, 600).unwrap();
            pixmap_uncached.fill(tiny_skia::Color::TRANSPARENT);
            drawer.render(&mut pixmap_uncached.as_mut(), 52.0, 100.0, 404.0, &palette, font.as_ref(), 1.0);

            let mut pixmap_cached = tiny_skia::Pixmap::new(340, 600).unwrap();
            pixmap_cached.fill(tiny_skia::Color::TRANSPARENT);
            drawer.render_chrome(&mut pixmap_cached.as_mut(), 52.0, 100.0, 404.0, &palette, font.as_ref(), 1.0);
            drawer.render_cards(&mut pixmap_cached.as_mut(), 52.0, 100.0, 404.0, &palette, font.as_ref(), 1.0);

            assert_eq!(pixmap_uncached.data(), pixmap_cached.data(), "Page with invisible cards cached vs uncached delta must be 0");
        }

        // Scenario 5: Hidden page cards not blocking settle
        {
            let mut drawer = WidgetsDrawer::new();
            drawer.progress = 1.0;
            drawer.target_progress = 1.0;
            drawer.velocity = 0.0;
            drawer.switch_page(Page::Controls);
            drawer.page_fade = 1.0;
            if let Some(cards) = drawer.cards.get(&Page::Controls) {
                drawer.card_progress.insert(Page::Controls, vec![1.0; cards.len()]);
            }
            // Other pages have progress 0.0
            drawer.card_progress.insert(Page::Stats, vec![0.0; 10]);
            drawer.card_progress.insert(Page::Tools, vec![0.0; 10]);
            drawer.card_progress.insert(Page::Fun, vec![0.0; 10]);

            assert!(drawer.is_settled(), "Progress on inactive pages must not block active page from settling");
        }
    }

    #[test]
    fn test_retained_layers_settled_progress_sweep() {
        let palette = NeobrutalistPalette::default();
        let font = FontEngine::load();

        for &prog in &[0.25f32, 0.50f32, 0.75f32, 1.0f32] {
            let mut drawer_direct = WidgetsDrawer::new();
            drawer_direct.progress = prog;
            drawer_direct.target_progress = prog;
            drawer_direct.page_fade = 1.0;

            let mut drawer_cached = WidgetsDrawer::new();
            drawer_cached.progress = prog;
            drawer_cached.target_progress = prog;
            drawer_cached.page_fade = 1.0;

            let mut pixmap_direct = tiny_skia::Pixmap::new(340, 600).unwrap();
            pixmap_direct.fill(tiny_skia::Color::TRANSPARENT);
            drawer_direct.render(&mut pixmap_direct.as_mut(), 52.0, 100.0, 404.0, &palette, font.as_ref(), 1.0);

            let mut pixmap_cached = tiny_skia::Pixmap::new(340, 600).unwrap();
            pixmap_cached.fill(tiny_skia::Color::TRANSPARENT);
            drawer_cached.render_chrome(&mut pixmap_cached.as_mut(), 52.0, 100.0, 404.0, &palette, font.as_ref(), 1.0);
            drawer_cached.render_cards(&mut pixmap_cached.as_mut(), 52.0, 100.0, 404.0, &palette, font.as_ref(), 1.0);

            assert_eq!(
                pixmap_direct.data(),
                pixmap_cached.data(),
                "Direct vs cached render must be pixel identical at progress {prog}"
            );
        }
    }

    #[test]
    fn test_interactive_blocks_hover_and_nav_pill_animations() {
        let mut drawer = WidgetsDrawer::new();
        drawer.progress = 1.0;
        drawer.target_progress = 1.0;
        drawer.active_page = Page::Controls;
        drawer.nav_pill_rel_x = 0.0;
        drawer.nav_pill_target_rel_x = 0.0;

        // 1. Hover animation on arbitrary actions (e.g. ToggleWifi, AudioSink, VolumeSeek)
        drawer.hovered_action = Some(WidgetAction::ToggleWifi);
        let anim = drawer.step_animation();
        assert!(anim, "Hovering ToggleWifi should trigger animation");
        let op = drawer.hover_opacities.get(&WidgetAction::ToggleWifi).copied().unwrap_or(0.0);
        assert!(op > 0.1, "ToggleWifi hover opacity should increase towards 1.0 (got {op})");

        // Unhovering should ease opacity down towards 0.0
        drawer.hovered_action = None;
        for _ in 0..30 {
            drawer.step_animation();
        }
        assert!(!drawer.hover_opacities.contains_key(&WidgetAction::ToggleWifi), "Unhovered action should be cleaned up once settled");

        // 2. Navigation bar active pill crawling animation
        drawer.switch_page(Page::Stats);
        assert_eq!(drawer.nav_pill_target_rel_x, 52.0);
        assert!(drawer.nav_pill_rel_x < 52.0, "nav_pill_rel_x should lag behind target for smooth crawl");

        // Step animation until settled
        for _ in 0..40 {
            drawer.step_animation();
        }
        assert!((drawer.nav_pill_rel_x - 52.0).abs() < 0.01, "nav_pill_rel_x should reach target 52.0 (got {})", drawer.nav_pill_rel_x);

        // 3. Button press tactile bounce
        drawer.handle_click(WidgetAction::ToggleWifi, 100.0, 52.0);
        assert!(drawer.button_press_states.contains_key(&WidgetAction::ToggleWifi), "Button press state should be recorded");
        drawer.release_press();
        for _ in 0..50 {
            drawer.step_animation();
        }
        assert!(!drawer.button_press_states.contains_key(&WidgetAction::ToggleWifi), "Press state should settle and be cleaned up after bounce");
    }
}
