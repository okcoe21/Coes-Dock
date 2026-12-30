#![allow(
    clippy::too_many_arguments,
    clippy::field_reassign_with_default,
    clippy::collapsible_if,
    clippy::collapsible_match,
    clippy::manual_range_contains,
    clippy::double_parens,
    clippy::unnecessary_map_or,
    clippy::double_ended_iterator_last,
    clippy::type_complexity
)]

mod theme;
mod widgets;
mod paths;
mod window_backend;
pub use window_backend::{RawWindow, WindowBackend};
mod config;
mod services;
pub mod sampler;
pub mod games;
pub mod render_layers;

use widgets::{cards, Page, WidgetAction};

use std::collections::{BTreeMap, HashMap, HashSet};
use std::num::NonZeroU32;
use std::os::fd::{AsFd, AsRawFd};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use serde::Deserialize;
use smithay_client_toolkit::{
    compositor::{CompositorHandler, CompositorState, FrameCallbackData, Region},
    delegate_registry,
    output::{OutputHandler, OutputState},
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    seat::{
        keyboard::{KeyEvent, KeyboardHandler, Keysym, Modifiers, RawModifiers, RepeatInfo},
        pointer::{PointerEvent, PointerEventKind, PointerHandler},
        Capability, SeatHandler, SeatState,
    },
    shell::{
        wlr_layer::{
            Anchor, KeyboardInteractivity, Layer, LayerShell, LayerShellHandler, LayerSurface,
            LayerSurfaceConfigure,
        },
        WaylandSurface,
    },
    shm::{slot::SlotPool, Shm, ShmHandler},
};
use theme::{
    extract_wallpaper_palette, get_system_wallpaper, load_sys_theme_palette, sys_theme_json_path,
    NeobrutalistPalette,
};
use tiny_skia::{
    FillRule, Paint, PathBuilder, PixmapMut, PremultipliedColorU8, Rect, Stroke, Transform,
};
use wayland_client::{
    globals::registry_queue_init,
    protocol::{wl_keyboard, wl_output, wl_pointer, wl_seat, wl_shm, wl_surface},
    Connection, QueueHandle,
};

#[derive(Deserialize, Debug)]
struct KScreenOutput {
    name: String,
    #[serde(default)]
    priority: u32,
    #[serde(default)]
    enabled: bool,
    #[serde(default)]
    connected: bool,
}

#[derive(Deserialize, Debug)]
struct KScreenConfig {
    #[serde(default)]
    outputs: Vec<KScreenOutput>,
}

#[derive(Deserialize, Debug)]
struct KWinSection {
    name: String,
    #[serde(default)]
    data: serde_json::Value,
}

#[derive(Deserialize, Debug)]
struct KWinSetupItem {
    #[serde(default)]
    outputs: Vec<KWinOutputItem>,
}

#[derive(Deserialize, Debug)]
struct KWinOutputItem {
    #[serde(rename = "outputIndex", default)]
    output_index: usize,
    #[serde(default)]
    enabled: bool,
    #[serde(default)]
    priority: u32,
    #[serde(default)]
    position: Option<KWinPos>,
}

#[derive(Deserialize, Debug, Default)]
struct KWinPos {
    #[serde(default)]
    x: i32,
    #[serde(default)]
    y: i32,
}

pub fn parse_kwin_primary_output(json_str: &str, known_outputs: Option<&[String]>) -> Option<String> {
    let sections: Vec<KWinSection> = serde_json::from_str(json_str).ok()?;

    // 1. Extract connector names from "outputs" section
    let outputs_section = sections.iter().find(|s| s.name == "outputs")?;
    let connector_names: Vec<String> = outputs_section
        .data
        .as_array()?
        .iter()
        .map(|item| {
            item.get("connectorName")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string()
        })
        .collect();

    if connector_names.is_empty() {
        return None;
    }

    // 2. Extract setups from "setups" section
    let setups_section = sections.iter().find(|s| s.name == "setups")?;
    let setups: Vec<KWinSetupItem> = serde_json::from_value(setups_section.data.clone()).ok()?;
    if setups.is_empty() {
        return None;
    }

    // 3. Find matching setup (preferring setups where all enabled outputs match known_outputs)
    let best_setup = if let Some(known) = known_outputs {
        if !known.is_empty() {
            setups.iter().max_by_key(|setup| {
                let enabled_count = setup.outputs.iter().filter(|o| o.enabled).count();
                let match_count = setup
                    .outputs
                    .iter()
                    .filter(|o| {
                        o.enabled
                            && o.output_index < connector_names.len()
                            && known.contains(&connector_names[o.output_index])
                    })
                    .count();
                if match_count == known.len() && enabled_count == known.len() {
                    match_count * 100
                } else {
                    match_count
                }
            })
        } else {
            setups.first()
        }
    } else {
        setups.first()
    };

    let setup = best_setup.or_else(|| setups.first())?;

    // 4. In chosen setup, find the enabled output with priority: 1, lowest priority > 0, or position (0, 0)
    let enabled_outputs: Vec<&KWinOutputItem> = setup.outputs.iter().filter(|o| o.enabled).collect();
    if enabled_outputs.is_empty() {
        return None;
    }

    let primary_item = enabled_outputs
        .iter()
        .find(|o| o.priority == 1)
        .copied()
        .or_else(|| {
            enabled_outputs
                .iter()
                .filter(|o| o.priority > 0)
                .min_by_key(|o| o.priority)
                .copied()
        })
        .or_else(|| {
            enabled_outputs
                .iter()
                .find(|o| o.position.as_ref().map_or(false, |p| p.x == 0 && p.y == 0))
                .copied()
        })
        .or_else(|| enabled_outputs.first().copied())?;

    if primary_item.output_index < connector_names.len() {
        let name = &connector_names[primary_item.output_index];
        if !name.is_empty() {
            return Some(name.clone());
        }
    }

    None
}

fn get_primary_output_name(known_outputs: Option<&[String]>) -> Option<String> {
    // 1. Read KWin's persistent output configuration file first (0ms, no subprocess, no D-Bus)
    if let Some(home) = std::env::var_os("HOME") {
        let path = PathBuf::from(home).join(".config/kwinoutputconfig.json");
        if let Ok(content) = std::fs::read_to_string(&path) {
            if let Some(primary) = parse_kwin_primary_output(&content, known_outputs) {
                return Some(primary);
            }
        }
    }

    // 2. Fallback to kscreen-doctor -j
    let output = std::process::Command::new("kscreen-doctor")
        .arg("-j")
        .output()
        .ok()?;

    if !output.status.success() {
        return None;
    }

    let config: KScreenConfig = serde_json::from_slice(&output.stdout).ok()?;

    let primary = config
        .outputs
        .iter()
        .filter(|o| o.enabled && o.connected)
        .min_by_key(|o| o.priority)?;

    Some(primary.name.clone())
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct DockVisibleWindow {
    pub wid: String,
    pub class: String,
    pub active: bool,
    pub minimized: bool,
}

impl From<&RawWindow> for DockVisibleWindow {
    fn from(w: &RawWindow) -> Self {
        Self {
            wid: w.wid.clone(),
            class: w.class.clone(),
            active: w.active,
            minimized: w.minimized,
        }
    }
}

pub fn windows_dock_signature(windows: &[RawWindow]) -> Vec<DockVisibleWindow> {
    let mut sig: Vec<DockVisibleWindow> = windows.iter().map(DockVisibleWindow::from).collect();
    sig.sort();
    sig
}

pub fn are_window_lists_equal_dock(a: &[RawWindow], b: &[RawWindow]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    windows_dock_signature(a) == windows_dock_signature(b)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PollerCadence {
    Fast250ms,
    Relaxed1s,
    Slow2s,
}

#[allow(dead_code)]
#[derive(Clone, Debug)]
pub struct DockItem {
    id: String,
    name: String,
    icon: String,
    command: Vec<String>,
    match_classes: Vec<String>,
    is_menu: bool,
    is_pinned: bool,
    is_running: bool,
    is_active: bool,
    windows: Vec<RawWindow>,
    entry_progress: f32,
}

impl DockItem {
    fn new_pinned(
        id: &str,
        name: &str,
        icon: &str,
        command: &[&str],
        match_classes: &[&str],
        is_menu: bool,
    ) -> Self {
        Self {
            id: id.to_string(),
            name: name.to_string(),
            icon: icon.to_string(),
            command: command.iter().map(|s| s.to_string()).collect(),
            match_classes: match_classes.iter().map(|s| s.to_string()).collect(),
            is_menu,
            is_pinned: true,
            is_running: false,
            is_active: false,
            windows: vec![],
            entry_progress: 1.0,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct KeyPressState {
    scale: f32,
    velocity: f32,
    phase: u8, // 1 = downstroke, 2 = upstroke bounce
    is_pointer_held: bool,
    frames_in_down: u32,
}

#[inline]
pub fn desired_interactivity(pinned: bool) -> KeyboardInteractivity {
    if pinned {
        KeyboardInteractivity::OnDemand
    } else {
        KeyboardInteractivity::None
    }
}

pub fn focus_restore_target(
    prev_interactivity: KeyboardInteractivity,
    desired_interactivity: KeyboardInteractivity,
    keyboard_focused: bool,
    last_active_wid: Option<&str>,
    items: &[DockItem],
) -> Option<String> {
    if prev_interactivity == KeyboardInteractivity::OnDemand
        && desired_interactivity == KeyboardInteractivity::None
        && keyboard_focused
    {
        if let Some(wid) = last_active_wid {
            let exists = items.iter().any(|item| item.windows.iter().any(|w| w.wid == wid));
            if exists {
                return Some(wid.to_string());
            }
        }
    }
    None
}

fn is_repeatable(event: &KeyEvent, modifiers: &Modifiers) -> bool {
    if modifiers.ctrl || modifiers.alt {
        return false;
    }
    match event.keysym {
        Keysym::BackSpace | Keysym::Delete | Keysym::Left | Keysym::Right | Keysym::Up | Keysym::Down | Keysym::Home | Keysym::End => true,
        Keysym::Escape | Keysym::Tab | Keysym::Return | Keysym::KP_Enter => false,
        Keysym::Shift_L | Keysym::Shift_R | Keysym::Control_L | Keysym::Control_R
        | Keysym::Alt_L | Keysym::Alt_R | Keysym::Super_L | Keysym::Super_R
        | Keysym::Caps_Lock | Keysym::Num_Lock => false,
        _ => {
            if let Some(ref s) = event.utf8 {
                s.chars().any(|c| !c.is_control())
            } else {
                false
            }
        }
    }
}

pub fn dispatch_key_event(
    interactivity: KeyboardInteractivity,
    event: &KeyEvent,
    modifiers: &Modifiers,
    widgets: &mut widgets::WidgetsDrawer,
    repeating_key: &mut Option<KeyEvent>,
    needs_redraw: &mut bool,
    repeat_enabled: bool,
    repeat_rate: u32,
    mut on_interactivity_changed: impl FnMut(),
    mut on_paste: impl FnMut(),
) -> bool {
    if interactivity == KeyboardInteractivity::None {
        return false;
    }

    // Two-stage Esc: if input is focused, Esc only unfocuses it; if nothing is focused, Esc unpins and closes drawer.
    if event.keysym == Keysym::Escape {
        if widgets.is_input_focused() {
            let handled = widgets.handle_key(event, modifiers);
            if handled {
                if let Some(cards) = widgets.cards.get_mut(&Page::Fun) {
                    for card in cards {
                        if let Some(gh) = card.as_any_mut_game_host() {
                            widgets.is_pinned = gh.pin_state.is_pinned;
                        }
                    }
                }
                widgets.target_drawer_height = widgets.compute_page_height(widgets.active_page);
                *needs_redraw = true;
                on_interactivity_changed();
            } else {
                widgets.unfocus_all();
                *needs_redraw = true;
            }
        } else {
            widgets.is_pinned = false;
            widgets.target_progress = 0.0;
            if let Some(cards) = widgets.cards.get_mut(&Page::Fun) {
                for card in cards {
                    if let Some(gh) = card.as_any_mut_game_host() {
                        gh.on_drawer_close();
                    }
                }
            }
            on_interactivity_changed();
        }
        *repeating_key = None;
        return true;
    }

    // Tab: move focus
    if event.keysym == Keysym::Tab {
        if widgets.cycle_focus(modifiers.shift) {
            *needs_redraw = true;
        }
        *repeating_key = None;
        return true;
    }

    // Ctrl+V: paste
    if modifiers.ctrl && !modifiers.alt && (event.keysym == Keysym::v || event.keysym == Keysym::V) {
        if widgets.is_input_focused() {
            on_paste();
        }
        *repeating_key = None;
        return true;
    }

    // Forward to widget drawer
    let handled = widgets.handle_key(event, modifiers);
    if handled {
        *needs_redraw = true;
        if repeat_enabled && repeat_rate > 0 && is_repeatable(event, modifiers) && !widgets.ignores_key_repeat() {
            *repeating_key = Some(event.clone());
        } else {
            *repeating_key = None;
        }
    } else {
        *repeating_key = None;
    }
    true
}

struct CurvedSidebar {
    registry_state: RegistryState,
    seat_state: SeatState,
    output_state: OutputState,
    compositor_state: CompositorState,
    layer_shell: LayerShell,
    shm: Shm,

    exit: bool,
    configured: bool,
    pool: SlotPool,
    width: u32,
    height: u32,
    layer: Option<LayerSurface>,
    current_output_name: Option<String>,
    last_output_check: Instant,
    last_kwin_mtime: Option<std::time::SystemTime>,
    bound_to_primary: bool,
    keyboard: Option<wl_keyboard::WlKeyboard>,
    pointer: Option<wl_pointer::WlPointer>,
    keyboard_interactivity: KeyboardInteractivity,
    keyboard_focused: bool,
    modifiers: Modifiers,
    repeat_enabled: bool,
    repeat_rate: u32,
    repeat_delay: u32,
    repeating_key: Option<KeyEvent>,
    next_repeat_at: Option<Instant>,
    services: services::Services,
    last_config_check: Instant,
    last_config_mtime: Option<std::time::SystemTime>,

    // Theme & Wallpaper State
    palette: NeobrutalistPalette,
    current_wallpaper: Option<PathBuf>,
    last_wallpaper_check: Instant,
    last_wallpaper_mtime: Option<std::time::SystemTime>,

    // Animation & Retractable State
    revealed_progress: f32, // 0.0 (retracted handle) -> 1.0 (fully open)
    revealed_velocity: f32,
    target_progress: f32,
    retract_at: Option<Instant>, // Delay timer before hiding on hover leave
    animating: bool,
    frame_pending: bool,
    frame_pending_since: Option<Instant>,
    last_frame_rendered: Instant,
    physics_accumulator: Duration,
    needs_redraw: bool,
    last_frame_instant: Instant,

    // Dock height & bounce animation
    current_tab_height: f32,
    target_tab_height: f32,
    tab_height_velocity: f32,
    divider2_opacity: f32,
    render_bench_samples: Vec<f64>,

    // Window tracking receiver
    window_rx: Receiver<Vec<RawWindow>>,

    // Interaction state
    cursor_pos: Option<(f64, f64)>,
    hovered_item: Option<usize>,
    pressed_item: Option<usize>,

    // Keypress bounce animation state
    key_press_states: HashMap<String, KeyPressState>,
    last_focused_wids: HashMap<String, String>,
    last_active_window_wid: Option<String>,
    window_backend: WindowBackend,
    icon_style: String,
    last_dock_signature: Option<Vec<DockVisibleWindow>>,
    window_poller: Arc<(Mutex<PollerCadence>, Condvar)>,

    // Items & Icon Cache
    pinned_items: Vec<DockItem>,
    unpinned_items: Vec<DockItem>,
    items: Vec<DockItem>,
    icon_cache: HashMap<String, Option<tiny_skia::Pixmap>>,

    // Crawling hover pill animation state
    hover_pill_y: f32,
    hover_pill_target_y: f32,
    hover_pill_h: f32,
    hover_pill_opacity: f32,
    hover_pill_target_opacity: f32,

    // Fluid active app highlight stretch transition state
    active_pill_y: f32,
    active_pill_target_y: f32,
    active_pill_h: f32,
    active_pill_opacity: f32,
    active_pill_target_opacity: f32,

    // Widgets drawer
    widgets: widgets::WidgetsDrawer,
    font_engine: Option<widgets::FontEngine>,
    widgets_retract_at: Option<Instant>,

    // Stats page sampling lifecycle
    stats_page_was_visible: bool,
    next_stats_sample: Option<Instant>,
    next_wifi_query: Option<Instant>,

    // Notifications burst rate limiting and coalesced redraw
    last_notif_redraw: Instant,
    notif_burst_count: u32,
    notif_burst_reset: Instant,
    last_redraw_reason: Option<&'static str>,
    profiler: LoopProfiler,
    retained_layers: render_layers::RetainedLayers,
    last_drawer_hide: Option<Instant>,
}

pub static KDOTOOL_SPAWNS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
pub static WINDOW_LIST_CHANGES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IdleCapReason {
    Base2000,
    Retract,
    WidgetsRetract,
    ClockSecond,
    MediaPlayback,
    StatsSample,
    GameWakeAfter,
    KeyRepeat,
    CaretBlink,
    ScrollbarFade,
}

pub struct LoopProfiler {
    pub enabled: bool,
    pub window_start: Instant,
    pub iterations: u64,
    pub frames: u64,
    pub timeout_sum: u64,
    pub timeout_min: i32,
    pub timeout_max: i32,
    pub timeout_count: u64,
    pub wake_timeout: u64,
    pub wake_timeout_caret: u64,
    pub wake_timeout_game: u64,
    pub wake_timeout_other: u64,
    pub wake_wayland: u64,
    pub wake_notifier: u64,
    pub wake_key_repeat: u64,
    pub wake_window_poller: u64,
    pub wake_physics_accumulator: u64,

    pub render_input: u64,
    pub render_win_changed: u64,
    pub render_retract: u64,
    pub render_wallpaper: u64,
    pub render_output: u64,
    pub render_tick_game: u64,
    pub render_tick_other: u64,
    pub render_periodic: u64,
    pub render_game_animating: u64,
    pub render_ui_animating: u64,

    pub time_clear_us: u64,
    pub time_dock_us: u64,
    pub time_drawer_us: u64,
    pub time_game_us: u64,
    pub time_buf_create_us: u64,
    pub time_commit_us: u64,
    pub time_poll_blocked_us: u64,
    pub buffer_addrs: HashSet<usize>,
}

impl LoopProfiler {
    pub fn new() -> Self {
        let enabled = std::env::var_os("CURVED_SIDEBAR_PROFILE").is_some();
        Self {
            enabled,
            window_start: Instant::now(),
            iterations: 0,
            frames: 0,
            timeout_sum: 0,
            timeout_min: i32::MAX,
            timeout_max: i32::MIN,
            timeout_count: 0,
            wake_timeout: 0,
            wake_timeout_caret: 0,
            wake_timeout_game: 0,
            wake_timeout_other: 0,
            wake_wayland: 0,
            wake_notifier: 0,
            wake_key_repeat: 0,
            wake_window_poller: 0,
            wake_physics_accumulator: 0,
            render_input: 0,
            render_win_changed: 0,
            render_retract: 0,
            render_wallpaper: 0,
            render_output: 0,
            render_tick_game: 0,
            render_tick_other: 0,
            render_periodic: 0,
            render_game_animating: 0,
            render_ui_animating: 0,
            time_clear_us: 0,
            time_dock_us: 0,
            time_drawer_us: 0,
            time_game_us: 0,
            time_buf_create_us: 0,
            time_commit_us: 0,
            time_poll_blocked_us: 0,
            buffer_addrs: HashSet::new(),
        }
    }
}

impl Default for LoopProfiler {
    fn default() -> Self {
        Self::new()
    }
}

impl LoopProfiler {
    pub fn record_timeout(&mut self, timeout: i32) {
        if !self.enabled {
            return;
        }
        self.timeout_sum += timeout.max(0) as u64;
        self.timeout_min = self.timeout_min.min(timeout);
        self.timeout_max = self.timeout_max.max(timeout);
        self.timeout_count += 1;
    }

    pub fn maybe_report(&mut self) {
        if !self.enabled {
            return;
        }
        let elapsed = self.window_start.elapsed();
        if elapsed < Duration::from_secs(1) {
            return;
        }
        let secs = elapsed.as_secs_f64();
        let iters_per_sec = self.iterations as f64 / secs;
        let frames_per_sec = self.frames as f64 / secs;
        let avg_timeout = if self.timeout_count > 0 {
            self.timeout_sum as f64 / self.timeout_count as f64
        } else {
            0.0
        };
        let f_count = self.frames.max(1) as f64;
        eprintln!(
            "[PROFILE] sec={:.2}: iters={:.1}/s, frames={:.1}/s, timeout_avg={:.1}ms (min={}, max={})",
            secs,
            iters_per_sec,
            frames_per_sec,
            avg_timeout,
            if self.timeout_min == i32::MAX { 0 } else { self.timeout_min },
            if self.timeout_max == i32::MIN { 0 } else { self.timeout_max },
        );
        eprintln!(
            "[PROFILE] Wakeups (/s): timeout={:.1} (caret={:.1}, game={:.1}, other={:.1}), wayland={:.1}, notifier={:.1}, key_repeat={:.1}, win_poller={:.1}, physics={:.1}",
            self.wake_timeout as f64 / secs,
            self.wake_timeout_caret as f64 / secs,
            self.wake_timeout_game as f64 / secs,
            self.wake_timeout_other as f64 / secs,
            self.wake_wayland as f64 / secs,
            self.wake_notifier as f64 / secs,
            self.wake_key_repeat as f64 / secs,
            self.wake_window_poller as f64 / secs,
            self.wake_physics_accumulator as f64 / secs,
        );
        eprintln!(
            "[PROFILE] Renders (/s): input={:.1}, win_changed={:.1}, retract={:.1}, wp={:.1}, output={:.1}, tick_game={:.1}, tick_other={:.1}, periodic={:.1}, game_anim={:.1}, ui_anim={:.1}",
            self.render_input as f64 / secs,
            self.render_win_changed as f64 / secs,
            self.render_retract as f64 / secs,
            self.render_wallpaper as f64 / secs,
            self.render_output as f64 / secs,
            self.render_tick_game as f64 / secs,
            self.render_tick_other as f64 / secs,
            self.render_periodic as f64 / secs,
            self.render_game_animating as f64 / secs,
            self.render_ui_animating as f64 / secs,
        );
        let k_spawns = KDOTOOL_SPAWNS.swap(0, std::sync::atomic::Ordering::Relaxed);
        let w_changes = WINDOW_LIST_CHANGES.swap(0, std::sync::atomic::Ordering::Relaxed);
        eprintln!(
            "[PROFILE] External: kdotool_spawns={:.2}/s, window_list_changes={}/{}s",
            k_spawns as f64 / secs, w_changes, secs as u64
        );
        eprintln!(
            "[PROFILE] distinct_buffers_seen={} (recycling: {})",
            self.buffer_addrs.len(),
            self.buffer_addrs.len() <= 4
        );
        eprintln!(
            "[PROFILE] Stages (avg per frame):\n  buf_create: {:.1} us\n  clear(fill 0): {:.1} us\n  dock_draw: {:.1} us\n  drawer_draw: {:.1} us (of which game_render: {:.1} us)\n  commit: {:.1} us\n  poll_blocked: {:.1} ms/sec",
            self.time_buf_create_us as f64 / f_count,
            self.time_clear_us as f64 / f_count,
            self.time_dock_us as f64 / f_count,
            self.time_drawer_us as f64 / f_count,
            self.time_game_us as f64 / f_count,
            self.time_commit_us as f64 / f_count,
            (self.time_poll_blocked_us as f64 / 1000.0) / secs,
        );
        let g_hits = crate::widgets::draw::GLYPH_CACHE_HITS.load(std::sync::atomic::Ordering::Relaxed);
        let g_misses = crate::widgets::draw::GLYPH_CACHE_MISSES.load(std::sync::atomic::Ordering::Relaxed);
        let g_total = g_hits + g_misses;
        let g_rate = if g_total > 0 { (g_hits as f64 / g_total as f64) * 100.0 } else { 0.0 };
        eprintln!(
            "[PROFILE] Glyph cache: hits={}, misses={}, hit_rate={:.2}%",
            g_hits, g_misses, g_rate
        );

        self.window_start = Instant::now();
        self.iterations = 0;
        self.frames = 0;
        self.timeout_sum = 0;
        self.timeout_min = i32::MAX;
        self.timeout_max = i32::MIN;
        self.timeout_count = 0;
        self.wake_timeout = 0;
        self.wake_timeout_caret = 0;
        self.wake_timeout_game = 0;
        self.wake_timeout_other = 0;
        self.wake_wayland = 0;
        self.wake_notifier = 0;
        self.wake_key_repeat = 0;
        self.wake_window_poller = 0;
        self.wake_physics_accumulator = 0;
        self.render_input = 0;
        self.render_win_changed = 0;
        self.render_retract = 0;
        self.render_wallpaper = 0;
        self.render_output = 0;
        self.render_tick_game = 0;
        self.render_tick_other = 0;
        self.render_periodic = 0;
        self.render_game_animating = 0;
        self.render_ui_animating = 0;
        self.time_clear_us = 0;
        self.time_dock_us = 0;
        self.time_drawer_us = 0;
        self.time_game_us = 0;
        self.time_buf_create_us = 0;
        self.time_commit_us = 0;
        self.time_poll_blocked_us = 0;
    }
}

#[derive(Clone, Debug)]
pub struct EmptyWakeGuard {
    pub consecutive_empty: u32,
    pub window_start: Instant,
    pub last_warn: Option<Instant>,
    pub backoff_active: bool,
}

impl EmptyWakeGuard {
    pub fn new() -> Self {
        Self {
            consecutive_empty: 0,
            window_start: Instant::now(),
            last_warn: None,
            backoff_active: false,
        }
    }

    pub fn record_wake(&mut self, rendered: bool, now: Instant, profile_enabled: bool) {
        if rendered {
            self.consecutive_empty = 0;
            self.window_start = now;
            self.backoff_active = false;
            return;
        }

        if now.saturating_duration_since(self.window_start) > Duration::from_millis(100) {
            self.consecutive_empty = 0;
            self.window_start = now;
            self.backoff_active = false;
        }

        self.consecutive_empty += 1;
        if self.consecutive_empty > 20 {
            self.backoff_active = true;
            if profile_enabled {
                let should_warn = match self.last_warn {
                    Some(last) => now.saturating_duration_since(last) >= Duration::from_secs(60),
                    None => true,
                };
                if should_warn {
                    eprintln!("[SIDEBAR WARN] High frequency empty wakes (> 20 in 100ms), backing off poll timeout by 10ms");
                    self.last_warn = Some(now);
                }
            }
        }
    }

    pub fn adjust_timeout(&self, timeout_ms: i32) -> i32 {
        if self.backoff_active {
            timeout_ms.max(10)
        } else {
            timeout_ms
        }
    }
}

impl Default for EmptyWakeGuard {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PacingState {
    pub frame_pending: bool,
    pub frame_pending_since: Option<Instant>,
    pub last_frame_rendered: Instant,
    pub ui_animating: bool,
    pub game_schedule: games::Schedule,
    pub frame_cap: u32,
    pub needs_redraw: bool,
    pub idle_timeout: Duration,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NextAction {
    pub render_now: bool,
    pub poll_timeout: Duration,
    pub drop_lost_frame: bool,
}

pub fn frame_interval_from_cap(cap: u32) -> Duration {
    let capped = cap.clamp(30, 60);
    let snapped = if capped < 45 { 30 } else { 60 };
    Duration::from_nanos((1_000_000_000.0 / snapped as f64).round() as u64)
}

pub fn check_frame_callback_timeout(
    frame_pending: bool,
    frame_pending_since: Option<Instant>,
    now: Instant,
    timeout: Duration,
) -> bool {
    if !frame_pending {
        return false;
    }
    match frame_pending_since {
        Some(since) => now.saturating_duration_since(since) >= timeout,
        None => true,
    }
}

pub fn next_action(mut state: PacingState, now: Instant) -> NextAction {
    let mut drop_lost_frame = false;
    if check_frame_callback_timeout(
        state.frame_pending,
        state.frame_pending_since,
        now,
        Duration::from_millis(100),
    ) {
        state.frame_pending = false;
        drop_lost_frame = true;
    }

    let is_game_animating = matches!(state.game_schedule, games::Schedule::Animating);
    let is_animating = state.ui_animating || is_game_animating;

    let target_interval = if state.ui_animating {
        Duration::from_millis(16) // 60 FPS fixed spring cadence
    } else if is_game_animating {
        frame_interval_from_cap(state.frame_cap)
    } else {
        Duration::ZERO
    };

    let elapsed = now.saturating_duration_since(state.last_frame_rendered);

    if is_animating {
        if state.frame_pending {
            // Waiting for compositor to present previous buffer.
            // Compositor presentation will wake poll via Wayland socket POLLIN.
            // Timeout guards against a lost frame callback (100ms deadline).
            let lost_rem = match state.frame_pending_since {
                Some(since) => Duration::from_millis(100).saturating_sub(now.saturating_duration_since(since)),
                None => Duration::from_millis(100),
            };
            return NextAction {
                render_now: false,
                poll_timeout: lost_rem.max(Duration::from_millis(1)),
                drop_lost_frame,
            };
        }

        // Allow a small jitter tolerance (2ms) so compositor frame callbacks arriving
        // at nominal refresh intervals (e.g. 16.6ms or 33.3ms) don't slip into the next
        // vblank cycle due to sub-millisecond scheduling jitter.
        let tolerance = Duration::from_millis(2);
        if elapsed + tolerance >= target_interval {
            return NextAction {
                render_now: true,
                poll_timeout: Duration::ZERO,
                drop_lost_frame,
            };
        } else {
            let rem = target_interval.saturating_sub(elapsed + tolerance);
            return NextAction {
                render_now: false,
                poll_timeout: rem,
                drop_lost_frame,
            };
        }
    }

    // Not animating: only render if needs_redraw is set and compositor is ready
    if state.needs_redraw {
        if state.frame_pending {
            let lost_rem = match state.frame_pending_since {
                Some(since) => Duration::from_millis(100).saturating_sub(now.saturating_duration_since(since)),
                None => Duration::from_millis(100),
            };
            return NextAction {
                render_now: false,
                poll_timeout: lost_rem.max(Duration::from_millis(1)),
                drop_lost_frame,
            };
        } else {
            return NextAction {
                render_now: true,
                poll_timeout: Duration::ZERO,
                drop_lost_frame,
            };
        }
    }

    // Idle: no render
    let timeout = match state.game_schedule {
        games::Schedule::WakeAfter(dur) => dur.max(Duration::from_millis(1)).min(state.idle_timeout),
        _ => state.idle_timeout,
    };

    NextAction {
        render_now: false,
        poll_timeout: timeout,
        drop_lost_frame,
    }
}

const TAB_WIDTH: f32 = 52.0;
const SURFACE_WIDTH: u32 = 340;
const HANDLE_WIDTH: f32 = 5.0;
const HANDLE_HEIGHT: f32 = 34.0;
const TRIGGER_HIT_WIDTH: f32 = 6.0;
const FILLET_SIZE: f32 = 22.0;
const ITEM_SIZE: f32 = 36.0;
const ITEM_GAP: f32 = 6.0;
const BORDER_WIDTH: f32 = 1.8;
const RETRACT_DELAY_MS: u64 = 2000;

pub fn spawn_detached(mut cmd: std::process::Command) {
    match cmd.spawn() {
        Ok(mut child) => {
            std::thread::spawn(move || {
                let _ = child.wait();
            });
        }
        Err(e) => {
            eprintln!("[SIDEBAR] Failed to spawn process: {e}");
        }
    }
}

fn launch_app(cmd: &[String]) {
    if cmd.is_empty() {
        return;
    }
    println!("[SIDEBAR] Spawning application: {:?}", cmd);
    let unit_name = format!(
        "app-dock-{}-{}",
        cmd[0].replace('/', "_"),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis()
    );

    let mut command = std::process::Command::new("systemd-run");
    command.args(["--user", "--slice=app.slice", "--unit", &unit_name]);
    command.args(cmd);

    match command.spawn() {
        Ok(mut child) => {
            std::thread::spawn(move || {
                let _ = child.wait();
            });
        }
        Err(e) => {
            eprintln!("[SIDEBAR] systemd-run failed ({e}), falling back to direct spawn...");
            let mut direct = std::process::Command::new(&cmd[0]);
            direct.args(&cmd[1..]);
            spawn_detached(direct);
        }
    }
}

fn matches_pinned(window_class: &str, match_classes: &[String]) -> bool {
    let c = window_class.to_lowercase();
    // Steam games are independent
    if match_classes.iter().any(|m| m == "steam") && c.starts_with("steam_app_") {
        return false;
    }
    // Dolphin emulator should not match dolphin file manager
    if match_classes.iter().any(|m| m == "dolphin") && c.contains("emu") {
        return false;
    }

    match_classes.iter().any(|m| {
        let target = m.to_lowercase();
        c == target
            || c == format!("org.kde.{target}")
            || c == format!("org.gnome.{target}")
            || c.ends_with(&format!(".{target}"))
            || c.starts_with(&format!("{target}-"))
            || c.starts_with(&format!("{target}."))
    })
}

struct DesktopIconEntry {
    stem_lower: String,
    last_seg_lower: String,
    wm_class_lower: String,
    name_lower: String,
    icon: String,
}

fn desktop_icon_index() -> &'static [DesktopIconEntry] {
    static INDEX: std::sync::OnceLock<Vec<DesktopIconEntry>> = std::sync::OnceLock::new();
    INDEX.get_or_init(|| {
        let mut dirs: Vec<PathBuf> = Vec::new();
        if let Some(home_dir) = paths::home_dir() {
            let data_home = std::env::var_os("XDG_DATA_HOME")
                .filter(|p| !p.is_empty())
                .map(PathBuf::from)
                .unwrap_or_else(|| home_dir.join(".local/share"));
            dirs.push(data_home.join("applications"));
            dirs.push(data_home.join("flatpak/exports/share/applications"));
        }
        let data_dirs_raw = std::env::var("XDG_DATA_DIRS")
            .ok()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "/usr/local/share:/usr/share".to_string());
        for base in data_dirs_raw.split(':').filter(|s| !s.is_empty()) {
            dirs.push(PathBuf::from(base).join("applications"));
        }
        // Always include Flatpak system exports and Snap even if XDG_DATA_DIRS is stripped
        for extra in [
            "/var/lib/flatpak/exports/share/applications",
            "/var/lib/snapd/desktop/applications",
            "/usr/local/share/applications",
            "/usr/share/applications",
        ] {
            let p = PathBuf::from(extra);
            if !dirs.contains(&p) {
                dirs.push(p);
            }
        }

        let mut entries = Vec::new();
        for dir in dirs {
            let Ok(rd) = std::fs::read_dir(&dir) else {
                continue;
            };
            for ent in rd.flatten() {
                let path = ent.path();
                if path.extension().and_then(|e| e.to_str()) != Some("desktop") {
                    continue;
                }
                let Ok(content) = std::fs::read_to_string(&path) else {
                    continue;
                };
                let stem_lower = path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("")
                    .to_lowercase();
                let last_seg_lower = stem_lower
                    .split('.')
                    .last()
                    .unwrap_or(&stem_lower)
                    .to_string();
                let mut in_entry = false;
                let mut icon = None;
                let mut wm_class = String::new();
                let mut name = String::new();
                for line in content.lines() {
                    let t = line.trim();
                    if t == "[Desktop Entry]" {
                        in_entry = true;
                        continue;
                    }
                    if t.starts_with('[') && t.ends_with(']') {
                        if in_entry {
                            break;
                        }
                        continue;
                    }
                    if !in_entry {
                        continue;
                    }
                    if let Some(val) = t.strip_prefix("Icon=") {
                        let v = val.trim();
                        if !v.is_empty() {
                            icon = Some(v.to_string());
                        }
                    } else if let Some(val) = t.strip_prefix("StartupWMClass=") {
                        wm_class = val.trim().to_lowercase();
                    } else if let Some(val) = t.strip_prefix("Name=") {
                        if name.is_empty() {
                            name = val.trim().to_lowercase();
                        }
                    }
                }
                if let Some(icon) = icon {
                    entries.push(DesktopIconEntry {
                        stem_lower,
                        last_seg_lower,
                        wm_class_lower: wm_class,
                        name_lower: name,
                        icon,
                    });
                }
            }
        }
        entries
    })
}

fn resolve_icons_from_desktop(app_class: &str) -> Vec<String> {
    let lower = app_class.to_lowercase();
    let last_seg = lower.split('.').last().unwrap_or(&lower);
    let idx = desktop_icon_index();
    let mut exact = Vec::new();
    let mut wm = Vec::new();
    let mut seg = Vec::new();
    for e in idx {
        if e.stem_lower == lower {
            exact.push(e.icon.clone());
        } else if !e.wm_class_lower.is_empty() && e.wm_class_lower == lower {
            wm.push(e.icon.clone());
        } else if e.last_seg_lower == lower || e.last_seg_lower == last_seg || e.name_lower == lower {
            seg.push(e.icon.clone());
        }
    }
    exact.extend(wm);
    exact.extend(seg);
    exact
}

fn collect_icon_dirs() -> Vec<PathBuf> {
    let mut icon_dirs: Vec<PathBuf> = Vec::new();
    // 1. User-overridable icons directory (drop `<name>.svg` or `<name>.png` here to replace any icon)
    icon_dirs.push(paths::icons_dir());

    // 2. XDG_DATA_HOME / ~/.local/share icons (including Flatpak user exports)
    if let Some(home_dir) = paths::home_dir() {
        let data_home = std::env::var_os("XDG_DATA_HOME")
            .filter(|p| !p.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| home_dir.join(".local/share"));
        for sub in [
            "icons",
            "icons/hicolor/256x256/apps",
            "icons/hicolor/128x128/apps",
            "icons/hicolor/64x64/apps",
            "icons/hicolor/48x48/apps",
            "icons/hicolor/32x32/apps",
            "icons/hicolor/scalable/apps",
            "flatpak/exports/share/icons/hicolor/scalable/apps",
            "flatpak/exports/share/icons/hicolor/256x256/apps",
            "flatpak/exports/share/icons/hicolor/128x128/apps",
            "flatpak/exports/share/icons/hicolor/64x64/apps",
            "flatpak/exports/share/icons/hicolor/48x48/apps",
        ] {
            icon_dirs.push(data_home.join(sub));
        }
        icon_dirs.push(home_dir.join(".config/heroic/icons"));
    }

    // 3. XDG_DATA_DIRS + unconditional Flatpak system & Snap export dirs
    let mut base_dirs: Vec<String> = std::env::var("XDG_DATA_DIRS")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".to_string())
        .split(':')
        .filter(|s| !s.is_empty())
        .map(String::from)
        .collect();
    for extra in [
        "/var/lib/flatpak/exports/share",
        "/var/lib/snapd/desktop",
        "/usr/local/share",
        "/usr/share",
    ] {
        if !base_dirs.iter().any(|b| b == extra) {
            base_dirs.push(extra.to_string());
        }
    }

    let theme_subdirs = [
        "icons/hicolor/scalable/apps",
        "icons/hicolor/128x128/apps",
        "icons/hicolor/256x256/apps",
        "icons/hicolor/64x64/apps",
        "icons/hicolor/48x48/apps",
        "icons/breeze/apps/48",
        "icons/breeze-dark/apps/48",
        "icons/Adwaita/scalable/apps",
        "icons/Adwaita/48x48/apps",
        "icons/Papirus/48x48/apps",
        "icons/Papirus-Dark/48x48/apps",
        "icons/hicolor/32x32/apps",
        "icons",
        "pixmaps",
    ];
    for base in &base_dirs {
        let base_path = PathBuf::from(base);
        for sub in &theme_subdirs {
            icon_dirs.push(base_path.join(sub));
        }
    }
    icon_dirs
}

fn find_app_icon_paths(app_class: &str) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let direct = PathBuf::from(app_class);
    if direct.is_file() {
        found.push(direct);
        return found;
    }

    let lower = app_class.to_lowercase();
    let mut candidates: Vec<String> = Vec::new();
    // 1. Always check user override name directly first
    candidates.push(app_class.to_string());
    // 2. Resolve exact Icon= name/path from .desktop entries (fixes Flatpak/case/StartupWMClass mismatch)
    for icon in resolve_icons_from_desktop(app_class) {
        let p = PathBuf::from(&icon);
        if p.is_file() {
            if !found.contains(&p) {
                found.push(p);
            }
        } else if !candidates.contains(&icon) {
            candidates.push(icon);
        }
    }
    // 3. Common normalized name variants
    for v in [
        lower.clone(),
        lower.replace("org.kde.", ""),
        lower.replace("org.gnome.", ""),
        format!("org.kde.{}", lower),
        lower.split('-').next().unwrap_or(&lower).to_string(),
        lower.split('.').last().unwrap_or(&lower).to_string(),
    ] {
        if !v.is_empty() && !candidates.contains(&v) {
            candidates.push(v);
        }
    }

    let icon_dirs = collect_icon_dirs();

    // Fast exact match across all dirs (SVG/PNG preferred)
    for name in &candidates {
        for dir in &icon_dirs {
            for ext in &[".svg", ".png", ".jpg", ".jpeg", ".ico"] {
                let p = dir.join(format!("{name}{ext}"));
                if p.is_file() && !found.contains(&p) {
                    found.push(p);
                }
            }
            let direct_p = dir.join(name);
            if direct_p.is_file() && !found.contains(&direct_p) {
                found.push(direct_p);
            }
        }
    }

    // Case-insensitive fallback if exact lookup found nothing (e.g. "sober" vs "org.vinegarhq.Sober.svg")
    if found.is_empty() {
        let target_lower: Vec<String> = candidates.iter().map(|c| c.to_lowercase()).collect();
        for dir in &icon_dirs {
            let Ok(rd) = std::fs::read_dir(dir) else {
                continue;
            };
            for ent in rd.flatten() {
                let p = ent.path();
                if !p.is_file() {
                    continue;
                }
                let ext = p
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(|e| e.to_lowercase())
                    .unwrap_or_default();
                if !matches!(ext.as_str(), "svg" | "png" | "jpg" | "jpeg" | "ico") {
                    continue;
                }
                let stem = p
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("")
                    .to_lowercase();
                let last_seg = stem.split('.').last().unwrap_or(&stem);
                if target_lower.iter().any(|t| t == &stem || t == last_seg) && !found.contains(&p) {
                    found.push(p);
                }
            }
            if !found.is_empty() {
                break;
            }
        }
    }

    found
}

#[cfg(test)]
fn find_app_icon_path(app_class: &str) -> Option<PathBuf> {
    find_app_icon_paths(app_class).into_iter().next()
}

fn tint_pixmap_to_palette(src: &tiny_skia::Pixmap, palette: &NeobrutalistPalette) -> tiny_skia::Pixmap {
    let w = src.width();
    let h = src.height();
    let Some(mut out) = tiny_skia::Pixmap::new(w, h) else {
        return src.clone();
    };

    let pr = palette.accent_primary.red();
    let pg = palette.accent_primary.green();
    let pb = palette.accent_primary.blue();

    let sr = palette.accent_secondary.red();
    let sg = palette.accent_secondary.green();
    let sb = palette.accent_secondary.blue();

    // Keep full contrast so internal icon details (eyes, swirls, logos) never wash out into blobs
    let hr = (pr * 0.85 + 0.15).clamp(0.0, 1.0);
    let hg = (pg * 0.85 + 0.15).clamp(0.0, 1.0);
    let hb = (pb * 0.85 + 0.15).clamp(0.0, 1.0);

    let dr = sr * 0.18;
    let dg = sg * 0.18;
    let db = sb * 0.18;

    for (dst_px, src_px) in out.pixels_mut().iter_mut().zip(src.pixels().iter()) {
        let a = src_px.alpha();
        if a == 0 {
            *dst_px = PremultipliedColorU8::TRANSPARENT;
            continue;
        }
        let af = a as f32 / 255.0;
        let r = (src_px.red() as f32 / 255.0 / af).clamp(0.0, 1.0);
        let g = (src_px.green() as f32 / 255.0 / af).clamp(0.0, 1.0);
        let b = (src_px.blue() as f32 / 255.0 / af).clamp(0.0, 1.0);

        // Contrast-preserving perceptual luminance
        let lum = (0.299 * r + 0.587 * g + 0.114 * b).clamp(0.0, 1.0);
        let t = lum.powf(1.35).clamp(0.0, 1.0);

        let (tr, tg, tb) = if t < 0.65 {
            let k = t / 0.65;
            (dr + (pr - dr) * k, dg + (pg - dg) * k, db + (pb - db) * k)
        } else {
            let k = (t - 0.65) / 0.35;
            (pr + (hr - pr) * k, pg + (hg - pg) * k, pb + (hb - pb) * k)
        };

        let r8 = (tr * af * 255.0).round().clamp(0.0, a as f32) as u8;
        let g8 = (tg * af * 255.0).round().clamp(0.0, a as f32) as u8;
        let b8 = (tb * af * 255.0).round().clamp(0.0, a as f32) as u8;
        *dst_px = PremultipliedColorU8::from_rgba(r8, g8, b8, a)
            .unwrap_or(PremultipliedColorU8::TRANSPARENT);
    }
    out
}

fn load_app_pixmap(app_class: &str) -> Option<tiny_skia::Pixmap> {
    for path in find_app_icon_paths(app_class) {
        let Some(ext) = path.extension().and_then(|e| e.to_str()).map(|e| e.to_lowercase()) else {
            continue;
        };

        if ext == "svg" {
            if let Ok(data) = std::fs::read(&path) {
                let opt = resvg::usvg::Options::default();
                if let Ok(tree) = resvg::usvg::Tree::from_data(&data, &opt) {
                    let target_w = 28;
                    let target_h = 28;
                    if let Some(mut pixmap) = tiny_skia::Pixmap::new(target_w, target_h) {
                        let w = tree.size().width();
                        let h = tree.size().height();
                        if w > 0.0 && h > 0.0 {
                            let sx = target_w as f32 / w;
                            let sy = target_h as f32 / h;
                            let transform = Transform::from_scale(sx, sy);
                            resvg::render(&tree, transform, &mut pixmap.as_mut());
                            return Some(pixmap);
                        }
                    }
                }
            }
        } else if ext == "png" || ext == "jpg" || ext == "jpeg" || ext == "ico" {
            let decoded = if let Ok(reader) = image::ImageReader::open(&path) {
                reader.with_guessed_format().ok().and_then(|r| r.decode().ok())
            } else {
                None
            };

            if let Some(img) = decoded {
                let resized = img.resize_exact(28, 28, image::imageops::FilterType::Triangle).to_rgba8();
                if let Some(mut pixmap) = tiny_skia::Pixmap::new(28, 28) {
                    for (x, y, pixel) in resized.enumerate_pixels() {
                        let p = PremultipliedColorU8::from_rgba(pixel[0], pixel[1], pixel[2], pixel[3])
                            .unwrap_or(PremultipliedColorU8::TRANSPARENT);
                        pixmap.pixels_mut()[(y * 28 + x) as usize] = p;
                    }
                    return Some(pixmap);
                }
            }
        }
    }
    None
}

fn draw_fallback_icon(
    pixmap: &mut PixmapMut,
    _name: &str,
    cx: f32,
    cy: f32,
    highlighted: bool,
    alpha: f32,
    transform: Transform,
) {
    let r = 5.0;
    let size = 20.0;
    let x = cx - size / 2.0;
    let y = cy - size / 2.0;

    let mut pb = PathBuilder::new();
    pb.move_to(x + r, y);
    pb.line_to(x + size - r, y);
    pb.quad_to(x + size, y, x + size, y + r);
    pb.line_to(x + size, y + size - r);
    pb.quad_to(x + size, y + size, x + size - r, y + size);
    pb.line_to(x + r, y + size);
    pb.quad_to(x, y + size, x, y + size - r);
    pb.line_to(x, y + r);
    pb.quad_to(x, y, x + r, y);
    pb.close();

    if let Some(path) = pb.finish() {
        let mut tile_paint = Paint::default();
        tile_paint.anti_alias = true;
        let base_a = if highlighted { 45.0 } else { 25.0 };
        tile_paint.set_color_rgba8(255, 255, 255, (base_a * alpha) as u8);
        pixmap.fill_path(&path, &tile_paint, FillRule::Winding, transform, None);

        let mut stroke_paint = Paint::default();
        stroke_paint.anti_alias = true;
        stroke_paint.set_color_rgba8(255, 255, 255, (120.0 * alpha) as u8);
        let mut s = Stroke::default();
        s.width = 1.2;
        pixmap.stroke_path(&path, &stroke_paint, &s, transform, None);
    }

    let tb = Rect::from_xywh(cx - 6.0, cy - 6.0, 12.0, 2.5).unwrap();
    let p1 = Rect::from_xywh(cx - 6.0, cy - 2.0, 5.0, 8.0).unwrap();
    let p2 = Rect::from_xywh(cx + 1.0, cy - 2.0, 5.0, 8.0).unwrap();
    let mut ip = Paint::default();
    ip.anti_alias = true;
    if highlighted {
        ip.set_color_rgba8(255, 255, 255, (240.0 * alpha) as u8);
    } else {
        ip.set_color_rgba8(218, 226, 240, (200.0 * alpha) as u8);
    }
    pixmap.fill_rect(tb, &ip, transform, None);
    pixmap.fill_rect(p1, &ip, transform, None);
    pixmap.fill_rect(p2, &ip, transform, None);
}

pub fn compute_item_metrics_pure(total_items: usize, unpinned_count: usize, screen_height: f32) -> (f32, f32) {
    let n = total_items.max(1) as f32;
    let divider_extra = 8.0 + if unpinned_count > 0 { 8.0 } else { 0.0 };
    let max_tab_height = (screen_height - 2.0 * (FILLET_SIZE + 12.0)).max(120.0);
    let max_content_height = max_tab_height - 24.0 - divider_extra;

    let needed_unscaled = n * ITEM_SIZE + (n - 1.0).max(0.0) * ITEM_GAP;
    if needed_unscaled <= max_content_height || max_content_height <= 0.0 {
        return (ITEM_SIZE, ITEM_GAP);
    }

    let effective_slots = n + (n - 1.0).max(0.0) / 6.0;
    let scaled_size = (max_content_height / effective_slots).min(ITEM_SIZE).max(4.0);
    let scaled_gap = scaled_size / 6.0;
    (scaled_size, scaled_gap)
}

pub fn compute_target_tab_height_pure(total_items: usize, unpinned_count: usize, screen_height: f32) -> f32 {
    let (item_size, item_gap) = compute_item_metrics_pure(total_items, unpinned_count, screen_height);
    let n = total_items as f32;
    let divider_extra = 8.0 + if unpinned_count > 0 { 8.0 } else { 0.0 };
    let content_height = n * item_size + (n - 1.0).max(0.0) * item_gap + divider_extra;
    let max_tab_height = (screen_height - 2.0 * (FILLET_SIZE + 12.0)).max(120.0);
    (content_height + 24.0).min(max_tab_height)
}

pub fn compute_layout_pure(tab_height: f32, screen_height: f32) -> (f32, f32, f32) {
    let min_tab_y = FILLET_SIZE + 12.0;
    let max_tab_bottom = (screen_height - FILLET_SIZE - 12.0).max(min_tab_y + 10.0);
    let ideal_tab_y = (screen_height - tab_height) / 2.0;
    let max_y = (max_tab_bottom - tab_height).max(min_tab_y);
    let tab_y = ideal_tab_y.clamp(min_tab_y, max_y);
    let content_height = (tab_height - 24.0).max(0.0);
    (tab_y, tab_height, content_height)
}

pub fn compute_item_rect_pure(
    index: usize,
    pinned_count: usize,
    unpinned_count: usize,
    tab_y: f32,
    item_size: f32,
    item_gap: f32,
) -> Rect {
    let start_y = tab_y + 12.0;
    let mut divider_offset = 0.0;
    if index > 0 {
        divider_offset += 8.0;
    }
    if index >= pinned_count && unpinned_count > 0 {
        divider_offset += 8.0;
    }
    let y = start_y + index as f32 * (item_size + item_gap) + divider_offset;
    let x = (TAB_WIDTH - item_size) / 2.0 - 1.0;
    Rect::from_xywh(x, y, item_size, item_size).unwrap()
}

impl CurvedSidebar {
    pub fn is_ui_settled(&self) -> bool {
        let (item_size, _) = self.compute_item_metrics();
        let dock_reveal_settled = (self.revealed_progress - self.target_progress).abs() < 0.005
            && self.revealed_velocity.abs() < 0.005;
        let dock_height_settled = (self.current_tab_height - self.target_tab_height).abs() < 0.5
            && self.tab_height_velocity.abs() < 0.5;
        let hover_pill_settled = (self.hover_pill_y - self.hover_pill_target_y).abs() < 0.5
            && (self.hover_pill_opacity - self.hover_pill_target_opacity).abs() < 0.02
            && (self.hover_pill_opacity < 0.01 || (self.hover_pill_h - item_size).abs() < 0.5);
        let active_pill_settled = (self.active_pill_y - self.active_pill_target_y).abs() < 0.5
            && (self.active_pill_opacity - self.active_pill_target_opacity).abs() < 0.02
            && (self.active_pill_opacity < 0.01 || (self.active_pill_h - item_size).abs() < 0.5);
        let keypress_settled = self.key_press_states.values().all(|s| s.phase == 0 || ((s.scale - 1.0).abs() < 0.01 && s.velocity.abs() < 0.01));
        let divider2_settled = {
            let target_div2 = if !self.unpinned_items.is_empty() { 1.0 } else { 0.0 };
            (self.divider2_opacity - target_div2).abs() < 0.02
        };
        let unpinned_fade_settled = self.unpinned_items.iter().all(|it| (it.entry_progress - 1.0).abs() < 0.02);

        let drawer_settled = self.widgets.is_settled();

        dock_reveal_settled
            && dock_height_settled
            && hover_pill_settled
            && active_pill_settled
            && keypress_settled
            && divider2_settled
            && unpinned_fade_settled
            && drawer_settled
    }

    pub fn set_redraw(&mut self, reason: &'static str) {
        self.needs_redraw = true;
        self.last_redraw_reason = Some(reason);
    }

    pub fn compute_idle_timeout(&self, now: Instant) -> (Duration, IdleCapReason) {
        let mut min_t = Duration::from_millis(2000);
        let mut reason = IdleCapReason::Base2000;

        if let Some(deadline) = self.retract_at {
            let rem = deadline.saturating_duration_since(now);
            if rem < min_t {
                min_t = rem;
                reason = IdleCapReason::Retract;
            }
        }
        if let Some(deadline) = self.widgets_retract_at {
            let rem = deadline.saturating_duration_since(now);
            if rem < min_t {
                min_t = rem;
                reason = IdleCapReason::WidgetsRetract;
            }
        }

        if let Some(fade_at) = self.widgets.scrollbar_fade_at {
            let rem = fade_at.saturating_duration_since(now).max(Duration::from_millis(1));
            if rem < min_t {
                min_t = rem;
                reason = IdleCapReason::ScrollbarFade;
            }
        }

        if self.widgets.progress >= 0.05 {
            match self.widgets.active_page {
                Page::Controls => {
                    // Exact second boundary scheduling for clock card
                    let now_sys = std::time::SystemTime::now();
                    let subsecond_millis = now_sys
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.subsec_millis())
                        .unwrap_or(0);
                    let millis_to_next_sec = (1000 - subsecond_millis).max(1);
                    let rem = Duration::from_millis(millis_to_next_sec as u64);
                    if rem < min_t {
                        min_t = rem;
                        reason = IdleCapReason::ClockSecond;
                    }

                    if self.widgets.is_media_playing() {
                        let rem_media = Duration::from_millis(250);
                        if rem_media < min_t {
                            min_t = rem_media;
                            reason = IdleCapReason::MediaPlayback;
                        }
                    }
                    if let Some(cards) = self.widgets.cards.get(&Page::Controls) {
                        if cards.iter().any(|c| c.as_any_vol().map_or(false, |v| v.held_button.is_some())) {
                            let rem_vol = Duration::from_millis(60);
                            if rem_vol < min_t {
                                min_t = rem_vol;
                                reason = IdleCapReason::MediaPlayback;
                            }
                        }
                    }
                }
                Page::Stats => {
                    if let Some(next_sample) = self.next_stats_sample {
                        let rem = next_sample.saturating_duration_since(now);
                        if rem < min_t {
                            min_t = rem;
                            reason = IdleCapReason::StatsSample;
                        }
                    }
                }
                Page::Fun => {
                    let sched = self.widgets.game_schedule();
                    if let games::Schedule::WakeAfter(dur) = sched {
                        let dur = dur.max(Duration::from_millis(1));
                        if dur < min_t {
                            min_t = dur;
                            reason = IdleCapReason::GameWakeAfter;
                        }
                    }
                }
                _ => {}
            }
        }

        if self.keyboard_focused {
            if let Some(repeat_at) = self.next_repeat_at {
                let rem = repeat_at.saturating_duration_since(now);
                if rem < min_t {
                    min_t = rem;
                    reason = IdleCapReason::KeyRepeat;
                }
            }
            if self.widgets.is_text_input_focused() {
                let rem = Duration::from_millis(self.widgets.time_until_caret_blink_ms() as u64);
                if rem < min_t {
                    min_t = rem;
                    reason = IdleCapReason::CaretBlink;
                }
            }
        }

        (min_t, reason)
    }

    pub fn current_poller_cadence(&self) -> PollerCadence {
        let is_pointer_near_dock = self.cursor_pos.map_or(false, |(cx, _)| cx < TAB_WIDTH as f64 + 40.0);
        let is_dock_animating = self.animating || self.revealed_velocity.abs() > 0.01;
        let is_dock_extended = self.revealed_progress > 0.01
            || self.target_progress > 0.0
            || self.widgets.is_pinned
            || self.widgets.progress > 0.01;

        if !is_dock_extended {
            PollerCadence::Slow2s
        } else if is_pointer_near_dock || is_dock_animating {
            PollerCadence::Fast250ms
        } else {
            PollerCadence::Slow2s
        }
    }

    pub fn notify_window_poller(&self, cadence: PollerCadence) {
        let (lock, cvar) = &*self.window_poller;
        if let Ok(mut state) = lock.lock() {
            let was = *state;
            *state = cadence;
            if cadence == PollerCadence::Fast250ms && was != PollerCadence::Fast250ms {
                cvar.notify_one();
            }
        }
    }

    pub fn clear_repeat(&mut self) {
        self.repeating_key = None;
        self.next_repeat_at = None;
    }

    pub fn process_key_event(&mut self, event: KeyEvent) -> (bool, bool) {
        let mut interactivity_changed = false;
        let mut do_paste = false;

        let processed = dispatch_key_event(
            self.keyboard_interactivity,
            &event,
            &self.modifiers,
            &mut self.widgets,
            &mut self.repeating_key,
            &mut self.needs_redraw,
            self.repeat_enabled,
            self.repeat_rate,
            || interactivity_changed = true,
            || do_paste = true,
        );

        if !processed {
            return (false, false);
        }

        if do_paste {
            self.services.paste_text();
        }

        let mut request_step = false;
        if interactivity_changed {
            self.update_keyboard_interactivity();
            request_step = true;
        }

        if self.repeating_key.is_some() {
            let is_game_soft_drop = self.widgets.active_page == widgets::Page::Fun
                && matches!(
                    event.keysym,
                    Keysym::Down | Keysym::s | Keysym::S
                );
            let delay_ms = if is_game_soft_drop {
                (self.repeat_delay as u64).min(120)
            } else {
                self.repeat_delay as u64
            };
            self.next_repeat_at = Some(Instant::now() + Duration::from_millis(delay_ms));
        } else {
            self.next_repeat_at = None;
        }

        (true, request_step)
    }

    pub fn update_keyboard_interactivity(&mut self) {
        let desired = desired_interactivity(self.widgets.is_pinned);
        if self.keyboard_interactivity != desired {
            let prev = self.keyboard_interactivity;
            self.keyboard_interactivity = desired;
            if let Some(ref layer) = self.layer {
                layer.set_keyboard_interactivity(desired);
                layer.commit();
            }
            if desired == KeyboardInteractivity::None {
                self.clear_repeat();
                self.widgets.unfocus_all();

                if let Some(target_wid) = focus_restore_target(
                    prev,
                    desired,
                    self.keyboard_focused,
                    self.last_active_window_wid.as_deref(),
                    &self.items,
                ) {
                    println!("[KEYBOARD] Restoring focus to previous window: {target_wid}");
                    if let Some(cmd) = self.window_backend.activate_command(&target_wid) {
                        spawn_detached(cmd);
                    }
                }
            }
        }
    }

    pub fn dispatch_service_tasks(&mut self) {
        if self.widgets.progress < 0.01 {
            self.services.stop_mic_meter();
            self.widgets.set_mic_level(0.0);
            return;
        }

        match self.widgets.active_page {
            Page::Controls => {
                // 1. Quick actions
                if let Some(cards_list) = self.widgets.cards.get_mut(&Page::Controls) {
                    for card in cards_list {
                        if let Some(quick) = card.as_any_mut_quick() {
                            if let Some(cmd) = quick.pending_command.take() {
                                self.services.run_quick_action(cmd);
                            }
                        }
                    }
                }

                // 2. Volume
                if let Some(cards_list) = self.widgets.cards.get_mut(&Page::Controls) {
                    for card in cards_list {
                        if let Some(vol) = card.as_any_mut_vol() {
                            if let Some(act) = vol.pending_action.take() {
                                match act {
                                    cards::volume::VolumeAction::SetVolume(v) => self.services.set_volume(v),
                                    cards::volume::VolumeAction::ToggleMute => self.services.toggle_mute(),
                                    cards::volume::VolumeAction::ToggleMicMute => self.services.toggle_mic_mute(),
                                }
                            }
                            if vol.needs_fetch {
                                vol.needs_fetch = false;
                                vol.in_flight = true;
                                self.services.fetch_volume();
                            }
                        }
                    }
                }

                // 3. Media
                if let Some(cards_list) = self.widgets.cards.get_mut(&Page::Controls) {
                    for card in cards_list {
                        if let Some(media) = card.as_any_mut_media() {
                            if let Some(act) = media.pending_action.take() {
                                match act {
                                    cards::media::MediaAction::PlayPause => self.services.media_play_pause(),
                                    cards::media::MediaAction::Next => self.services.media_next(),
                                    cards::media::MediaAction::Previous => self.services.media_previous(),
                                    cards::media::MediaAction::Seek(s) => self.services.media_seek(s),
                                }
                            }
                            if media.needs_fetch {
                                media.needs_fetch = false;
                                media.in_flight = true;
                                self.services.fetch_media();
                            }
                        }
                    }
                }

                // 5. Clock (uptime)
                if let Some(cards_list) = self.widgets.cards.get_mut(&Page::Controls) {
                    for card in cards_list {
                        if let Some(clock) = card.as_any_mut_clock() {
                            if clock.needs_fetch {
                                clock.needs_fetch = false;
                                clock.in_flight = true;
                                self.services.fetch_uptime();
                            }
                        }
                    }
                }

                // 6. Brightness
                if let Some(cards_list) = self.widgets.cards.get_mut(&Page::Controls) {
                    for card in cards_list {
                        if let Some(bright) = card.as_any_mut_brightness() {
                            let now = Instant::now();
                            if let Some((id, val, max)) = bright.pop_pending_write(now) {
                                self.services.set_brightness(id, val, max);
                            }
                            if bright.needs_fetch {
                                bright.needs_fetch = false;
                                bright.in_flight = true;
                                self.services.fetch_brightness();
                            }
                        }
                    }
                }

                // 7. Battery
                if let Some(cards_list) = self.widgets.cards.get_mut(&Page::Controls) {
                    for card in cards_list {
                        if let Some(bat) = card.as_any_mut_battery() {
                            if bat.needs_fetch {
                                bat.needs_fetch = false;
                                bat.in_flight = true;
                                self.services.fetch_battery();
                            }
                        }
                    }
                }

                // 8. Power Profile
                if let Some(cards_list) = self.widgets.cards.get_mut(&Page::Controls) {
                    for card in cards_list {
                        if let Some(prof) = card.as_any_mut_power_profile() {
                            if let Some(p) = prof.pending_profile.take() {
                                self.services.set_power_profile(p);
                            }
                            if prof.needs_fetch {
                                prof.needs_fetch = false;
                                prof.in_flight = true;
                                self.services.fetch_power_profile();
                            }
                        }
                    }
                }

                // 8.1 Toggles
                if let Some(cards_list) = self.widgets.cards.get_mut(&Page::Controls) {
                    for card in cards_list {
                        if let Some(tog) = card.as_any_mut_toggles() {
                            if let Some(act) = tog.pending_toggle.take() {
                                match act {
                                    WidgetAction::ToggleWifi => self.services.toggle_wifi(tog.wifi),
                                    WidgetAction::ToggleBluetooth => self.services.toggle_bluetooth(tog.bluetooth),
                                    WidgetAction::ToggleNightLight => self.services.toggle_night_light(tog.nightlight),
                                    WidgetAction::ToggleAirplane => self.services.toggle_airplane(tog.airplane),
                                    _ => {}
                                }
                            }
                            if tog.needs_fetch {
                                tog.needs_fetch = false;
                                tog.in_flight = true;
                                self.services.fetch_toggles();
                            }
                        }
                    }
                }

                // 8.2 Audio Output Switcher
                if let Some(cards_list) = self.widgets.cards.get_mut(&Page::Controls) {
                    for card in cards_list {
                        if let Some(sink) = card.as_any_mut_output_switcher() {
                            if let Some(id) = sink.pending_sink.take() {
                                self.services.set_audio_sink(id);
                            }
                            if sink.needs_fetch {
                                sink.needs_fetch = false;
                                sink.in_flight = true;
                                self.services.fetch_audio_sinks();
                            }
                        }
                    }
                }

                // 8.3 Mic Meter (sample only while drawer is visible AND mic is unmuted)
                let should_sample_mic = !self.widgets.is_mic_muted();
                if should_sample_mic {
                    self.services.start_mic_meter();
                    let level = self.services.get_mic_level();
                    self.widgets.set_mic_level(level);
                } else {
                    self.services.stop_mic_meter();
                    self.widgets.set_mic_level(0.0);
                }
            }
            Page::Stats => {
                self.services.stop_mic_meter();
                self.widgets.set_mic_level(0.0);

                // 4. System Monitor
                if let Some(cards_list) = self.widgets.cards.get_mut(&Page::Stats) {
                    for card in cards_list {
                        if let Some(sys) = card.as_any_mut_sys() {
                            if sys.needs_fetch {
                                sys.needs_fetch = false;
                                sys.in_flight = true;
                                self.services.fetch_sys_stats(sys.sys_stats.last_total, sys.sys_stats.last_idle);
                            }
                        }
                    }
                }
            }
            Page::Tools => {
                self.services.stop_mic_meter();
                self.widgets.set_mic_level(0.0);

                // 8.4 Tools: Weather, Next Event, Notifications, Clipboard
                if let Some(cards_list) = self.widgets.cards.get_mut(&Page::Tools) {
                    for card in cards_list {
                        if let Some(w) = card.as_any_mut_weather() {
                            if w.needs_fetch {
                                w.needs_fetch = false;
                                if let (Some(lat), Some(lon)) = (w.latitude, w.longitude) {
                                    w.in_flight = true;
                                    self.services.fetch_weather(lat, lon, w.units.clone(), false);
                                }
                            }
                        } else if let Some(ev) = card.as_any_mut_next_event() {
                            if ev.needs_fetch {
                                ev.needs_fetch = false;
                                if ev.is_configured() {
                                    ev.in_flight = true;
                                    self.services.fetch_next_event(ev.ics_path.clone(), ev.source.clone());
                                }
                            }
                        } else if let Some(n) = card.as_any_mut_notifications() {
                            if n.pending_clear {
                                n.pending_clear = false;
                                self.services.clear_all_notifications();
                            }
                            while let Some(id) = n.pending_dismiss.pop() {
                                self.services.dismiss_notification(id);
                            }
                        } else if let Some(clip) = card.as_any_mut_clipboard() {
                            if clip.needs_fetch {
                                clip.needs_fetch = false;
                                clip.in_flight = true;
                                self.services.fetch_clipboard();
                            }
                            if clip.pending_clear {
                                clip.pending_clear = false;
                                self.services.clear_clipboard_history();
                            }
                            if let Some(text) = clip.pending_copy.take() {
                                self.services.set_clipboard_contents(text);
                            }
                        }
                    }
                }
            }
            Page::Fun => {
                self.services.stop_mic_meter();
                self.widgets.set_mic_level(0.0);

                if let Some(cards_list) = self.widgets.cards.get_mut(&Page::Fun) {
                    for card in cards_list {
                        if let Some(gh) = card.as_any_mut_game_host() {
                            if gh.pending_save_scores {
                                gh.pending_save_scores = false;
                                self.services.save_scores(gh.scores.clone());
                            }
                        }
                    }
                }
            }
        }

        // 9. State saving (debounced 500ms)
        if self.widgets.state_dirty {
            if let Some(save_at) = self.widgets.state_save_at {
                if Instant::now() >= save_at {
                    self.widgets.state_dirty = false;
                    self.widgets.state_save_at = None;
                    self.services.save_state(self.widgets.app_state.clone());
                }
            }
        }

        // 7. Live config reload (check mtime every 2s while drawer is visible)
        if self.widgets.progress >= 0.01 {
            let now = Instant::now();
            if now.duration_since(self.last_config_check) >= Duration::from_secs(2) {
                self.last_config_check = now;
                let cfg_path = paths::config_path();
                if let Ok(meta) = std::fs::metadata(&cfg_path) {
                    if let Ok(mtime) = meta.modified() {
                        if self.last_config_mtime.map(|m| mtime > m).unwrap_or(false) {
                            self.last_config_mtime = Some(mtime);
                            self.services.reload_config(&cfg_path);
                            self.retained_layers.invalidate_all();
                        }
                    }
                }
            }
        }

        // 8. Stats page sampling lifecycle
        let stats_visible = self.widgets.progress >= 0.01 && self.widgets.active_page == Page::Stats;
        if stats_visible && !self.stats_page_was_visible {
            self.stats_page_was_visible = true;
            self.widgets.reset_stats_buffers();
            self.services.reset_sampler_state();
            // Immediate priming sample
            self.services.fetch_stats_sample(true);
            // Second sample in 250ms
            self.next_stats_sample = Some(Instant::now() + Duration::from_millis(250));
            // Immediate Wi-Fi query
            self.services.fetch_wifi_info();
            self.next_wifi_query = Some(Instant::now() + Duration::from_secs(15));
        } else if !stats_visible && self.stats_page_was_visible {
            self.stats_page_was_visible = false;
            self.next_stats_sample = None;
            self.next_wifi_query = None;
        } else if stats_visible {
            let now = Instant::now();
            if let Some(next_sample) = self.next_stats_sample {
                if now >= next_sample {
                    self.services.fetch_stats_sample(false);
                    let interval = Duration::from_millis(self.widgets.config.stats.interval_ms);
                    self.next_stats_sample = Some(now + interval);
                }
            }
            if let Some(next_wifi) = self.next_wifi_query {
                if now >= next_wifi {
                    self.services.fetch_wifi_info();
                    self.next_wifi_query = Some(now + Duration::from_secs(15));
                }
            }
        }
    }

    pub fn drain_service_responses(&mut self) {
        while let Ok(resp) = self.services.try_recv() {
            match resp.key {
                "media_fetch" => {
                    if let Ok(boxed) = resp.payload {
                        if let Ok(data) = boxed.downcast::<services::MediaStateData>() {
                            self.widgets.update_media(*data);
                            self.needs_redraw = true;
                        }
                    } else if let Some(cards_list) = self.widgets.cards.get_mut(&Page::Controls) {
                        for card in cards_list {
                            if let Some(m) = card.as_any_mut_media() {
                                m.in_flight = false;
                            }
                        }
                    }
                }
                "volume_fetch" => {
                    if let Ok(boxed) = resp.payload {
                        if let Ok(data) = boxed.downcast::<services::VolumeStateData>() {
                            self.widgets.update_volume(*data);
                            self.needs_redraw = true;
                        }
                    } else if let Some(cards_list) = self.widgets.cards.get_mut(&Page::Controls) {
                        for card in cards_list {
                            if let Some(v) = card.as_any_mut_vol() {
                                v.in_flight = false;
                            }
                        }
                    }
                }
                "sys_stats_fetch" => {
                    if let Ok(boxed) = resp.payload {
                        if let Ok(data) = boxed.downcast::<services::SysStatsData>() {
                            self.widgets.update_sys_stats(*data);
                            self.needs_redraw = true;
                        }
                    } else if let Some(cards_list) = self.widgets.cards.get_mut(&Page::Stats) {
                        for card in cards_list {
                            if let Some(s) = card.as_any_mut_sys() {
                                s.in_flight = false;
                            }
                        }
                    }
                }
                "uptime_fetch" => {
                    if let Ok(boxed) = resp.payload {
                        if let Ok(up) = boxed.downcast::<String>() {
                            self.widgets.update_uptime(*up);
                            self.needs_redraw = true;
                        }
                    } else if let Some(cards_list) = self.widgets.cards.get_mut(&Page::Controls) {
                        for card in cards_list {
                            if let Some(c) = card.as_any_mut_clock() {
                                c.in_flight = false;
                            }
                        }
                    }
                }
                "paste_text" => {
                    if let Ok(boxed) = resp.payload {
                        if let Ok(text) = boxed.downcast::<String>() {
                            if self.widgets.paste_text(&text) {
                                self.needs_redraw = true;
                            }
                        }
                    }
                }
                "reload_config" => {
                    if let Ok(boxed) = resp.payload {
                        if let Ok(res) = boxed.downcast::<Result<config::Config, String>>() {
                            if let Ok(cfg) = *res {
                                self.widgets.update_config(cfg);
                                self.needs_redraw = true;
                            }
                        }
                    }
                }
                "brightness_fetch" => {
                    if let Ok(boxed) = resp.payload {
                        if let Ok(data) = boxed.downcast::<Vec<services::DisplayBrightnessData>>() {
                            self.widgets.update_brightness(*data);
                            self.needs_redraw = true;
                        }
                    } else if let Some(cards_list) = self.widgets.cards.get_mut(&Page::Controls) {
                        for card in cards_list {
                            if let Some(b) = card.as_any_mut_brightness() {
                                b.in_flight = false;
                            }
                        }
                    }
                }
                "battery_fetch" => {
                    if let Ok(boxed) = resp.payload {
                        if let Ok(data) = boxed.downcast::<services::BatteryStateData>() {
                            self.widgets.update_battery(*data);
                            self.needs_redraw = true;
                        }
                    } else if let Some(cards_list) = self.widgets.cards.get_mut(&Page::Controls) {
                        for card in cards_list {
                            if let Some(b) = card.as_any_mut_battery() {
                                b.in_flight = false;
                            }
                        }
                    }
                }
                "power_profile_fetch" => {
                    if let Ok(boxed) = resp.payload {
                        if let Ok(data) = boxed.downcast::<services::PowerProfileStateData>() {
                            self.widgets.update_power_profile(*data);
                            self.needs_redraw = true;
                        }
                    } else if let Some(cards_list) = self.widgets.cards.get_mut(&Page::Controls) {
                        for card in cards_list {
                            if let Some(p) = card.as_any_mut_power_profile() {
                                p.in_flight = false;
                            }
                        }
                    }
                }
                "power_profile_set" => {
                    self.services.fetch_power_profile();
                }
                "toggles_fetch" | "toggles_action" => {
                    if let Ok(boxed) = resp.payload {
                        if let Ok(data) = boxed.downcast::<services::TogglesStateData>() {
                            self.widgets.update_toggles(*data);
                            self.needs_redraw = true;
                        }
                    } else if let Some(cards_list) = self.widgets.cards.get_mut(&Page::Controls) {
                        for card in cards_list {
                            if let Some(t) = card.as_any_mut_toggles() {
                                t.in_flight = false;
                            }
                        }
                    }
                }
                "audio_sinks_fetch" | "audio_sink_set" => {
                    if let Ok(boxed) = resp.payload {
                        if let Ok(data) = boxed.downcast::<Vec<services::AudioSinkData>>() {
                            self.widgets.update_audio_sinks(*data);
                            self.needs_redraw = true;
                            if (self.widgets.target_drawer_height - self.widgets.current_drawer_height).abs() > 0.5 {
                                self.animating = true;
                            }
                        }
                    } else if let Some(cards_list) = self.widgets.cards.get_mut(&Page::Controls) {
                        for card in cards_list {
                            if let Some(s) = card.as_any_mut_output_switcher() {
                                s.in_flight = false;
                            }
                        }
                    }
                }
                "stats_sample" => {
                    if let Ok(boxed) = resp.payload {
                        if let Ok(tuple) = boxed.downcast::<(crate::sampler::StatsSampleData, bool)>() {
                            let (data, is_priming) = *tuple;
                            self.widgets.update_stats_sample(data, is_priming);
                            self.needs_redraw = true;
                        }
                    }
                }
                "wifi_info" => {
                    if let Ok(boxed) = resp.payload {
                        if let Ok(info) = boxed.downcast::<crate::sampler::WifiInfo>() {
                            self.widgets.update_wifi_info(*info);
                            self.needs_redraw = true;
                        }
                    }
                }
                "weather_fetch" => {
                    if let Ok(boxed) = resp.payload {
                        if let Ok(res) = boxed.downcast::<Result<services::WeatherData, String>>() {
                            if let Ok(data) = *res {
                                self.widgets.update_weather(data);
                                self.needs_redraw = true;
                            }
                        }
                    }
                    if let Some(cards_list) = self.widgets.cards.get_mut(&Page::Tools) {
                        for card in cards_list {
                            if let Some(w) = card.as_any_mut_weather() {
                                w.in_flight = false;
                            }
                        }
                    }
                }
                "next_event_fetch" => {
                    if let Ok(boxed) = resp.payload {
                        if let Ok(opt) = boxed.downcast::<Option<services::NextEventData>>() {
                            self.widgets.update_next_event(*opt);
                            self.needs_redraw = true;
                        }
                    }
                    if let Some(cards_list) = self.widgets.cards.get_mut(&Page::Tools) {
                        for card in cards_list {
                            if let Some(ev) = card.as_any_mut_next_event() {
                                ev.in_flight = false;
                            }
                        }
                    }
                }
                "notif_initial" => {
                    if let Ok(boxed) = resp.payload {
                        if let Ok(items) = boxed.downcast::<Vec<services::NotificationItem>>() {
                            self.widgets.update_notifications_initial(*items);
                            if self.revealed_progress > 0.01 {
                                self.needs_redraw = true;
                            }
                        }
                    }
                }
                "notif_new" => {
                    if let Ok(boxed) = resp.payload {
                        if let Ok(item) = boxed.downcast::<services::NotificationItem>() {
                            let now = Instant::now();
                            if now.duration_since(self.notif_burst_reset) >= Duration::from_secs(1) {
                                self.notif_burst_count = 0;
                                self.notif_burst_reset = now;
                            }
                            if self.notif_burst_count < 50 {
                                self.notif_burst_count += 1;
                                self.widgets.add_notification(*item);
                                if self.revealed_progress > 0.01 {
                                    if now.duration_since(self.last_notif_redraw) >= Duration::from_millis(100) {
                                        self.needs_redraw = true;
                                        self.last_notif_redraw = now;
                                    }
                                }
                            }
                        }
                    }
                }
                "notif_updated" => {
                    if let Ok(boxed) = resp.payload {
                        if let Ok(item) = boxed.downcast::<services::NotificationItem>() {
                            self.widgets.update_notification(*item);
                            if self.revealed_progress > 0.01 {
                                let now = Instant::now();
                                if now.duration_since(self.last_notif_redraw) >= Duration::from_millis(100) {
                                    self.needs_redraw = true;
                                    self.last_notif_redraw = now;
                                }
                            }
                        }
                    }
                }
                "notif_removed" => {
                    if let Ok(boxed) = resp.payload {
                        if let Ok(id) = boxed.downcast::<u64>() {
                            self.widgets.remove_notification(*id);
                            if self.revealed_progress > 0.01 {
                                self.needs_redraw = true;
                            }
                        }
                    }
                }
                "notif_cleared" => {
                    self.widgets.clear_notifications();
                    if self.revealed_progress > 0.01 {
                        self.needs_redraw = true;
                    }
                }
                "notif_unavailable" => {
                    self.widgets.set_notifications_available(false);
                    if self.revealed_progress > 0.01 {
                        self.needs_redraw = true;
                    }
                }
                "clipboard_fetch" => {
                    if let Ok(boxed) = resp.payload {
                        if let Ok(opt) = boxed.downcast::<Option<Vec<String>>>() {
                            if let Some(items) = *opt {
                                self.widgets.update_clipboard(items);
                            } else {
                                self.widgets.set_clipboard_available(false);
                            }
                            if self.revealed_progress > 0.01 {
                                self.needs_redraw = true;
                            }
                        }
                    }
                    if let Some(cards) = self.widgets.cards.get_mut(&Page::Tools) {
                        for card in cards {
                            if let Some(clip) = card.as_any_mut_clipboard() {
                                clip.in_flight = false;
                            }
                        }
                    }
                }
                "clipboard_set" | "clipboard_clear" => {
                    if self.revealed_progress > 0.01 {
                        self.needs_redraw = true;
                    }
                }
                _ => {}
            }
        }
    }

    fn ensure_icon_cached(&mut self, app_class: &str) {
        if app_class == "widgets" || self.icon_cache.contains_key(app_class) {
            return;
        }
        // In default "dynamic" mode, pinned apps use the crisp built-in vector glyphs
        // (which already match the live wallpaper palette), while unpinned running apps
        // are tinted dynamically to match. "system" uses full-color real icons for all.
        let pixmap = load_app_pixmap(app_class).map(|pm| {
            if self.icon_style == "dynamic" {
                tint_pixmap_to_palette(&pm, &self.palette)
            } else {
                pm
            }
        });
        self.icon_cache.insert(app_class.to_string(), pixmap);
    }

    fn refresh_icon_cache_for_palette(&mut self) {
        if self.icon_style == "dynamic" {
            self.icon_cache.clear();
            let icons: Vec<String> = self
                .unpinned_items
                .iter()
                .filter(|i| !i.is_menu)
                .map(|i| i.icon.clone())
                .collect();
            for icon in icons {
                self.ensure_icon_cached(&icon);
            }
        }
    }

    fn compute_item_metrics(&self) -> (f32, f32) {
        compute_item_metrics_pure(self.items.len(), self.unpinned_items.len(), self.height as f32)
    }

    fn compute_target_tab_height(&self) -> f32 {
        compute_target_tab_height_pure(self.items.len(), self.unpinned_items.len(), self.height as f32)
    }

    fn compute_layout(&self) -> (f32, f32, f32) {
        compute_layout_pure(self.current_tab_height, self.height as f32)
    }

    fn item_rect(&self, index: usize) -> Rect {
        let (tab_y, _, _) = self.compute_layout();
        let (item_size, item_gap) = self.compute_item_metrics();
        let pinned_count = if self.pinned_items.is_empty() { 9 } else { self.pinned_items.len() };
        let unpinned_count = if self.unpinned_items.is_empty() && self.items.len() > pinned_count {
            self.items.len() - pinned_count
        } else {
            self.unpinned_items.len()
        };
        compute_item_rect_pure(index, pinned_count, unpinned_count, tab_y, item_size, item_gap)
    }

    fn update_hover(&mut self) -> bool {
        let old_hover = self.hovered_item;
        self.hovered_item = None;

        if self.revealed_progress > 0.5 {
            if let Some((cx, cy)) = self.cursor_pos {
                let cx = cx as f32;
                let cy = cy as f32;

                if !self.items.is_empty() {
                    let first_rect = self.item_rect(0);
                    let last_rect = self.item_rect(self.items.len() - 1);

                    // Continuous hit area: vertically within item span and horizontally within tab column
                    if cx >= 1.0 && cx <= TAB_WIDTH + 2.0
                        && cy >= first_rect.top() - 6.0
                        && cy <= last_rect.bottom() + 6.0
                    {
                        let mut best_idx = 0;
                        let mut min_dist = f32::MAX;
                        for i in 0..self.items.len() {
                            let rect = self.item_rect(i);
                            let center_y = rect.top() + rect.height() / 2.0;
                            let dist = (cy - center_y).abs();
                            if dist < min_dist {
                                min_dist = dist;
                                best_idx = i;
                            }
                        }
                        self.hovered_item = Some(best_idx);
                    }
                }
            }
        }

        if let Some(idx) = self.hovered_item {
            let target_rect = self.item_rect(idx);
            self.hover_pill_target_y = target_rect.top();
            self.hover_pill_target_opacity = 1.0;
            // If the pill was completely faded out or uninitialized, start at the target item
            if self.hover_pill_opacity < 0.05 {
                self.hover_pill_y = target_rect.top();
                self.hover_pill_h = target_rect.height();
            }
        } else {
            self.hover_pill_target_opacity = 0.0;
        }

        let (tab_y, tab_height, _) = self.compute_layout();
        let widgets_hover_changed = self.widgets.update_hover(TAB_WIDTH, tab_y, tab_height, self.cursor_pos);

        // Detect if cursor is inside widgets drawer or traversing the seam between dock & drawer.
        // Only keep an already-open drawer open; never open a closed drawer just by exiting right.
        let drawer_is_active = self.widgets.target_progress > 0.5 || self.widgets.progress > 0.05;
        let in_widgets_area = if drawer_is_active {
            if let Some((cx, cy)) = self.cursor_pos {
                let cx = cx as f32;
                let cy = cy as f32;
                let bounds = self.widgets.drawer_bounds(TAB_WIDTH, tab_y, tab_height);
                // Include seamless horizontal bridge from dock edge across into drawer
                (cx >= TAB_WIDTH - 4.0 && cx <= bounds.right() + 4.0)
                    && (cy >= bounds.top() - 6.0 && cy <= bounds.bottom() + 6.0)
            } else {
                false
            }
        } else {
            false
        };

        if self.hovered_item == Some(0) || in_widgets_area || self.widgets.is_pinned {
            if self.widgets.target_progress != 1.0 {
                self.widgets.target_progress = 1.0;
                self.widgets.on_drawer_open();
            }
            self.widgets_retract_at = None;
            self.retract_at = None; // Keep dock open while interacting with widgets or pinned
        } else if self.widgets.target_progress > 0.0 {
            // Cursor has left item 0 and drawer area: schedule smooth slide-back
            if self.widgets_retract_at.is_none() {
                self.widgets_retract_at = Some(Instant::now() + Duration::from_millis(300));
            }
        }

        old_hover != self.hovered_item || widgets_hover_changed
    }

    fn step_hover_animation(&mut self) -> bool {
        if self.hover_pill_opacity < 0.01 && self.hover_pill_target_opacity == 0.0 {
            self.hover_pill_opacity = 0.0;
            return false;
        }

        let mut still_animating = false;

        // 1. Fluid crawl towards target Y position (relaxed, buttery smooth glide)
        let dy = self.hover_pill_target_y - self.hover_pill_y;
        if dy.abs() > 0.5 {
            self.hover_pill_y += dy * 0.20;
            still_animating = true;
        } else {
            self.hover_pill_y = self.hover_pill_target_y;
        }

        // 2. Liquid stretch calculation
        let (item_size, _) = self.compute_item_metrics();
        let target_h = item_size + (dy.abs() * 0.16).min(10.0);
        let dh = target_h - self.hover_pill_h;
        if dh.abs() > 0.5 {
            self.hover_pill_h += dh * 0.20;
            still_animating = true;
        } else {
            self.hover_pill_h = target_h;
            if (self.hover_pill_h - item_size).abs() > 0.5 {
                still_animating = true;
            }
        }

        // 3. Smooth Opacity fade in / out
        let dop = self.hover_pill_target_opacity - self.hover_pill_opacity;
        if dop.abs() > 0.02 {
            self.hover_pill_opacity += dop * 0.20;
            still_animating = true;
        } else {
            self.hover_pill_opacity = self.hover_pill_target_opacity;
        }

        still_animating
    }

    fn update_active_highlight(&mut self) -> bool {
        let active_idx = self.items.iter().position(|it| it.is_active);
        let old_target_y = self.active_pill_target_y;
        let old_target_op = self.active_pill_target_opacity;

        if let Some(idx) = active_idx {
            let rect = self.item_rect(idx);
            self.active_pill_target_y = rect.top();
            self.active_pill_target_opacity = 1.0;

            if self.active_pill_opacity < 0.01 {
                // If previously invisible, jump directly to target position so it doesn't fly in from top
                self.active_pill_y = self.active_pill_target_y;
                self.active_pill_h = rect.height();
            }
        } else {
            self.active_pill_target_opacity = 0.0;
        }

        (self.active_pill_target_y - old_target_y).abs() > 0.5
            || (self.active_pill_target_opacity - old_target_op).abs() > 0.05
    }

    fn step_active_highlight_animation(&mut self) -> bool {
        if self.active_pill_opacity < 0.01 && self.active_pill_target_opacity == 0.0 {
            self.active_pill_opacity = 0.0;
            return false;
        }

        let mut still_animating = false;

        // 1. Fluid crawl towards target Y position
        let dy = self.active_pill_target_y - self.active_pill_y;
        if dy.abs() > 0.5 {
            self.active_pill_y += dy * 0.18;
            still_animating = true;
        } else {
            self.active_pill_y = self.active_pill_target_y;
        }

        // 2. Liquid stretch calculation along the motion axis
        let (item_size, _) = self.compute_item_metrics();
        let target_h = item_size + (dy.abs() * 0.38).min(28.0);
        let dh = target_h - self.active_pill_h;
        if dh.abs() > 0.5 {
            self.active_pill_h += dh * 0.18;
            still_animating = true;
        } else {
            self.active_pill_h = target_h;
            if (self.active_pill_h - item_size).abs() > 0.5 {
                still_animating = true;
            }
        }

        // 3. Smooth opacity transition
        let dop = self.active_pill_target_opacity - self.active_pill_opacity;
        if dop.abs() > 0.02 {
            self.active_pill_opacity += dop * 0.18;
            still_animating = true;
        } else {
            self.active_pill_opacity = self.active_pill_target_opacity;
        }

        still_animating
    }

    fn step_key_bounce_animation(&mut self) -> bool {
        if self.key_press_states.is_empty() {
            return false;
        }

        let mut to_remove = Vec::new();

        for (id, state) in self.key_press_states.iter_mut() {
            let target = if state.phase == 1 { 0.80 } else { 1.0 };
            let stiffness = if state.phase == 1 { 0.09 } else { 0.08 };
            let damping = if state.phase == 1 { 0.76 } else { 0.80 };

            let displacement = target - state.scale;
            state.velocity = (state.velocity + displacement * stiffness) * damping;
            state.scale += state.velocity;

            state.frames_in_down += 1;

            if state.phase == 1 {
                // Hold downstroke for a deliberate, tactile compression (~130ms)
                if (state.scale <= 0.82 && !state.is_pointer_held && state.frames_in_down >= 8)
                    || (!state.is_pointer_held && state.frames_in_down >= 12)
                {
                    state.phase = 2; // Switch to upstroke spring bounce!
                }
            } else if state.phase == 2 {
                if (state.scale - 1.0).abs() < 0.004 && state.velocity.abs() < 0.003 && state.frames_in_down > 15 {
                    to_remove.push(id.clone());
                }
            }
        }

        for id in to_remove {
            self.key_press_states.remove(&id);
        }

        !self.key_press_states.is_empty()
    }

    pub fn request_animation_step(&mut self, _qh: &QueueHandle<Self>) {
        if !self.animating {
            self.animating = true;
            if self.physics_accumulator < Duration::from_millis(16) {
                self.physics_accumulator = Duration::from_millis(16);
            }
        }
        self.needs_redraw = true;
    }

    fn activate_window_for_item(&mut self, item_id: &str, target_wid: &str) {
        self.last_focused_wids.insert(item_id.to_string(), target_wid.to_string());

        for item in &mut self.items {
            if item.id == item_id {
                item.is_active = true;
                for w in &mut item.windows {
                    w.active = w.wid == target_wid;
                }
            } else {
                item.is_active = false;
                for w in &mut item.windows {
                    w.active = false;
                }
            }
        }

        for item in &mut self.pinned_items {
            if item.id == item_id {
                item.is_active = true;
                for w in &mut item.windows {
                    w.active = w.wid == target_wid;
                }
            } else {
                item.is_active = false;
                for w in &mut item.windows {
                    w.active = false;
                }
            }
        }

        for item in &mut self.unpinned_items {
            if item.id == item_id {
                item.is_active = true;
                for w in &mut item.windows {
                    w.active = w.wid == target_wid;
                }
            } else {
                item.is_active = false;
                for w in &mut item.windows {
                    w.active = false;
                }
            }
        }

        self.update_active_highlight();
        self.animating = true;
    }

    fn minimize_window_for_item(&mut self, item_id: &str, target_wid: &str) {
        for item in &mut self.items {
            if item.id == item_id {
                item.is_active = false;
                for w in &mut item.windows {
                    if w.wid == target_wid {
                        w.active = false;
                    }
                }
            }
        }
        for item in &mut self.pinned_items {
            if item.id == item_id {
                item.is_active = false;
                for w in &mut item.windows {
                    if w.wid == target_wid {
                        w.active = false;
                    }
                }
            }
        }
        for item in &mut self.unpinned_items {
            if item.id == item_id {
                item.is_active = false;
                for w in &mut item.windows {
                    if w.wid == target_wid {
                        w.active = false;
                    }
                }
            }
        }

        self.update_active_highlight();
        self.animating = true;
    }

    fn update_windows(&mut self) -> bool {
        let mut changed = false;
        let mut latest_windows: Option<Vec<RawWindow>> = None;

        // Drain latest window state from background poller
        while let Ok(raw_windows) = self.window_rx.try_recv() {
            latest_windows = Some(raw_windows);
        }

        if let Some(raw_windows) = latest_windows {
            let sig = windows_dock_signature(&raw_windows);
            if self.last_dock_signature.as_ref() == Some(&sig) {
                return false;
            }
            self.last_dock_signature = Some(sig);

            if let Some(act) = raw_windows.iter().find(|w| w.active && !w.wid.is_empty()) {
                self.last_active_window_wid = Some(act.wid.clone());
            }

            let mut used_wids = HashSet::new();

            for item in &mut self.pinned_items {
                if item.is_menu {
                    continue;
                }
                let matched: Vec<RawWindow> = raw_windows
                    .iter()
                    .filter(|w| matches_pinned(&w.class, &item.match_classes))
                    .cloned()
                    .collect();

                for w in &matched {
                    used_wids.insert(w.wid.clone());
                }

                let is_running = !matched.is_empty();
                let is_active = matched.iter().any(|w| w.active);

                let active_changed = item.windows.iter().map(|w| (&w.wid, w.active))
                    .ne(matched.iter().map(|w| (&w.wid, w.active)));

                if item.is_running != is_running
                    || item.is_active != is_active
                    || item.windows.len() != matched.len()
                    || active_changed
                {
                    item.is_running = is_running;
                    item.is_active = is_active;
                    item.windows = matched;
                    changed = true;
                } else {
                    item.windows = matched;
                }
            }

            // Discover unpinned running windows
            let mut unpinned_groups: BTreeMap<String, Vec<RawWindow>> = BTreeMap::new();
            for w in &raw_windows {
                if !used_wids.contains(&w.wid) {
                    let key = w.class.to_lowercase();
                    unpinned_groups.entry(key).or_default().push(w.clone());
                }
            }
            for wins in unpinned_groups.values_mut() {
                wins.sort_by(|a, b| a.wid.cmp(&b.wid));
            }

            let mut final_unpinned = Vec::new();
            for (class_key, wins) in unpinned_groups {
                let is_active = wins.iter().any(|w| w.active);
                let first_title = wins[0].title.clone();
                let app_name = if !first_title.is_empty() {
                    first_title
                } else {
                    wins[0].class.clone()
                };

                let item_id = format!("unpinned_{class_key}");
                let existing_progress = self
                    .unpinned_items
                    .iter()
                    .find(|old| old.id == item_id)
                    .map(|old| old.entry_progress);
                let entry_progress = existing_progress.unwrap_or(0.0);

                final_unpinned.push(DockItem {
                    id: item_id,
                    name: app_name,
                    icon: class_key.clone(),
                    command: vec![],
                    match_classes: vec![class_key.clone()],
                    is_menu: false,
                    is_pinned: false,
                    is_running: true,
                    is_active,
                    windows: wins,
                    entry_progress,
                });
            }

            // Check if unpinned items changed
            let unpinned_changed = final_unpinned.len() != self.unpinned_items.len()
                || final_unpinned.iter().zip(&self.unpinned_items).any(|(a, b)| {
                    a.id != b.id
                        || a.is_active != b.is_active
                        || a.windows.len() != b.windows.len()
                        || a.windows.iter().map(|w| (&w.wid, w.active)).ne(b.windows.iter().map(|w| (&w.wid, w.active)))
                });

            if unpinned_changed {
                for item in &final_unpinned {
                    self.ensure_icon_cached(&item.icon);
                }
                println!(
                    "[TASKBAR] Dynamic apps updated: {:?}",
                    final_unpinned.iter().map(|i| (&i.name, &i.icon)).collect::<Vec<_>>()
                );
                self.unpinned_items = final_unpinned;
                changed = true;
            }

            // Keep last_focused_wids updated from current active windows
            for item in self.pinned_items.iter().chain(self.unpinned_items.iter()) {
                if let Some(active_win) = item.windows.iter().find(|w| w.active) {
                    self.last_focused_wids.insert(item.id.clone(), active_win.wid.clone());
                }
            }

            if changed {
                let mut combined = self.pinned_items.clone();
                combined.extend(self.unpinned_items.clone());
                self.items = combined;

                // Update target tab height for the elastic bounce animation
                self.target_tab_height = self.compute_target_tab_height();

                self.update_hover();
                self.update_input_region();
            }

            let active_highlight_changed = self.update_active_highlight();
            if changed || active_highlight_changed {
                self.animating = true;
            }
            if changed {
                WINDOW_LIST_CHANGES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
        }

        changed
    }

    fn update_input_region(&mut self) {
        if !self.configured {
            return;
        }
        let (tab_y, tab_height, _) = self.compute_layout();
        if let Ok(region) = Region::new(&self.compositor_state) {
            if self.target_progress == 0.0 {
                // Strictly bound input region to the small handlebar only
                let handle_h = HANDLE_HEIGHT;
                let handle_y = tab_y + (tab_height - handle_h) / 2.0;
                region.add(
                    0,
                    (handle_y - 2.0).max(0.0) as i32,
                    TRIGGER_HIT_WIDTH as i32,
                    (handle_h + 4.0) as i32,
                );
            } else {
                // Expanded input region covering the curved dock
                let start_y = (tab_y - FILLET_SIZE).max(0.0) as i32;
                let total_h = (tab_height + FILLET_SIZE * 2.0) as i32;
                let active_w = (TAB_WIDTH + 6.0) as i32;
                region.add(0, start_y, active_w, total_h);

                // If widgets drawer is showing or opening, include dynamic drawer hit area
                if self.widgets.progress > 0.01 || self.widgets.target_progress > 0.0 {
                    let bounds = self.widgets.drawer_bounds(TAB_WIDTH, tab_y, tab_height);
                    let dw_x = (bounds.left() - 4.0).max(0.0) as i32;
                    let dw_y = (bounds.top() - 6.0).max(0.0) as i32;
                    let dw_w = (bounds.width() + 14.0) as i32;
                    let dw_h = (bounds.height() + 12.0) as i32;
                    region.add(dw_x, dw_y, dw_w, dw_h);
                }
            }
            if let Some(ref layer) = self.layer {
                layer.wl_surface().set_input_region(Some(region.wl_region()));
            }
        }
    }

    pub fn check_retract(&mut self, qh: &QueueHandle<Self>) -> bool {
        if self.widgets.is_pinned {
            self.widgets_retract_at = None;
            self.retract_at = None;
            return false;
        }

        let mut changed = false;

        if let Some(deadline) = self.widgets_retract_at {
            if Instant::now() >= deadline {
                self.widgets_retract_at = None;
                if self.widgets.target_progress != 0.0 {
                    self.widgets.target_progress = 0.0;
                    self.widgets.unfocus_all();
                    self.clear_repeat();
                    if let Some(cards) = self.widgets.cards.get_mut(&Page::Fun) {
                        for card in cards {
                            if let Some(gh) = card.as_any_mut_game_host() {
                                gh.on_drawer_close();
                            }
                        }
                    }
                    self.request_animation_step(qh);
                    changed = true;
                }
            }
        }

        if let Some(deadline) = self.retract_at {
            if Instant::now() >= deadline {
                self.retract_at = None;
                if self.target_progress != 0.0 {
                    self.target_progress = 0.0;
                    self.widgets.target_progress = 0.0;
                    self.widgets.unfocus_all();
                    self.clear_repeat();
                    if let Some(cards) = self.widgets.cards.get_mut(&Page::Fun) {
                        for card in cards {
                            if let Some(gh) = card.as_any_mut_game_host() {
                                gh.on_drawer_close();
                            }
                        }
                    }
                    self.request_animation_step(qh);
                    changed = true;
                }
            }
        }

        changed
    }

    pub fn check_wallpaper(&mut self) -> bool {
        if self.last_wallpaper_check.elapsed().as_millis() < 3000 {
            return false;
        }
        self.last_wallpaper_check = Instant::now();

        // Fast path: live Material You palette from sys-theme-engine (~/.config/sys_theme_0.json)
        if let Some(sys_path) = sys_theme_json_path() {
            if let Ok(meta) = std::fs::metadata(&sys_path) {
                if let Ok(mtime) = meta.modified() {
                    if self.last_wallpaper_mtime == Some(mtime) {
                        return false;
                    }
                    if let Some(pal) = load_sys_theme_palette() {
                        println!("[THEME] Loaded live sys-theme-engine palette from {}", sys_path.display());
                        self.last_wallpaper_mtime = Some(mtime);
                        self.palette = pal;
                        self.refresh_icon_cache_for_palette();
                        self.retained_layers.invalidate_all();
                        return true;
                    }
                }
            }
        }

        // Fallback: Check mtime of plasma config file first to avoid reading when untouched
        if let Ok(home) = std::env::var("HOME") {
            let cfg_path = PathBuf::from(home).join(".config/plasma-org.kde.plasma.desktop-appletsrc");
            if let Ok(meta) = std::fs::metadata(&cfg_path) {
                if let Ok(mtime) = meta.modified() {
                    if self.last_wallpaper_mtime == Some(mtime) {
                        return false;
                    }
                    self.last_wallpaper_mtime = Some(mtime);
                }
            }
        }

        if let Some(wp_path) = get_system_wallpaper() {
            if self.current_wallpaper.as_ref() != Some(&wp_path) {
                println!("[SIDEBAR] Wallpaper changed to: {}", wp_path.display());
                self.palette = extract_wallpaper_palette(&wp_path);
                self.refresh_icon_cache_for_palette();
                self.current_wallpaper = Some(wp_path);
                return true;
            }
        }
        false
    }

    pub fn ensure_on_primary_output(&mut self, qh: &QueueHandle<Self>) -> bool {
        let known_names: Vec<String> = self
            .output_state
            .outputs()
            .filter_map(|o| self.output_state.info(&o).and_then(|info| info.name))
            .collect();

        let (target_name, is_authoritative_primary) = match get_primary_output_name(Some(&known_names)) {
            Some(name) => (name, true),
            None => {
                // Compositor coordinate origin fallback: display located at (0, 0)
                let primary_by_pos = self.output_state.outputs().find_map(|o| {
                    self.output_state.info(&o).and_then(|info| {
                        if info.logical_position == Some((0, 0)) || info.location == (0, 0) {
                            info.name
                        } else {
                            None
                        }
                    })
                });

                match primary_by_pos.or_else(|| known_names.first().cloned()) {
                    Some(name) => (name, false),
                    None => return false,
                }
            }
        };

        if self.current_output_name.as_deref() == Some(&target_name) && self.layer.is_some() {
            if is_authoritative_primary {
                self.bound_to_primary = true;
            }
            return false;
        }

        let target_output = self.output_state.outputs().find(|o| {
            self.output_state.info(o).and_then(|info| info.name) == Some(target_name.clone())
        });

        let target_output = match target_output {
            Some(o) => o,
            None => {
                eprintln!("[SIDEBAR] Target primary output '{target_name}' not yet available in Wayland output_state");
                self.bound_to_primary = false;
                return false;
            }
        };

        println!("[SIDEBAR] Binding coes-dock to primary display: {target_name}");

        // Drop previous layer surface so it is cleanly destroyed by the compositor
        self.layer = None;

        let surface = self.compositor_state.create_surface(qh);
        let layer = self.layer_shell.create_layer_surface(
            qh,
            surface,
            Layer::Top,
            Some("coes_dock"),
            Some(&target_output),
        );

        layer.set_anchor(Anchor::LEFT | Anchor::TOP | Anchor::BOTTOM);
        layer.set_keyboard_interactivity(self.keyboard_interactivity);
        layer.set_size(SURFACE_WIDTH, 0);
        layer.set_exclusive_zone(0);
        layer.commit();

        self.layer = Some(layer);
        self.current_output_name = Some(target_name);
        self.bound_to_primary = is_authoritative_primary;
        self.configured = false;
        self.cursor_pos = None;
        self.hovered_item = None;
        self.pressed_item = None;
        true
    }

    pub fn check_display_config(&mut self, qh: &QueueHandle<Self>) -> bool {
        if self.last_output_check.elapsed() < Duration::from_millis(2000) {
            return false;
        }
        self.last_output_check = Instant::now();

        let config_path = match std::env::var_os("HOME") {
            Some(home) => PathBuf::from(home).join(".config/kwinoutputconfig.json"),
            None => return false,
        };

        let current_mtime = std::fs::metadata(&config_path).and_then(|m| m.modified()).ok();
        let mtime_changed = current_mtime.is_some() && current_mtime != self.last_kwin_mtime;

        if mtime_changed || !self.bound_to_primary || self.layer.is_none() {
            self.last_kwin_mtime = current_mtime;
            return self.ensure_on_primary_output(qh);
        }

        false
    }

    pub fn step_ui_springs(&mut self) -> bool {
        // 1. Reveal slide animation with spring overshoot bounce (~750ms)
        let reveal_animating = {
            let diff = self.target_progress - self.revealed_progress;
            if diff.abs() > 0.005 || self.revealed_velocity.abs() > 0.005 {
                let (stiffness, damping) = if self.target_progress > 0.5 {
                    (0.038, 0.80) // Coming out: slower, deliberate spring with ~9% elastic overshoot bounce!
                } else {
                    (0.035, 0.75) // Going in: smooth, graceful slide back into bezel with soft deceleration
                };
                self.revealed_velocity = (self.revealed_velocity + diff * stiffness) * damping;
                self.revealed_progress += self.revealed_velocity;
                true
            } else {
                self.revealed_progress = self.target_progress;
                self.revealed_velocity = 0.0;
                false
            }
        };

        // 2. Crawling hover pill animation
        let hover_animating = self.step_hover_animation();

        // 3. Dock height spring bounce animation
        let mut height_animating = false;
        let h_diff = self.target_tab_height - self.current_tab_height;
        if h_diff.abs() > 0.5 || self.tab_height_velocity.abs() > 0.5 {
            let stiffness = 0.10; // Gentle smooth spring pull
            let damping = 0.75;   // Buttery damped settling
            self.tab_height_velocity = (self.tab_height_velocity + h_diff * stiffness) * damping;
            self.current_tab_height += self.tab_height_velocity;
            height_animating = true;
        } else {
            self.current_tab_height = self.target_tab_height;
            self.tab_height_velocity = 0.0;
        }

        // 4. Unpinned apps slow fade-in animation
        let mut fade_animating = false;
        for item in &mut self.unpinned_items {
            if item.entry_progress < 1.0 {
                // Smooth fade-in: step factor 0.12 (~250ms graceful blooming)
                item.entry_progress += (1.0 - item.entry_progress) * 0.12;
                if 1.0 - item.entry_progress < 0.02 {
                    item.entry_progress = 1.0;
                }
                fade_animating = true;
            }
        }

        // 5. Divider 2 opacity animation
        let mut div2_animating = false;
        let target_div2 = if !self.unpinned_items.is_empty() { 1.0 } else { 0.0 };
        let d2_diff = target_div2 - self.divider2_opacity;
        if d2_diff.abs() > 0.02 {
            self.divider2_opacity += d2_diff * 0.18;
            div2_animating = true;
        } else {
            self.divider2_opacity = target_div2;
        }

        // Keep items in sync with unpinned_items entry_progress
        if fade_animating {
            let mut combined = self.pinned_items.clone();
            combined.extend(self.unpinned_items.clone());
            self.items = combined;
        }

        // 6. Keyboard key click spring bounce animation ("go in then come out with bounce")
        let key_animating = self.step_key_bounce_animation();

        // 7. Active app highlight fluid stretch transition
        let active_animating = self.step_active_highlight_animation();

        // 8. Widgets drawer slide animation
        let widgets_animating = self.widgets.step_animation();

        self.update_hover();
        self.update_input_region();

        reveal_animating
            || hover_animating
            || height_animating
            || fade_animating
            || div2_animating
            || key_animating
            || active_animating
            || widgets_animating
    }

    pub fn advance_physics_accumulator(&mut self, now: Instant) {
        if !self.animating {
            self.physics_accumulator = Duration::ZERO;
            self.last_frame_instant = now;
            return;
        }

        let elapsed = now.saturating_duration_since(self.last_frame_instant).min(Duration::from_millis(100));
        self.last_frame_instant = now;
        self.physics_accumulator += elapsed;

        const DT: Duration = Duration::from_millis(16);
        let mut steps = 0;
        while self.physics_accumulator >= DT && steps < 4 {
            self.physics_accumulator -= DT;
            let still_animating = self.step_ui_springs();
            steps += 1;
            if !still_animating {
                self.animating = false;
                self.physics_accumulator = Duration::ZERO;
                break;
            }
        }
        if self.physics_accumulator >= DT {
            self.physics_accumulator = Duration::ZERO;
        }
    }

    fn render_dock_elements(
        icon_cache: &HashMap<String, Option<tiny_skia::Pixmap>>,
        pixmap: &mut PixmapMut,
        tab_y: f32,
        tab_height: f32,
        slide_x: f32,
        progress: f32,
        palette: &NeobrutalistPalette,
        rendered_items: &[(Rect, String, String, bool, bool, bool, bool, f32, f32)],
        div2_y: Option<f32>,
        active_press_scale: f32,
        hovered_press_scale: f32,
        hover_pill_y: f32,
        hover_pill_h: f32,
        hover_pill_opacity: f32,
        active_pill_y: f32,
        active_pill_h: f32,
        active_pill_opacity: f32,
        divider2_opacity: f32,
    ) {
        let build_silhouette = |ox: f32, oy: f32| -> Option<tiny_skia::Path> {
            let mut pb = PathBuilder::new();
            let base_x = slide_x + ox;

            pb.move_to(base_x, tab_y - FILLET_SIZE + oy);

            pb.cubic_to(
                base_x,
                tab_y - FILLET_SIZE * 0.15 + oy,
                base_x + TAB_WIDTH - 6.0,
                tab_y + oy,
                base_x + TAB_WIDTH,
                tab_y + FILLET_SIZE + oy,
            );

            pb.line_to(base_x + TAB_WIDTH, tab_y + tab_height - FILLET_SIZE + oy);

            pb.cubic_to(
                base_x + TAB_WIDTH - 6.0,
                tab_y + tab_height + oy,
                base_x,
                tab_y + tab_height + FILLET_SIZE * 0.15 + oy,
                base_x,
                tab_y + tab_height + FILLET_SIZE + oy,
            );

            pb.close();
            pb.finish()
        };

        // 1. MAIN CURVED TAB BODY (Sleek dark translucent glass)
        if let Some(tab_path) = build_silhouette(0.0, 0.0) {
            let mut bg_paint = Paint::default();
            bg_paint.set_color(palette.tab_bg);
            bg_paint.anti_alias = true;
            pixmap.fill_path(&tab_path, &bg_paint, FillRule::Winding, Transform::identity(), None);

            // BORDER IN THE EXACT SAME COLOR AS THE RETRACTED HANDLEBAR
            let mut stroke_paint = Paint::default();
            stroke_paint.set_color(palette.tab_border);
            stroke_paint.anti_alias = true;
            let mut stroke = Stroke::default();
            stroke.width = BORDER_WIDTH;
            pixmap.stroke_path(&tab_path, &stroke_paint, &stroke, Transform::identity(), None);
        }

        // 2. PEEKING HANDLE INDICATOR (Visible when retracted)
        if progress < 0.40 {
            let handle_alpha = ((0.40 - progress) / 0.40).clamp(0.0, 1.0);
            let handle_h = HANDLE_HEIGHT;
            let handle_y = tab_y + (tab_height - handle_h) / 2.0;
            let visible_w = HANDLE_WIDTH;

            let mut h_pb = PathBuilder::new();
            let hr = 2.5;
            h_pb.move_to(0.0, handle_y);
            h_pb.line_to(visible_w - hr, handle_y);
            h_pb.quad_to(visible_w, handle_y, visible_w, handle_y + hr);
            h_pb.line_to(visible_w, handle_y + handle_h - hr);
            h_pb.quad_to(visible_w, handle_y + handle_h, visible_w - hr, handle_y + handle_h);
            h_pb.line_to(0.0, handle_y + handle_h);
            h_pb.close();

            if let Some(hp) = h_pb.finish() {
                // Fill with wallpaper accent (exact same color as dock border)
                let mut h_paint = Paint::default();
                h_paint.set_color(palette.accent_primary);
                pixmap.fill_path(&hp, &h_paint, FillRule::Winding, Transform::identity(), None);

                let mut hb_paint = Paint::default();
                hb_paint.set_color_rgba8(10, 14, 20, (140.0 * handle_alpha) as u8);
                let mut s = Stroke::default();
                s.width = 1.0;
                pixmap.stroke_path(&hp, &hb_paint, &s, Transform::identity(), None);
            }
        }

        // 3. APPLICATION MENU & TASKBAR ITEMS
        if progress > 0.20 {
            let item_alpha = ((progress - 0.20) / 0.80).clamp(0.0, 1.0);
            let item_size = rendered_items.first().map(|(r, ..)| r.width()).unwrap_or(ITEM_SIZE);

            // Draw subtle divider between App Menu button and Taskbar items
            let div_y = tab_y + 12.0 + item_size + 4.0;
            let div_w = TAB_WIDTH - 20.0;
            let div_x = slide_x + 10.0;
            let div_rect = Rect::from_xywh(div_x, div_y, div_w, 1.0).unwrap();
            let mut div_paint = Paint::default();
            div_paint.set_color_rgba8(255, 255, 255, (30.0 * item_alpha) as u8);
            pixmap.fill_rect(div_rect, &div_paint, Transform::identity(), None);

            // Divider 2: between pinned shortcuts and unpinned running apps
            if divider2_opacity > 0.01 {
                if let Some(d2_y) = div2_y {
                    let div2_rect = Rect::from_xywh(div_x, d2_y, div_w, 1.0).unwrap();
                    let mut d2_paint = Paint::default();
                    d2_paint.set_color_rgba8(255, 255, 255, (30.0 * item_alpha * divider2_opacity) as u8);
                    pixmap.fill_rect(div2_rect, &d2_paint, Transform::identity(), None);
                }
            }

            // 1. Base resting tiles for all items
            for (rect, _, _, is_menu, _, _is_active, _, entry_prog, press_scale) in rendered_items {
                if *entry_prog < 0.01 {
                    continue;
                }
                let effective_alpha = item_alpha * entry_prog;
                let y_offset = (1.0 - entry_prog) * 8.0;

                // Center of the item
                let cx = rect.left() + slide_x + rect.width() / 2.0;
                let cy = rect.top() + y_offset + rect.height() / 2.0;

                // Scaled dimensions according to mechanical keypress bounce
                let w = rect.width() * *press_scale;
                let h = rect.height() * *press_scale;
                let x = cx - w / 2.0;
                let y = cy - h / 2.0;
                let r = (9.0f32 * *press_scale).max(2.0f32);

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

                if let Some(card_p) = pb.finish() {
                    let mut card_paint = Paint::default();
                    card_paint.anti_alias = true;

                    // Depth & mechanical depression factor
                    let depth_factor = ((1.0f32 - *press_scale) / 0.18f32).clamp(0.0f32, 1.0f32);

                    let fill_a = if *is_menu {
                        16.0 + depth_factor * 30.0
                    } else {
                        10.0 + depth_factor * 35.0
                    };
                    card_paint.set_color_rgba8(255, 255, 255, (fill_a * effective_alpha) as u8);
                    pixmap.fill_path(&card_p, &card_paint, FillRule::Winding, Transform::identity(), None);

                    let mut b_paint = Paint::default();
                    b_paint.anti_alias = true;
                    let mut stroke = Stroke::default();

                    if depth_factor > 0.05 {
                        let ar = (palette.accent_primary.red() * 255.0) as u8;
                        let ag = (palette.accent_primary.green() * 255.0) as u8;
                        let ab = (palette.accent_primary.blue() * 255.0) as u8;
                        let stroke_a = ((20.0 + depth_factor * 160.0) * effective_alpha) as u8;
                        b_paint.set_color_rgba8(ar, ag, ab, stroke_a);
                        stroke.width = 1.0 + depth_factor * 0.6;
                    } else {
                        b_paint.set_color_rgba8(255, 255, 255, (20.0 * effective_alpha) as u8);
                        stroke.width = 1.0;
                    }
                    pixmap.stroke_path(&card_p, &b_paint, &stroke, Transform::identity(), None);
                }
            }

            // 2. FLUID STRETCHING ACTIVE APP HIGHLIGHT PILL
            if active_pill_opacity > 0.01 {
                let pill_alpha = item_alpha * active_pill_opacity;
                let pill_x = (TAB_WIDTH - item_size) / 2.0 - 1.0 + slide_x;
                let pill_w = item_size;
                let pill_h = active_pill_h;
                let pill_y = active_pill_y - (pill_h - item_size) * 0.5;

                let pill_cx = pill_x + pill_w / 2.0;
                let pill_cy = pill_y + pill_h / 2.0;
                let pw = pill_w * active_press_scale;
                let ph = pill_h * active_press_scale;
                let px = pill_cx - pw / 2.0;
                let py = pill_cy - ph / 2.0;
                let r = (9.0 * active_press_scale).max(2.0);

                let ar = (palette.accent_primary.red() * 255.0) as u8;
                let ag = (palette.accent_primary.green() * 255.0) as u8;
                let ab = (palette.accent_primary.blue() * 255.0) as u8;

                // Soft ambient outer halo glow
                let halo_expand = 2.0 * active_press_scale;
                let hr = r + 1.5;
                let mut halo_pb = PathBuilder::new();
                halo_pb.move_to(px - halo_expand + hr, py - halo_expand);
                halo_pb.line_to(px + pw + halo_expand - hr, py - halo_expand);
                halo_pb.quad_to(px + pw + halo_expand, py - halo_expand, px + pw + halo_expand, py - halo_expand + hr);
                halo_pb.line_to(px + pw + halo_expand, py + ph + halo_expand - hr);
                halo_pb.quad_to(px + pw + halo_expand, py + ph + halo_expand, px + pw + halo_expand - hr, py + ph + halo_expand);
                halo_pb.line_to(px - halo_expand + hr, py + ph + halo_expand);
                halo_pb.quad_to(px - halo_expand, py + ph + halo_expand, px - halo_expand, py + ph + halo_expand - hr);
                halo_pb.line_to(px - halo_expand, py - halo_expand + hr);
                halo_pb.quad_to(px - halo_expand, py - halo_expand, px - halo_expand + hr, py - halo_expand);
                halo_pb.close();

                if let Some(halo_p) = halo_pb.finish() {
                    let mut halo_paint = Paint::default();
                    halo_paint.anti_alias = true;
                    halo_paint.set_color_rgba8(ar, ag, ab, (40.0 * pill_alpha) as u8);
                    pixmap.fill_path(&halo_p, &halo_paint, FillRule::Winding, Transform::identity(), None);
                }

                // Active glowing card body
                let mut pill_pb = PathBuilder::new();
                pill_pb.move_to(px + r, py);
                pill_pb.line_to(px + pw - r, py);
                pill_pb.quad_to(px + pw, py, px + pw, py + r);
                pill_pb.line_to(px + pw, py + ph - r);
                pill_pb.quad_to(px + pw, py + ph, px + pw - r, py + ph);
                pill_pb.line_to(px + r, py + ph);
                pill_pb.quad_to(px, py + ph, px, py + ph - r);
                pill_pb.line_to(px, py + r);
                pill_pb.quad_to(px, py, px + r, py);
                pill_pb.close();

                if let Some(pill_p) = pill_pb.finish() {
                    let mut pill_paint = Paint::default();
                    pill_paint.anti_alias = true;
                    let fill_alpha = if active_press_scale < 0.95 { 55.0 } else { 35.0 };
                    pill_paint.set_color_rgba8(ar, ag, ab, (fill_alpha * pill_alpha) as u8);
                    pixmap.fill_path(&pill_p, &pill_paint, FillRule::Winding, Transform::identity(), None);

                    let mut border_paint = Paint::default();
                    border_paint.anti_alias = true;
                    border_paint.set_color_rgba8(ar, ag, ab, (240.0 * pill_alpha) as u8);
                    let mut stroke = Stroke::default();
                    stroke.width = 1.5;
                    pixmap.stroke_path(&pill_p, &border_paint, &stroke, Transform::identity(), None);
                }
            }

            // 3. FLUID HOVER HIGHLIGHT PILL
            if hover_pill_opacity > 0.01 {
                let pill_alpha = item_alpha * hover_pill_opacity;
                let pill_x = (TAB_WIDTH - item_size) / 2.0 - 1.0 + slide_x;
                let pill_w = item_size;
                let pill_h = hover_pill_h;
                let pill_y = hover_pill_y - (pill_h - item_size) * 0.5;

                let pill_cx = pill_x + pill_w / 2.0;
                let pill_cy = pill_y + pill_h / 2.0;
                let pw = pill_w * hovered_press_scale;
                let ph = pill_h * hovered_press_scale;
                let px = pill_cx - pw / 2.0;
                let py = pill_cy - ph / 2.0;
                let r = (9.0 * hovered_press_scale).max(2.0);

                // Soft ambient outer halo glow
                let halo_expand = 2.5 * hovered_press_scale;
                let hr = r + 2.0;
                let mut halo_pb = PathBuilder::new();
                halo_pb.move_to(px - halo_expand + hr, py - halo_expand);
                halo_pb.line_to(px + pw + halo_expand - hr, py - halo_expand);
                halo_pb.quad_to(px + pw + halo_expand, py - halo_expand, px + pw + halo_expand, py - halo_expand + hr);
                halo_pb.line_to(px + pw + halo_expand, py + ph + halo_expand - hr);
                halo_pb.quad_to(px + pw + halo_expand, py + ph + halo_expand, px + pw + halo_expand - hr, py + ph + halo_expand);
                halo_pb.line_to(px - halo_expand + hr, py + ph + halo_expand);
                halo_pb.quad_to(px - halo_expand, py + ph + halo_expand, px - halo_expand, py + ph + halo_expand - hr);
                halo_pb.line_to(px - halo_expand, py - halo_expand + hr);
                halo_pb.quad_to(px - halo_expand, py - halo_expand, px - halo_expand + hr, py - halo_expand);
                halo_pb.close();

                if let Some(halo_p) = halo_pb.finish() {
                    let mut halo_paint = Paint::default();
                    halo_paint.anti_alias = true;
                    let ar = (palette.accent_primary.red() * 255.0) as u8;
                    let ag = (palette.accent_primary.green() * 255.0) as u8;
                    let ab = (palette.accent_primary.blue() * 255.0) as u8;
                    let halo_alpha = (45.0 * pill_alpha) as u8;
                    halo_paint.set_color_rgba8(ar, ag, ab, halo_alpha);
                    pixmap.fill_path(&halo_p, &halo_paint, FillRule::Winding, Transform::identity(), None);
                }

                // Frosted glass glowing pill body
                let mut pill_pb = PathBuilder::new();
                pill_pb.move_to(px + r, py);
                pill_pb.line_to(px + pw - r, py);
                pill_pb.quad_to(px + pw, py, px + pw, py + r);
                pill_pb.line_to(px + pw, py + ph - r);
                pill_pb.quad_to(px + pw, py + ph, px + pw - r, py + ph);
                pill_pb.line_to(px + r, py + ph);
                pill_pb.quad_to(px, py + ph, px, py + ph - r);
                pill_pb.line_to(px, py + r);
                pill_pb.quad_to(px, py, px + r, py);
                pill_pb.close();

                if let Some(pill_p) = pill_pb.finish() {
                    let mut pill_paint = Paint::default();
                    pill_paint.anti_alias = true;
                    let fill_alpha = if hovered_press_scale < 0.95 { 58.0 } else { 38.0 };
                    pill_paint.set_color_rgba8(255, 255, 255, (fill_alpha * pill_alpha) as u8);
                    pixmap.fill_path(&pill_p, &pill_paint, FillRule::Winding, Transform::identity(), None);

                    let mut border_paint = Paint::default();
                    border_paint.anti_alias = true;
                    let ar = (palette.accent_primary.red() * 255.0) as u8;
                    let ag = (palette.accent_primary.green() * 255.0) as u8;
                    let ab = (palette.accent_primary.blue() * 255.0) as u8;
                    border_paint.set_color_rgba8(ar, ag, ab, (255.0 * pill_alpha) as u8);
                    let mut stroke = Stroke::default();
                    stroke.width = 1.6;
                    pixmap.stroke_path(&pill_p, &border_paint, &stroke, Transform::identity(), None);
                }
            }

            // 4. Draw active/running indicators and app icons on top
            for (rect, _, icon, _, is_running, is_active, icon_highlighted, entry_prog, press_scale) in rendered_items {
                if *entry_prog < 0.01 {
                    continue;
                }
                let effective_alpha = item_alpha * entry_prog;
                let y_offset = (1.0 - entry_prog) * 8.0;

                let cx = rect.left() + slide_x + rect.width() / 2.0;
                let cy = rect.top() + y_offset + rect.height() / 2.0;

                let _w = rect.width() * press_scale;
                let h = rect.height() * press_scale;
                let y = cy - h / 2.0;

                // RUNNING TASKBAR INDICATORS (Pills for running apps: active is elongated glow, inactive is compact dot)
                if *is_running {
                    let dot_w = (if *is_active { 11.0 } else { 5.0 }) * press_scale;
                    let dot_h = (if *is_active { 2.6 } else { 2.4 }) * press_scale;
                    let dot_r = dot_h / 2.0;
                    let dot_y = y + h - (3.5 * press_scale).max(2.0);
                    let dot_x = cx - dot_w / 2.0;

                    let mut dot_pb = PathBuilder::new();
                    dot_pb.move_to(dot_x + dot_r, dot_y);
                    dot_pb.line_to(dot_x + dot_w - dot_r, dot_y);
                    dot_pb.quad_to(dot_x + dot_w, dot_y, dot_x + dot_w, dot_y + dot_r);
                    dot_pb.line_to(dot_x + dot_w, dot_y + dot_h - dot_r);
                    dot_pb.quad_to(dot_x + dot_w, dot_y + dot_h, dot_x + dot_w - dot_r, dot_y + dot_h);
                    dot_pb.line_to(dot_x + dot_r, dot_y + dot_h);
                    dot_pb.quad_to(dot_x, dot_y + dot_h, dot_x, dot_y + dot_h - dot_r);
                    dot_pb.line_to(dot_x, dot_y + dot_r);
                    dot_pb.quad_to(dot_x, dot_y, dot_x + dot_r, dot_y);
                    dot_pb.close();

                    if let Some(dot_p) = dot_pb.finish() {
                        let mut dot_paint = Paint::default();
                        dot_paint.anti_alias = true;
                        let ar = (palette.accent_primary.red() * 255.0) as u8;
                        let ag = (palette.accent_primary.green() * 255.0) as u8;
                        let ab = (palette.accent_primary.blue() * 255.0) as u8;
                        let alpha = if *is_active { 255.0 } else { 190.0 };
                        dot_paint.set_color_rgba8(ar, ag, ab, (alpha * effective_alpha) as u8);
                        pixmap.fill_path(&dot_p, &dot_paint, FillRule::Winding, Transform::identity(), None);
                    }
                }

                // Draw clean modern icon on top with mechanical scale transform
                let icon_scale = (rect.width() / ITEM_SIZE).min(1.0);
                let cached = icon_cache.get(icon).and_then(|opt| opt.as_ref());
                Self::draw_app_icon(pixmap, icon, cached, cx, cy, *icon_highlighted, effective_alpha, *press_scale, icon_scale);
            }
        }
    }

    pub fn draw(&mut self, qh: &QueueHandle<Self>) {
        let width = self.width;
        let height = self.height;
        if !self.configured || width == 0 || height == 0 || self.layer.is_none() {
            return;
        }

        // If a frame callback is already pending from the compositor,
        // do not commit another buffer prematurely! Mark that a redraw is needed
        // once the current frame is presented.
        if self.frame_pending {
            self.needs_redraw = true;
            return;
        }

        let render_start = Instant::now();

        let (tab_y, tab_height, _) = self.compute_layout();
        let palette = self.palette.clone();
        let progress = self.revealed_progress;
        let hover_pill_y = self.hover_pill_y;
        let hover_pill_h = self.hover_pill_h;
        let hover_pill_opacity = self.hover_pill_opacity;
        let active_pill_y = self.active_pill_y;
        let active_pill_h = self.active_pill_h;
        let active_pill_opacity = self.active_pill_opacity;
        let divider2_opacity = self.divider2_opacity;

        let max_slide = TAB_WIDTH;
        let slide_x = (progress - 1.0) * max_slide;

        let active_press_scale = self.items.iter().find(|it| it.is_active)
            .and_then(|it| self.key_press_states.get(&it.id))
            .map(|s| s.scale)
            .unwrap_or(1.0);

        let rendered_items: Vec<(Rect, String, String, bool, bool, bool, bool, f32, f32)> = self
            .items
            .iter()
            .enumerate()
            .map(|(i, item)| {
                let rect = self.item_rect(i);
                let item_size = rect.width();
                let item_center_y = rect.top() + rect.height() / 2.0;
                let pill_center_y = hover_pill_y + item_size / 2.0;
                let active_center_y = active_pill_y + item_size / 2.0;
                let dist = (item_center_y - pill_center_y).abs();
                let active_dist = (item_center_y - active_center_y).abs();
                let icon_highlighted = (active_dist < item_size * 0.55 && active_pill_opacity > 0.35)
                    || (dist < item_size * 0.55 && hover_pill_opacity > 0.35);
                let press_scale = self.key_press_states.get(&item.id).map(|s| s.scale).unwrap_or(1.0);
                (
                    rect,
                    item.id.clone(),
                    item.icon.clone(),
                    item.is_menu,
                    item.is_running,
                    item.is_active,
                    icon_highlighted,
                    item.entry_progress,
                    press_scale,
                )
            })
            .collect();

        let pinned_count = if self.pinned_items.is_empty() { 9 } else { self.pinned_items.len() };
        let div2_y = if !self.unpinned_items.is_empty() && self.items.len() > pinned_count - 1 {
            Some(self.item_rect(pinned_count - 1).bottom() + 4.0)
        } else if self.items.len() > 8 && self.pinned_items.is_empty() {
            Some(self.item_rect(8).bottom() + 4.0)
        } else {
            None
        };

        let hovered_press_scale = self.hovered_item
            .and_then(|idx| self.items.get(idx))
            .and_then(|it| self.key_press_states.get(&it.id))
            .map(|s| s.scale)
            .unwrap_or(1.0);

        let settled = self.is_ui_settled();
        if settled && !self.retained_layers.was_settled {
            self.retained_layers.invalidate_all();
        }
        self.retained_layers.was_settled = settled;

        let use_cache = self.retained_layers.enabled && settled;
        let item_alpha = ((progress - 0.20) / 0.80).clamp(0.0, 1.0);

        if use_cache && !self.retained_layers.is_valid(width, height) {
            let mut static_pixmap = tiny_skia::Pixmap::new(width, height).expect("static cache pixmap");
            Self::render_dock_elements(
                &self.icon_cache,
                &mut static_pixmap.as_mut(),
                tab_y,
                tab_height,
                slide_x,
                progress,
                &palette,
                &rendered_items,
                div2_y,
                active_press_scale,
                hovered_press_scale,
                hover_pill_y,
                hover_pill_h,
                hover_pill_opacity,
                active_pill_y,
                active_pill_h,
                active_pill_opacity,
                divider2_opacity,
            );
            if self.widgets.progress > 0.005 || self.widgets.target_progress > 0.0 {
                self.widgets.render_chrome(
                    &mut static_pixmap.as_mut(),
                    TAB_WIDTH,
                    tab_y,
                    tab_height,
                    &palette,
                    self.font_engine.as_ref(),
                    item_alpha,
                );
            }
            self.retained_layers.static_cache = Some(static_pixmap);
            self.retained_layers.static_cache_valid = true;
        }

        let t_buf_start = Instant::now();
        let stride = width as i32 * 4;
        let (buffer, canvas) = match self
            .pool
            .create_buffer(width as i32, height as i32, stride, wl_shm::Format::Argb8888)
        {
            Ok(res) => res,
            Err(e) => {
                eprintln!("Failed to create buffer: {e}");
                return;
            }
        };
        let t_buf = t_buf_start.elapsed();

        let canvas_ptr = canvas.as_ptr() as usize;

        let mut t_clear = Duration::ZERO;
        let t_dock_start = Instant::now();
        if use_cache {
            render_layers::RetainedLayers::composite_method_b(
                canvas,
                self.retained_layers.static_cache.as_ref().unwrap(),
            );
        } else {
            let t_clear_start = Instant::now();
            canvas.fill(0);
            t_clear = t_clear_start.elapsed();
        }

        let mut pixmap = PixmapMut::from_bytes(canvas, width, height).expect("pixmap buffer");

        if !use_cache {
            Self::render_dock_elements(
                &self.icon_cache,
                &mut pixmap,
                tab_y,
                tab_height,
                slide_x,
                progress,
                &palette,
                &rendered_items,
                div2_y,
                active_press_scale,
                hovered_press_scale,
                hover_pill_y,
                hover_pill_h,
                hover_pill_opacity,
                active_pill_y,
                active_pill_h,
                active_pill_opacity,
                divider2_opacity,
            );
        }
        let t_dock = t_dock_start.elapsed();

        // 4. Render Widgets Drawer if active
        let t_drawer_start = Instant::now();
        if self.widgets.progress > 0.005 || self.widgets.target_progress > 0.0 {
            self.widgets.has_keyboard_focus = self.keyboard_focused;
            if use_cache {
                self.widgets.render_cards(
                    &mut pixmap,
                    TAB_WIDTH,
                    tab_y,
                    tab_height,
                    &palette,
                    self.font_engine.as_ref(),
                    item_alpha,
                );
            } else {
                self.widgets.render(
                    &mut pixmap,
                    TAB_WIDTH,
                    tab_y,
                    tab_height,
                    &palette,
                    self.font_engine.as_ref(),
                    item_alpha,
                );
            }
        }
        let t_drawer = t_drawer_start.elapsed();

        // tiny-skia writes RGBA bytes; wl_shm::Format::Argb8888 expects BGRA on little-endian.
        for px in canvas.chunks_exact_mut(4) {
            px.swap(0, 2);
        }

        let t_commit_start = Instant::now();
        let layer = self.layer.as_ref().unwrap();

        // Damage surface
        layer.wl_surface().damage_buffer(0, 0, width as i32, height as i32);

        layer.wl_surface().frame(qh, FrameCallbackData(layer.wl_surface().clone()));
        self.frame_pending = true;
        self.frame_pending_since = Some(Instant::now());

        buffer.attach_to(layer.wl_surface()).expect("buffer attach");
        layer.commit();
        self.needs_redraw = false;
        self.last_frame_rendered = Instant::now();
        let t_commit = t_commit_start.elapsed();

        if self.profiler.enabled {
            self.profiler.frames += 1;
            if let Some(reason) = self.last_redraw_reason.take() {
                match reason {
                    "input" => self.profiler.render_input += 1,
                    "win_changed" => self.profiler.render_win_changed += 1,
                    "retract_changed" => self.profiler.render_retract += 1,
                    "wp_changed" => self.profiler.render_wallpaper += 1,
                    "output_changed" => self.profiler.render_output += 1,
                    "game_host" => self.profiler.render_tick_game += 1,
                    "periodic_controls_stats" => self.profiler.render_periodic += 1,
                    _ => self.profiler.render_tick_other += 1,
                }
            } else if matches!(self.widgets.game_schedule(), crate::games::Schedule::Animating) {
                self.profiler.render_game_animating += 1;
            } else if self.animating {
                self.profiler.render_ui_animating += 1;
            } else {
                self.profiler.render_tick_other += 1;
            }
            self.profiler.time_buf_create_us += t_buf.as_micros() as u64;
            self.profiler.time_clear_us += t_clear.as_micros() as u64;
            self.profiler.time_dock_us += t_dock.as_micros() as u64;
            self.profiler.time_drawer_us += t_drawer.as_micros() as u64;
            self.profiler.time_commit_us += t_commit.as_micros() as u64;
            let g_us = crate::games::LAST_GAME_RENDER_US.swap(0, std::sync::atomic::Ordering::Relaxed);
            self.profiler.time_game_us += g_us;
            self.profiler.buffer_addrs.insert(canvas_ptr);
        }

        if self.widgets.game_schedule() == crate::games::Schedule::Animating {
            let elapsed_ms = render_start.elapsed().as_secs_f64() * 1000.0;
            self.render_bench_samples.push(elapsed_ms);
            if self.render_bench_samples.len().is_multiple_of(60) {
                let n = self.render_bench_samples.len();
                let last_chunk = &self.render_bench_samples[n - 60..n];
                let avg = last_chunk.iter().sum::<f64>() / 60.0;
                let mut sorted = last_chunk.to_vec();
                sorted.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
                let p95 = sorted[57];
                println!(
                    "[BENCHMARK-LIVE] 2048 Animating (full render+commit): n=60, avg={:.3}ms, p95={:.3}ms",
                    avg, p95
                );
            }
        }
    }

    fn draw_app_icon(
        pixmap: &mut PixmapMut,
        icon: &str,
        cached_pixmap: Option<&tiny_skia::Pixmap>,
        cx: f32,
        cy: f32,
        highlighted: bool,
        alpha: f32,
        press_scale: f32,
        icon_scale: f32,
    ) {
        let total_scale = press_scale * icon_scale;
        let transform = if (total_scale - 1.0).abs() > 0.001 {
            Transform::from_row(total_scale, 0.0, 0.0, total_scale, cx * (1.0 - total_scale), cy * (1.0 - total_scale))
        } else {
            Transform::identity()
        };

        if let Some(img) = cached_pixmap {
            let half_w = img.width() as f32 / 2.0;
            let half_h = img.height() as f32 / 2.0;
            let x = (cx - half_w).round() as i32;
            let y = (cy - half_h).round() as i32;
            let mut paint = tiny_skia::PixmapPaint::default();
            paint.opacity = alpha;
            pixmap.draw_pixmap(
                x,
                y,
                img.as_ref(),
                &paint,
                transform,
                None,
            );
            return;
        }

        let mut paint = Paint::default();
        paint.anti_alias = true;
        if highlighted {
            paint.set_color_rgba8(255, 255, 255, (255.0 * alpha) as u8);
        } else {
            paint.set_color_rgba8(218, 226, 240, (220.0 * alpha) as u8);
        }

        let mut stroke = Stroke::default();
        stroke.width = 1.8;

        match icon {
            "widgets" | "dashboard" => {
                // Modern Dashboard Widgets icon (2x2 layout with varying tile proportions)
                let r1 = Rect::from_xywh(cx - 7.5, cy - 7.5, 6.5, 6.5).unwrap();
                let r2 = Rect::from_xywh(cx + 1.0, cy - 7.5, 6.5, 4.5).unwrap();
                let r3 = Rect::from_xywh(cx - 7.5, cy + 1.0, 6.5, 6.5).unwrap();
                let r4 = Rect::from_xywh(cx + 1.0, cy - 1.0, 6.5, 8.5).unwrap();
                pixmap.fill_rect(r1, &paint, transform, None);
                pixmap.fill_rect(r2, &paint, transform, None);
                pixmap.fill_rect(r3, &paint, transform, None);
                pixmap.fill_rect(r4, &paint, transform, None);
            }
            "menu" => {
                // Application Menu (3x3 grid launcher)
                let size = 3.6;
                let offset = 5.2;
                for &dx in &[-offset, 0.0, offset] {
                    for &dy in &[-offset, 0.0, offset] {
                        let r = Rect::from_xywh(cx + dx - size / 2.0, cy + dy - size / 2.0, size, size).unwrap();
                        pixmap.fill_rect(r, &paint, transform, None);
                    }
                }
            }
            "firefox" | "browser" => {
                let mut pb = PathBuilder::new();
                pb.move_to(cx - 3.0, cy - 8.0);
                pb.cubic_to(cx + 6.0, cy - 8.5, cx + 8.5, cy - 2.5, cx + 7.5, cy + 2.5);
                pb.cubic_to(cx + 6.5, cy + 7.5, cx - 1.0, cy + 8.5, cx - 5.5, cy + 5.5);
                pb.cubic_to(cx - 8.5, cy + 2.5, cx - 8.0, cy - 3.5, cx - 3.0, cy - 8.0);
                pb.close();
                if let Some(p) = pb.finish() {
                    pixmap.stroke_path(&p, &paint, &stroke, transform, None);
                }
                let core = Rect::from_xywh(cx - 3.0, cy - 3.0, 6.0, 6.0).unwrap();
                pixmap.fill_rect(core, &paint, transform, None);
            }
            "dolphin" | "files" | "system-file-manager" | "nautilus" | "org.gnome.Nautilus" | "thunar" | "nemo" | "pcmanfm" => {
                let mut pb = PathBuilder::new();
                pb.move_to(cx - 7.5, cy - 4.5);
                pb.line_to(cx - 3.0, cy - 4.5);
                pb.line_to(cx - 1.5, cy - 6.5);
                pb.line_to(cx + 7.5, cy - 6.5);
                pb.line_to(cx + 7.5, cy + 5.5);
                pb.line_to(cx - 7.5, cy + 5.5);
                pb.close();
                if let Some(p) = pb.finish() {
                    pixmap.stroke_path(&p, &paint, &stroke, transform, None);
                }
                let line = Rect::from_xywh(cx - 5.5, cy, 11.0, 1.8).unwrap();
                pixmap.fill_rect(line, &paint, transform, None);
            }
            "konsole" | "terminal" | "utilities-terminal" | "kitty" | "alacritty" | "foot" | "wezterm" | "ghostty" | "gnome-terminal" | "xfce4-terminal" => {
                let mut pb = PathBuilder::new();
                pb.move_to(cx - 6.5, cy - 5.5);
                pb.line_to(cx - 1.0, cy);
                pb.line_to(cx - 6.5, cy + 5.5);
                if let Some(p) = pb.finish() {
                    pixmap.stroke_path(&p, &paint, &stroke, transform, None);
                }
                let underscore = Rect::from_xywh(cx + 1.0, cy + 4.0, 6.0, 2.0).unwrap();
                pixmap.fill_rect(underscore, &paint, transform, None);
            }
            "whatsapp" | "ferdium" => {
                let mut pb = PathBuilder::new();
                pb.move_to(cx - 5.0, cy + 4.5);
                pb.line_to(cx - 7.0, cy + 7.0);
                pb.line_to(cx - 3.5, cy + 5.8);
                pb.cubic_to(cx - 1.2, cy + 6.8, cx + 1.8, cy + 6.8, cx + 4.5, cy + 5.0);
                pb.cubic_to(cx + 7.2, cy + 2.8, cx + 7.2, cy - 2.8, cx + 4.5, cy - 5.0);
                pb.cubic_to(cx + 1.8, cy - 6.8, cx - 3.2, cy - 6.8, cx - 5.5, cy - 4.5);
                pb.cubic_to(cx - 7.2, cy - 2.5, cx - 7.2, cy + 2.0, cx - 5.0, cy + 4.5);
                pb.close();
                if let Some(p) = pb.finish() {
                    pixmap.stroke_path(&p, &paint, &stroke, transform, None);
                }
                let mut phone = PathBuilder::new();
                phone.move_to(cx - 2.8, cy + 1.2);
                phone.cubic_to(cx - 2.0, cy + 2.5, cx - 0.8, cy + 2.8, cx + 0.6, cy + 2.0);
                phone.cubic_to(cx + 1.8, cy + 1.0, cx + 2.2, cy - 0.6, cx + 1.8, cy - 1.8);
                if let Some(pp) = phone.finish() {
                    let mut phone_stroke = Stroke::default();
                    phone_stroke.width = 1.8;
                    pixmap.stroke_path(&pp, &paint, &phone_stroke, transform, None);
                }
                let ear = Rect::from_xywh(cx + 1.0, cy - 2.8, 1.8, 1.8).unwrap();
                let mouth = Rect::from_xywh(cx - 3.4, cy + 1.2, 1.8, 1.8).unwrap();
                pixmap.fill_rect(ear, &paint, transform, None);
                pixmap.fill_rect(mouth, &paint, transform, None);
            }
            "heroic" => {
                let mut pb = PathBuilder::new();
                pb.move_to(cx - 6.5, cy - 6.5);
                pb.line_to(cx + 6.5, cy - 6.5);
                pb.line_to(cx + 6.5, cy + 1.0);
                pb.cubic_to(cx + 6.5, cy + 5.5, cx, cy + 8.0, cx, cy + 8.0);
                pb.cubic_to(cx, cy + 8.0, cx - 6.5, cy + 5.5, cx - 6.5, cy + 1.0);
                pb.close();
                if let Some(p) = pb.finish() {
                    pixmap.stroke_path(&p, &paint, &stroke, transform, None);
                }
                let left_bar = Rect::from_xywh(cx - 3.5, cy - 3.0, 1.8, 6.0).unwrap();
                let right_bar = Rect::from_xywh(cx + 1.8, cy - 3.0, 1.8, 6.0).unwrap();
                let cross = Rect::from_xywh(cx - 3.5, cy - 0.6, 7.0, 1.5).unwrap();
                pixmap.fill_rect(left_bar, &paint, transform, None);
                pixmap.fill_rect(right_bar, &paint, transform, None);
                pixmap.fill_rect(cross, &paint, transform, None);
            }
            "steam" => {
                let mut pb = PathBuilder::new();
                let r1 = 7.5;
                pb.move_to(cx + r1, cy);
                pb.cubic_to(cx + r1, cy + r1 * 0.552, cx + r1 * 0.552, cy + r1, cx, cy + r1);
                pb.cubic_to(cx - r1 * 0.552, cy + r1, cx - r1, cy + r1 * 0.552, cx - r1, cy);
                pb.cubic_to(cx - r1, cy - r1 * 0.552, cx - r1 * 0.552, cy - r1, cx, cy - r1);
                pb.cubic_to(cx + r1 * 0.552, cy - r1, cx + r1, cy - r1 * 0.552, cx + r1, cy);
                pb.close();
                if let Some(p) = pb.finish() {
                    pixmap.stroke_path(&p, &paint, &stroke, transform, None);
                }
                let mut arm = PathBuilder::new();
                arm.move_to(cx - 3.5, cy - 2.5);
                arm.line_to(cx + 4.0, cy + 4.0);
                if let Some(ap) = arm.finish() {
                    let mut arm_stroke = Stroke::default();
                    arm_stroke.width = 3.0;
                    pixmap.stroke_path(&ap, &paint, &arm_stroke, transform, None);
                }
                let hub = Rect::from_xywh(cx - 3.5, cy - 3.0, 3.0, 3.0).unwrap();
                pixmap.fill_rect(hub, &paint, transform, None);
            }
            "settings" | "systemsettings" | "gnome-settings" | "org.gnome.Settings" | "xfce-settings" | "org.xfce.settings.manager" | "preferences-system" => {
                let tracks = [cy - 4.5, cy, cy + 4.5];
                let knobs = [cx - 2.5, cx + 3.0, cx - 1.0];
                for (i, &y) in tracks.iter().enumerate() {
                    let line = Rect::from_xywh(cx - 6.5, y - 0.6, 13.0, 1.2).unwrap();
                    pixmap.fill_rect(line, &paint, transform, None);
                    let knob = Rect::from_xywh(knobs[i] - 1.5, y - 2.2, 3.0, 4.4).unwrap();
                    pixmap.fill_rect(knob, &paint, transform, None);
                }
            }
            "discord" => {
                let mut pb = PathBuilder::new();
                pb.move_to(cx - 7.0, cy - 4.5);
                pb.cubic_to(cx - 3.5, cy - 3.0, cx + 3.5, cy - 3.0, cx + 7.0, cy - 4.5);
                pb.cubic_to(cx + 8.0, cy + 1.0, cx + 6.5, cy + 5.5, cx + 4.0, cy + 6.0);
                pb.line_to(cx + 2.5, cy + 4.2);
                pb.cubic_to(cx + 1.2, cy + 4.8, cx - 1.2, cy + 4.8, cx - 2.5, cy + 4.2);
                pb.line_to(cx - 4.0, cy + 6.0);
                pb.cubic_to(cx - 6.5, cy + 5.5, cx - 8.0, cy + 1.0, cx - 7.0, cy - 4.5);
                pb.close();
                if let Some(p) = pb.finish() {
                    pixmap.stroke_path(&p, &paint, &stroke, transform, None);
                }
                let eye_l = Rect::from_xywh(cx - 3.8, cy - 0.5, 1.8, 2.4).unwrap();
                let eye_r = Rect::from_xywh(cx + 1.8, cy - 0.5, 1.8, 2.4).unwrap();
                pixmap.fill_rect(eye_l, &paint, transform, None);
                pixmap.fill_rect(eye_r, &paint, transform, None);
            }
            _ => {
                draw_fallback_icon(pixmap, icon, cx, cy, highlighted, alpha, transform);
            }
        }
    }
}

impl CompositorHandler for CurvedSidebar {
    fn scale_factor_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: i32) {}
    fn transform_changed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: wl_output::Transform) {}
    fn frame(&mut self, _: &Connection, _qh: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: u32) {
        self.frame_pending = false;
        self.frame_pending_since = None;
    }
    fn surface_enter(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: &wl_output::WlOutput) {}
    fn surface_leave(&mut self, _: &Connection, _: &QueueHandle<Self>, _: &wl_surface::WlSurface, _: &wl_output::WlOutput) {}
}

impl OutputHandler for CurvedSidebar {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.output_state
    }
    fn new_output(&mut self, _: &Connection, _qh: &QueueHandle<Self>, _: wl_output::WlOutput) {
        println!("[SIDEBAR] New Wayland output event received");
    }
    fn update_output(&mut self, _: &Connection, qh: &QueueHandle<Self>, _: wl_output::WlOutput) {
        self.ensure_on_primary_output(qh);
    }
    fn output_destroyed(&mut self, _: &Connection, qh: &QueueHandle<Self>, _: wl_output::WlOutput) {
        println!("[SIDEBAR] Wayland output destroyed event received");
        self.current_output_name = None;
        self.bound_to_primary = false;
        self.ensure_on_primary_output(qh);
    }
}

impl LayerShellHandler for CurvedSidebar {
    fn closed(&mut self, _: &Connection, qh: &QueueHandle<Self>, layer: &LayerSurface) {
        if self.layer.as_ref() == Some(layer) {
            println!("[SIDEBAR] Layer surface closed by compositor, reattaching to primary display...");
            self.layer = None;
            self.current_output_name = None;
            self.frame_pending = false;
            self.ensure_on_primary_output(qh);
        }
    }

    fn configure(
        &mut self,
        _: &Connection,
        qh: &QueueHandle<Self>,
        layer: &LayerSurface,
        configure: LayerSurfaceConfigure,
        _: u32,
    ) {
        if let Some(ref cur_layer) = self.layer {
            if cur_layer != layer {
                return;
            }
        } else {
            return;
        }

        let w = NonZeroU32::new(configure.new_size.0).map_or(SURFACE_WIDTH, NonZeroU32::get);
        let h = NonZeroU32::new(configure.new_size.1).map_or(self.height, NonZeroU32::get);

        if self.width != w || self.height != h {
            self.width = w;
            self.height = h;
            self.widgets.set_screen_height(h as f32);
            self.target_tab_height = self.compute_target_tab_height();
            self.current_tab_height = self.target_tab_height;
            self.retained_layers.free_caches();
        } else {
            self.retained_layers.invalidate_all();
        }

        self.configured = true;
        self.frame_pending = false;
        self.update_input_region();
        self.draw(qh);
    }
}

impl SeatHandler for CurvedSidebar {
    fn seat_state(&mut self) -> &mut SeatState {
        &mut self.seat_state
    }
    fn new_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
    fn new_capability(&mut self, _: &Connection, qh: &QueueHandle<Self>, seat: wl_seat::WlSeat, capability: Capability) {
        if capability == Capability::Keyboard && self.keyboard.is_none() {
            let keyboard = self.seat_state.get_keyboard(qh, &seat, None).expect("Failed to get keyboard");
            self.keyboard = Some(keyboard);
        }
        if capability == Capability::Pointer && self.pointer.is_none() {
            let pointer = self.seat_state.get_pointer(qh, &seat).expect("Failed to get pointer");
            self.pointer = Some(pointer);
        }
    }
    fn remove_capability(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat, capability: Capability) {
        if capability == Capability::Keyboard && self.keyboard.is_some() {
            self.keyboard.take().unwrap().release();
            self.keyboard_focused = false;
            self.clear_repeat();
        }
        if capability == Capability::Pointer && self.pointer.is_some() {
            self.pointer.take().unwrap().release();
        }
    }
    fn remove_seat(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_seat::WlSeat) {}
}

impl KeyboardHandler for CurvedSidebar {
    fn enter(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: &wl_surface::WlSurface,
        _: u32,
        _: &[u32],
        _: &[Keysym],
    ) {
        println!("[KEYBOARD] enter surface at {:?}", std::time::SystemTime::now());
        self.keyboard_focused = true;
        self.widgets.has_keyboard_focus = true;
        self.needs_redraw = true;
    }

    fn leave(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: &wl_surface::WlSurface,
        _: u32,
    ) {
        println!("[KEYBOARD] leave surface at {:?}", std::time::SystemTime::now());
        self.keyboard_focused = false;
        self.widgets.has_keyboard_focus = false;
        self.clear_repeat();
        self.needs_redraw = true;
    }

    fn press_key(
        &mut self,
        _: &Connection,
        qh: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        event: KeyEvent,
    ) {
        let (_processed, step) = self.process_key_event(event);
        if step {
            self.request_animation_step(qh);
        }
    }

    fn repeat_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        _: KeyEvent,
    ) {
    }

    fn release_key(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        event: KeyEvent,
    ) {
        if self.keyboard_interactivity == KeyboardInteractivity::None {
            return;
        }
        if let Some(ref rep_key) = self.repeating_key {
            if rep_key.raw_code == event.raw_code {
                self.clear_repeat();
            }
        }
        if matches!(event.keysym, Keysym::Down | Keysym::s | Keysym::S) {
            if let Some(cards) = self.widgets.cards.get_mut(&widgets::Page::Fun) {
                for card in cards.iter_mut() {
                    if let Some(gh) = card.as_any_mut_game_host() {
                        if let Some(ref mut g) = gh.active_game {
                            if let Some(tet) = g.as_any_mut_tetris() {
                                tet.soft_drop_held = false;
                                gh.update_schedule(Instant::now());
                            }
                        }
                    }
                }
            }
        }
    }

    fn update_modifiers(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        _: u32,
        modifiers: Modifiers,
        _: RawModifiers,
        _: u32,
    ) {
        self.modifiers = modifiers;
    }

    fn update_repeat_info(
        &mut self,
        _: &Connection,
        _: &QueueHandle<Self>,
        _: &wl_keyboard::WlKeyboard,
        info: RepeatInfo,
    ) {
        match info {
            RepeatInfo::Repeat { rate, delay } => {
                self.repeat_enabled = true;
                self.repeat_rate = rate.get();
                self.repeat_delay = delay;
            }
            RepeatInfo::Disable => {
                self.repeat_enabled = false;
                self.clear_repeat();
            }
        }
    }
}

impl PointerHandler for CurvedSidebar {
    fn pointer_frame(
        &mut self,
        _conn: &Connection,
        qh: &QueueHandle<Self>,
        _pointer: &wl_pointer::WlPointer,
        events: &[PointerEvent],
    ) {
        use PointerEventKind::*;

        for event in events {
            let layer = match self.layer.as_ref() {
                Some(l) => l,
                None => continue,
            };
            if &event.surface != layer.wl_surface() {
                continue;
            }

            match event.kind {
                Enter { .. } => {
                    self.cursor_pos = Some(event.position);
                    self.retract_at = None; // Cancel any pending retract delay

                    let wp_changed = self.check_wallpaper();
                    let win_changed = self.update_windows();

                    if self.target_progress != 1.0 {
                        self.target_progress = 1.0;
                        self.notify_window_poller(PollerCadence::Fast250ms);
                        self.request_animation_step(qh);
                    } else {
                        let hover_changed = self.update_hover();
                        let need_anim = hover_changed
                            || (self.hover_pill_y - self.hover_pill_target_y).abs() > 0.2
                            || (self.hover_pill_opacity - self.hover_pill_target_opacity).abs() > 0.01;

                        if need_anim || wp_changed || win_changed {
                            self.request_animation_step(qh);
                        }
                    }
                }
                Leave { .. } => {
                    self.cursor_pos = None;
                    self.hovered_item = None;
                    self.pressed_item = None;
                    self.hover_pill_target_opacity = 0.0;
                    self.widgets.hovered_action = None;
                    if let Some(_) = self.widgets.dragging_slider.take() {
                        self.widgets.release_press();
                        self.dispatch_service_tasks();
                        self.retained_layers.invalidate_all();
                    } else {
                        self.widgets.release_press();
                    }
                    self.widgets.forward_game_pointer(games::PointerAction::Cancel, (0.0, 0.0));
                    for state in self.key_press_states.values_mut() {
                        state.is_pointer_held = false;
                        if state.frames_in_down >= 8 {
                            state.phase = 2;
                        }
                    }

                    if !self.widgets.is_pinned {
                        if self.target_progress == 1.0 || self.revealed_progress > 0.05 {
                            // Set 2-second grace period before sliding back in
                            self.retract_at = Some(Instant::now() + Duration::from_millis(RETRACT_DELAY_MS));
                        }
                        if self.widgets.target_progress == 1.0 || self.widgets.progress > 0.05 {
                            self.widgets_retract_at = Some(Instant::now() + Duration::from_millis(350));
                        }
                    }

                    self.request_animation_step(qh);
                }
                Motion { .. } => {
                    self.cursor_pos = Some(event.position);
                    self.retract_at = None; // Cancel any pending retract delay

                    let pos_f = (event.position.0 as f32, event.position.1 as f32);
                    let game_motion = self.widgets.forward_game_pointer(games::PointerAction::Motion, pos_f);

                    if let Some(drag_action) = self.widgets.dragging_slider {
                        self.widgets.handle_slider_drag(drag_action, pos_f.0, TAB_WIDTH);
                        self.dispatch_service_tasks();
                        self.retained_layers.invalidate_all();
                        self.needs_redraw = true;
                        self.request_animation_step(qh);
                        return;
                    }

                    if self.target_progress != 1.0 {
                        self.target_progress = 1.0;
                        self.notify_window_poller(PollerCadence::Fast250ms);
                        self.request_animation_step(qh);
                    } else {
                        let win_changed = self.update_windows();
                        let hover_changed = self.update_hover();
                        let need_anim = hover_changed
                            || game_motion
                            || (self.hover_pill_y - self.hover_pill_target_y).abs() > 0.2
                            || (self.hover_pill_opacity - self.hover_pill_target_opacity).abs() > 0.01
                            || (self.hover_pill_h - ITEM_SIZE).abs() > 0.2
                            || (self.widgets.target_progress - self.widgets.progress).abs() > 0.01
                            || !self.key_press_states.is_empty();

                        if need_anim {
                            self.request_animation_step(qh);
                        } else if win_changed && !self.animating {
                            self.needs_redraw = true;
                        }
                    }
                }
                Press { button, .. } => {
                    if button == 0x110 {
                        let pos_f = (event.position.0 as f32, event.position.1 as f32);
                        // Always let game-chrome buttons ([< BACK], [RESTART], etc.) win over board pointer handling
                        if let Some(action) = self.widgets.hovered_action {
                            if matches!(
                                action,
                                WidgetAction::GameBack
                                    | WidgetAction::GameRestart
                                    | WidgetAction::GameKeepGoing
                                    | WidgetAction::GameRetry
                                    | WidgetAction::SwitchPage(_)
                                    | WidgetAction::TogglePin
                            ) {
                                let cx = event.position.0 as f32;
                                self.widgets.handle_click(action, cx, TAB_WIDTH);
                                self.update_keyboard_interactivity();
                                self.request_animation_step(qh);
                                return;
                            }
                        }

                        let game_press = self.widgets.forward_game_pointer(games::PointerAction::Down, pos_f);
                        if game_press {
                            self.needs_redraw = true;
                            self.request_animation_step(qh);
                            return;
                        }

                        // Check if a widget button or slider was clicked
                        if let Some(action) = self.widgets.hovered_action {
                            let cx = event.position.0 as f32;
                            self.widgets.handle_click(action, cx, TAB_WIDTH);
                            if matches!(
                                action,
                                WidgetAction::VolumeSeek
                                    | WidgetAction::BrightnessSeek(_)
                                    | WidgetAction::MediaSeek
                                    | WidgetAction::SlideSysTask(_)
                            ) {
                                self.widgets.dragging_slider = Some(action);
                                self.dispatch_service_tasks();
                                self.retained_layers.invalidate_all();
                            }
                            if self.widgets.config.ui.close_after_action
                                && matches!(action, WidgetAction::QuickAction(_))
                            {
                                self.widgets.is_pinned = false;
                                self.widgets.target_progress = 0.0;
                                self.widgets.unfocus_all();
                            }
                            self.update_keyboard_interactivity();
                            self.request_animation_step(qh);
                            return;
                        }

                        // Clicking outside widgets: clear input focus (except when in an active game)
                        let in_active_game = self.widgets.active_page == Page::Fun
                            && self.widgets.cards.get(&Page::Fun).map_or(false, |cards| {
                                cards.iter().any(|c| c.as_any_game_host().map_or(false, |gh| !gh.is_in_picker))
                            });
                        if !in_active_game {
                            self.widgets.unfocus_all();
                        }

                        // Left click on dock item
                        self.pressed_item = self.hovered_item;
                        if let Some(idx) = self.pressed_item {
                            let item = self.items[idx].clone();
                            let item_id = item.id.clone();

                            // Start keypress downward stroke with tactile compression spring
                            self.key_press_states.insert(
                                item_id.clone(),
                                KeyPressState {
                                    scale: 1.0,
                                    velocity: -0.028,
                                    phase: 1, // downstroke
                                    is_pointer_held: true,
                                    frames_in_down: 0,
                                },
                            );

                            if item.is_menu {
                                println!("[SIDEBAR] Toggling Widgets Drawer...");
                                if self.widgets.target_progress > 0.5 {
                                    self.widgets.target_progress = 0.0;
                                    self.widgets.is_pinned = false; // Closed via item 0 unpins
                                    if let Some(cards) = self.widgets.cards.get_mut(&Page::Fun) {
                                        for card in cards {
                                            if let Some(gh) = card.as_any_mut_game_host() {
                                                gh.on_user_unpin();
                                            }
                                        }
                                    }
                                    self.update_keyboard_interactivity();
                                } else {
                                    self.widgets.target_progress = 1.0;
                                    self.widgets.on_drawer_open();
                                    self.widgets_retract_at = None;
                                }
                                self.request_animation_step(qh);
                            } else if !item.windows.is_empty() {
                                if item.windows.len() == 1 {
                                    let wid = item.windows[0].wid.clone();
                                    if item.is_active {
                                        if let Some(cmd) = self.window_backend.minimize_command(&wid) {
                                            println!("[SIDEBAR] Minimizing active window: {wid}");
                                            self.minimize_window_for_item(&item_id, &wid);
                                            spawn_detached(cmd);
                                        }
                                    } else {
                                        println!("[SIDEBAR] Activating single window: {wid}");
                                        self.activate_window_for_item(&item_id, &wid);
                                        if let Some(cmd) = self.window_backend.activate_command(&wid) {
                                            spawn_detached(cmd);
                                        }
                                    }
                                } else {
                                    // Multiple windows: CYCLE through them on every click!
                                    let curr_pos = item.windows.iter().position(|w| w.active);
                                    let next_idx = if item.is_active {
                                        if let Some(pos) = curr_pos {
                                            (pos + 1) % item.windows.len()
                                        } else {
                                            0
                                        }
                                    } else {
                                        // App is not active: bring up last focused window, or next in cycle
                                        if let Some(pos) = curr_pos {
                                            pos
                                        } else if let Some(last_wid) = self.last_focused_wids.get(&item_id) {
                                            item.windows.iter().position(|w| &w.wid == last_wid).unwrap_or(0)
                                        } else {
                                            0
                                        }
                                    };

                                    let target_wid = item.windows[next_idx].wid.clone();
                                    println!(
                                        "[SIDEBAR] Cycling app '{}' to window {}/{} ({})",
                                        item.name,
                                        next_idx + 1,
                                        item.windows.len(),
                                        target_wid
                                    );

                                    // Immediately update internal state so fast repeated clicks switch immediately!
                                    self.activate_window_for_item(&item_id, &target_wid);

                                    if let Some(cmd) = self.window_backend.activate_command(&target_wid) {
                                        spawn_detached(cmd);
                                    }
                                }
                            } else {
                                // Launch app
                                launch_app(&item.command);
                            }

                            self.request_animation_step(qh);
                        }
                    } else if button == 0x112 {
                        // Middle click: close active window if running
                        if let Some(idx) = self.hovered_item {
                            let item = self.items[idx].clone();
                            let item_id = item.id.clone();
                            self.key_press_states.insert(
                                item_id,
                                KeyPressState {
                                    scale: 1.0,
                                    velocity: -0.028,
                                    phase: 1,
                                    is_pointer_held: false,
                                    frames_in_down: 0,
                                },
                            );

                            if !item.is_menu && !item.windows.is_empty() {
                                let target = item.windows.iter().find(|w| w.active).unwrap_or(&item.windows[0]);
                                println!("[SIDEBAR] Middle click: closing window {}", target.wid);
                                if let Some(cmd) = self.window_backend.close_command(&target.wid) {
                                    spawn_detached(cmd);
                                }
                            }

                            self.request_animation_step(qh);
                        }
                    }
                }
                Release { button, .. } => {
                    if button == 0x110 {
                        let pos_f = (event.position.0 as f32, event.position.1 as f32);
                        let game_up = self.widgets.forward_game_pointer(games::PointerAction::Up, pos_f);
                        if game_up {
                            self.needs_redraw = true;
                            self.request_animation_step(qh);
                        }
                        self.pressed_item = None;
                        if let Some(drag_action) = self.widgets.dragging_slider.take() {
                            self.widgets.handle_slider_drag(drag_action, pos_f.0, TAB_WIDTH);
                            self.widgets.release_press();
                            self.dispatch_service_tasks();
                            self.retained_layers.invalidate_all();
                        } else {
                            self.widgets.release_press();
                        }
                        for state in self.key_press_states.values_mut() {
                            state.is_pointer_held = false;
                            if state.frames_in_down >= 8 {
                                state.phase = 2; // Trigger upstroke bounce!
                            }
                        }
                        if !self.key_press_states.is_empty() || !self.widgets.button_press_states.is_empty() {
                            self.request_animation_step(qh);
                        } else if !self.animating {
                            self.needs_redraw = true;
                        }
                    }
                }
                Axis { vertical, .. } => {
                    let (tab_y, tab_height, _) = self.compute_layout();
                    let in_drawer = if let Some((cx, cy)) = self.cursor_pos {
                        let cx = cx as f32;
                        let cy = cy as f32;
                        let bounds = self.widgets.drawer_bounds(TAB_WIDTH, tab_y, tab_height);
                        widgets::rect_contains(&bounds, cx, cy)
                    } else {
                        false
                    };

                    if in_drawer && self.widgets.can_scroll() {
                        let delta = if vertical.absolute.abs() > 0.001 {
                            vertical.absolute as f32
                        } else {
                            vertical.discrete as f32 * 20.0
                        };
                        self.widgets.handle_scroll(delta);
                        self.widgets.update_hover(TAB_WIDTH, tab_y, tab_height, self.cursor_pos);
                        self.request_animation_step(qh);
                    }
                }
            }
        }
    }
}

impl ShmHandler for CurvedSidebar {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

delegate_registry!(CurvedSidebar);

impl ProvidesRegistryState for CurvedSidebar {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry_state
    }
    registry_handlers![OutputState, SeatState];
}

smithay_client_toolkit::delegate_dispatch2!(CurvedSidebar);

fn main() {
    println!("[SIDEBAR] Initializing Native Rust Application Menu & Taskbar...");

    let conn = Connection::connect_to_env().expect("Failed to connect to Wayland compositor");
    let (globals, mut event_queue) = registry_queue_init(&conn).expect("Registry init failed");
    let qh = event_queue.handle();

    let compositor_state = CompositorState::bind(&globals, &qh).expect("wl_compositor is not available");
    let layer_shell = LayerShell::bind(&globals, &qh).expect("zwlr_layer_shell_v1 is not available");
    let shm = Shm::bind(&globals, &qh).expect("wl_shm is not available");

    let current_wallpaper = get_system_wallpaper();
    let palette = if let Some(ref wp) = current_wallpaper {
        println!("[SIDEBAR] Active wallpaper: {}", wp.display());
        extract_wallpaper_palette(wp)
    } else {
        load_sys_theme_palette().unwrap_or_else(NeobrutalistPalette::default)
    };

    let pool = SlotPool::new((SURFACE_WIDTH * 1080 * 4) as usize, &shm)
        .expect("Failed to create SHM pool");

    let poller_state = Arc::new((Mutex::new(PollerCadence::Slow2s), Condvar::new()));
    let poller_worker_state = poller_state.clone();

    // Spawn background worker to track running windows across Wayland compositors
    let window_backend = WindowBackend::detect();
    println!("[TASKBAR] Using window backend: {}", window_backend.name());
    let (window_tx, window_rx) = channel::<Vec<RawWindow>>();
    if window_backend != WindowBackend::None {
        let poller_backend = window_backend;
        std::thread::spawn(move || {
            let kwin_script = if poller_backend == WindowBackend::KWin {
                let s = paths::resolve_script_path("get_windows.js");
                if s.is_none() {
                    eprintln!("[TASKBAR] Could not locate scripts/get_windows.js; KWin window tracking disabled");
                    return;
                }
                s
            } else {
                None
            };
            let mut last_sig: Option<Vec<DockVisibleWindow>> = None;
            loop {
                KDOTOOL_SPAWNS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                match poller_backend.list_windows(kwin_script.as_ref()) {
                    Ok(wins) => {
                        let sig = windows_dock_signature(&wins);
                        if last_sig.as_ref() != Some(&sig) {
                            last_sig = Some(sig);
                            let _ = window_tx.send(wins);
                        }
                    }
                    Err(e) => {
                        eprintln!("[TASKBAR] {e}");
                    }
                }

                let (lock, cvar) = &*poller_worker_state;
                if let Ok(cadence) = lock.lock() {
                    let timeout = match *cadence {
                        PollerCadence::Fast250ms => Duration::from_millis(250),
                        PollerCadence::Relaxed1s => Duration::from_millis(1000),
                        PollerCadence::Slow2s => Duration::from_millis(2000),
                    };
                    let _ = cvar.wait_timeout(cadence, timeout);
                } else {
                    std::thread::sleep(Duration::from_millis(250));
                }
            }
        });
    } else {
        eprintln!("[TASKBAR] No supported window-tracking backend found (kdotool/hyprctl/swaymsg/niri); running as launcher only");
    }

    // Pinned apps: use config.json `pinned_apps` if provided (easily replaceable),
    // otherwise auto-detect installed cross-DE defaults.
    let loaded_cfg = config::Config::load_or_create();
    let mut pinned_items = vec![
        DockItem::new_pinned("widgets", "Dashboard Widgets", "widgets", &[], &[], true),
    ];
    if let Some(custom_apps) = loaded_cfg.pinned_apps.filter(|a| !a.is_empty()) {
        for app in custom_apps {
            if app.id.is_empty() || app.command.is_empty() {
                continue;
            }
            let cmd_refs: Vec<&str> = app.command.iter().map(|s| s.as_str()).collect();
            let class_refs: Vec<&str> = if app.classes.is_empty() {
                vec![app.id.as_str()]
            } else {
                app.classes.iter().map(|s| s.as_str()).collect()
            };
            let icon = if app.icon.is_empty() { &app.id } else { &app.icon };
            let name = if app.name.is_empty() { &app.id } else { &app.name };
            pinned_items.push(DockItem::new_pinned(&app.id, name, icon, &cmd_refs, &class_refs, false));
        }
    } else {
        let pin_first_installed = |items: &mut Vec<DockItem>, candidates: &[(&str, &str, &str, &str, &[&str])]| {
            for (id, name, icon, bin, classes) in candidates {
                if window_backend::command_exists(bin) {
                    items.push(DockItem::new_pinned(id, name, icon, &[bin], classes, false));
                    break;
                }
            }
        };
        pin_first_installed(&mut pinned_items, &[
            ("firefox", "Firefox", "firefox", "firefox", &["firefox", "org.mozilla.firefox"]),
            ("chromium", "Chromium", "chromium", "chromium", &["chromium", "chromium-browser"]),
            ("brave", "Brave", "brave-browser", "brave", &["brave-browser", "brave"]),
            ("google-chrome", "Chrome", "google-chrome", "google-chrome", &["google-chrome"]),
        ]);
        pin_first_installed(&mut pinned_items, &[
            ("dolphin", "Dolphin", "dolphin", "dolphin", &["dolphin", "org.kde.dolphin"]),
            ("nautilus", "Files", "org.gnome.Nautilus", "nautilus", &["org.gnome.nautilus", "nautilus"]),
            ("thunar", "Thunar", "thunar", "thunar", &["thunar"]),
            ("nemo", "Nemo", "nemo", "nemo", &["nemo"]),
            ("pcmanfm", "PCManFM", "system-file-manager", "pcmanfm", &["pcmanfm", "pcmanfm-qt"]),
        ]);
        pin_first_installed(&mut pinned_items, &[
            ("konsole", "Konsole", "konsole", "konsole", &["konsole", "org.kde.konsole"]),
            ("kitty", "Kitty", "kitty", "kitty", &["kitty"]),
            ("alacritty", "Alacritty", "Alacritty", "alacritty", &["alacritty"]),
            ("foot", "Foot", "foot", "foot", &["foot"]),
            ("wezterm", "WezTerm", "org.wezfurlong.wezterm", "wezterm", &["org.wezfurlong.wezterm", "wezterm"]),
            ("ghostty", "Ghostty", "com.mitchellh.ghostty", "ghostty", &["com.mitchellh.ghostty", "ghostty"]),
            ("gnome-terminal", "Terminal", "org.gnome.Terminal", "gnome-terminal", &["gnome-terminal-server", "gnome-terminal"]),
            ("xfce4-terminal", "Terminal", "org.xfce.terminal", "xfce4-terminal", &["xfce4-terminal"]),
        ]);
        pin_first_installed(&mut pinned_items, &[
            ("settings", "System Settings", "settings", "systemsettings", &["systemsettings", "org.kde.systemsettings"]),
            ("gnome-settings", "Settings", "org.gnome.Settings", "gnome-control-center", &["gnome-control-center", "org.gnome.settings"]),
            ("xfce-settings", "Settings", "org.xfce.settings.manager", "xfce4-settings-manager", &["xfce4-settings-manager"]),
        ]);
    }

    let icon_style = match loaded_cfg.ui.icon_style.to_lowercase().as_str() {
        "system" => "system".to_string(),
        "vector" => "vector".to_string(),
        _ => "dynamic".to_string(),
    };

    let items = pinned_items.clone();
    let initial_tab_height = 9.0 * ITEM_SIZE + 8.0 * ITEM_GAP + 8.0 + 24.0;
    let services = services::Services::new().expect("Failed to initialize background services");
    let last_config_mtime = std::fs::metadata(paths::config_path())
        .and_then(|m| m.modified())
        .ok();

    let mut sidebar = CurvedSidebar {
        registry_state: RegistryState::new(&globals),
        seat_state: SeatState::new(&globals, &qh),
        output_state: OutputState::new(&globals, &qh),
        compositor_state,
        layer_shell,
        shm,
        exit: false,
        configured: false,
        pool,
        width: SURFACE_WIDTH,
        height: 1080,
        layer: None,
        current_output_name: None,
        last_output_check: Instant::now(),
        last_kwin_mtime: std::env::var_os("HOME").and_then(|home| {
            std::fs::metadata(PathBuf::from(home).join(".config/kwinoutputconfig.json"))
                .and_then(|m| m.modified())
                .ok()
        }),
        bound_to_primary: false,
        keyboard: None,
        pointer: None,
        keyboard_interactivity: KeyboardInteractivity::None,
        keyboard_focused: false,
        modifiers: Modifiers::default(),
        repeat_enabled: false,
        repeat_rate: 25,
        repeat_delay: 400,
        repeating_key: None,
        next_repeat_at: None,
        services,
        last_config_check: Instant::now(),
        last_config_mtime,
        palette,
        current_wallpaper,
        last_wallpaper_check: Instant::now(),
        last_wallpaper_mtime: None,
        revealed_progress: 0.0,
        revealed_velocity: 0.0,
        target_progress: 0.0,
        retract_at: None,
        animating: false,
        frame_pending: false,
        frame_pending_since: None,
        last_frame_rendered: Instant::now(),
        physics_accumulator: Duration::ZERO,
        needs_redraw: false,
        last_frame_instant: Instant::now(),
        current_tab_height: initial_tab_height,
        target_tab_height: initial_tab_height,
        tab_height_velocity: 0.0,
        divider2_opacity: 0.0,
        render_bench_samples: Vec::new(),
        window_rx,
        cursor_pos: None,
        hovered_item: None,
        pressed_item: None,
        key_press_states: HashMap::new(),
        last_focused_wids: HashMap::new(),
        last_active_window_wid: None,
        window_backend,
        icon_style,
        last_dock_signature: None,
        window_poller: poller_state,
        pinned_items,
        unpinned_items: vec![],
        items,
        icon_cache: HashMap::new(),
        hover_pill_y: 0.0,
        hover_pill_target_y: 0.0,
        hover_pill_h: ITEM_SIZE,
        hover_pill_opacity: 0.0,
        hover_pill_target_opacity: 0.0,
        active_pill_y: 0.0,
        active_pill_target_y: 0.0,
        active_pill_h: ITEM_SIZE,
        active_pill_opacity: 0.0,
        active_pill_target_opacity: 0.0,
        widgets: widgets::WidgetsDrawer::new(),
        font_engine: widgets::FontEngine::load(),
        widgets_retract_at: None,
        stats_page_was_visible: false,
        next_stats_sample: None,
        next_wifi_query: None,
        last_notif_redraw: Instant::now(),
        notif_burst_count: 0,
        notif_burst_reset: Instant::now(),
        last_redraw_reason: None,
        profiler: LoopProfiler::new(),
        retained_layers: render_layers::RetainedLayers::new(),
        last_drawer_hide: None,
    };

    // Synchronize outputs with Wayland compositor (two roundtrips to receive globals and properties)
    event_queue.roundtrip(&mut sidebar).expect("roundtrip error");
    event_queue.roundtrip(&mut sidebar).expect("roundtrip error");

    // Bind coes-dock to the primary monitor
    if sidebar.icon_style == "system" {
        let initial_icons: Vec<String> = sidebar
            .pinned_items
            .iter()
            .filter(|i| !i.is_menu)
            .map(|i| i.icon.clone())
            .collect();
        for icon in initial_icons {
            sidebar.ensure_icon_cached(&icon);
        }
    }
    sidebar.ensure_on_primary_output(&qh);

    // Synchronize initial window state & active app highlight
    sidebar.update_windows();
    sidebar.update_active_highlight();

    println!("[SIDEBAR] Ready with Application Menu, Taskbar and Widgets! Hover left bezel to test.");

    let mut empty_wake_guard = EmptyWakeGuard::new();

    while !sidebar.exit {
        let dispatched = event_queue.dispatch_pending(&mut sidebar).expect("dispatch error");

        // Drain service responses
        sidebar.drain_service_responses();

        // Check synthetic key repeat (re-checking keyboard_focused!)
        if sidebar.keyboard_focused && sidebar.keyboard_interactivity != KeyboardInteractivity::None && sidebar.repeat_enabled && sidebar.repeat_rate > 0 {
            if let (Some(event), Some(deadline)) = (&sidebar.repeating_key, sidebar.next_repeat_at) {
                let now = Instant::now();
                if now >= deadline {
                    let event_clone = event.clone();
                    if sidebar.widgets.handle_key(&event_clone, &sidebar.modifiers) {
                        sidebar.set_redraw("key_repeat");
                    }
                    let interval_ms = (1000 / sidebar.repeat_rate).max(1);
                    sidebar.next_repeat_at = Some(now + Duration::from_millis(interval_ms as u64));
                }
            }
        }

        let retract_changed = sidebar.check_retract(&qh);
        let win_changed = sidebar.update_windows();
        let wp_changed = sidebar.check_wallpaper();
        let output_changed = sidebar.check_display_config(&qh);

        let cadence = sidebar.current_poller_cadence();
        sidebar.notify_window_poller(cadence);

        if win_changed {
            sidebar.request_animation_step(&qh);
            sidebar.set_redraw("win_changed");
            sidebar.retained_layers.invalidate_all();
        }
        if wp_changed {
            sidebar.set_redraw("wp_changed");
            sidebar.retained_layers.invalidate_all();
        }
        if retract_changed {
            sidebar.set_redraw("retract_changed");
            sidebar.retained_layers.invalidate_all();
        }
        if output_changed {
            sidebar.set_redraw("output_changed");
            sidebar.retained_layers.free_caches();
        }

        let now = Instant::now();

        // Drop retained caches if drawer has been hidden for more than 30s
        if sidebar.widgets.progress < 0.005 && sidebar.widgets.target_progress == 0.0 {
            match sidebar.last_drawer_hide {
                None => sidebar.last_drawer_hide = Some(now),
                Some(hide_time) if hide_time.elapsed() > Duration::from_secs(30) => {
                    sidebar.retained_layers.free_caches();
                }
                _ => {}
            }
        } else {
            sidebar.last_drawer_hide = None;
        }

        if sidebar.widgets.progress >= 0.01 {
            let (ticked, card_reason) = sidebar.widgets.tick(now, true);
            if ticked {
                sidebar.dispatch_service_tasks();
                let reason = card_reason.unwrap_or("widgets_tick");
                sidebar.set_redraw(reason);
            }

            // Periodic redraw only for active Controls or Stats page
            if (sidebar.widgets.active_page == Page::Controls || sidebar.widgets.active_page == Page::Stats)
                && sidebar.widgets.last_periodic_draw.elapsed().as_millis() >= 1000
            {
                sidebar.widgets.last_periodic_draw = now;
                sidebar.set_redraw("periodic_controls_stats");
            }
        }

        // Dispatch any newly requested service jobs
        sidebar.dispatch_service_tasks();

        // 1. Advance UI spring physics using fixed 16ms accumulator
        sidebar.advance_physics_accumulator(now);

        // 2. Query game schedule
        let game_sched = sidebar.widgets.game_schedule();

        // 3. Compute demand-driven idle timeout and next pacing action
        let (idle_timeout, idle_reason) = sidebar.compute_idle_timeout(now);
        let pacing_state = PacingState {
            frame_pending: sidebar.frame_pending,
            frame_pending_since: sidebar.frame_pending_since,
            last_frame_rendered: sidebar.last_frame_rendered,
            ui_animating: sidebar.animating,
            game_schedule: game_sched,
            frame_cap: sidebar.widgets.config.games.frame_cap,
            needs_redraw: sidebar.needs_redraw,
            idle_timeout,
        };

        let action = next_action(pacing_state, now);
        if action.drop_lost_frame {
            sidebar.frame_pending = false;
            sidebar.frame_pending_since = None;
        }

        if action.render_now {
            if matches!(game_sched, games::Schedule::Animating) {
                sidebar.widgets.step_game(now);
            }
            sidebar.draw(&qh);
        }

        empty_wake_guard.record_wake(action.render_now, now, sidebar.profiler.enabled);

        let _ = conn.flush();

        let base_timeout = if action.poll_timeout == Duration::ZERO {
            0
        } else {
            action.poll_timeout.as_micros().div_ceil(1000).min(i32::MAX as u128) as i32
        };
        let timeout = empty_wake_guard.adjust_timeout(base_timeout);

        let notifier_fd = sidebar.services.notifier_fd();
        sidebar.profiler.iterations += 1;
        sidebar.profiler.record_timeout(timeout);

        if let Some(guard) = conn.prepare_read() {
            let mut pfds = [
                libc::pollfd {
                    fd: conn.as_fd().as_raw_fd(),
                    events: libc::POLLIN,
                    revents: 0,
                },
                libc::pollfd {
                    fd: notifier_fd,
                    events: libc::POLLIN,
                    revents: 0,
                },
            ];
            let t_poll_start = Instant::now();
            let ret = unsafe { libc::poll(pfds.as_mut_ptr(), 2, timeout) };
            if sidebar.profiler.enabled {
                sidebar.profiler.time_poll_blocked_us += t_poll_start.elapsed().as_micros() as u64;
                if ret == 0 {
                    sidebar.profiler.wake_timeout += 1;
                    match idle_reason {
                        IdleCapReason::CaretBlink => sidebar.profiler.wake_timeout_caret += 1,
                        IdleCapReason::GameWakeAfter => sidebar.profiler.wake_timeout_game += 1,
                        _ => sidebar.profiler.wake_timeout_other += 1,
                    }
                } else if ret > 0 {
                    if pfds[0].revents & libc::POLLIN != 0 {
                        sidebar.profiler.wake_wayland += 1;
                    }
                    if pfds[1].revents & libc::POLLIN != 0 {
                        sidebar.profiler.wake_notifier += 1;
                    }
                }
            }
            if ret > 0 {
                if pfds[0].revents & libc::POLLIN != 0 {
                    let _ = guard.read();
                }
                if pfds[1].revents & libc::POLLIN != 0 {
                    sidebar.services.drain_notifier();
                    sidebar.drain_service_responses();
                }
            }
        } else if dispatched == 0 {
            sidebar.drain_service_responses();
            std::thread::sleep(Duration::from_millis(1));
        }

        sidebar.profiler.maybe_report();
    }

    println!("[SIDEBAR] Exited cleanly.");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_app_icon_resolution() {
        for app in ["org.kde.kcalc", "org.kde.kate", "vlc", "mpv"] {
            let p = find_app_icon_path(app);
            println!("{app} icon path: {:?}", p);
            if p.is_none() {
                if std::env::var_os("CI").is_some() {
                    continue;
                }
            }
            assert!(p.is_some(), "{app} icon path should be found");
            let pixmap = load_app_pixmap(app);
            assert!(pixmap.is_some(), "{app} pixmap should be rendered");
            let px = pixmap.unwrap();
            assert_eq!(px.width(), 28);
            assert_eq!(px.height(), 28);
        }
        if std::path::Path::new("/var/lib/flatpak/exports/share/applications/org.vinegarhq.Sober.desktop").exists() {
            for alias in ["sober", "org.vinegarhq.Sober"] {
                let p = find_app_icon_path(alias);
                println!("{alias} icon path: {:?}", p);
                assert!(p.is_some(), "{alias} icon path should resolve via .desktop / Flatpak exports");
                assert!(load_app_pixmap(alias).is_some(), "{alias} pixmap should render");
            }
        }
    }

    #[test]
    fn test_transform_scale() {
        let s = 0.85f32;
        let cx = 26.0f32;
        let cy = 26.0f32;
        let t = Transform::from_row(s, 0.0, 0.0, s, cx * (1.0 - s), cy * (1.0 - s));
        let mut pm = tiny_skia::Pixmap::new(52, 52).unwrap();
        let rect = Rect::from_xywh(10.0, 10.0, 32.0, 32.0).unwrap();
        let paint = Paint::default();
        pm.fill_rect(rect, &paint, t, None);
    }

    #[test]
    fn test_key_bounce_physics() {
        let mut scale = 1.0f32;
        let mut velocity = -0.028f32; // initial tap impulse
        let mut phase = 1; // 1 = downstroke, 2 = upstroke bounce
        let mut frames_in_down = 0;
        let is_pointer_held = false;
        let mut settled = false;

        println!("--- Simulating Key Click Bounce ---");
        for frame in 0..60 {
            let target = if phase == 1 { 0.80 } else { 1.0 };
            let stiffness = if phase == 1 { 0.09 } else { 0.08 };
            let damping = if phase == 1 { 0.76 } else { 0.80 };

            let displacement = target - scale;
            velocity = (velocity + displacement * stiffness) * damping;
            scale += velocity;

            frames_in_down += 1;

            if phase == 1 {
                if (scale <= 0.82 && !is_pointer_held && frames_in_down >= 8)
                    || (!is_pointer_held && frames_in_down >= 12)
                {
                    phase = 2;
                }
            } else if phase == 2 {
                if (scale - 1.0).abs() < 0.004 && velocity.abs() < 0.003 && frames_in_down > 15 {
                    println!("Settled at frame {frame} (frames_in_down = {frames_in_down})!");
                    settled = true;
                    break;
                }
            }

            println!("Frame {frame:2}: scale = {scale:.4}, vel = {velocity:.4}, phase = {phase}, frames_in_down = {frames_in_down}");
        }

        assert!(settled, "Key bounce physics should settle within 60 frames");
    }

    #[test]
    fn test_primary_output_detection() {
        if std::env::var_os("CI").is_some() {
            return;
        }
        let has_kwin_cfg = paths::home_dir()
            .map(|h| h.join(".config/kwinoutputconfig.json").exists())
            .unwrap_or(false);
        if !has_kwin_cfg {
            return;
        }
        let primary = get_primary_output_name(None);
        println!("Detected primary output: {:?}", primary);
        assert!(primary.is_some());
    }

    #[test]
    fn test_parse_kwin_primary_output() {
        let sample_kwin_json = r#"[
            {
                "data": [
                    { "connectorName": "eDP-1" },
                    { "connectorName": "HDMI-A-1" }
                ],
                "name": "outputs"
            },
            {
                "data": [
                    {
                        "lidClosed": false,
                        "outputs": [
                            {
                                "enabled": true,
                                "outputIndex": 0,
                                "position": { "x": 1920, "y": 0 },
                                "priority": 2
                            },
                            {
                                "enabled": true,
                                "outputIndex": 1,
                                "position": { "x": 0, "y": 0 },
                                "priority": 1
                            }
                        ]
                    },
                    {
                        "lidClosed": false,
                        "outputs": [
                            {
                                "enabled": true,
                                "outputIndex": 0,
                                "position": { "x": 0, "y": 0 },
                                "priority": 1
                            }
                        ]
                    }
                ],
                "name": "setups"
            }
        ]"#;

        // Dual monitor setup: HDMI-A-1 is priority 1
        let dual = vec!["eDP-1".to_string(), "HDMI-A-1".to_string()];
        let res = parse_kwin_primary_output(sample_kwin_json, Some(&dual));
        assert_eq!(res.as_deref(), Some("HDMI-A-1"));

        // Single monitor setup (laptop only)
        let single = vec!["eDP-1".to_string()];
        let res_single = parse_kwin_primary_output(sample_kwin_json, Some(&single));
        assert_eq!(res_single.as_deref(), Some("eDP-1"));
    }

    #[test]
    fn test_window_cycling_logic() {
        let windows = vec!["w0", "w1", "w2"];
        let mut curr_active: Option<usize> = None;
        let mut is_active = false;

        let mut cycle_sequence = Vec::new();

        for _ in 0..4 {
            let next_idx = if is_active {
                curr_active.map(|pos| (pos + 1) % windows.len()).unwrap_or(0)
            } else {
                curr_active.unwrap_or(0)
            };
            cycle_sequence.push(windows[next_idx]);
            curr_active = Some(next_idx);
            is_active = true;
        }

        assert_eq!(cycle_sequence, vec!["w0", "w1", "w2", "w0"]);
    }

    #[test]
    fn test_interactivity_flip() {
        assert_eq!(desired_interactivity(false), KeyboardInteractivity::None);
        assert_eq!(desired_interactivity(true), KeyboardInteractivity::OnDemand);
    }

    #[test]
    fn test_repeatable_key_filter() {
        let no_mods = Modifiers::default();
        let mut ctrl_mods = Modifiers::default();
        ctrl_mods.ctrl = true;
        let mut alt_mods = Modifiers::default();
        alt_mods.alt = true;

        let char_event = KeyEvent {
            time: 0,
            raw_code: 38,
            keysym: Keysym::a,
            utf8: Some("a".into()),
        };
        assert!(is_repeatable(&char_event, &no_mods));
        assert!(!is_repeatable(&char_event, &ctrl_mods));
        assert!(!is_repeatable(&char_event, &alt_mods));

        let bs_event = KeyEvent {
            time: 0,
            raw_code: 22,
            keysym: Keysym::BackSpace,
            utf8: None,
        };
        assert!(is_repeatable(&bs_event, &no_mods));

        let up_event = KeyEvent {
            time: 0,
            raw_code: 111,
            keysym: Keysym::Up,
            utf8: None,
        };
        assert!(is_repeatable(&up_event, &no_mods));

        let down_event = KeyEvent {
            time: 0,
            raw_code: 116,
            keysym: Keysym::Down,
            utf8: None,
        };
        assert!(is_repeatable(&down_event, &no_mods));

        let esc_event = KeyEvent {
            time: 0,
            raw_code: 9,
            keysym: Keysym::Escape,
            utf8: None,
        };
        assert!(!is_repeatable(&esc_event, &no_mods));

        let tab_event = KeyEvent {
            time: 0,
            raw_code: 23,
            keysym: Keysym::Tab,
            utf8: None,
        };
        assert!(!is_repeatable(&tab_event, &no_mods));
    }

    #[test]
    fn test_next_action_idle_in_game_states() {
        let now = Instant::now();
        // Waiting, paused, idle
        for sched in [
            games::Schedule::Idle,
            games::Schedule::WakeAfter(Duration::from_millis(150)),
        ] {
            let state = PacingState {
                frame_pending: false,
                frame_pending_since: None,
                last_frame_rendered: now - Duration::from_millis(100),
                ui_animating: false,
                game_schedule: sched,
                frame_cap: 60,
                needs_redraw: false,
                idle_timeout: Duration::from_millis(1500),
            };
            let action = next_action(state, now);
            assert!(!action.render_now, "Idle game state must not render when needs_redraw is false");
            if sched == games::Schedule::Idle {
                assert!(action.poll_timeout >= Duration::from_millis(1000));
            } else {
                assert_eq!(action.poll_timeout, Duration::from_millis(150));
            }
        }
    }

    #[test]
    fn test_consecutive_empty_wake_backoff() {
        let mut guard = EmptyWakeGuard::new();
        let t0 = Instant::now();

        // 20 unrendered wakes within 50ms: backoff should NOT be active yet
        for i in 1..=20 {
            guard.record_wake(false, t0 + Duration::from_millis(i * 2), false);
            assert!(!guard.backoff_active);
            assert_eq!(guard.adjust_timeout(0), 0);
        }

        // 21st unrendered wake within 100ms: backoff MUST activate!
        guard.record_wake(false, t0 + Duration::from_millis(45), false);
        assert!(guard.backoff_active);
        assert_eq!(guard.adjust_timeout(0), 10);
        assert_eq!(guard.adjust_timeout(5), 10);
        assert_eq!(guard.adjust_timeout(25), 25);

        // A single rendered wake must immediately clear backoff!
        guard.record_wake(true, t0 + Duration::from_millis(50), false);
        assert!(!guard.backoff_active);
        assert_eq!(guard.consecutive_empty, 0);
        assert_eq!(guard.adjust_timeout(0), 0);
    }

    #[test]
    fn test_next_action_idle_game_never_keeps_loop_awake() {
        let now = Instant::now();
        let state = PacingState {
            frame_pending: false,
            frame_pending_since: None,
            last_frame_rendered: now - Duration::from_secs(1),
            ui_animating: false,
            game_schedule: games::Schedule::Idle,
            frame_cap: 30,
            needs_redraw: false,
            idle_timeout: Duration::from_millis(2000),
        };
        let action = next_action(state, now);
        assert!(!action.render_now);
        assert_eq!(action.poll_timeout, Duration::from_millis(2000));
        assert!(!action.drop_lost_frame);
    }

    #[test]
    fn test_next_action_cap_30_one_render_per_33ms() {
        let t0 = Instant::now();
        let state = PacingState {
            frame_pending: false,
            frame_pending_since: None,
            last_frame_rendered: t0,
            ui_animating: false,
            game_schedule: games::Schedule::Animating,
            frame_cap: 30,
            needs_redraw: false,
            idle_timeout: Duration::from_millis(2000),
        };

        // At 10ms: too early to render
        let action_10ms = next_action(state.clone(), t0 + Duration::from_millis(10));
        assert!(!action_10ms.render_now);
        assert!(action_10ms.poll_timeout <= Duration::from_millis(24));

        // At 34ms: ready to render
        let action_34ms = next_action(state.clone(), t0 + Duration::from_millis(34));
        assert!(action_34ms.render_now);
        assert_eq!(action_34ms.poll_timeout, Duration::ZERO);
    }

    #[test]
    fn test_next_action_lost_frame_dropped_after_100ms() {
        let t0 = Instant::now();
        let state = PacingState {
            frame_pending: true,
            frame_pending_since: Some(t0),
            last_frame_rendered: t0,
            ui_animating: false,
            game_schedule: games::Schedule::Animating,
            frame_cap: 30,
            needs_redraw: false,
            idle_timeout: Duration::from_millis(2000),
        };

        // At 50ms: still waiting for frame callback
        let action_50ms = next_action(state.clone(), t0 + Duration::from_millis(50));
        assert!(!action_50ms.render_now);
        assert!(!action_50ms.drop_lost_frame);

        // At 105ms: dropped lost frame and allowed to render
        let action_105ms = next_action(state, t0 + Duration::from_millis(105));
        assert!(action_105ms.drop_lost_frame);
        assert!(action_105ms.render_now);
    }

    #[test]
    fn test_next_action_no_render_when_nothing_changed() {
        let now = Instant::now();
        let state = PacingState {
            frame_pending: false,
            frame_pending_since: None,
            last_frame_rendered: now - Duration::from_millis(500),
            ui_animating: false,
            game_schedule: games::Schedule::Idle,
            frame_cap: 60,
            needs_redraw: false,
            idle_timeout: Duration::from_millis(1500),
        };
        let action = next_action(state, now);
        assert!(!action.render_now);
        assert_eq!(action.poll_timeout, Duration::from_millis(1500));
    }

    #[test]
    fn test_next_action_at_most_one_render_per_iteration() {
        let t0 = Instant::now();
        let mut state = PacingState {
            frame_pending: false,
            frame_pending_since: None,
            last_frame_rendered: t0 - Duration::from_millis(100),
            ui_animating: true,
            game_schedule: games::Schedule::Idle,
            frame_cap: 60,
            needs_redraw: true,
            idle_timeout: Duration::from_millis(2000),
        };

        let action = next_action(state.clone(), t0);
        assert!(action.render_now);

        // After rendering, frame_pending is set and last_frame_rendered updated
        state.frame_pending = true;
        state.frame_pending_since = Some(t0);
        state.last_frame_rendered = t0;
        state.needs_redraw = false;

        let second_call = next_action(state, t0);
        assert!(!second_call.render_now);
    }

    #[test]
    fn test_next_action_wake_after_respects_timeout_and_no_render_without_redraw() {
        let t0 = Instant::now();
        let state = PacingState {
            frame_pending: false,
            frame_pending_since: None,
            last_frame_rendered: t0 - Duration::from_millis(500),
            ui_animating: false,
            game_schedule: games::Schedule::WakeAfter(Duration::from_millis(150)),
            frame_cap: 60,
            needs_redraw: false,
            idle_timeout: Duration::from_millis(2000),
        };

        // When needs_redraw is false, WakeAfter produces NO render and sleeps for exactly WakeAfter duration
        let action = next_action(state.clone(), t0);
        assert!(!action.render_now);
        assert_eq!(action.poll_timeout, Duration::from_millis(150));

        // When a tick marks needs_redraw = true, next_action allows exactly one render immediately
        let mut ready_state = state;
        ready_state.needs_redraw = true;
        let ready_action = next_action(ready_state, t0);
        assert!(ready_action.render_now);
        assert_eq!(ready_action.poll_timeout, Duration::ZERO);
    }

    #[test]
    fn test_next_action_wake_after_min_with_other_deadlines() {
        let t0 = Instant::now();
        // Case 1: WakeAfter is shorter than idle timeout (e.g. 80ms vs 2000ms) -> 80ms
        let state1 = PacingState {
            frame_pending: false,
            frame_pending_since: None,
            last_frame_rendered: t0,
            ui_animating: false,
            game_schedule: games::Schedule::WakeAfter(Duration::from_millis(80)),
            frame_cap: 30,
            needs_redraw: false,
            idle_timeout: Duration::from_millis(2000),
        };
        let act1 = next_action(state1, t0);
        assert_eq!(act1.poll_timeout, Duration::from_millis(80));

        // Case 2: Other deadline is shorter than WakeAfter (e.g. 50ms clock deadline vs 150ms WakeAfter) -> 50ms
        let state2 = PacingState {
            frame_pending: false,
            frame_pending_since: None,
            last_frame_rendered: t0,
            ui_animating: false,
            game_schedule: games::Schedule::WakeAfter(Duration::from_millis(150)),
            frame_cap: 30,
            needs_redraw: false,
            idle_timeout: Duration::from_millis(50),
        };
        let act2 = next_action(state2, t0);
        assert_eq!(act2.poll_timeout, Duration::from_millis(50));
    }

    #[test]
    fn test_next_action_wake_after_never_animates_at_cap() {
        let t0 = Instant::now();
        // Even if 100ms has elapsed since last render, WakeAfter without needs_redraw does NOT trigger a frame
        let state = PacingState {
            frame_pending: false,
            frame_pending_since: None,
            last_frame_rendered: t0 - Duration::from_millis(100),
            ui_animating: false,
            game_schedule: games::Schedule::WakeAfter(Duration::from_millis(120)),
            frame_cap: 60,
            needs_redraw: false,
            idle_timeout: Duration::from_millis(2000),
        };
        let action = next_action(state, t0);
        assert!(!action.render_now);
        assert_eq!(action.poll_timeout, Duration::from_millis(120));
    }

    #[test]
    fn test_fake_game_wake_after_cadence() {
        use crate::widgets::card::Card;

        struct FakeTickGame {
            tick_count: u32,
            interval: Duration,
            acc: Duration,
        }
        impl games::Game for FakeTickGame {
            fn name(&self) -> &'static str { "fake" }
            fn icon(&self) -> &'static str { "fake" }
            fn update(&mut self, dt: Duration) -> games::Schedule {
                self.acc += dt;
                while self.acc >= self.interval {
                    self.acc -= self.interval;
                    self.tick_count += 1;
                }
                games::Schedule::WakeAfter(self.interval)
            }
            fn render(&self, _: &mut tiny_skia::PixmapMut, _: &tiny_skia::Rect, _: Option<&widgets::draw::FontEngine>, _: &theme::NeobrutalistPalette, _: f32, _: bool) {}
            fn on_key(&mut self, _: &smithay_client_toolkit::seat::keyboard::KeyEvent, _: &smithay_client_toolkit::seat::keyboard::Modifiers) -> bool { false }
            fn on_pointer(&mut self, _: games::PointerAction, _: (f32, f32), _: &tiny_skia::Rect) -> bool { false }
            fn pause(&mut self) {}
            fn resume(&mut self) {}
            fn score(&self) -> u32 { self.tick_count }
            fn best(&self) -> u32 { self.tick_count }
            fn restart(&mut self) { self.tick_count = 0; self.acc = Duration::ZERO; }
        }

        let mut host = games::GameHostCard::new();
        let fake = Box::new(FakeTickGame {
            tick_count: 0,
            interval: Duration::from_millis(100),
            acc: Duration::ZERO,
        });
        host.active_game = Some(fake);
        host.is_in_picker = false;

        let t0 = Instant::now();
        // Initial step returns WakeAfter(100ms)
        let (s0, _) = host.step_game(t0);
        assert_eq!(s0, games::Schedule::WakeAfter(Duration::from_millis(100)));

        // At t0 + 50ms, schedule remaining is 50ms and no tick occurs
        let sched_50 = host.current_schedule_at(t0 + Duration::from_millis(50));
        assert_eq!(sched_50, games::Schedule::WakeAfter(Duration::from_millis(50)));
        assert!(!host.tick(t0 + Duration::from_millis(50), true));

        // At t0 + 100ms, tick occurs, returns true (changed), and schedules next WakeAfter(100ms)
        assert!(host.tick(t0 + Duration::from_millis(100), true));
        let sched_100 = host.current_schedule_at(t0 + Duration::from_millis(100));
        assert_eq!(sched_100, games::Schedule::WakeAfter(Duration::from_millis(100)));
        assert_eq!(host.active_game.as_ref().unwrap().score(), 1);
    }

    #[test]
    fn test_drop_key_events_when_interactivity_none() {
        let mut widgets = widgets::WidgetsDrawer::new();
        widgets.is_pinned = true;
        let mut repeating_key = None;
        let mut needs_redraw = false;
        let modifiers = Modifiers::default();
        let esc_key = KeyEvent {
            time: 0,
            raw_code: 9,
            keysym: Keysym::Escape,
            utf8: None,
        };

        let mut interactivity_changed = false;
        let mut paste_called = false;

        // 1. With KeyboardInteractivity::None, simulated key event is dropped and produces NO state change
        let processed = dispatch_key_event(
            KeyboardInteractivity::None,
            &esc_key,
            &modifiers,
            &mut widgets,
            &mut repeating_key,
            &mut needs_redraw,
            true,
            25,
            || interactivity_changed = true,
            || paste_called = true,
        );

        assert!(!processed, "Key event must be dropped when interactivity is None");
        assert!(widgets.is_pinned, "is_pinned must NOT change when interactivity is None");
        assert!(!needs_redraw, "needs_redraw must remain false");
        assert!(repeating_key.is_none(), "No repeating key scheduled");
        assert!(!interactivity_changed, "Interactivity must not change");
        assert!(!paste_called, "Paste must not be called");

        // 2. With KeyboardInteractivity::OnDemand, key event is processed and updates state
        let processed_ondemand = dispatch_key_event(
            KeyboardInteractivity::OnDemand,
            &esc_key,
            &modifiers,
            &mut widgets,
            &mut repeating_key,
            &mut needs_redraw,
            true,
            25,
            || interactivity_changed = true,
            || paste_called = true,
        );

        assert!(processed_ondemand, "Key event must be processed when interactivity is OnDemand");
        assert!(!widgets.is_pinned, "is_pinned should be unpinned by Escape");
        assert!(interactivity_changed, "Interactivity change must be triggered by Escape unpin");
    }

    #[test]
    fn test_drop_synthetic_key_repeats_when_game_ignores_repeat() {
        let mut widgets = widgets::WidgetsDrawer::new();
        widgets.switch_page(widgets::Page::Fun);
        let mut repeating_key = None;
        let mut needs_redraw = false;
        let modifiers = Modifiers::default();
        let down_key = KeyEvent {
            time: 0,
            raw_code: 116,
            keysym: Keysym::Down,
            utf8: None,
        };

        // 1. In Fun picker, ignores_key_repeat is true -> repeating_key must not be set
        assert!(widgets.ignores_key_repeat());
        let _ = dispatch_key_event(
            KeyboardInteractivity::OnDemand,
            &down_key,
            &modifiers,
            &mut widgets,
            &mut repeating_key,
            &mut needs_redraw,
            true,
            25,
            || {},
            || {},
        );
        assert!(repeating_key.is_none(), "Picker must drop synthetic key repeats");

        // 2. Launch 2048: ignores_key_repeat is false -> repeating_key can be set
        widgets.handle_click(widgets::WidgetAction::LaunchGame("2048"), 50.0, 0.0);
        assert!(!widgets.ignores_key_repeat());
        let _ = dispatch_key_event(
            KeyboardInteractivity::OnDemand,
            &down_key,
            &modifiers,
            &mut widgets,
            &mut repeating_key,
            &mut needs_redraw,
            true,
            25,
            || {},
            || {},
        );
        if repeating_key.is_none() {
            let up_key = KeyEvent {
                time: 0,
                raw_code: 111,
                keysym: Keysym::Up,
                utf8: None,
            };
            let _ = dispatch_key_event(
                KeyboardInteractivity::OnDemand,
                &up_key,
                &modifiers,
                &mut widgets,
                &mut repeating_key,
                &mut needs_redraw,
                true,
                25,
                || {},
                || {},
            );
        }
        assert!(repeating_key.is_some(), "2048 allows repeat keys");
        repeating_key = None;

        // 3. Launch Reaction: ignores_key_repeat is true -> dropped
        widgets.handle_click(widgets::WidgetAction::LaunchGame("Reaction"), 50.0, 0.0);
        assert!(widgets.ignores_key_repeat());
        let space_key = KeyEvent {
            time: 0,
            raw_code: 65,
            keysym: Keysym::space,
            utf8: Some(" ".into()),
        };
        let _ = dispatch_key_event(
            KeyboardInteractivity::OnDemand,
            &space_key,
            &modifiers,
            &mut widgets,
            &mut repeating_key,
            &mut needs_redraw,
            true,
            25,
            || {},
            || {},
        );
        assert!(repeating_key.is_none(), "Reaction Time must drop synthetic key repeats");

        // 4. Launch Runner: ignores_key_repeat is true -> dropped
        widgets.handle_click(widgets::WidgetAction::LaunchGame("Runner"), 50.0, 0.0);
        assert!(widgets.ignores_key_repeat());
        let _ = dispatch_key_event(
            KeyboardInteractivity::OnDemand,
            &space_key,
            &modifiers,
            &mut widgets,
            &mut repeating_key,
            &mut needs_redraw,
            true,
            25,
            || {},
            || {},
        );
        assert!(repeating_key.is_none(), "Runner must drop synthetic key repeats");
    }

    #[test]
    fn test_focus_restore_target() {
        let items = vec![DockItem {
            id: "kate".into(),
            name: "Kate".into(),
            icon: "kate".into(),
            command: vec![],
            match_classes: vec![],
            is_menu: false,
            is_pinned: true,
            is_running: true,
            is_active: false,
            windows: vec![RawWindow {
                wid: "win-kate-101".into(),
                class: "kate".into(),
                active: false,
                minimized: false,
                title: "Kate".into(),
            }],
            entry_progress: 1.0,
        }];

        // 1. Restores focus when transitioning OnDemand -> None, surface was keyboard focused, and window exists
        assert_eq!(
            focus_restore_target(
                KeyboardInteractivity::OnDemand,
                KeyboardInteractivity::None,
                true,
                Some("win-kate-101"),
                &items
            ),
            Some("win-kate-101".into())
        );

        // 2. Does not restore if our surface was not keyboard focused
        assert_eq!(
            focus_restore_target(
                KeyboardInteractivity::OnDemand,
                KeyboardInteractivity::None,
                false,
                Some("win-kate-101"),
                &items
            ),
            None
        );

        // 3. Does not restore if target window no longer exists
        assert_eq!(
            focus_restore_target(
                KeyboardInteractivity::OnDemand,
                KeyboardInteractivity::None,
                true,
                Some("win-closed-999"),
                &items
            ),
            None
        );

        // 4. Does not restore if transition was not OnDemand -> None
        assert_eq!(
            focus_restore_target(
                KeyboardInteractivity::None,
                KeyboardInteractivity::OnDemand,
                true,
                Some("win-kate-101"),
                &items
            ),
            None
        );
    }

    #[test]
    fn test_window_dedupe_reordered_list() {
        let w1 = RawWindow { wid: "1".into(), class: "firefox".into(), active: true, minimized: false, title: "Title 1".into() };
        let w2 = RawWindow { wid: "2".into(), class: "konsole".into(), active: false, minimized: true, title: "Title 2".into() };

        let list_a = vec![w1.clone(), w2.clone()];
        let list_b = vec![w2, w1];

        assert!(are_window_lists_equal_dock(&list_a, &list_b));
        assert_eq!(windows_dock_signature(&list_a), windows_dock_signature(&list_b));
    }

    #[test]
    fn test_window_dedupe_changed_caption_only() {
        let w1 = RawWindow { wid: "1".into(), class: "firefox".into(), active: true, minimized: false, title: "Google Search".into() };
        let w2 = RawWindow { wid: "1".into(), class: "firefox".into(), active: true, minimized: false, title: "YouTube".into() };

        let list_a = vec![w1];
        let list_b = vec![w2];

        assert!(are_window_lists_equal_dock(&list_a, &list_b));
        assert_eq!(windows_dock_signature(&list_a), windows_dock_signature(&list_b));
    }

    #[test]
    fn test_window_dedupe_window_added() {
        let w1 = RawWindow { wid: "1".into(), class: "firefox".into(), active: true, minimized: false, title: "Title 1".into() };
        let w2 = RawWindow { wid: "2".into(), class: "konsole".into(), active: false, minimized: false, title: "Title 2".into() };

        let list_a = vec![w1.clone()];
        let list_b = vec![w1, w2];

        assert!(!are_window_lists_equal_dock(&list_a, &list_b));
        assert_ne!(windows_dock_signature(&list_a), windows_dock_signature(&list_b));
    }

    #[test]
    fn test_window_dedupe_window_minimized() {
        let w1 = RawWindow { wid: "1".into(), class: "firefox".into(), active: true, minimized: false, title: "Title 1".into() };
        let w1_min = RawWindow { wid: "1".into(), class: "firefox".into(), active: false, minimized: true, title: "Title 1".into() };

        let list_a = vec![w1];
        let list_b = vec![w1_min];

        assert!(!are_window_lists_equal_dock(&list_a, &list_b));
        assert_ne!(windows_dock_signature(&list_a), windows_dock_signature(&list_b));
    }

    #[test]
    fn test_auto_mid_align_and_no_overflow() {
        for screen_h in [768.0f32, 1080.0f32, 1440.0f32] {
            let max_allowed_tab_h = screen_h - 2.0 * (FILLET_SIZE + 12.0);

            for (total_items, unpinned_count) in [(9, 0), (12, 3), (18, 9), (28, 19), (40, 31)] {
                let tab_h = compute_target_tab_height_pure(total_items, unpinned_count, screen_h);
                let (tab_y, tab_height, _content_h) = compute_layout_pure(tab_h, screen_h);

                // Tab height must never exceed max allowed
                assert!(
                    tab_height <= max_allowed_tab_h + 0.01,
                    "Tab height {tab_height} exceeds max allowed {max_allowed_tab_h} for screen_h {screen_h}"
                );

                // Auto mid-align: center of the dock should match center of screen (within 0.5px) unless clamped
                let dock_center = tab_y + tab_height / 2.0;
                let screen_center = screen_h / 2.0;
                assert!(
                    (dock_center - screen_center).abs() <= 1.0,
                    "Dock center {dock_center} should match screen center {screen_center} for screen {screen_h}, items {total_items}"
                );

                // Top fillet boundary check
                let top_fillet = tab_y - FILLET_SIZE;
                assert!(
                    top_fillet >= 12.0 - 0.01,
                    "Top fillet {top_fillet} overflows above screen margin for screen {screen_h}, items {total_items}"
                );

                // Bottom fillet boundary check
                let bottom_fillet = tab_y + tab_height + FILLET_SIZE;
                assert!(
                    bottom_fillet <= screen_h - 12.0 + 0.01,
                    "Bottom fillet {bottom_fillet} overflows below screen margin for screen {screen_h}, items {total_items}"
                );

                // Verify every item rect fits comfortably inside tab
                let (item_size, item_gap) = compute_item_metrics_pure(total_items, unpinned_count, screen_h);
                for i in 0..total_items {
                    let rect = compute_item_rect_pure(i, 9, unpinned_count, tab_y, item_size, item_gap);
                    assert!(rect.top() >= tab_y + 12.0 - 0.01);
                    assert!(rect.bottom() <= tab_y + tab_height - 12.0 + 0.01);
                }
            }
        }
    }

    #[test]
    fn test_item_metrics_scaling() {
        // Standard 9 items on 1080p: exact default metrics
        let (s9, g9) = compute_item_metrics_pure(9, 0, 1080.0);
        assert_eq!(s9, ITEM_SIZE);
        assert_eq!(g9, ITEM_GAP);

        // Heavy workload: 35 apps on 1080p -> scales down gracefully
        let (s35, g35) = compute_item_metrics_pure(35, 26, 1080.0);
        assert!(s35 < ITEM_SIZE, "Tile size should scale down from 36.0, got {s35}");
        assert!(s35 >= 16.0, "Tile size should remain readable (>= 16.0), got {s35}");
        assert!(g35 < ITEM_GAP && g35 >= 1.0, "Tile gap should scale down proportionally, got {g35}");

        // Small screen: 20 apps on 768p -> scales down and fits within max tab height
        let (s20, _g20) = compute_item_metrics_pure(20, 11, 768.0);
        assert!(s20 < ITEM_SIZE);
        let tab_h = compute_target_tab_height_pure(20, 11, 768.0);
        let max_tab_h = 768.0 - 2.0 * (FILLET_SIZE + 12.0);
        assert!(tab_h <= max_tab_h + 0.01);
    }
}
