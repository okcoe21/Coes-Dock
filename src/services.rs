use std::any::Any;
use std::collections::{HashMap, HashSet, VecDeque};
use std::os::fd::RawFd;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MediaStateData {
    pub player_name: String,
    pub status: String,
    pub title: String,
    pub artist: String,
    pub position_secs: f32,
    pub length_secs: f32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct VolumeStateData {
    pub volume: f32,
    pub muted: bool,
    pub mic_muted: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SysStatsData {
    pub last_total: u64,
    pub last_idle: u64,
    pub cpu_pct: f32,
    pub ram_used_gb: f32,
    pub ram_total_gb: f32,
    pub ram_pct: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DisplayBrightnessData {
    pub id: String,
    pub label: String,
    pub current: i32,
    pub max: i32,
    pub is_internal: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct BatteryStateData {
    pub available: bool,
    pub capacity: u8,
    pub status: String,
    pub time_remaining_mins: Option<u32>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PowerProfileStateData {
    pub available: bool,
    pub active: crate::widgets::card::PowerProfile,
    pub profiles: Vec<crate::widgets::card::PowerProfile>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TogglesStateData {
    pub available: bool,
    pub wifi: bool,
    pub bluetooth: bool,
    pub nightlight: bool,
    pub airplane: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct AudioSinkData {
    pub id: u32,
    pub name: String,
    pub is_default: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum WeatherCondition {
    Sun,
    Cloud,
    Rain,
    Snow,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WeatherData {
    pub temperature: f32,
    pub condition: WeatherCondition,
    pub temp_max: f32,
    pub temp_min: f32,
    pub unit: String,
    pub fetched_at_secs: u64,
    pub is_stale_offline: bool,
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct NextEventData {
    pub title: String,
    pub relative_time: String,
    pub start_timestamp: i64,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct NotificationItem {
    pub id: u64,
    pub app: String,
    pub summary: String,
    pub body: String,
    pub timestamp_secs: u64,
}

pub enum NotificationCommand {
    Dismiss(u64),
    ClearAll,
    Shutdown,
}

pub struct ServiceResponse {
    pub key: &'static str,
    pub payload: Result<Box<dyn Any + Send>, String>,
}

pub struct EventFdNotifier {
    fd: RawFd,
}

impl EventFdNotifier {
    pub fn new() -> std::io::Result<Self> {
        let fd = unsafe { libc::eventfd(0, libc::EFD_NONBLOCK | libc::EFD_CLOEXEC) };
        if fd < 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(Self { fd })
    }

    pub fn raw_fd(&self) -> RawFd {
        self.fd
    }

    pub fn notify(&self) {
        let val: u64 = 1;
        loop {
            let res = unsafe { libc::write(self.fd, &val as *const u64 as *const libc::c_void, 8) };
            if res >= 0 {
                break;
            }
            let err = std::io::Error::last_os_error();
            if err.raw_os_error() == Some(libc::EINTR) {
                continue;
            }
            if err.raw_os_error() == Some(libc::EAGAIN) {
                break;
            }
            eprintln!("[SERVICES] eventfd write error: {err}");
            break;
        }
    }

    pub fn read_count(&self) -> u64 {
        let mut val: u64 = 0;
        loop {
            let res =
                unsafe { libc::read(self.fd, &mut val as *mut u64 as *mut libc::c_void, 8) };
            if res >= 0 {
                return val;
            }
            let err = std::io::Error::last_os_error();
            if err.raw_os_error() == Some(libc::EINTR) {
                continue;
            }
            if err.raw_os_error() == Some(libc::EAGAIN) {
                return 0;
            }
            eprintln!("[SERVICES] eventfd read error: {err}");
            return 0;
        }
    }
}

impl Drop for EventFdNotifier {
    fn drop(&mut self) {
        unsafe {
            libc::close(self.fd);
        }
    }
}

type JobFn = Box<dyn FnOnce() -> Box<dyn Any + Send> + Send>;

struct JobQueue {
    queue: VecDeque<&'static str>,
    queued_jobs: HashMap<&'static str, JobFn>,
    running_keys: HashSet<&'static str>,
    pending_jobs: HashMap<&'static str, JobFn>,
    shutdown: bool,
}

impl JobQueue {
    fn new() -> Self {
        Self {
            queue: VecDeque::new(),
            queued_jobs: HashMap::new(),
            running_keys: HashSet::new(),
            pending_jobs: HashMap::new(),
            shutdown: false,
        }
    }

    fn enqueue(&mut self, key: &'static str, task: JobFn) {
        if self.running_keys.contains(key) {
            // One is currently running: remember at most one pending (latest wins)
            self.pending_jobs.insert(key, task);
        } else {
            // Not running: if already queued, replace in-place (latest wins)
            if self.queued_jobs.contains_key(key) {
                self.queued_jobs.insert(key, task);
            } else {
                self.queue.push_back(key);
                self.queued_jobs.insert(key, task);
            }
        }
    }

    fn pop_job(&mut self) -> Option<(&'static str, JobFn)> {
        while let Some(key) = self.queue.pop_front() {
            if let Some(task) = self.queued_jobs.remove(key) {
                self.running_keys.insert(key);
                return Some((key, task));
            }
        }
        None
    }

    fn finish_job(&mut self, key: &'static str) {
        self.running_keys.remove(key);
        // If there was a pending task while running, queue it now
        if let Some(pending_task) = self.pending_jobs.remove(key) {
            self.queue.push_back(key);
            self.queued_jobs.insert(key, pending_task);
        }
    }
}

pub struct MicMeter {
    running: Arc<AtomicBool>,
    peak_level: Arc<AtomicU32>, // (peak * 1000.0) as u32
    child_pid: Arc<Mutex<Option<u32>>>,
}

impl MicMeter {
    pub fn new() -> Self {
        Self {
            running: Arc::new(AtomicBool::new(false)),
            peak_level: Arc::new(AtomicU32::new(0)),
            child_pid: Arc::new(Mutex::new(None)),
        }
    }

    pub fn start(&self) {
        if self.running.swap(true, Ordering::SeqCst) {
            return;
        }

        let running = Arc::clone(&self.running);
        let peak_level = Arc::clone(&self.peak_level);
        let child_pid = Arc::clone(&self.child_pid);

        thread::Builder::new()
            .name("mic_meter_thread".to_string())
            .spawn(move || {
                let mut child = match Command::new("parec")
                    .args(["--latency-msec=50", "--rate=8000", "--channels=1", "--format=s16le"])
                    .stdout(Stdio::piped())
                    .stderr(Stdio::null())
                    .spawn()
                {
                    Ok(c) => c,
                    Err(e) => {
                        eprintln!("[SERVICES] Failed to spawn parec for mic meter: {e}");
                        running.store(false, Ordering::SeqCst);
                        return;
                    }
                };

                if let Ok(mut lock) = child_pid.lock() {
                    *lock = Some(child.id());
                }

                if let Some(mut stdout) = child.stdout.take() {
                    use std::io::Read;
                    let mut buf = [0u8; 512];
                    let mut current_peak = 0.0f32;

                    while running.load(Ordering::Relaxed) {
                        match stdout.read_exact(&mut buf) {
                            Ok(()) => {
                                let mut max_sample = 0i16;
                                for chunk in buf.as_chunks::<2>().0 {
                                    let s = i16::from_le_bytes([chunk[0], chunk[1]]);
                                    let abs_s = s.saturating_abs();
                                    if abs_s > max_sample {
                                        max_sample = abs_s;
                                    }
                                }
                                let sample_peak = max_sample as f32 / 32768.0;
                                current_peak = sample_peak.max(current_peak * 0.80);
                                let scaled = (current_peak * 1000.0).clamp(0.0, 1000.0) as u32;
                                peak_level.store(scaled, Ordering::Relaxed);
                            }
                            Err(_) => break,
                        }
                    }
                }

                let _ = child.kill();
                let _ = child.wait();
                peak_level.store(0, Ordering::SeqCst);
                if let Ok(mut lock) = child_pid.lock() {
                    *lock = None;
                }
            })
            .expect("spawn mic_meter_thread");
    }

    pub fn stop(&self) {
        if self.running.swap(false, Ordering::SeqCst) {
            if let Ok(lock) = self.child_pid.lock() {
                if let Some(pid) = *lock {
                    unsafe {
                        libc::kill(pid as i32, libc::SIGTERM);
                    }
                }
            }
            self.peak_level.store(0, Ordering::SeqCst);
        }
    }

    pub fn get_level(&self) -> f32 {
        self.peak_level.load(Ordering::Relaxed) as f32 / 1000.0
    }
}

struct WorkerShared {
    queue: Mutex<JobQueue>,
    cond: Condvar,
    response_tx: Sender<ServiceResponse>,
    notifier: Arc<EventFdNotifier>,
}

pub struct Services {
    shared: Arc<WorkerShared>,
    response_rx: Receiver<ServiceResponse>,
    notifier: Arc<EventFdNotifier>,
    mic_meter: Arc<MicMeter>,
    sampler_state: Arc<Mutex<crate::sampler::SamplerState>>,
    notif_cmd_tx: Sender<NotificationCommand>,
    clipboard_fallback: Arc<Mutex<Vec<String>>>,
    clipboard_watcher_child: Arc<Mutex<Option<u32>>>,
}

impl Services {
    pub fn new() -> Result<Self, std::io::Error> {
        let notifier = Arc::new(EventFdNotifier::new()?);
        let (response_tx, response_rx) = channel();
        let mic_meter = Arc::new(MicMeter::new());
        let sampler_state = Arc::new(Mutex::new(crate::sampler::SamplerState::new()));

        let shared = Arc::new(WorkerShared {
            queue: Mutex::new(JobQueue::new()),
            cond: Condvar::new(),
            response_tx,
            notifier: notifier.clone(),
        });

        // Spawn a 3-thread worker pool
        for i in 0..3 {
            let worker_shared = shared.clone();
            std::thread::Builder::new()
                .name(format!("service-worker-{i}"))
                .spawn(move || worker_loop(worker_shared))?;
        }

        let (notif_cmd_tx, notif_cmd_rx) = channel();
        let notif_resp_tx = shared.response_tx.clone();
        let notif_notifier = notifier.clone();
        let notif_path = crate::paths::notifications_path();
        let notif_cfg = crate::config::Config::load_or_create().notif;

        std::thread::Builder::new()
            .name("notif_monitor".to_string())
            .spawn(move || {
                notification_monitor_loop(
                    notif_cmd_rx,
                    notif_resp_tx,
                    notif_notifier,
                    notif_path,
                    notif_cfg.persist,
                    notif_cfg.max_history,
                    notif_cfg.max_age_days,
                );
            })?;

        let clipboard_fallback = Arc::new(Mutex::new(Vec::<String>::new()));
        let clipboard_watcher_child: Arc<Mutex<Option<u32>>> = Arc::new(Mutex::new(None));

        // If Klipper is not available, check for wl-paste fallback
        if !is_klipper_available() {
            let has_wl_paste = Command::new("wl-paste")
                .arg("--version")
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .map(|s| s.success())
                .unwrap_or(false);

            if has_wl_paste {
                let fallback_clone = clipboard_fallback.clone();
                let child_pid_clone = clipboard_watcher_child.clone();
                let _ = std::thread::Builder::new()
                    .name("clipboard_wl_watcher".to_string())
                    .spawn(move || {
                        let mut child = match Command::new("wl-paste")
                            .args(["--watch", "cat"])
                            .stdout(Stdio::piped())
                            .stderr(Stdio::null())
                            .spawn()
                        {
                            Ok(c) => c,
                            Err(e) => {
                                eprintln!("[SERVICES] Failed to spawn wl-paste --watch: {e}");
                                return;
                            }
                        };

                        if let Ok(mut lock) = child_pid_clone.lock() {
                            *lock = Some(child.id());
                        }

                        if let Some(stdout) = child.stdout.take() {
                            use std::io::{BufRead, BufReader};
                            let reader = BufReader::new(stdout);
                            for line in reader.lines().map_while(Result::ok) {
                                let trimmed = line.trim();
                                if !trimmed.is_empty() {
                                    if let Ok(mut hist) = fallback_clone.lock() {
                                        hist.retain(|item| item != trimmed);
                                        hist.insert(0, trimmed.to_string());
                                        hist.truncate(30);
                                    }
                                }
                            }
                        }
                        let _ = child.wait();
                    });
            }
        }

        Ok(Self {
            shared,
            response_rx,
            notifier,
            mic_meter,
            sampler_state,
            notif_cmd_tx,
            clipboard_fallback,
            clipboard_watcher_child,
        })
    }

    pub fn notifier_fd(&self) -> RawFd {
        self.notifier.raw_fd()
    }

    pub fn drain_notifier(&self) -> u64 {
        self.notifier.read_count()
    }

    pub fn try_recv(&self) -> Result<ServiceResponse, std::sync::mpsc::TryRecvError> {
        self.response_rx.try_recv()
    }

    pub fn spawn<F>(&self, key: &'static str, f: F)
    where
        F: FnOnce() -> Box<dyn Any + Send> + Send + 'static,
    {
        let mut q = self.shared.queue.lock().unwrap();
        q.enqueue(key, Box::new(f));
        self.shared.cond.notify_one();
    }

    // Typed convenience wrappers

    pub fn fetch_media(&self) {
        self.spawn("media_fetch", || {
            let res = execute_command_timeout(
                "playerctl",
                &[
                    "metadata",
                    "--format",
                    "{{playerName}};;{{status}};;{{title}};;{{artist}};;{{position}};;{{mpris:length}}",
                ],
                Duration::from_secs(2),
            );

            let mut data = MediaStateData {
                status: "Idle".to_string(),
                title: "No Media Playing".to_string(),
                artist: "System Audio".to_string(),
                player_name: String::new(),
                position_secs: 0.0,
                length_secs: 0.0,
            };

            if let Ok(out) = res {
                if out.status.success() {
                    let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
                    let parts: Vec<&str> = text.split(";;").collect();
                    if parts.len() >= 4 {
                        let p = parts[0].trim();
                        data.player_name = p.to_string();
                        let st = parts[1].trim();
                        data.status = if st.is_empty() { "Idle".into() } else { st.into() };
                        let t = parts[2].trim();
                        data.title = if t.is_empty() { "Unknown Track".into() } else { t.into() };
                        let a = parts[3].trim();
                        data.artist = if a.is_empty() { "Unknown Artist".into() } else { a.into() };

                        if parts.len() >= 5 {
                            let pos_us: f32 = parts[4].trim().parse().unwrap_or(0.0);
                            data.position_secs = pos_us / 1_000_000.0;
                        }
                        if parts.len() >= 6 {
                            let len_us: f32 = parts[5].trim().parse().unwrap_or(0.0);
                            data.length_secs = len_us / 1_000_000.0;
                        }
                    }
                }
            }

            Box::new(data)
        });
    }

    pub fn fetch_volume(&self) {
        self.spawn("volume_fetch", || {
            let mut data = VolumeStateData {
                volume: 0.5,
                muted: false,
                mic_muted: false,
            };

            if let Ok(out) = execute_command_timeout(
                "wpctl",
                &["get-volume", "@DEFAULT_AUDIO_SINK@"],
                Duration::from_secs(2),
            ) {
                if out.status.success() {
                    let text = String::from_utf8_lossy(&out.stdout);
                    data.muted = text.contains("[MUTED]");
                    if let Some(vol_str) = text.split_whitespace().nth(1) {
                        if let Ok(vol) = vol_str.parse::<f32>() {
                            data.volume = vol.clamp(0.0, 1.5);
                        }
                    }
                    if data.volume < 0.005 {
                        data.muted = true;
                    }
                }
            }

            if let Ok(out) = execute_command_timeout(
                "wpctl",
                &["get-volume", "@DEFAULT_AUDIO_SOURCE@"],
                Duration::from_secs(2),
            ) {
                if out.status.success() {
                    let text = String::from_utf8_lossy(&out.stdout);
                    data.mic_muted = text.contains("[MUTED]");
                }
            }

            Box::new(data)
        });
    }

    pub fn fetch_sys_stats(&self, last_total: u64, last_idle: u64) {
        self.spawn("sys_stats_fetch", move || {
            let data = read_proc_sys_stats(last_total, last_idle);
            Box::new(data)
        });
    }

    pub fn fetch_uptime(&self) {
        self.spawn("uptime_fetch", || {
            let up = read_proc_uptime();
            Box::new(up)
        });
    }

    pub fn run_quick_action(&self, command: Vec<String>) {
        self.spawn("quick_action_run", move || {
            let _ = spawn_detached_reaped(&command);
            Box::new(())
        });
    }

    pub fn set_volume(&self, vol: f32) {
        self.spawn("volume_set", move || {
            let clamped = vol.clamp(0.0, 1.5);
            let vol_str = format!("{:.2}", clamped);
            let _ = execute_command_timeout(
                "wpctl",
                &["set-volume", "-l", "1.5", "@DEFAULT_AUDIO_SINK@", &vol_str],
                Duration::from_secs(2),
            );
            let mute_flag = if clamped < 0.005 { "1" } else { "0" };
            let _ = execute_command_timeout(
                "wpctl",
                &["set-mute", "@DEFAULT_AUDIO_SINK@", mute_flag],
                Duration::from_secs(2),
            );
            Box::new(())
        });
    }

    pub fn toggle_mute(&self) {
        self.spawn("volume_toggle_mute", || {
            let _ = execute_command_timeout(
                "wpctl",
                &["set-mute", "@DEFAULT_AUDIO_SINK@", "toggle"],
                Duration::from_secs(2),
            );
            Box::new(())
        });
    }

    pub fn toggle_mic_mute(&self) {
        self.spawn("volume_toggle_mic_mute", || {
            let _ = execute_command_timeout(
                "wpctl",
                &["set-mute", "@DEFAULT_AUDIO_SOURCE@", "toggle"],
                Duration::from_secs(2),
            );
            Box::new(())
        });
    }

    pub fn media_play_pause(&self) {
        self.spawn("media_play_pause", || {
            let _ = execute_command_timeout(
                "playerctl",
                &["play-pause"],
                Duration::from_secs(2),
            );
            Box::new(())
        });
    }

    pub fn media_next(&self) {
        self.spawn("media_next", || {
            let _ = execute_command_timeout("playerctl", &["next"], Duration::from_secs(2));
            Box::new(())
        });
    }

    pub fn media_previous(&self) {
        self.spawn("media_previous", || {
            let _ = execute_command_timeout(
                "playerctl",
                &["previous"],
                Duration::from_secs(2),
            );
            Box::new(())
        });
    }

    pub fn media_seek(&self, target_sec: f32) {
        self.spawn("media_seek", move || {
            let pos_str = format!("{:.2}", target_sec.max(0.0));
            let _ = execute_command_timeout(
                "playerctl",
                &["position", &pos_str],
                Duration::from_secs(2),
            );
            Box::new(())
        });
    }

    pub fn paste_text(&self) {
        self.spawn("paste_text", || {
            let res = execute_command_timeout("wl-paste", &["-n"], Duration::from_secs(2));
            let mut text = String::new();
            if let Ok(out) = res {
                if out.status.success() {
                    let raw = String::from_utf8_lossy(&out.stdout);
                    let normalized = raw.replace("\r\n", "\n").replace('\r', "\n").replace('\n', " ");
                    text = normalized
                        .chars()
                        .filter(|c| !c.is_control() || *c == ' ')
                        .take(1024)
                        .collect();
                }
            }
            Box::new(text)
        });
    }

    pub fn reload_config(&self, path: &Path) {
        let p = path.to_path_buf();
        self.spawn("reload_config", move || {
            match std::fs::read_to_string(&p) {
                Ok(content) => {
                    let cfg = crate::config::Config::from_json_str(&content);
                    Box::new(Ok::<crate::config::Config, String>(cfg))
                }
                Err(e) => Box::new(Err::<crate::config::Config, String>(format!(
                    "Failed to read config {}: {e}",
                    p.display()
                ))),
            }
        });
    }

    pub fn save_state(&self, state: crate::config::AppState) {
        self.spawn("save_state", move || {
            let _ = state.save_atomic();
            Box::new(())
        });
    }

    pub fn save_scores(&self, scores: crate::games::Scores) {
        let path = crate::paths::scores_path();
        self.spawn("save_scores", move || {
            let _ = scores.save_atomic(&path);
            Box::new(())
        });
    }

    pub fn fetch_brightness(&self) {
        self.spawn("brightness_fetch", || {
            let data = read_brightness_displays();
            Box::new(data)
        });
    }

    pub fn set_brightness(&self, id: String, value: i32, max: i32) {
        self.spawn("brightness_set", move || {
            set_display_brightness(&id, value, max);
            Box::new(())
        });
    }

    pub fn fetch_battery(&self) {
        self.spawn("battery_fetch", || {
            let data = read_sysfs_battery();
            Box::new(data)
        });
    }

    pub fn fetch_power_profile(&self) {
        self.spawn("power_profile_fetch", || {
            let data = read_power_profile_state();
            Box::new(data)
        });
    }

    pub fn set_power_profile(&self, profile: crate::widgets::card::PowerProfile) {
        self.spawn("power_profile_set", move || {
            set_power_profile_cmd(profile);
            Box::new(())
        });
    }

    pub fn fetch_toggles(&self) {
        self.spawn("toggles_fetch", || {
            let data = read_toggles_state();
            Box::new(data)
        });
    }

    pub fn toggle_wifi(&self, enabled: bool) {
        self.spawn("toggles_action", move || {
            set_wifi(enabled);
            let data = read_toggles_state();
            Box::new(data)
        });
    }

    pub fn toggle_bluetooth(&self, enabled: bool) {
        self.spawn("toggles_action", move || {
            set_bluetooth(enabled);
            let data = read_toggles_state();
            Box::new(data)
        });
    }

    pub fn toggle_night_light(&self, enabled: bool) {
        self.spawn("toggles_action", move || {
            set_night_light(enabled);
            let data = read_toggles_state();
            Box::new(data)
        });
    }

    pub fn toggle_airplane(&self, enabled: bool) {
        self.spawn("toggles_action", move || {
            set_airplane(enabled);
            let data = read_toggles_state();
            Box::new(data)
        });
    }

    pub fn fetch_audio_sinks(&self) {
        self.spawn("audio_sinks_fetch", || {
            let data = read_audio_sinks();
            Box::new(data)
        });
    }

    pub fn set_audio_sink(&self, id: u32) {
        self.spawn("audio_sink_set", move || {
            set_audio_sink(id);
            let data = read_audio_sinks();
            Box::new(data)
        });
    }

    pub fn start_mic_meter(&self) {
        self.mic_meter.start();
    }

    pub fn stop_mic_meter(&self) {
        self.mic_meter.stop();
    }

    pub fn get_mic_level(&self) -> f32 {
        self.mic_meter.get_level()
    }

    pub fn reset_sampler_state(&self) {
        if let Ok(mut state) = self.sampler_state.lock() {
            state.reset_baselines();
        }
    }

    pub fn fetch_stats_sample(&self, is_priming: bool) {
        let state_arc = Arc::clone(&self.sampler_state);
        self.spawn("stats_sample", move || {
            let mut state = state_arc.lock().unwrap();
            let sample = crate::sampler::read_all_stats(&mut state, Instant::now());
            Box::new((sample, is_priming))
        });
    }

    pub fn fetch_wifi_info(&self) {
        self.spawn("wifi_info", || {
            let info = crate::sampler::read_wifi_info();
            Box::new(info)
        });
    }

    pub fn fetch_weather(&self, lat: f64, lon: f64, units: String, force_refresh: bool) {
        self.spawn("weather_fetch", move || {
            let res = get_weather_data(lat, lon, &units, force_refresh);
            Box::new(res)
        });
    }

    pub fn fetch_next_event(&self, ics_path: Option<String>, source: Option<String>) {
        self.spawn("next_event_fetch", move || {
            let res = get_next_event_data(ics_path.as_deref(), source.as_deref());
            Box::new(res)
        });
    }

    pub fn dismiss_notification(&self, id: u64) {
        let tx = self.notif_cmd_tx.clone();
        self.spawn("notif_dismiss", move || {
            let _ = tx.send(NotificationCommand::Dismiss(id));
            Box::new(())
        });
    }

    pub fn clear_all_notifications(&self) {
        let tx = self.notif_cmd_tx.clone();
        self.spawn("notif_clear_all", move || {
            let _ = tx.send(NotificationCommand::ClearAll);
            Box::new(())
        });
    }

    pub fn fetch_clipboard(&self) {
        let fallback = self.clipboard_fallback.clone();
        self.spawn("clipboard_fetch", move || {
            // 1. Try Klipper first
            let klipper_res = execute_command_timeout(
                "busctl",
                &[
                    "--user",
                    "--json=short",
                    "call",
                    "org.kde.klipper",
                    "/klipper",
                    "org.kde.klipper.klipper",
                    "getClipboardHistoryMenu",
                ],
                Duration::from_secs(2),
            );

            if let Ok(out) = klipper_res {
                if out.status.success() {
                    if let Ok(json_str) = String::from_utf8(out.stdout) {
                        if let Some(items) = parse_klipper_history_json(&json_str) {
                            return Box::new(Some(items));
                        }
                    }
                }
            }

            // 2. Try Fallback memory
            if let Ok(lock) = fallback.lock() {
                if !lock.is_empty() {
                    return Box::new(Some(lock.clone()));
                }
            }

            // Fallback attempt: single wl-paste -n
            let wl_res = execute_command_timeout("wl-paste", &["-n"], Duration::from_secs(1));
            if let Ok(out) = wl_res {
                if out.status.success() {
                    if let Ok(s) = String::from_utf8(out.stdout) {
                        let trimmed = s.trim();
                        if !trimmed.is_empty() {
                            return Box::new(Some(vec![trimmed.to_string()]));
                        } else {
                            return Box::new(Some(Vec::<String>::new()));
                        }
                    }
                }
            }

            // 3. Neither works
            Box::new(None as Option<Vec<String>>)
        });
    }

    pub fn set_clipboard_contents(&self, text: String) {
        let fallback = self.clipboard_fallback.clone();
        self.spawn("clipboard_set", move || {
            // Update fallback in memory
            if let Ok(mut hist) = fallback.lock() {
                hist.retain(|s| s != &text);
                hist.insert(0, text.clone());
                hist.truncate(30);
            }

            // Try Klipper D-Bus
            let _ = execute_command_timeout(
                "busctl",
                &[
                    "--user",
                    "call",
                    "org.kde.klipper",
                    "/klipper",
                    "org.kde.klipper.klipper",
                    "setClipboardContents",
                    "s",
                    &text,
                ],
                Duration::from_secs(2),
            );

            // Also copy via wl-copy
            if let Ok(mut child) = Command::new("wl-copy")
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
            {
                if let Some(mut stdin) = child.stdin.take() {
                    use std::io::Write;
                    let _ = stdin.write_all(text.as_bytes());
                }
                let _ = child.wait();
            }

            Box::new(())
        });
    }

    pub fn clear_clipboard_history(&self) {
        let fallback = self.clipboard_fallback.clone();
        self.spawn("clipboard_clear", move || {
            // Clear fallback
            if let Ok(mut hist) = fallback.lock() {
                hist.clear();
            }

            // Clear Klipper
            let _ = execute_command_timeout(
                "busctl",
                &[
                    "--user",
                    "call",
                    "org.kde.klipper",
                    "/klipper",
                    "org.kde.klipper.klipper",
                    "clearClipboardHistory",
                ],
                Duration::from_secs(2),
            );
            let _ = execute_command_timeout(
                "busctl",
                &[
                    "--user",
                    "call",
                    "org.kde.klipper",
                    "/klipper",
                    "org.kde.klipper.klipper",
                    "clearClipboardContents",
                ],
                Duration::from_secs(2),
            );

            // Clear wl-copy
            let _ = execute_command_timeout("wl-copy", &["--clear"], Duration::from_secs(2));

            Box::new(())
        });
    }
}

impl Drop for Services {
    fn drop(&mut self) {
        self.mic_meter.stop();
        if let Ok(lock) = self.clipboard_watcher_child.lock() {
            if let Some(pid) = *lock {
                unsafe { libc::kill(pid as libc::pid_t, libc::SIGTERM) };
            }
        }
        let _ = self.notif_cmd_tx.send(NotificationCommand::Shutdown);
        let mut q = self.shared.queue.lock().unwrap();
        q.shutdown = true;
        self.shared.cond.notify_all();
    }
}

fn worker_loop(shared: Arc<WorkerShared>) {
    loop {
        let job = {
            let mut q = shared.queue.lock().unwrap();
            loop {
                if q.shutdown {
                    return;
                }
                if let Some(j) = q.pop_job() {
                    break j;
                }
                q = shared.cond.wait(q).unwrap();
            }
        };

        let (key, task) = job;

        let result = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(task)) {
            Ok(payload) => Ok(payload),
            Err(_) => Err(format!("Worker job '{key}' panicked")),
        };

        // Send response first, then notify eventfd
        let response = ServiceResponse { key, payload: result };
        if let Err(e) = shared.response_tx.send(response) {
            eprintln!("[SERVICES] Response send failed (receiver disconnected): {e}");
            return;
        }

        shared.notifier.notify();

        // Release running key and queue any pending tasks that accumulated while running
        {
            let mut q = shared.queue.lock().unwrap();
            q.finish_job(key);
            if !q.queue.is_empty() {
                shared.cond.notify_one();
            }
        }
    }
}

pub fn execute_command_timeout(
    program: &str,
    args: &[&str],
    timeout: Duration,
) -> Result<std::process::Output, String> {
    let mut child = std::process::Command::new(program)
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| format!("Failed to spawn {program}: {e}"))?;

    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let mut stdout = Vec::new();
                let mut stderr = Vec::new();
                if let Some(mut out) = child.stdout.take() {
                    let _ = std::io::Read::read_to_end(&mut out, &mut stdout);
                }
                if let Some(mut err) = child.stderr.take() {
                    let _ = std::io::Read::read_to_end(&mut err, &mut stderr);
                }
                return Ok(std::process::Output {
                    status,
                    stdout,
                    stderr,
                });
            }
            Ok(None) => {
                if start.elapsed() >= timeout {
                    let _ = child.kill();
                    let _ = child.wait(); // reap killed process
                    return Err(format!("{program} timed out after {}s", timeout.as_secs()));
                }
                std::thread::sleep(Duration::from_millis(15));
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("try_wait error on {program}: {e}"));
            }
        }
    }
}

pub fn spawn_detached_reaped(command: &[String]) -> Result<u32, String> {
    if command.is_empty() {
        return Err("Empty command".to_string());
    }
    let program = &command[0];
    let args = &command[1..];

    let mut cmd = std::process::Command::new(program);
    cmd.args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());

    #[cfg(unix)]
    unsafe {
        use std::os::unix::process::CommandExt;
        cmd.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }

    let mut spawned = cmd
        .spawn()
        .map_err(|e| format!("Spawn failed for {program}: {e}"))?;
    let pid = spawned.id();

    // Small reaper thread waits on the child to ensure zero zombies remain
    std::thread::spawn(move || {
        let _ = spawned.wait();
    });

    Ok(pid)
}

pub fn read_proc_sys_stats(last_total: u64, last_idle: u64) -> SysStatsData {
    let mut data = SysStatsData {
        last_total,
        last_idle,
        cpu_pct: 0.0,
        ram_used_gb: 0.0,
        ram_total_gb: 0.0,
        ram_pct: 0.0,
    };

    if let Ok(content) = std::fs::read_to_string("/proc/stat") {
        if let Some(line) = content.lines().next() {
            let parts: Vec<u64> = line
                .split_whitespace()
                .skip(1)
                .filter_map(|s| s.parse().ok())
                .collect();
            if parts.len() >= 4 {
                let idle = parts[3] + parts.get(4).copied().unwrap_or(0);
                let total: u64 = parts.iter().sum();
                if last_total > 0 && total > last_total {
                    let total_delta = (total - last_total) as f32;
                    let idle_delta = (idle - last_idle) as f32;
                    let usage = ((total_delta - idle_delta) / total_delta) * 100.0;
                    data.cpu_pct = usage.clamp(0.0, 100.0);
                }
                data.last_total = total;
                data.last_idle = idle;
            }
        }
    }

    if let Ok(content) = std::fs::read_to_string("/proc/meminfo") {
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
            data.ram_total_gb = total_kb as f32 / (1024.0 * 1024.0);
            data.ram_used_gb = used_kb as f32 / (1024.0 * 1024.0);
            data.ram_pct = (used_kb as f32 / total_kb as f32 * 100.0).clamp(0.0, 100.0);
        }
    }

    data
}

pub fn read_proc_uptime() -> String {
    if let Ok(content) = std::fs::read_to_string("/proc/uptime") {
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

pub fn read_brightness_displays() -> Vec<DisplayBrightnessData> {
    let mut displays = Vec::new();

    // 1. Try KDE's org.kde.ScreenBrightness D-Bus service
    let res = execute_command_timeout(
        "busctl",
        &[
            "--user",
            "get-property",
            "org.kde.ScreenBrightness",
            "/org/kde/ScreenBrightness",
            "org.kde.ScreenBrightness",
            "DisplaysDBusNames",
        ],
        Duration::from_secs(2),
    );

    if let Ok(out) = res {
        if out.status.success() {
            let stdout = String::from_utf8_lossy(&out.stdout);
            // e.g. as 2 "display0" "display2"
            let mut names = Vec::new();
            for part in stdout.split('"') {
                let trimmed = part.trim();
                if trimmed.starts_with("display") {
                    names.push(trimmed.to_string());
                }
            }

            for name in names {
                let path = format!("/org/kde/ScreenBrightness/{name}");
                let prop_res = execute_command_timeout(
                    "busctl",
                    &[
                        "--user",
                        "get-property",
                        "org.kde.ScreenBrightness",
                        &path,
                        "org.kde.ScreenBrightness.Display",
                        "Brightness",
                        "MaxBrightness",
                        "Label",
                        "IsInternal",
                    ],
                    Duration::from_secs(2),
                );

                if let Ok(prop_out) = prop_res {
                    if prop_out.status.success() {
                        let stdout_str = String::from_utf8_lossy(&prop_out.stdout);
                        let lines: Vec<&str> = stdout_str
                            .lines()
                            .map(|l| l.trim())
                            .filter(|l| !l.is_empty())
                            .collect();

                        if lines.len() >= 4 {
                            let current = lines[0].strip_prefix("i ").unwrap_or("0").parse::<i32>().unwrap_or(0);
                            let max = lines[1].strip_prefix("i ").unwrap_or("10000").parse::<i32>().unwrap_or(10000);
                            let label = lines[2].strip_prefix("s \"").and_then(|s| s.strip_suffix('"')).unwrap_or(&name).to_string();
                            let is_internal = lines[3].strip_prefix("b ").map(|s| s == "true").unwrap_or(false);

                            displays.push(DisplayBrightnessData {
                                id: name,
                                label,
                                current,
                                max: if max <= 0 { 10000 } else { max },
                                is_internal,
                            });
                        }
                    }
                }
            }
        }
    }

    // 2. Fallback to /sys/class/backlight for the internal panel if no displays found
    if displays.is_empty() {
        if let Ok(entries) = std::fs::read_dir("/sys/class/backlight") {
            for entry in entries.flatten() {
                let p = entry.path();
                let cur = std::fs::read_to_string(p.join("brightness"))
                    .ok()
                    .and_then(|s| s.trim().parse::<i32>().ok());
                let mx = std::fs::read_to_string(p.join("max_brightness"))
                    .ok()
                    .and_then(|s| s.trim().parse::<i32>().ok());

                if let (Some(current), Some(max)) = (cur, mx) {
                    let folder_name = p.file_name().unwrap_or_default().to_string_lossy().to_string();
                    displays.push(DisplayBrightnessData {
                        id: format!("sysfs:{folder_name}"),
                        label: "Built-in Screen".to_string(),
                        current,
                        max: if max <= 0 { 100 } else { max },
                        is_internal: true,
                    });
                    break;
                }
            }
        }
    }

    displays
}

pub fn set_display_brightness(id: &str, value: i32, max: i32) {
    if let Some(sysfs_name) = id.strip_prefix("sysfs:") {
        let pct = if max > 0 { ((value as f32 / max as f32) * 100.0).round() as i32 } else { 50 };
        let pct_str = format!("{}%", pct.clamp(0, 100));
        let _ = execute_command_timeout("brightnessctl", &["-d", sysfs_name, "s", &pct_str], Duration::from_secs(2));
    } else {
        let val_str = value.to_string();
        let path = format!("/org/kde/ScreenBrightness/{id}");
        let _ = execute_command_timeout(
            "busctl",
            &[
                "--user",
                "call",
                "org.kde.ScreenBrightness",
                &path,
                "org.kde.ScreenBrightness.Display",
                "SetBrightness",
                "iu",
                &val_str,
                "0",
            ],
            Duration::from_secs(2),
        );
    }
}

pub fn read_sysfs_battery() -> BatteryStateData {
    let mut best_bat: Option<std::path::PathBuf> = None;
    if let Ok(entries) = std::fs::read_dir("/sys/class/power_supply") {
        for entry in entries.flatten() {
            let p = entry.path();
            let is_bat = p.file_name().map(|n| n.to_string_lossy().starts_with("BAT")).unwrap_or(false)
                || std::fs::read_to_string(p.join("type")).map(|t| t.trim() == "Battery").unwrap_or(false);
            if is_bat {
                best_bat = Some(p);
                break;
            }
        }
    }

    let Some(bat) = best_bat else {
        return BatteryStateData {
            available: false,
            capacity: 0,
            status: String::new(),
            time_remaining_mins: None,
        };
    };

    let capacity = std::fs::read_to_string(bat.join("capacity"))
        .ok()
        .and_then(|s| s.trim().parse::<u8>().ok())
        .unwrap_or(0);

    let status = std::fs::read_to_string(bat.join("status"))
        .unwrap_or_default()
        .trim()
        .to_string();

    let energy_now = std::fs::read_to_string(bat.join("energy_now"))
        .or_else(|_| std::fs::read_to_string(bat.join("charge_now")))
        .ok()
        .and_then(|s| s.trim().parse::<f64>().ok())
        .unwrap_or(0.0);

    let energy_full = std::fs::read_to_string(bat.join("energy_full"))
        .or_else(|_| std::fs::read_to_string(bat.join("charge_full")))
        .ok()
        .and_then(|s| s.trim().parse::<f64>().ok())
        .unwrap_or(0.0);

    let power_now = std::fs::read_to_string(bat.join("power_now"))
        .or_else(|_| std::fs::read_to_string(bat.join("current_now")))
        .ok()
        .and_then(|s| s.trim().parse::<f64>().ok())
        .unwrap_or(0.0);

    let time_remaining_mins = if status.eq_ignore_ascii_case("discharging") && power_now > 1000.0 && energy_now > 0.0 {
        Some(((energy_now / power_now) * 60.0).round() as u32)
    } else if status.eq_ignore_ascii_case("charging") && power_now > 1000.0 && energy_full > energy_now {
        Some((((energy_full - energy_now) / power_now) * 60.0).round() as u32)
    } else {
        None
    };

    BatteryStateData {
        available: true,
        capacity: capacity.min(100),
        status,
        time_remaining_mins,
    }
}

pub fn read_power_profile_state() -> PowerProfileStateData {
    let res = execute_command_timeout("powerprofilesctl", &["get"], Duration::from_secs(2));
    match res {
        Ok(out) if out.status.success() => {
            let active_str = String::from_utf8_lossy(&out.stdout).trim().to_lowercase();
            let active = match active_str.as_str() {
                "power-saver" => crate::widgets::card::PowerProfile::PowerSaver,
                "performance" => crate::widgets::card::PowerProfile::Performance,
                _ => crate::widgets::card::PowerProfile::Balanced,
            };
            PowerProfileStateData {
                available: true,
                active,
                profiles: vec![
                    crate::widgets::card::PowerProfile::PowerSaver,
                    crate::widgets::card::PowerProfile::Balanced,
                    crate::widgets::card::PowerProfile::Performance,
                ],
            }
        }
        _ => PowerProfileStateData {
            available: false,
            active: crate::widgets::card::PowerProfile::Balanced,
            profiles: Vec::new(),
        },
    }
}

pub fn set_power_profile_cmd(profile: crate::widgets::card::PowerProfile) {
    let name = match profile {
        crate::widgets::card::PowerProfile::PowerSaver => "power-saver",
        crate::widgets::card::PowerProfile::Balanced => "balanced",
        crate::widgets::card::PowerProfile::Performance => "performance",
    };
    let _ = execute_command_timeout("powerprofilesctl", &["set", name], Duration::from_secs(2));
}

pub fn read_toggles_state() -> TogglesStateData {
    // 1. Wi-Fi (nmcli radio wifi)
    let wifi = if let Ok(out) = execute_command_timeout("nmcli", &["radio", "wifi"], Duration::from_secs(2)) {
        String::from_utf8_lossy(&out.stdout).trim() == "enabled"
    } else {
        false
    };

    // 2. Bluetooth (bluetoothctl show)
    let bluetooth = if let Ok(out) = execute_command_timeout("bluetoothctl", &["show"], Duration::from_secs(2)) {
        String::from_utf8_lossy(&out.stdout).contains("Powered: yes")
    } else {
        false
    };

    // 3. Night Light (KWin D-Bus on org.kde.KWin or kwinrc)
    let nightlight = match execute_command_timeout(
        "busctl",
        &[
            "--user",
            "get-property",
            "org.kde.KWin",
            "/org/kde/KWin/NightLight",
            "org.kde.KWin.NightLight",
            "enabled",
        ],
        Duration::from_secs(2),
    ) {
        Ok(out) if out.status.success() => {
            String::from_utf8_lossy(&out.stdout).trim() == "b true"
        }
        _ => match execute_command_timeout(
            "kreadconfig6",
            &["--file", "kwinrc", "--group", "NightColor", "--key", "Active"],
            Duration::from_secs(2),
        ) {
            Ok(out) if out.status.success() => {
                String::from_utf8_lossy(&out.stdout).trim() == "true"
            }
            _ => false,
        },
    };

    // 4. Airplane mode (rfkill list all)
    let airplane = if let Ok(out) = execute_command_timeout("rfkill", &["list", "all"], Duration::from_secs(2)) {
        let stdout = String::from_utf8_lossy(&out.stdout);
        let mut has_devices = false;
        let mut all_blocked = true;
        for line in stdout.lines() {
            if line.contains("Soft blocked:") {
                has_devices = true;
                if !line.contains("yes") {
                    all_blocked = false;
                    break;
                }
            }
        }
        has_devices && all_blocked
    } else {
        false
    };

    TogglesStateData {
        available: true,
        wifi,
        bluetooth,
        nightlight,
        airplane,
    }
}

pub fn set_wifi(enabled: bool) {
    let arg = if enabled { "on" } else { "off" };
    let _ = execute_command_timeout("nmcli", &["radio", "wifi", arg], Duration::from_secs(2));
}

pub fn set_bluetooth(enabled: bool) {
    let arg = if enabled { "on" } else { "off" };
    let _ = execute_command_timeout("bluetoothctl", &["power", arg], Duration::from_secs(2));
}

pub fn set_night_light(enabled: bool) {
    let active_str = if enabled { "true" } else { "false" };
    let _ = execute_command_timeout(
        "kwriteconfig6",
        &["--file", "kwinrc", "--group", "NightColor", "--key", "Active", active_str],
        Duration::from_secs(2),
    );
    let _ = execute_command_timeout("qdbus6", &["org.kde.KWin", "/KWin", "reconfigure"], Duration::from_secs(2));
}

pub fn set_airplane(enabled: bool) {
    let arg = if enabled { "block" } else { "unblock" };
    let _ = execute_command_timeout("rfkill", &[arg, "all"], Duration::from_secs(2));
}

pub fn simplify_sink_name(desc: &str) -> String {
    let trimmed = desc.trim();
    let without_prefix = if let Some(idx) = trimmed.find("High Definition Audio (HD Audio)") {
        &trimmed[idx + "High Definition Audio (HD Audio)".len()..]
    } else if let Some(idx) = trimmed.find("HD Audio") {
        &trimmed[idx + "HD Audio".len()..]
    } else {
        trimmed
    };
    let clean = without_prefix.trim_start_matches([' ', '-', ':']).trim();
    if clean.is_empty() {
        trimmed.to_string()
    } else {
        clean.to_string()
    }
}

pub fn parse_wpctl_sinks(stdout: &str) -> Vec<AudioSinkData> {
    let mut sinks = Vec::new();
    let mut in_sinks = false;

    for line in stdout.lines() {
        if line.contains("Sinks:") {
            in_sinks = true;
            continue;
        }
        if in_sinks {
            if line.contains("Sources:") || line.contains("Filters:") || line.contains("Streams:") || line.contains("Video") {
                break;
            }
            let trimmed = line.trim_start_matches([' ', '│', '├', '└', '─']);
            if trimmed.is_empty() {
                continue;
            }
            let is_default = trimmed.starts_with('*');
            let content = if is_default {
                trimmed.strip_prefix('*').unwrap_or(trimmed).trim()
            } else {
                trimmed.trim()
            };

            if let Some((id_str, rest)) = content.split_once('.') {
                if let Ok(id) = id_str.trim().parse::<u32>() {
                    let mut desc = rest.trim();
                    if let Some((clean_name, _)) = desc.rsplit_once('[') {
                        desc = clean_name.trim();
                    }
                    let desc_lower = desc.to_ascii_lowercase();
                    // Filter out HDMI and DisplayPort sinks ("remove all the HDMI bs cause they not speaker")
                    if desc_lower.contains("hdmi")
                        || desc_lower.contains("displayport")
                        || desc_lower.contains("display port")
                    {
                        continue;
                    }

                    let name = simplify_sink_name(desc);
                    sinks.push(AudioSinkData {
                        id,
                        name,
                        is_default,
                    });
                    if sinks.len() >= 6 {
                        break;
                    }
                }
            }
        }
    }
    sinks
}

pub fn read_audio_sinks() -> Vec<AudioSinkData> {
    if let Ok(out) = execute_command_timeout("wpctl", &["status"], Duration::from_secs(2)) {
        if out.status.success() {
            let stdout = String::from_utf8_lossy(&out.stdout);
            return parse_wpctl_sinks(&stdout);
        }
    }
    Vec::new()
}

pub fn set_audio_sink(id: u32) {
    let id_str = id.to_string();
    let _ = execute_command_timeout("wpctl", &["set-default", &id_str], Duration::from_secs(2));
}

pub fn get_weather_data(lat: f64, lon: f64, units: &str, force_refresh: bool) -> Result<WeatherData, String> {
    let cache_file = crate::paths::weather_cache_path();
    let now_secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);

    let cached: Option<WeatherData> = std::fs::read_to_string(&cache_file)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok());

    // 30 minute cache expiration: 30 * 60 = 1800s
    if !force_refresh {
        if let Some(ref data) = cached {
            if now_secs.saturating_sub(data.fetched_at_secs) < 1800 {
                return Ok(data.clone());
            }
        }
    }

    let unit_param = if units == "imperial" {
        "&temperature_unit=fahrenheit"
    } else {
        ""
    };

    let url = format!(
        "https://api.open-meteo.com/v1/forecast?latitude={:.4}&longitude={:.4}&current=temperature_2m,weather_code&daily=temperature_2m_max,temperature_2m_min&timezone=auto{}",
        lat, lon, unit_param
    );

    let res = execute_command_timeout(
        "curl",
        &["-s", "--connect-timeout", "4", "--max-time", "6", &url],
        Duration::from_secs(7),
    );

    if let Ok(out) = res {
        if out.status.success() {
            if let Ok(json) = serde_json::from_slice::<serde_json::Value>(&out.stdout) {
                let temp = json.get("current").and_then(|c| c.get("temperature_2m")).and_then(|t| t.as_f64()).map(|f| f as f32);
                let wmo = json.get("current").and_then(|c| c.get("weather_code")).and_then(|w| w.as_u64()).map(|u| u as u32).unwrap_or(0);
                let temp_max = json.get("daily").and_then(|d| d.get("temperature_2m_max")).and_then(|arr| arr.get(0)).and_then(|t| t.as_f64()).map(|f| f as f32).unwrap_or(temp.unwrap_or(0.0));
                let temp_min = json.get("daily").and_then(|d| d.get("temperature_2m_min")).and_then(|arr| arr.get(0)).and_then(|t| t.as_f64()).map(|f| f as f32).unwrap_or(temp.unwrap_or(0.0));
                let unit = if units == "imperial" { "°F" } else { "°C" }.to_string();

                if let Some(temperature) = temp {
                    let condition = match wmo {
                        0 => WeatherCondition::Sun,
                        1 | 2 | 3 | 45 | 48 => WeatherCondition::Cloud,
                        51..=67 | 80..=82 | 95..=99 => WeatherCondition::Rain,
                        71..=77 | 85..=86 => WeatherCondition::Snow,
                        _ => WeatherCondition::Cloud,
                    };

                    let data = WeatherData {
                        temperature,
                        condition,
                        temp_max,
                        temp_min,
                        unit,
                        fetched_at_secs: now_secs,
                        is_stale_offline: false,
                    };

                    let _ = crate::paths::ensure_data_dir();
                    if let Ok(serialized) = serde_json::to_string(&data) {
                        let _ = std::fs::write(&cache_file, serialized);
                    }

                    return Ok(data);
                }
            }
        }
    }

    if let Some(mut stale) = cached {
        stale.is_stale_offline = true;
        Ok(stale)
    } else {
        Err("Failed to fetch weather and no cache available".to_string())
    }
}

pub fn parse_relative_time(start_secs: i64, now_secs: i64) -> String {
    let diff = start_secs - now_secs;
    if diff < -1800 {
        "ended".to_string()
    } else if diff <= 0 {
        "now".to_string()
    } else if diff < 3600 {
        let mins = (diff / 60).max(1);
        format!("in {}m", mins)
    } else if diff < 86400 {
        let hours = diff / 3600;
        let mins = (diff % 3600) / 60;
        if mins > 0 && hours < 3 {
            format!("in {}h {}m", hours, mins)
        } else {
            format!("in {}h", hours)
        }
    } else {
        let days = diff / 86400;
        if days == 1 {
            "tomorrow".to_string()
        } else {
            format!("in {}d", days)
        }
    }
}

pub fn parse_ics_timestamp(raw: &str) -> Option<i64> {
    let s = raw.trim();
    let digits: Vec<char> = s.chars().filter(|c| c.is_ascii_digit()).collect();
    if digits.len() >= 8 {
        let y: i32 = digits[0..4].iter().collect::<String>().parse().ok()?;
        let m: u32 = digits[4..6].iter().collect::<String>().parse().ok()?;
        let d: u32 = digits[6..8].iter().collect::<String>().parse().ok()?;
        let (h, min, sec) = if digits.len() >= 14 {
            let h: u32 = digits[8..10].iter().collect::<String>().parse().ok()?;
            let min: u32 = digits[10..12].iter().collect::<String>().parse().ok()?;
            let sec: u32 = digits[12..14].iter().collect::<String>().parse().ok()?;
            (h, min, sec)
        } else {
            (0, 0, 0)
        };
        Some(naive_datetime_to_unix(y, m, d, h, min, sec))
    } else {
        None
    }
}

fn naive_datetime_to_unix(year: i32, month: u32, day: u32, hour: u32, min: u32, sec: u32) -> i64 {
    fn is_leap(y: i32) -> bool {
        (y % 4 == 0 && y % 100 != 0) || (y % 400 == 0)
    }
    let mut days: i64 = 0;
    for y in 1970..year {
        days += if is_leap(y) { 366 } else { 365 };
    }
    let days_in_months = [31, 28 + if is_leap(year) { 1 } else { 0 }, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    for m in 1..month {
        days += days_in_months[(m - 1) as usize] as i64;
    }
    days += (day as i64) - 1;
    days * 86400 + (hour as i64) * 3600 + (min as i64) * 60 + (sec as i64)
}

pub fn parse_ics_content(content: &str, now_secs: i64) -> Option<NextEventData> {
    let mut upcoming: Vec<(i64, String)> = Vec::new();
    let mut in_vevent = false;
    let mut current_summary: Option<String> = None;
    let mut current_start: Option<i64> = None;

    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed == "BEGIN:VEVENT" {
            in_vevent = true;
            current_summary = None;
            current_start = None;
        } else if trimmed == "END:VEVENT" {
            if in_vevent {
                if let (Some(summary), Some(start)) = (current_summary.take(), current_start.take()) {
                    if start >= now_secs - 1800 {
                        upcoming.push((start, summary));
                    }
                }
                in_vevent = false;
            }
        } else if in_vevent {
            if let Some(summary) = trimmed.strip_prefix("SUMMARY:") {
                current_summary = Some(summary.trim().to_string());
            } else if trimmed.starts_with("DTSTART") {
                if let Some(colon) = trimmed.find(':') {
                    current_start = parse_ics_timestamp(&trimmed[colon + 1..]);
                }
            }
        }
    }

    upcoming.sort_by_key(|(s, _)| *s);
    if let Some((start_timestamp, title)) = upcoming.into_iter().next() {
        let relative_time = parse_relative_time(start_timestamp, now_secs);
        Some(NextEventData {
            title,
            relative_time,
            start_timestamp,
        })
    } else {
        None
    }
}

pub fn get_next_event_data(ics_path: Option<&str>, source: Option<&str>) -> Option<NextEventData> {
    let now_secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);

    if source == Some("khal") || (ics_path.is_none() && which_exists("khal")) {
        if let Ok(out) = execute_command_timeout(
            "khal",
            &["list", "--format", "{title}|{start-date} {start-time}", "now", "7d"],
            Duration::from_secs(2),
        ) {
            if out.status.success() {
                let text = String::from_utf8_lossy(&out.stdout);
                for line in text.lines() {
                    let line = line.trim();
                    if line.is_empty() || line.starts_with("Today:") || line.starts_with("Tomorrow:") {
                        continue;
                    }
                    let parts: Vec<&str> = line.split('|').collect();
                    if !parts.is_empty() {
                        let title = parts[0].trim().to_string();
                        let time_str = if parts.len() > 1 { parts[1].trim() } else { "Upcoming" };
                        return Some(NextEventData {
                            title,
                            relative_time: time_str.to_string(),
                            start_timestamp: now_secs,
                        });
                    }
                }
            }
        }
    }

    if let Some(path) = ics_path {
        let p = if path.starts_with('~') {
            if let Some(home) = std::env::var_os("HOME") {
                PathBuf::from(home).join(path.trim_start_matches("~/"))
            } else {
                PathBuf::from(path)
            }
        } else {
            PathBuf::from(path)
        };

        if let Ok(content) = std::fs::read_to_string(&p) {
            return parse_ics_content(&content, now_secs);
        }
    }

    None
}

fn which_exists(cmd: &str) -> bool {
    std::env::var_os("PATH")
        .map(|paths| {
            std::env::split_paths(&paths).any(|dir| dir.join(cmd).is_file())
        })
        .unwrap_or(false)
}

pub fn is_klipper_available() -> bool {
    let out = execute_command_timeout(
        "busctl",
        &[
            "--user",
            "--json=short",
            "call",
            "org.kde.klipper",
            "/klipper",
            "org.kde.klipper.klipper",
            "getClipboardHistoryMenu",
        ],
        Duration::from_millis(500),
    );
    match out {
        Ok(o) => o.status.success(),
        Err(_) => false,
    }
}

pub fn parse_klipper_history_json(json_str: &str) -> Option<Vec<String>> {
    #[derive(serde::Deserialize)]
    struct KlipperMenuResp {
        data: Option<Vec<Vec<String>>>,
    }
    let parsed: KlipperMenuResp = serde_json::from_str(json_str).ok()?;
    let mut items = parsed.data?.into_iter().next()?;
    items.retain(|s| !s.is_empty());
    items.truncate(30);
    Some(items)
}

// --- NOTIFICATION MONITOR & STORAGE ---

enum MonitorEvent {
    Line(String),
    Command(NotificationCommand),
    ChildExited,
}

pub fn parse_busctl_json_line(line: &str) -> Option<(String, u32, String, String)> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return None;
    }
    let v: serde_json::Value = serde_json::from_str(trimmed).ok()?;
    if v.get("type").and_then(|t| t.as_str()) != Some("method_call") {
        return None;
    }
    if v.get("member").and_then(|m| m.as_str()) != Some("Notify") {
        return None;
    }
    let data = v.get("payload")?.get("data")?.as_array()?;
    if data.len() < 5 {
        return None;
    }
    let app = data[0].as_str()?.to_string();
    let replaces_id = data[1].as_u64()? as u32;
    let summary = data[3].as_str()?.to_string();
    let body = data[4].as_str()?.to_string();
    Some((app, replaces_id, summary, body))
}

pub fn parse_dbus_monitor_output(text: &str) -> Option<(String, u32, String, String)> {
    if !text.contains("member=Notify") || !text.contains("org.freedesktop.Notifications") {
        return None;
    }
    fn extract_string(l: &str) -> Option<&str> {
        let trimmed = l.trim();
        let s = trimmed.strip_prefix("string \"")?;
        s.strip_suffix('"')
    }

    let mut lines = text.lines().map(|l| l.trim());
    let _ = lines.find(|l| l.contains("member=Notify"))?;

    let mut app = None;
    let mut replaces_id = None;
    let mut summary = None;
    let mut body = None;

    let mut state = 0;
    for l in lines {
        match state {
            0 => {
                if let Some(s) = extract_string(l) {
                    app = Some(s.to_string());
                    state = 1;
                }
            }
            1 => {
                if let Some(val_str) = l.strip_prefix("uint32 ") {
                    if let Ok(id) = val_str.parse::<u32>() {
                        replaces_id = Some(id);
                        state = 2;
                    }
                }
            }
            2 => {
                if extract_string(l).is_some() {
                    state = 3;
                }
            }
            3 => {
                if let Some(s) = extract_string(l) {
                    summary = Some(s.to_string());
                    state = 4;
                }
            }
            4 => {
                if let Some(s) = extract_string(l) {
                    body = Some(s.to_string());
                    break;
                }
            }
            _ => break,
        }
    }

    if let (Some(a), Some(r), Some(s), Some(b)) = (app, replaces_id, summary, body) {
        Some((a, r, s, b))
    } else {
        None
    }
}

pub fn sanitize_notification_text(raw: &str, max_chars: usize) -> String {
    // 1. Strip markup tags: <...>
    let mut in_tag = false;
    let mut stripped = String::with_capacity(raw.len());
    for c in raw.chars() {
        if c == '<' {
            in_tag = true;
        } else if c == '>' && in_tag {
            in_tag = false;
        } else if !in_tag {
            stripped.push(c);
        }
    }

    // 2. Decode basic entities: &amp; &lt; &gt; &quot; &#39; &apos;
    let decoded = stripped
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&amp;", "&");

    // 3. Remove control characters (preserve \n and \t)
    let normalized = decoded.replace("\r\n", "\n").replace('\r', "\n");
    let mut cleaned = String::with_capacity(normalized.len());
    for c in normalized.chars() {
        if !c.is_control() || c == '\n' || c == '\t' {
            cleaned.push(c);
        }
    }

    // 4. Cap on char boundaries
    cleaned.chars().take(max_chars).collect()
}

pub fn sanitize_single_line_text(raw: &str, max_chars: usize) -> String {
    let s = sanitize_notification_text(raw, max_chars);
    let single = s.replace(['\n', '\t'], " ");
    single.trim().chars().take(max_chars).collect()
}

pub fn format_relative_time(timestamp_secs: u64, now_secs: u64) -> String {
    let diff = now_secs.saturating_sub(timestamp_secs);
    if diff < 60 {
        "just now".to_string()
    } else if diff < 3600 {
        format!("{}m ago", diff / 60)
    } else if diff < 86400 {
        format!("{}h ago", diff / 3600)
    } else {
        format!("{}d ago", diff / 86400)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IngestResult {
    DroppedEmpty,
    DroppedDuplicate,
    Updated(NotificationItem),
    Appended(NotificationItem),
    IgnoredOwnApp,
}

pub fn ingest_notification(
    items: &mut Vec<NotificationItem>,
    next_id: &mut u64,
    app: &str,
    replaces_id: u32,
    summary: &str,
    body: &str,
    now_secs: u64,
    max_history: usize,
) -> IngestResult {
    if app == "coes-dock" {
        return IngestResult::IgnoredOwnApp;
    }

    let clean_app = sanitize_single_line_text(app, 64);
    let clean_summary = sanitize_single_line_text(summary, 200);
    let clean_body = sanitize_notification_text(body, 500);

    // Rule: Skip items with empty summary AND empty body
    if clean_summary.trim().is_empty() && clean_body.trim().is_empty() {
        return IngestResult::DroppedEmpty;
    }

    // Rule: Drop incoming item identical in app+summary+body to the previous one within 5 seconds
    if let Some(prev) = items.first() {
        if prev.app == clean_app && prev.summary == clean_summary && prev.body == clean_body {
            if now_secs.saturating_sub(prev.timestamp_secs) <= 5 {
                return IngestResult::DroppedDuplicate;
            }
        }
    }

    // Rule: if replaces_id is non-zero and the same app has a recent entry (last 10 minutes), update that entry instead of appending
    if replaces_id != 0 {
        if let Some(existing) = items
            .iter_mut()
            .find(|it| it.app == clean_app && now_secs.saturating_sub(it.timestamp_secs) <= 600)
        {
            existing.summary = clean_summary;
            existing.body = clean_body;
            existing.timestamp_secs = now_secs;
            return IngestResult::Updated(existing.clone());
        }
    }

    // Otherwise append (insert at front: index 0 is most recent)
    let item = NotificationItem {
        id: *next_id,
        app: clean_app,
        summary: clean_summary,
        body: clean_body,
        timestamp_secs: now_secs,
    };
    *next_id += 1;
    items.insert(0, item.clone());
    if items.len() > max_history {
        items.truncate(max_history);
    }
    IngestResult::Appended(item)
}

pub fn load_persisted_notifications(
    path: &Path,
    max_history: usize,
    max_age_days: u32,
    now_secs: u64,
) -> Vec<NotificationItem> {
    if !path.exists() {
        return Vec::new();
    }
    let content = match std::fs::read_to_string(path) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("[SERVICES] Failed to read notifications file {}: {e}", path.display());
            return Vec::new();
        }
    };
    let raw_items: Vec<NotificationItem> = match serde_json::from_str(&content) {
        Ok(items) => items,
        Err(e) => {
            eprintln!("[SERVICES] Corrupt notifications JSON {}: {e}, starting empty", path.display());
            return Vec::new();
        }
    };

    let max_age_secs = (max_age_days as u64) * 86400;
    let mut filtered = Vec::new();
    for it in raw_items {
        if max_age_days == 0 || now_secs.saturating_sub(it.timestamp_secs) <= max_age_secs {
            filtered.push(it);
        }
    }
    filtered.truncate(max_history);
    filtered
}

pub fn save_persisted_notifications(path: &Path, items: &[NotificationItem]) -> std::io::Result<()> {
    if let Some(_parent) = path.parent() {
        let _ = crate::paths::ensure_data_dir();
    }
    let tmp_path = path.with_extension(format!("tmp.{}", std::process::id()));
    let json_bytes = serde_json::to_vec_pretty(items)
        .map_err(std::io::Error::other)?;

    use std::fs::OpenOptions;
    use std::os::unix::fs::OpenOptionsExt;
    let mut file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&tmp_path)?;

    use std::io::Write;
    file.write_all(&json_bytes)?;
    file.sync_all()?;
    drop(file);

    std::fs::rename(&tmp_path, path)?;
    Ok(())
}

fn spawn_monitor_child() -> Result<(std::process::Child, bool), std::io::Error> {
    use std::os::unix::process::CommandExt;

    // First try busctl
    let mut cmd = Command::new("busctl");
    cmd.args([
        "--user",
        "monitor",
        "--json=short",
        "--match=type='method_call',interface='org.freedesktop.Notifications',member='Notify'",
    ]);
    cmd.stdin(Stdio::null());
    cmd.stdout(Stdio::piped());
    cmd.stderr(Stdio::null());

    unsafe {
        cmd.pre_exec(|| {
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
            Ok(())
        });
    }

    match cmd.spawn() {
        Ok(child) => Ok((child, true)), // true = is_busctl
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            // Try fallback dbus-monitor
            let mut dbus_cmd = Command::new("dbus-monitor");
            dbus_cmd.args([
                "--session",
                "type='method_call',interface='org.freedesktop.Notifications',member='Notify'",
            ]);
            dbus_cmd.stdin(Stdio::null());
            dbus_cmd.stdout(Stdio::piped());
            dbus_cmd.stderr(Stdio::null());

            unsafe {
                dbus_cmd.pre_exec(|| {
                    libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
                    Ok(())
                });
            }

            match dbus_cmd.spawn() {
                Ok(child) => Ok((child, false)), // false = dbus-monitor
                Err(err) => Err(err),
            }
        }
        Err(e) => Err(e),
    }
}

fn spawn_reader_thread(
    child: &mut std::process::Child,
    event_tx: Sender<MonitorEvent>,
) -> Option<std::thread::JoinHandle<()>> {
    let stdout = child.stdout.take()?;
    thread::Builder::new()
        .name("notif_reader".to_string())
        .spawn(move || {
            use std::io::{BufRead, BufReader};
            let reader = BufReader::new(stdout);
            for line_res in reader.lines() {
                match line_res {
                    Ok(line) => {
                        if event_tx.send(MonitorEvent::Line(line)).is_err() {
                            break;
                        }
                    }
                    Err(_) => break,
                }
            }
            let _ = event_tx.send(MonitorEvent::ChildExited);
        })
        .ok()
}

fn notification_monitor_loop(
    cmd_rx: Receiver<NotificationCommand>,
    response_tx: Sender<ServiceResponse>,
    notifier: Arc<EventFdNotifier>,
    notif_path: PathBuf,
    persist: bool,
    max_history: usize,
    max_age_days: u32,
) {
    let now_secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();

    let mut items = if persist {
        load_persisted_notifications(&notif_path, max_history, max_age_days, now_secs)
    } else {
        Vec::new()
    };

    let mut next_id = items.iter().map(|it| it.id).max().unwrap_or(0) + 1;

    // Send initial snapshot to main thread
    let _ = response_tx.send(ServiceResponse {
        key: "notif_initial",
        payload: Ok(Box::new(items.clone())),
    });
    notifier.notify();

    let (event_tx, event_rx) = channel::<MonitorEvent>();

    // Forward commands from cmd_rx to event_tx
    let cmd_fwd_tx = event_tx.clone();
    let cmd_fwd_thread = thread::Builder::new()
        .name("notif_cmd_fwd".to_string())
        .spawn(move || {
            while let Ok(cmd) = cmd_rx.recv() {
                let is_shutdown = matches!(cmd, NotificationCommand::Shutdown);
                let _ = cmd_fwd_tx.send(MonitorEvent::Command(cmd));
                if is_shutdown {
                    break;
                }
            }
        });

    let (mut child, mut is_busctl) = match spawn_monitor_child() {
        Ok(res) => res,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            eprintln!("[SERVICES] Neither busctl nor dbus-monitor found (ENOENT), disabling notifications feature");
            let _ = response_tx.send(ServiceResponse {
                key: "notif_unavailable",
                payload: Ok(Box::new(())),
            });
            notifier.notify();
            return;
        }
        Err(e) => {
            eprintln!("[SERVICES] Failed to spawn initial notification monitor: {e}");
            return;
        }
    };

    let mut child_spawn_time = Instant::now();
    let mut backoff = Duration::from_secs(1);
    let mut reader_join = spawn_reader_thread(&mut child, event_tx.clone());

    let mut save_deadline: Option<Instant> = None;
    let mut is_dirty = false;

    loop {
        let timeout = match save_deadline {
            Some(dl) => {
                let now = Instant::now();
                if now >= dl {
                    Duration::ZERO
                } else {
                    dl.duration_since(now)
                }
            }
            None => Duration::from_millis(500),
        };

        let ev = match event_rx.recv_timeout(timeout) {
            Ok(event) => Some(event),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => None,
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
        };

        // Check if debounced save deadline has elapsed
        if let Some(dl) = save_deadline {
            if Instant::now() >= dl {
                if is_dirty && persist {
                    let _ = save_persisted_notifications(&notif_path, &items);
                    is_dirty = false;
                }
                save_deadline = None;
            }
        }

        match ev {
            Some(MonitorEvent::Line(line)) => {
                let parsed = if is_busctl {
                    parse_busctl_json_line(&line)
                } else {
                    parse_dbus_monitor_output(&line)
                };

                if let Some((app, replaces_id, summary, body)) = parsed {
                    let current_secs = std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_secs();

                    match ingest_notification(
                        &mut items,
                        &mut next_id,
                        &app,
                        replaces_id,
                        &summary,
                        &body,
                        current_secs,
                        max_history,
                    ) {
                        IngestResult::Appended(item) => {
                            is_dirty = true;
                            if persist {
                                save_deadline = Some(Instant::now() + Duration::from_millis(500));
                            }
                            let _ = response_tx.send(ServiceResponse {
                                key: "notif_new",
                                payload: Ok(Box::new(item)),
                            });
                            notifier.notify();
                        }
                        IngestResult::Updated(item) => {
                            is_dirty = true;
                            if persist {
                                save_deadline = Some(Instant::now() + Duration::from_millis(500));
                            }
                            let _ = response_tx.send(ServiceResponse {
                                key: "notif_updated",
                                payload: Ok(Box::new(item)),
                            });
                            notifier.notify();
                        }
                        _ => {}
                    }
                }
            }
            Some(MonitorEvent::Command(cmd)) => match cmd {
                NotificationCommand::Dismiss(id) => {
                    if let Some(pos) = items.iter().position(|it| it.id == id) {
                        items.remove(pos);
                        is_dirty = true;
                        if persist {
                            save_deadline = Some(Instant::now() + Duration::from_millis(500));
                        }
                        let _ = response_tx.send(ServiceResponse {
                            key: "notif_removed",
                            payload: Ok(Box::new(id)),
                        });
                        notifier.notify();
                    }
                }
                NotificationCommand::ClearAll => {
                    items.clear();
                    is_dirty = true;
                    if persist {
                        save_deadline = Some(Instant::now() + Duration::from_millis(500));
                    }
                    let _ = response_tx.send(ServiceResponse {
                        key: "notif_cleared",
                        payload: Ok(Box::new(())),
                    });
                    notifier.notify();
                }
                NotificationCommand::Shutdown => {
                    if is_dirty && persist {
                        let _ = save_persisted_notifications(&notif_path, &items);
                    }
                    let _ = child.kill();
                    let _ = child.wait();
                    if let Some(join) = reader_join.take() {
                        let _ = join.join();
                    }
                    break;
                }
            },
            Some(MonitorEvent::ChildExited) => {
                let _ = child.wait();
                if let Some(join) = reader_join.take() {
                    let _ = join.join();
                }

                if child_spawn_time.elapsed() >= Duration::from_secs(60) {
                    backoff = Duration::from_secs(1);
                } else {
                    backoff = (backoff * 2).min(Duration::from_secs(10));
                }

                let wake_at = Instant::now() + backoff;
                let mut shutdown = false;
                while Instant::now() < wake_at {
                    let rem = wake_at.saturating_duration_since(Instant::now());
                    if let Ok(ev) = event_rx.recv_timeout(rem) {
                        if let MonitorEvent::Command(NotificationCommand::Shutdown) = ev {
                            shutdown = true;
                            break;
                        }
                    }
                }

                if shutdown {
                    if is_dirty && persist {
                        let _ = save_persisted_notifications(&notif_path, &items);
                    }
                    break;
                }

                match spawn_monitor_child() {
                    Ok((new_child, new_is_busctl)) => {
                        child = new_child;
                        is_busctl = new_is_busctl;
                        child_spawn_time = Instant::now();
                        reader_join = spawn_reader_thread(&mut child, event_tx.clone());
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                        let _ = response_tx.send(ServiceResponse {
                            key: "notif_unavailable",
                            payload: Ok(Box::new(())),
                        });
                        notifier.notify();
                        break;
                    }
                    Err(e) => {
                        eprintln!("[SERVICES] Failed to respawn notification monitor child: {e}");
                    }
                }
            }
            None => {}
        }
    }

    if is_dirty && persist {
        let _ = save_persisted_notifications(&notif_path, &items);
    }
    let _ = child.kill();
    let _ = child.wait();
    if let Ok(handle) = cmd_fwd_thread {
        let _ = handle.join();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_eventfd_notifier() {
        let notifier = EventFdNotifier::new().expect("Failed to create eventfd");
        assert_eq!(notifier.read_count(), 0);

        notifier.notify();
        notifier.notify();
        let count = notifier.read_count();
        assert_eq!(count, 2);
        assert_eq!(notifier.read_count(), 0);
    }

    #[test]
    fn test_job_coalescing_and_generic_spawn() {
        let services = Services::new().expect("Failed to initialize services");
        let (tx, rx) = std::sync::mpsc::channel();

        // Hold the worker busy on the first job so subsequent queued jobs deterministically coalesce
        let (started_tx, started_rx) = std::sync::mpsc::channel();
        let (release_tx, release_rx) = std::sync::mpsc::channel();
        {
            let tx_clone = tx.clone();
            services.spawn("coalesce_blocker", move || {
                let _ = started_tx.send(());
                let _ = release_rx.recv_timeout(Duration::from_secs(2));
                let _ = tx_clone;
                Box::new(0i32)
            });
        }
        let _ = started_rx.recv_timeout(Duration::from_secs(2));

        // Spawn multiple jobs with the same key while worker is busy
        for i in 0..5 {
            let tx_clone = tx.clone();
            services.spawn("coalesce_test", move || {
                let _ = tx_clone.send(i);
                Box::new(i)
            });
        }
        let _ = release_tx.send(());

        // Wait a short time for workers to process
        std::thread::sleep(Duration::from_millis(100));

        let mut received = Vec::new();
        while let Ok(v) = rx.try_recv() {
            received.push(v);
        }

        // Because of coalescing, fewer than 5 executions must have occurred,
        // and the latest item (4) must be executed.
        assert!(!received.is_empty());
        assert!(received.len() < 5, "Jobs should be coalesced: received {:?}", received);
        assert_eq!(*received.last().unwrap(), 4, "Latest queued task must win");
    }

    #[test]
    fn test_command_timeout_kills_and_reaps() {
        let res = execute_command_timeout("sleep", &["5"], Duration::from_millis(100));
        assert!(res.is_err());
        assert!(res.unwrap_err().contains("timed out"));
    }

    #[test]
    fn test_detached_spawns_zero_zombies() {
        // Spawn 20 quick commands in their own sessions
        for _ in 0..20 {
            let pid = spawn_detached_reaped(&["true".to_string()]).expect("spawn failed");
            assert!(pid > 0);
        }

        // Allow reaper threads to collect exit statuses
        std::thread::sleep(Duration::from_millis(250));

        // Verify zero zombie child processes in /proc
        let my_pid = std::process::id();
        let status = std::fs::read_to_string(format!("/proc/{my_pid}/status")).unwrap();
        for line in status.lines() {
            if line.starts_with("Zombie:") {
                let count: usize = line.split_whitespace().nth(1).unwrap().parse().unwrap();
                assert_eq!(count, 0, "No zombie processes should remain");
            }
        }
    }

    #[test]
    fn test_parse_wpctl_sinks() {
        let sample_output = r#"
PipeWire 'pipewire-0' [1.6.10, user@host, cookie:2118979738]
 └─ Clients:
        32. kwin_wayland                        [1.6.10, user@host, pid:1830]

Audio
 ├─ Devices:
 │      43. 500 Series Chipset Family On-Package High Definition Audio (HD Audio) [alsa]
 │     104. Dubstep Pop 1200/1210               [bluez5]
 │  
 ├─ Sinks:
 │      52. 500 Series Chipset Family On-Package High Definition Audio (HD Audio) HDMI / DisplayPort 3 Output (Stereo) [vol: 1.00]
 │      53. 500 Series Chipset Family On-Package High Definition Audio (HD Audio) HDMI / DisplayPort 2 Output (Stereo) [vol: 1.00]
 │      54. 500 Series Chipset Family On-Package High Definition Audio (HD Audio) HDMI / DisplayPort 1 Output (Stereo) [vol: 1.00]
 │  *   55. 500 Series Chipset Family On-Package High Definition Audio (HD Audio) Speaker [vol: 0.00]
 │     117. Dubstep Pop 1200/1210               [vol: 0.00 MUTED]
 │  
 ├─ Sources:
 │      56. 500 Series Chipset Family On-Package High Definition Audio (HD Audio) Stereo Microphone [vol: 1.00]
        "#;

        let sinks = parse_wpctl_sinks(sample_output);
        assert_eq!(sinks.len(), 2, "HDMI sinks must be excluded, keeping real Speaker and Bluetooth device");
        assert_eq!(sinks[0].id, 55);
        assert_eq!(sinks[0].name, "Speaker");
        assert!(sinks[0].is_default);

        assert_eq!(sinks[1].id, 117);
        assert_eq!(sinks[1].name, "Dubstep Pop 1200/1210");
        assert!(!sinks[1].is_default);
    }

    #[test]
    fn test_mic_meter_lifecycle() {
        let meter = MicMeter::new();
        assert_eq!(meter.get_level(), 0.0);

        meter.start();
        meter.stop();
        assert_eq!(meter.get_level(), 0.0);
    }

    #[test]
    fn test_parse_ics_and_relative_time() {
        let sample_ics = r#"BEGIN:VCALENDAR
VERSION:2.0
PRODID:-//Example Corp.//EN
BEGIN:VEVENT
UID:12345
DTSTART:20261110T233000Z
SUMMARY:Sprint Review & Retro
END:VEVENT
BEGIN:VEVENT
UID:67890
DTSTART:20261111T100000Z
SUMMARY:Architecture Sync
END:VEVENT
END:VCALENDAR
"#;
        // Reference time: 2026-11-10 23:00:00 UTC (1794351600)
        let ref_secs = parse_ics_timestamp("20261110T230000Z").unwrap();
        let event = parse_ics_content(sample_ics, ref_secs).expect("Should find upcoming event");
        assert_eq!(event.title, "Sprint Review & Retro");
        assert_eq!(event.relative_time, "in 30m");

        // Relative time tests
        assert_eq!(parse_relative_time(ref_secs, ref_secs), "now");
        assert_eq!(parse_relative_time(ref_secs + 7200, ref_secs), "in 2h");
        assert_eq!(parse_relative_time(ref_secs + 90000, ref_secs), "tomorrow");
    }

    #[test]
    fn test_adversarial_busctl_json_parser() {
        // 1. Normal valid notify call
        let valid = r#"{"type":"method_call","member":"Notify","payload":{"data":["testapp",0,"","Test Summary","Test Body",[],{},-1]}}"#;
        let parsed = parse_busctl_json_line(valid);
        assert_eq!(parsed, Some(("testapp".to_string(), 0, "Test Summary".to_string(), "Test Body".to_string())));

        // 2. Body containing string " and quotes and backslashes
        let quotes_and_slashes = r#"{"type":"method_call","member":"Notify","payload":{"data":["terminal",0,"","Build failed","Output: string \"foo\" and \\path\\to\\file",[],{},-1]}}"#;
        let parsed_quotes = parse_busctl_json_line(quotes_and_slashes);
        assert_eq!(parsed_quotes, Some(("terminal".to_string(), 0, "Build failed".to_string(), "Output: string \"foo\" and \\path\\to\\file".to_string())));

        // 3. Body containing newlines
        let newlines = r#"{"type":"method_call","member":"Notify","payload":{"data":["email",0,"","New message","Line 1\nLine 2\nLine 3",[],{},-1]}}"#;
        let parsed_newlines = parse_busctl_json_line(newlines);
        assert_eq!(parsed_newlines, Some(("email".to_string(), 0, "New message".to_string(), "Line 1\nLine 2\nLine 3".to_string())));

        // 4. Text like "member=Notify" or "method call" in summary and body
        let deceptive_strings = r#"{"type":"method_call","member":"Notify","payload":{"data":["debugger",0,"","member=Notify in log","Received method call type='method_call' from sender",[],{},-1]}}"#;
        let parsed_dec = parse_busctl_json_line(deceptive_strings);
        assert_eq!(parsed_dec, Some(("debugger".to_string(), 0, "member=Notify in log".to_string(), "Received method call type='method_call' from sender".to_string())));

        // 5. Very long strings
        let long_body = "x".repeat(15000);
        let long_json = format!(r#"{{"type":"method_call","member":"Notify","payload":{{"data":["slack",0,"","Long text","{}",[],{{}},-1]}}}}"#, long_body);
        let parsed_long = parse_busctl_json_line(&long_json);
        assert!(parsed_long.is_some());
        assert_eq!(parsed_long.unwrap().3.len(), 15000);

        // 6. Empty fields
        let empty_json = r#"{"type":"method_call","member":"Notify","payload":{"data":["",0,"","","",-1]}}"#;
        let parsed_empty = parse_busctl_json_line(empty_json);
        assert_eq!(parsed_empty, Some(("".to_string(), 0, "".to_string(), "".to_string())));

        // 7. Non-Notify member or not a method_call
        let signal = r#"{"type":"signal","member":"NotificationClosed","payload":{"data":[1,2]}}"#;
        assert_eq!(parse_busctl_json_line(signal), None);

        let other_call = r#"{"type":"method_call","member":"GetServerInformation","payload":{"data":[]}}"#;
        assert_eq!(parse_busctl_json_line(other_call), None);

        // 8. Corrupt JSON and random text
        assert_eq!(parse_busctl_json_line(""), None);
        assert_eq!(parse_busctl_json_line("{invalid json"), None);
        assert_eq!(parse_busctl_json_line("member=Notify"), None);
    }

    #[test]
    fn test_adversarial_dbus_monitor_parser() {
        let block = r#"method call time=1794338408.708236 sender=:1.22 -> destination=:1.20 serial=9 path=/org/freedesktop/Notifications; interface=org.freedesktop.Notifications; member=Notify
   string "testapp"
   uint32 0
   string ""
   string "Test Summary"
   string "Line 1\nLine 2 with \"quotes\""
   array [
   ]
   dict entry(
   )"#;
        let parsed = parse_dbus_monitor_output(block);
        assert_eq!(parsed, Some(("testapp".to_string(), 0, "Test Summary".to_string(), "Line 1\\nLine 2 with \\\"quotes\\\"".to_string())));

        // Malformed or empty
        assert_eq!(parse_dbus_monitor_output(""), None);
        assert_eq!(parse_dbus_monitor_output("method call without notify"), None);
    }

    #[test]
    fn test_sanitizer_markup_entities_and_capping() {
        // Strip markup tags and decode basic entities
        let raw = "<b>Bold</b> &amp; <i>italic</i> &lt;code&gt; &quot;quoted&quot; &#39;single&#39;";
        let clean = sanitize_notification_text(raw, 200);
        assert_eq!(clean, "Bold & italic <code> \"quoted\" 'single'");

        // Control characters removal (preserve \n and \t)
        let with_ctrl = "Hello\x00\x07\x1bWorld\nNew\tLine";
        let cleaned_ctrl = sanitize_notification_text(with_ctrl, 100);
        assert_eq!(cleaned_ctrl, "HelloWorld\nNew\tLine");

        // Single line removes \n and \t
        let single = sanitize_single_line_text("Line 1\nLine 2\tEnd", 100);
        assert_eq!(single, "Line 1 Line 2 End");

        // Capping on char boundaries (multi-byte UTF-8)
        let multi_byte = "héllo 世界 λ ant";
        // 8 characters: 'h', 'é', 'l', 'l', 'o', ' ', '世', '界'
        let capped = sanitize_notification_text(multi_byte, 8);
        assert_eq!(capped, "héllo 世界");
    }

    #[test]
    fn test_notification_updates_and_dupes_rules() {
        let mut items = Vec::new();
        let mut next_id = 1;
        let now = 1000;

        // 1. Skip items with empty summary AND empty body
        let res_empty = ingest_notification(&mut items, &mut next_id, "app1", 0, "   ", "   ", now, 50);
        assert_eq!(res_empty, IngestResult::DroppedEmpty);
        assert!(items.is_empty());

        // 2. Normal append
        let res1 = ingest_notification(&mut items, &mut next_id, "app1", 0, "Summary 1", "Body 1", now, 50);
        assert!(matches!(res1, IngestResult::Appended(_)));
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].id, 1);
        assert_eq!(items[0].summary, "Summary 1");

        // 3. Drop identical dupe within 5 seconds
        let res_dupe = ingest_notification(&mut items, &mut next_id, "app1", 0, "Summary 1", "Body 1", now + 3, 50);
        assert_eq!(res_dupe, IngestResult::DroppedDuplicate);
        assert_eq!(items.len(), 1);

        // 4. Identical after 5 seconds is accepted
        let res_after5 = ingest_notification(&mut items, &mut next_id, "app1", 0, "Summary 1", "Body 1", now + 6, 50);
        assert!(matches!(res_after5, IngestResult::Appended(_)));
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].id, 2);

        // 5. replaces_id non-zero updates recent entry within 10 minutes (same app)
        let res_upd = ingest_notification(&mut items, &mut next_id, "app1", 42, "Updated Summary", "Updated Body", now + 30, 50);
        assert!(matches!(res_upd, IngestResult::Updated(_)));
        assert_eq!(items.len(), 2, "Items count should not increase on update");
        assert_eq!(items[0].summary, "Updated Summary");
        assert_eq!(items[0].body, "Updated Body");

        // 6. replaces_id for a different app does NOT update app1, appends instead
        let res_other_app = ingest_notification(&mut items, &mut next_id, "app2", 42, "App2 Summary", "App2 Body", now + 35, 50);
        assert!(matches!(res_other_app, IngestResult::Appended(_)));
        assert_eq!(items.len(), 3);
        assert_eq!(items[0].app, "app2");

        // 7. Ignore own app ("coes-dock")
        let res_own = ingest_notification(&mut items, &mut next_id, "coes-dock", 0, "Sidebar", "Text", now + 40, 50);
        assert_eq!(res_own, IngestResult::IgnoredOwnApp);
        assert_eq!(items.len(), 3);
    }

    #[test]
    fn test_notification_persistence_and_permissions() {
        let dir = std::env::temp_dir().join(format!("coes_dock_test_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("notifications.json");

        let items = vec![
            NotificationItem {
                id: 1,
                app: "slack".to_string(),
                summary: "Meeting".to_string(),
                body: "Join now".to_string(),
                timestamp_secs: 1000,
            },
            NotificationItem {
                id: 2,
                app: "email".to_string(),
                summary: "Invoice".to_string(),
                body: "Due today".to_string(),
                timestamp_secs: 2000,
            },
        ];

        // Save
        save_persisted_notifications(&path, &items).expect("Save should succeed");
        assert!(path.exists());

        // Verify mode 0600 on Unix
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let meta = std::fs::metadata(&path).expect("Metadata");
            let mode = meta.permissions().mode() & 0o777;
            assert_eq!(mode, 0o600, "notifications.json must have mode 0600");
        }

        // Load with age filtering (now = 2000)
        // max_age_days = 7 -> all valid
        let loaded = load_persisted_notifications(&path, 50, 7, 2000);
        assert_eq!(loaded.len(), 2);
        assert_eq!(loaded[0].id, 1);
        assert_eq!(loaded[1].id, 2);

        // Load with expired cutoff (e.g. now = 2000 + 800_000, max_age_days = 7 => 604_800s cutoff)
        let loaded_expired = load_persisted_notifications(&path, 50, 7, 2000 + 800_000);
        assert!(loaded_expired.is_empty(), "Expired items should be dropped");

        // Corrupt file resilience
        std::fs::write(&path, "not json content").unwrap();
        let loaded_corrupt = load_persisted_notifications(&path, 50, 7, 2000);
        assert!(loaded_corrupt.is_empty(), "Corrupt JSON should yield empty Vec without panic");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_parse_klipper_history_json() {
        let valid = r#"{"type":"as","data":[["hello world","line 1\nline 2","test 3"]]}"#;
        let items = parse_klipper_history_json(valid).unwrap();
        assert_eq!(items.len(), 3);
        assert_eq!(items[0], "hello world");
        assert_eq!(items[1], "line 1\nline 2");
        assert_eq!(items[2], "test 3");

        let empty = r#"{"type":"as","data":[[]]}"#;
        let items_empty = parse_klipper_history_json(empty).unwrap();
        assert!(items_empty.is_empty());

        // Oversized list (> 30)
        let mut lots = Vec::new();
        for i in 0..50 {
            lots.push(format!("item {i}"));
        }
        let lots_json = serde_json::to_string(&serde_json::json!({
            "type": "as",
            "data": [lots],
        })).unwrap();
        let items_truncated = parse_klipper_history_json(&lots_json).unwrap();
        assert_eq!(items_truncated.len(), 30);
        assert_eq!(items_truncated[0], "item 0");
        assert_eq!(items_truncated[29], "item 29");

        // Invalid JSON & missing data
        assert_eq!(parse_klipper_history_json(""), None);
        assert_eq!(parse_klipper_history_json("{invalid"), None);
        assert_eq!(parse_klipper_history_json(r#"{"type":"as"}"#), None);
    }
}
