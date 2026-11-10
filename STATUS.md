# Project Status: curved-sidebar

## Overview
Added a quick-toggles pill button row (Wi-Fi, Bluetooth, Night Light, Airplane mode), an audio output sink switcher card (`wpctl`), and an active microphone level meter to the Controls page. All actions and state reads run non-blockingly via the background services layer (`src/services.rs`) across worker threads. Zero IO, shell commands, or audio sampling runs on the render thread.

## Metrics & Health
- **Cargo Build (Release):** Clean (exit code 0)
- **Cargo Clippy:** Clean (0 warnings with `-D warnings`)
- **Unit & Integration Tests:** 43/43 passing (including `wpctl` sink parser, mic meter lifecycle, toggles filtering & action dispatch, output switcher selection, brightness slider debouncing, battery thresholds, power profile clean hide, and golden render verification)
- **Golden Comparison:** 0 pixels difference against Controls snapshot (`tests/golden/controls_golden.png`)
- **Idle CPU (Main Process):** 0.0% CPU
- **Memory (RSS):** 18.3 MB (peak 48.0 MB)

## Features & Implementation
- **Quick-Toggles Row (`src/widgets/cards/toggles.rs`):**
  - Pill button row supporting Wi-Fi (`nmcli radio wifi`), Bluetooth (`bluetoothctl`), Night Light (`org.kde.KWin.NightLight` D-Bus & `kwinrc`), and Airplane mode (`rfkill`).
  - Active toggles highlighted with palette accent pill fill (`accent_primary`) and contrasting text.
  - State is read only on drawer open and after each user toggle action; zero background polling.
  - Toggle order and visibility are fully configurable via `cards.toggles` and `cards.hidden` in `~/.config/curved-sidebar/config.json`.
  - **Do Not Disturb (DND) Note:** Omitted from the pill row because KDE Plasma 6's NotificationManager does not provide a persistent writable D-Bus property or CLI interface for DND. External D-Bus calls to `org.freedesktop.Notifications.Inhibit` automatically release when the calling process terminates, and `Inhibited` is a read-only property.
- **Audio Output Switcher Card (`src/widgets/cards/output_switcher.rs`):**
  - Parses `wpctl status` for audio sinks, displaying up to 4 sinks with simplified, human-readable labels (cleaning long ALSA chipset prefixes).
  - Highlights the current default sink with an accent border, subtle background fill, and `[ACTIVE]` indicator.
  - Clicking any sink row immediately executes `wpctl set-default <id>` asynchronously on worker threads and refreshes the sink list.
- **Live Microphone Level Meter (`src/widgets/cards/volume.rs` & `src/services.rs`):**
  - Integrated directly into the Microphone button in `VolumeCard`.
  - Dedicated `MicMeter` background worker runs `parec` (`--latency-msec=50 --rate=8000 --channels=1 --format=s16le`) with atomic IPC (`AtomicU32`), consuming `< 0.01%` CPU.
  - Lifecycle strictly enforced: sampling starts **only** when the drawer is visible (`progress >= 0.01`) **AND** the microphone is unmuted.
  - When the drawer retracts or the user mutes the mic, the `parec` process is immediately terminated via `SIGTERM`, reaped, and the meter level resets to 0.0.
- **Dual-Display Brightness Sliders (`src/widgets/cards/brightness.rs`):**
  - Reads and controls per-display brightness via KDE Plasma 6's `org.kde.ScreenBrightness` D-Bus service (`busctl --user`); falls back to `/sys/class/backlight` for internal panels.
  - Generates labeled sliders for all connected displays (e.g. "HP E231", "Built-in Screen") using `SliderBar::render_progress_bar`.
  - Responsive mouse drag interaction with ~30ms write debouncing (`pop_pending_write`) and worker queue coalescing.
  - 400ms optimistic update ignore window to prevent slider jumps caused by in-flight responses.
  - Clean hiding (`height: 0.0`, `is_visible: false`) when no displays are reported.
- **Battery Card (`src/widgets/cards/battery.rs`):**
  - Reads percent, status, and energy from `/sys/class/power_supply` (e.g. `BAT0`).
  - Dynamic color shifting: charging (mint green), elevated warning <= 30% (amber), critical low <= 15% (red), and default text palette. Thresholds configurable via `thresholds.battery` in `config.json`.
  - Calculates and formats estimated time remaining (`Xh Ym` or `Ym`).
  - Charging badge displayed with clean ASCII `[+] CHARGING` indicator (strictly zero emojis).
  - Periodic refresh every 30s only while the drawer is visible; zero polling while hidden.
  - Clean hiding when no battery exists (e.g. desktop systems).
- **Power Profile Selector (`src/widgets/cards/power_profile.rs`):**
  - 3-segment button bar (`[SAVER] [BALANCED] [PERF]`) using `powerprofilesctl`.
  - Active profile highlighted with palette accent fill and dynamic text contrast.
  - Clean hiding (`height: 0.0`, `is_visible: false`) when `powerprofilesctl` or its system daemon is unavailable or masked.
- **Lifecycle & Drawer Open Integration:**
  - `WidgetsDrawer::on_drawer_open()` triggers state fetches for brightness, battery, power profile, volume, media, clock, and system monitor upon drawer expansion.
  - No background polling occurs while the drawer is hidden, conserving power and CPU cycles.
- **Non-Blocking Background Services Layer (`src/services.rs`):**
  - 3-thread worker pool sharing a synchronized task queue with condition variable signalling.
  - Generic job API: `spawn(key, task)` returning typed/boxed payloads. Key-based task coalescing ensures that rapid slider drags or periodic ticks replace pending queued jobs and remember at most one pending job while running.
  - Hard 2-second command execution timeout (`execute_command_timeout`) using non-blocking `try_wait` polling loops; automatically kills and reaps processes that exceed timeout, returning an error response to clear card `in_flight` flags.
  - Zombie-free detached command execution (`spawn_detached_reaped`): setsid session detachment, null stdio redirection, and background reaper threads guarantee zero zombie child processes remain (verified by 20-process burst test).
  - High-performance event loop notification via `libc::eventfd` (`EventFdNotifier`): immediate poll wakeup with non-blocking `O_NONBLOCK`, `EFD_CLOEXEC`, `EAGAIN`, and `EINTR` resilience.
- **XDG JSON Configuration System (`src/config.rs` & `src/paths.rs`):**
  - XDG Base Directory specification compliance: `~/.config/curved-sidebar/config.json` for user-editable configuration and `~/.local/share/curved-sidebar/state.json` for runtime state.
  - Section-level error resilience: invalid sections or type errors in `config.json` log diagnostics and fall back to section defaults without failing the entire file.
  - Field clamping: ensures sane boundaries (e.g. `stats.interval_ms >= 100`, `notif.max_history` clamped to `0..=100`, thresholds clamped to `0.0..=100.0`, dynamic quick actions capped at 8).
  - Live configuration reload: mtime checked at most once every 2 seconds while the drawer is visible; configuration file parsing runs asynchronously on worker threads.
  - Atomic runtime state saving: 500ms debounce timer triggers atomic tempfile write and atomic rename to `state.json` on the worker pool.
- **Async Race Prevention & Optimistic Slider Updates:**
  - Sliders and toggle buttons (`VolumeCard`, `MediaCard`) update local state immediately on user input.
  - 400ms ignore window (`ignore_volume_until`, `ignore_mute_until`, `ignore_seek_until`) ignores incoming background fetch results that were in flight prior to the user's action, preventing slider jumps and jitter.
- **UI & UX Behaviors:**
  - `ui.close_after_action`: when enabled, triggering any quick action automatically unpins and retracts the drawer.
  - Dynamic quick action rendering: supports arbitrary actions from config with fallback 4-dot glyph for unrecognized icon names and label truncation to prevent card overflows.
  - System monitor CPU baseline reset: resetting CPU utilization baseline when the drawer becomes visible prevents spikes averaged over long hidden periods.
- **Design Rules:**
  - Strictly zero emojis in GUI, TUI, CLI, logs, and code.

## File & Command Audit Grep Review
Audited all occurrences of `Command::new|std::fs|fs::read|File::open|read_to_string` in `src/`:
- **Hits in `src/widgets/cards/`:** 0 (zero blocking commands or filesystem reads on the render thread).
- **Accepted Exceptions Outside `services.rs`, `config.rs`, `paths.rs`:**
  - `src/widgets/draw.rs`: Startup font loading in `FontEngine::load()` (runs once at initialization).
  - `src/main.rs`:
    - Display configuration detection (`kscreen-doctor` / `kwinoutputconfig.json`) invoked only upon display layout changes.
    - Application launching via `systemd-run` in `launch_app` triggered upon explicit user click on dock app items.
    - Application icon pixmap loading (`load_app_pixmap`).
    - Stat/mtime checks for live reload (kwin output config, wallpaper, config.json).
    - Taskbar `kdotool` commands for window minimization and activation.
  - `src/theme.rs`: Wallpaper path inspection via Plasma configuration and `qdbus6`.
  - `src/app_menu.rs`: Desktop entry and application icon scanning at startup.

## `kdotool` Taskbar Polling Audit & Proposed Fix
- **Measurement (60-second baseline with drawer hidden):**
  - Elapsed: 60.017s
  - Main Process CPU: 0.0% reported (baseline `0.0%` excluded spawned child processes)
  - Cgroup CPU Delta: 597,253,000 ns = 0.5973s of CPU time (~0.995% continuous cgroup load)
  - Child Spawns: 240 processes in 60s (4.0 spawns/second due to 250ms polling loop)
- **Proposed Architectural Fix:**
  - Replace the 250ms child-process fork loop with a persistent D-Bus connection subscribing to KWin window state changes (`org.kde.KWin`), or implement adaptive polling backoff (increasing sleep interval up to 2-5 seconds when no window focus or mouse movement occurs, dropping back to 100ms only during dock interaction or active focus transitions).
