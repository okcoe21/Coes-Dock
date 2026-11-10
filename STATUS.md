# Project Status: curved-sidebar

## Overview
Added the **Stats Page** featuring an expanded system monitor: CPU utilization with 60-sample sparkline and collapsible per-core mini bars, Memory & Swap load bars with GiB metrics and RAM sparkline, Disk storage card (`libc::statvfs` on `/`), Temperature monitor with configurable thermal thresholds (`thresholds.temp`), GPU card (cleanly hidden on unsupported Intel Iris Xe integrated graphics), and Network monitor with active Wi-Fi SSID/signal strength, live up/down throughput, and an auto-scaling download sparkline.

Sampling runs entirely off the render thread on the worker pool (`src/services.rs`), strictly adhering to a zero-overhead lifecycle: zero background timers or IO tasks run while the Stats page is hidden.

## Metrics & Health
- **Cargo Build (Release):** Clean (exit code 0)
- **Cargo Clippy:** Clean (0 warnings with `-D warnings`)
- **Unit & Integration Tests:** 52/52 passing (including RingBuffer circular math, nmcli parser with escaped colons `\:`, network interface default-route selection, hwmon sensor discovery, vector sparkline path generation, Stats page reveal lifecycle & buffer reset, dynamic height with/without GPU card, CPU card collapse toggle & state persistence, and Controls golden render verification)
- **Golden Comparison:** 0 pixels difference against Controls snapshot (`tests/golden/controls_golden.png`)
- **Idle CPU (Main Process):** 0.0% - 0.2% CPU
- **Memory (RSS):** 22.7 MB (peak 48.5 MB)
- **Zero Emojis:** Strictly enforced across all GUI, TUI, CLI, logs, and code.

## Stats Page Features & Implementation
- **Vector Sparkline Component (`src/widgets/sparkline.rs`):**
  - High-performance 2D vector path drawing in `tiny-skia` with soft fill (accent primary at 16% opacity), upper contour stroke (1.5px width at 90% opacity), and rightmost endpoint dot.
  - Path caching: `Path` instances are built once and cached in `SparklineRenderer`; cached geometry is reused across frames until new samples advance the buffer generation counter.
  - Right-aligned partial buffers: renders smoothly starting from the right boundary when fewer than 60 samples exist.
  - Fixed scale (0..100%) for CPU, RAM, and GPU; auto-smoothed dynamic scale with 100 KB/s minimum ceiling for network throughput.
- **CPU Card (`src/widgets/cards/cpu.rs`):**
  - Displays total CPU utilization percentage alongside a 60-sample vector sparkline.
  - Collapsible per-core mini bars: 8 mini vertical load bars (`C0`..`C7`) with core index labels and percentages.
  - Header click toggles collapse state; persistent state saved to `state.json` via `app_state.cards_collapsed`.
  - Dynamic height: 78.0px collapsed, 132.0px expanded.
- **Memory & Swap Card (`src/widgets/cards/memory.rs`):**
  - RAM load bar with exact GiB metrics (`{used} / {total} GiB`) and 60-sample RAM utilization sparkline.
  - Swap load bar with exact GiB metrics, automatically hidden on swap-less systems (`SwapTotal == 0`).
  - Sampled every 10s for swap and disk, `stats.interval_ms` for RAM.
- **Disk Card (`src/widgets/cards/disk.rs`):**
  - Direct `libc::statvfs("/")` inspection matching `df`: `f_bavail` for available and `(f_blocks - f_bfree)` for used storage.
  - Displays total used and free capacity in GiB alongside load-responsive color-shifted bar.
- **Temperatures Card (`src/widgets/cards/temperature.rs`):**
  - Scans `/sys/class/hwmon/` at startup, caching CPU package sensor (`coretemp` Package id 0 / `temp1_input`) and GPU sensors.
  - Displays CPU and GPU temperatures in °C with dynamic warning badges (`[ELEV]`, `[HIGH]`) based on configurable thresholds (`thresholds.temp.elevated`, `thresholds.temp.high`).
- **GPU Card (`src/widgets/cards/gpu.rs`):**
  - Hardware check: reads `/sys/bus/pci/devices/<id>/power/runtime_status` prior to any query. Only queries when `"active"`; never wakes suspended or idle devices.
  - Intel Iris Xe Graphics (`0000:00:02.0`): does not report AMD `gpu_busy_percent` or Nvidia SMI; card cleanly reports `height: 0.0` and `is_visible: false`.
  - Layout pass skips invisible cards completely: zero gap and zero stagger slot allocated.
- **Network Card (`src/widgets/cards/network.rs`):**
  - Interface selection: extracts active interface from default route in `/proc/net/route`, filtering out virtual adapters (`lo`, `docker*`, `veth*`, `br-*`, `virbr*`, `tailscale*`).
  - Connection status badge: parses `nmcli -t` supporting escaped colons (`\:`), displaying SSID and signal percentage (e.g. `Amis-5G (47%)`), `[Wired]`, or `[Offline]`.
  - Live throughput: calculates true elapsed delta from `/proc/net/dev`, treating counter resets or wraps as 0 B/s.
  - Download sparkline: dynamic auto-smoothed peak scale with minimum 100 KB/s ceiling.
  - Privacy: Wi-Fi SSID is displayed in UI but never logged to disk or console.

## Strict Zero-Overhead Verification & Lifecycle
- **Reveal Lifecycle:**
  - When the Stats page becomes visible (drawer opens or user switches tabs to Stats):
    1. All card ring buffers and renderers are reset (`reset_stats_buffers()`).
    2. CPU, per-core, and network baselines in `SamplerState` are cleared (`reset_sampler_state()`).
    3. An immediate priming sample is taken (`is_priming: true`) to set static limits (disk, swap, RAM totals) without generating delta spikes.
    4. A second sample is dispatched 250ms later (`is_priming: false`) to compute the initial real CPU% and network rate.
    5. Regular sampling continues at `config.stats.interval_ms` (default 1000ms).
    6. Wi-Fi SSID and signal strength are queried on reveal and refreshed every 15s only while visible.
- **Hidden Invariant:**
  - When the drawer retracts or the user switches to Controls, Tools, or Fun:
    - `next_stats_sample` and `next_wifi_query` are set to `None`.
    - Zero timer threads exist; zero recurring jobs are queued.
    - Worker pool threads remain parked on `Condvar::wait()`.
    - Poll timeout returns to normal (100ms or 250ms).
- **GPU Runtime Status Verification:**
  - Checked `/sys/bus/pci/devices/0000:00:02.0/power/runtime_status`: reports `active` both before and after drawer interactions without state disturbance.
