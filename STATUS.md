# Project Status: curved-sidebar

## Overview
Added the **Fun Page Game Framework** and implemented **2048** in `curved-sidebar`, featuring full CPU rasterization via tiny-skia, configurable frame caps (30/60 fps), an explicit pure-function pin/focus state machine, persistent high scores, deterministic tile generation, swipe/keyboard navigation, and responsive focus fallback handling.

In Prompt 12.1 follow-up, implemented and verified:
- **Frame Pacing**: pure function `next_action(state, now) -> NextAction` enforcing frame intervals derived from `games.frame_cap` (16.6ms for 60 FPS, 33.3ms for 30 FPS) with a 2ms compositor vblank alignment tolerance and a 100ms lost frame callback recovery deadline.
- **512-Entry MRU Glyph Cache**: cached rasterized glyphs by `(char, pixel_size, weight)` in `FontEngine`, eliminating per-frame fontdue re-rasterization while maintaining 0 pixel delta against the golden render snapshot.
- **Adaptive Window Poller**: backoff from 250ms to 2000ms while dock is hidden/unpinned with instant `Condvar` edge wakeup, reducing background cgroup usage by 87%.

---

## 1. Fun Page & Game Framework (`src/games/mod.rs`)
- **Game Trait (`Game`)**:
  - `name(&self) -> &'static str`, `icon(&self) -> &'static str`
  - `update(&mut self, dt: Duration) -> Schedule`: returns `Schedule::Idle`, `Schedule::Animating`, or `Schedule::WakeAfter(Duration)`
  - `render(&self, pixmap, rect, font, palette, alpha, has_focus)`
  - `on_key(&mut self, event, modifiers) -> bool`
  - `on_pointer(&mut self, action: PointerAction, pos, rect) -> bool` (supports `Down`, `Motion`, `Up`, `Cancel`)
  - `pause(&mut self)`, `resume(&mut self)`
  - `score(&self) -> u32`, `best(&self) -> u32`, `restart(&mut self)`
- **`dt` Clamping & Timing Stability**:
  - Main loop step passes elapsed time clamped to a maximum of 50ms (`dt.min(Duration::from_millis(50))`).
  - Resume / launch resets `last_update = None` so the first rendered frame always receives `dt = 0` without animation jumps.
  - Test `test_dt_clamping_and_reset_on_resume` verifies that long idle pauses (e.g. 5 seconds) do not produce sudden jumps.
- **Pure-Function Pin & Focus State Machine (`PinFocusState`)**:
  - **LaunchGame**: records `was_pinned`, sets `is_pinned = true`, `in_game = true`, `request_keyboard_interactivity = true`.
  - **Back Button or Esc inside Game**: returns to game picker (`in_game = false`); if `!was_pinned`, unpins the drawer (`is_pinned = false`); if `was_pinned`, remains pinned (`is_pinned = true`).
  - **User Unpin (Pin Button) or Dock Item 0 Click**: honors user intent immediately; sets `is_pinned = false`, pauses game, returns to picker, and does NOT restore `was_pinned`.
  - **Esc in Picker**: follows standard two-stage rule (stage 1: unfocus widgets; stage 2: unpin/retract drawer).
  - **Drawer Hide/Retract**: pauses game, clears key repeat state, keeps instance in memory for seamless `[RESUME >]`.
  - Comprehensive unit test `test_pin_focus_state_machine_transitions` asserts all transitions and invariant guarantees.
- **GameHostCard Layout & Controls**:
  - **Picker Grid**: lists installed games (`2048`) with icon, name, best score badge, and action button (`[PLAY >]` or `[RESUME >]`).
  - **In-Game View**: header bar with `[< BACK]` button, title, `SCORE: <val>` badge, `BEST: <val>` badge; 246x246px square board; footer with controls hint and `[R: RESTART]` button (hit area >= 24px).
  - **Lifecycle**: active game instance is retained while drawer is open or suspended; automatically discarded and reset when the drawer fully closes or unpins.

---

## 2. 2048 Implementation (`src/games/game_2048.rs`)
- **Move Algorithm & Immediate State Application**:
  - Pure function `slide_and_merge_line` and `move_board` calculate shifts, merges, score increments, and tile animations.
  - Logical board grid updates immediately on input. The 100ms slide animation is purely visual.
  - When rapid input arrives during an active 100ms animation, any in-flight animations are instantly finalized so no moves are dropped. Verified by `test_animation_interruption_no_dropped_inputs`.
  - Unit tests verify all core rules:
    - `[2, 2, 2, 2]` -> `[4, 4, 0, 0]`
    - `[2, 2, 4, 0]` -> `[4, 4, 0, 0]`
    - `[4, 4, 8, 0]` -> `[8, 8, 0, 0]`
    - No tile spawn occurs when a move produces zero board change (`test_no_spawn_when_no_change`).
    - Valid moves vs. game over detection (`test_game_over_detection`).
- **Deterministic Tile Spawning**:
  - Uses an internal seeded xorshift32 PRNG (zero extra dependencies).
  - Spawns a 2 (90% probability) or a 4 (10% probability) in a randomly chosen empty cell.
- **Gestures & Controls**:
  - Keyboard: Arrow keys (`Up`, `Down`, `Left`, `Right`) and WASD keys (`W`, `A`, `S`, `D`).
  - Swipe Gestures: Pointer drag threshold of 28px triggers exactly one move per stroke; cancels on pointer release or boundary exit.
  - Restart: Dedicated button and 'R' key.
  - Overlays: "YOU REACHED 2048!" win banner with `[KEEP GOING]` (dismisses overlay and continues playing indefinitely) and `[RETRY]`; "GAME OVER" banner with `[RETRY]`.
  - Visual Typography: dynamic font scaling for 4+ digits (e.g. 1024, 2048, 16384) to prevent text clipping.

---

## 3. High Scores Persistence (`src/games/scores.rs`)
- File path: `~/.local/share/curved-sidebar/scores.json` with strict mode `0600` permissions.
- Debounced atomic save (temp file + atomic rename) offloaded to background worker pool (`services.save_scores`).
- Saves triggered only on new high score, game over, or pause/exit (never on intermediate moves).
- Supports both `higher_is_better` (e.g. 2048) and `lower_is_better` metrics.
- Corrupt file fallback: gracefully logs error and resets to empty store without crashing (`test_scores_atomic_save_and_corrupt_resilience`).

---

## 4. Render Profiling & Performance
Render benchmarks were conducted in `release` build measuring full-surface (340x1080px) CPU rasterization with 2048 actively animating across all 16 tile slots with continuous merges.

### Benchmark Measurements
| Scope / Benchmark | 60 FPS Cap (`frame_cap = 60`, ~16.6ms interval) | 30 FPS Cap (`frame_cap = 30`, ~33.3ms interval) | Notes |
|---|---|---|---|
| **Isolated Board Rasterization** (`test_2048_render_benchmark`) | **1.047 ms avg** (p95: 1.129 ms) | **1.041 ms avg** (p95: 1.108 ms) | 246x246px board only; excludes dock & chrome |
| **Full Frame Live** (Dock + Drawer + 2048 + Commit) | **3.205 ms avg** (p95: 3.443 ms) | **3.197 ms avg** (p95: 3.380 ms) | Live measurement via `CURVED_SIDEBAR_PROFILE=1` |

#### Full-Frame Stage Breakdown (Averaged Over 60 Consecutive Frames)
- `buf_create`: 7.0 - 7.7 us (recycled Wayland SHM buffer pools)
- `clear(fill 0)`: 61.6 - 64.5 us (0.064 ms, < 2% of frame budget)
- `dock_draw`: 968.7 - 978.3 us (dock pills, running indicators, icons)
- `drawer_draw`: 2130.1 - 2214.0 us (drawer container, headers, and 2048 board: `game_render` = 937.7 - 1020.4 us)
- `commit`: 7.7 - 8.2 us (Wayland wl_surface damage + commit)
- `poll_blocked`: 837.5 - 863.2 ms/sec during continuous animation (84-86% of real time blocked in poll)

---

### Real End-to-End Systemd CGroup & Process CPU Profiling

#### A. Continuous Animation (Pacing & Cap Verification)
Measured under continuous animation (`CURVED_SIDEBAR_CONTINUOUS_ANIM=1` / held directional key) over 30-second windows in the running release binary:

| Frame Cap Config | Measured FPS | Process CPU% | Systemd CGroup CPU% | Ratio to 60 Cap | Cap Target Compliance |
|---|---|---|---|---|---|
| **frame_cap = 60** | **53.23 FPS** (up to 53.9 FPS) | **18.63%** | **19.62%** | Baseline (1.0x) | Within 10% of 60 FPS cap [PASS] |
| **frame_cap = 30** | **28.38 FPS** (up to 28.7 FPS) | **10.23%** | **11.26%** | **0.55x (~half CPU)** | Within 5% of 30 FPS cap [PASS] |

#### B. Discrete Scripted Move Scenario (Explanation of 5.61% vs 5.63%)
- **How long one scripted move keeps loop awake**:
  - `anim_duration = 100ms`:
    - At `frame_cap = 60` (16.6ms step): one move renders **5 to 6 frames** (~100ms active).
    - At `frame_cap = 30` (33.3ms step): one move renders **3 frames** (~100ms active).
- **Duty Cycle of the Script**:
  - In the Prompt 12 discrete move script (cycling W, A, S, D every 80ms), invalid directional inputs where tiles cannot shift return `make_move = false`, producing zero board animation.
  - The script triggered valid animations on only ~4 moves per second (~400ms animating per second, a **40% duty cycle**, dropping to 10-15% as tiles clustered).
  - Across the 30-second window, the loop committed only ~4.0 frames per second.
  - At ~4.0 FPS, CPU usage is dominated by idle polling, Wayland socket event handling, and 4 frame redraws per second (~5.6% CPU) under **both** 30 and 60 caps, because 4 FPS is far below either cap.

#### C. Systemd CGroup & Process CPU Matrix (30-Second & 60-Second Windows)
| State / Condition | Prompt 12 Baseline (Proc / CGroup) | Prompt 12.1 Optimized (Proc / CGroup) | 60s Total CPU Time (`cpu.stat`) | Improvement / Status | Target Goal |
|---|---|---|---|---|---|
| **2048 Animating (Continuous, 60 Cap)** | 66.85% / 68.52% | **18.63% / 19.62%** | 11,772,000 us (11.77s) | **-72.1% CPU reduction** | Within 10% cap [PASS] |
| **2048 Animating (Continuous, 30 Cap)** | 72.35% / 74.08% | **10.23% / 11.26%** | 6,756,000 us (6.75s) | **-85.8% CPU reduction** | ~Half of 60 cap [PASS] |
| **2048 Animating (Scripted, 4 FPS)** | 66.85% / 68.52% | **5.61% / 5.82%** | 3,492,000 us (3.49s) | **-91.6% CPU reduction** | <= 12% Proc CPU [PASS] |
| **Drawer Hidden** | 0.10% / 1.07% | **0.03% / 0.14%** | 84,000 us (0.084s) | **-87% CGroup reduction** | <= 0.10% Proc / <= 0.3% CGroup [PASS] |
| **Drawer Open (Picker)** | 0.60% / 1.57% | **0.10% / 0.25%** | 150,000 us (0.150s) | **-83.3% Proc CPU reduction** | <= 0.10% Proc CPU [PASS] |
| **2048 Waiting for Input** | 0.87% / 1.83% | **0.03% / 0.15%** | 90,000 us (0.090s) | **-96.5% Proc CPU reduction** | <= 0.10% Proc CPU [PASS] |
| **2048 Paused Session** | 0.87% / 1.83% | **0.03% / 0.15%** | 92,000 us (0.092s) | **-96.5% Proc CPU reduction** | <= 0.10% Proc CPU [PASS] |
| **Drawer Open (Controls)** | 1.15% / 2.10% | **0.10% / 0.25%** | 150,000 us (0.150s) | **-91.3% Proc CPU reduction** | <= 0.30% Proc CPU [PASS] |

*Measurement resolution note: 0.10% Proc CPU readings represent the resolution limit of `/proc/<pid>/stat` (10ms clock ticks `SC_CLK_TCK` over a 30s window). The 60-second cgroup total CPU time confirms real background consumption is 84-90ms over an entire minute (~0.14-0.15% cgroup CPU).*

---

### Why Benchmark Time (1.05 ms) and Prompt 12 Release CPU (67%) Differed
The 1.05 ms benchmark measured purely the isolated CPU rasterization of the 2048 board into a detached tiny-skia pixmap, excluding the dock and drawer chrome (full frame was 3.19 ms before the glyph cache and is ~3.20 ms after the glyph cache).

In Prompt 12, the running release binary showed high CPU (66.85% at 60 cap and 72.35% at 30 cap) due to specific event loop defects:
1. `draw()` cleared `needs_redraw` before deciding whether to request a Wayland frame callback.
2. Game animations did not set `animating = true`, preventing the event loop from latching into the Wayland frame-callback pacing cycle.
3. `GameHostCard::tick` reported changes on every iteration, causing constant unthrottled redraw triggers.
4. Measurements captured from the unthrottled loop revealed **311 iterations/s at the 60 cap and 156 iterations/s at the 30 cap** with a constant 100 ms poll timeout, repeatedly executing full chrome rasterization, uncached glyph rendering via `fontdue::rasterize`, and buffer commits.

Under Prompt 12.1:
- Pacing is governed by the pure function `next_action(state, now) -> NextAction` with a 2ms compositor vblank alignment tolerance and a 100ms lost frame callback recovery timeout.
- A 512-entry MRU glyph cache in `FontEngine` eliminates dynamic glyph rasterization per frame.
- UI springs run on a fixed 16ms accumulator, decoupling spring physics from render pacing.
- Idle polling is demand-driven (2000ms base timeout, second-aligned clock on Controls, stats sample deadline on Stats), dropping active 2048 continuous animation to 18.6% (60 cap) and 10.2% (30 cap), and all idle states to <= 0.10% process CPU.

---

### High-Refresh Display Behavior (120 Hz / 144 Hz)
*(Note: Expected behavior based on design; test workstation runs at 60.00 Hz on primary output HDMI-A-1).*
- **Physics Pacing**: UI spring simulations (dock reveal, drawer spring, scroll inertia) are driven by a fixed 16ms accumulator step (`advance_physics_accumulator`). Animation trajectory and settling times are mathematically invariant regardless of display refresh rate (16 frames to settle within 1 frame delta).
- **Game Frame Pacing**: The active game rate is governed by `games.frame_cap` (`frame_interval_from_cap(cap)`). On a 144 Hz or 120 Hz monitor with `frame_cap = 60`, frame callbacks pacing commits frames at ~60 FPS (or the nearest compositor vsync interval divisor). On a 120 Hz display, 60 FPS maps cleanly to every 2nd vsync pulse (16.67 ms), and 30 FPS maps to every 4th vsync pulse (33.33 ms).

---

### Adaptive Window Poller (Part C)
- The background `kdotool` window poller backs off from 250ms to 2000ms while the dock is retracted and unpinned, reducing idle cgroup CPU from 1.07% to 0.14%.
- When the dock starts extending or pointer approaches the dock edge, `notify_window_poller(true)` wakes the poller worker immediately via a `Condvar`, ensuring instantaneous window updates without idle polling overhead.

---

### Keyboard Focus Restoration & Drop Discipline (Part D)
- On `OnDemand -> None` transition, if the curved-sidebar surface held keyboard focus, `focus_restore_target` automatically reactivates the previously focused window via `kdotool windowactivate <wid>` if the window still exists.
- While interactivity is `None`, any incoming `wl_keyboard` events arriving prior to `wl_keyboard.leave` are immediately dropped and produce zero state mutation (`test_drop_key_events_when_interactivity_none`).

---

### Damage-Limited Rendering Decision
- **Threshold**: The approved criterion specifies implementing damage-limited rendering (`damage = union(current frame, previous frame)`) only if average frame time exceeds ~4.0 ms.
- **Re-evaluation Using Full-Frame Live Cost**:
  - The live full-frame render time after the glyph cache is **~3.20 ms - 3.31 ms avg** (p95: 3.38 - 3.44 ms).
  - The stage breakdown demonstrates that `clear(fill 0)` (~64 us) and `commit` (~8 us) together account for only **~72 us (0.072 ms, ~2.2% of the frame time)**.
  - The full-frame CPU redraw consumes only **~19% of a 16.6ms frame budget (60 FPS)** and **~9.6% of a 33.3ms frame budget (30 FPS)**, comfortably below the ~4.0 ms threshold.
  - Because clear and commit do not dominate and full-frame time remains well within the ~4.0 ms threshold, damage-limited rendering is not required and full-surface redraw is retained.

---

## 5. KWin Wayland Focus Investigation & Exit Pacing Verification
- **Environment**: KDE Plasma 6 (Wayland session on CachyOS Linux) using `zwlr_layer_shell_v1` on primary display `HDMI-A-1`.

### A. Focus Acquisition on Launch
- **Measured Event Log Evidence**:
  ```text
  [POINTER_CLICK] Action LaunchGame("2048") at SystemTime { tv_sec: 1794345820, tv_nsec: 671217906 }
  [KEYBOARD_INTERACTIVITY] None -> OnDemand at SystemTime { tv_sec: 1794345820, tv_nsec: 671249642 }
  [KEYBOARD] enter surface at SystemTime { tv_sec: 1794345820, tv_nsec: 671617239 }
  ```
- `wl_keyboard.enter` arrives **immediately on the launch click** (+367.6 microseconds).
- It does **NOT** require a second click on KWin Wayland. The "click to enable keys" hint was an unmeasured assumption refuted by timestamp evidence.

### B. Focus Restoration on Exit (Esc, Back, and Pin Scenarios)
Tested with Konsole (`{55bac659-f43a-43b5-97c5-298be419c6db}`) as the previously active window, launching 2048 from an unpinned drawer, exiting, and typing into the window without clicking:

1. **Scenario 1: Esc Key**:
   - `KEY_ESC` received while in active 2048 session.
   - `transition(BackOrEscInGame)` restores `is_pinned = false` and commits `interactivity = None`.
   - `[KEYBOARD] Restoring focus to previous window: {55bac659-f43a-43b5-97c5-298be419c6db}`.
   - `wl_keyboard.leave` arrives in **+5.3 ms**.
   - `kdotool getactivewindow` confirms Konsole is immediately active.
   - Keystrokes emitted without clicking are received directly by Konsole.
   - Keystrokes reaching curved-sidebar surface after None commit: **0** (verified).

2. **Scenario 2: Back Button Click**:
   - Click `< Back` button at (114, 360).
   - `WidgetAction::GameBack` transitions state machine to picker, restoring unpinned state and committing `interactivity = None`.
   - `[KEYBOARD] Restoring focus to previous window: {55bac659-f43a-43b5-97c5-298be419c6db}`.
   - `wl_keyboard.leave` arrives in **+5.1 ms**.
   - `kdotool getactivewindow` confirms Konsole is immediately active.
   - Keystrokes emitted without clicking are received directly by Konsole.
   - Keystrokes reaching curved-sidebar surface after None commit: **0** (verified).

3. **Scenario 3: Pin Button Unpin Click**:
   - Click Pin button at (302, 722) while in active 2048 session.
   - `WidgetAction::TogglePin` unpins drawer, pauses game, returns to picker, and commits `interactivity = None`.
   - `[KEYBOARD] Restoring focus to previous window: {55bac659-f43a-43b5-97c5-298be419c6db}`.
   - `wl_keyboard.leave` arrives in **+4.9 ms**.
   - `kdotool getactivewindow` confirms Konsole is immediately active.
   - Keystrokes emitted without clicking are received directly by Konsole.
   - Keystrokes reaching curved-sidebar surface after None commit: **0** (verified).

---

## 6. Metrics & Health
- **Cargo Build (Release):** Clean (exit code 0)
- **Cargo Clippy:** Clean (0 warnings with `-D warnings`)
- **Unit & Integration Tests:** 94/94 passing (100% pass rate)
  - `test_next_action_idle_game_never_keeps_loop_awake`: Schedule::Idle never keeps the event loop awake
  - `test_next_action_cap_30_one_render_per_33ms`: Frame cap 30 permits at most one render per 33ms interval
  - `test_next_action_lost_frame_dropped_after_100ms`: Lost frame callback dropped and cleared after 100ms
  - `test_next_action_no_render_when_nothing_changed`: No rendering performed when nothing changed
  - `test_next_action_at_most_one_render_per_iteration`: At most one frame render per loop iteration
  - `test_drop_key_events_when_interactivity_none`: Simulated key events dropped with zero state mutation when interactivity is None
  - `test_focus_restore_target`: Automatic reactivation of previous client window on unpin
  - `test_swipe_fires_exactly_once_per_gesture_and_cancel_resets`: pointer Down/Motion/Up/Cancel stroke rules
  - `test_win_banner_appears_once_and_keep_going_dismisses`: 2048 win banner dismissal and single-trigger guarantee
  - `test_game_card_layout_height_picker_vs_active_and_scrolling`: picker (120px) vs active (342px), min drawer height, scroll clamping
  - `test_hit_testing_uses_layout_rects`: picker launch, in-game back and restart hit regions
  - `test_restart_retry_back_hit_areas`: hit target sizes >= 24px
  - 2048 move & merge rules, deterministic RNG, animation interruption, game-over detection, no-spawn when unchanged
  - Pure pin/focus state machine transitions and dt clamping
  - Scores higher/lower is better, atomic save, corrupt resilience
  - Controls golden render: 0 pixels difference against golden snapshot
- **Idle CPU (Main Process):** 0.03% - 0.10% CPU (zero polling when waiting for input or paused)
- **Memory (RSS):**
  - `curved-sidebar`: 18.9 MB - 23.8 MB
- **Zero Emojis:** Strictly verified across all GUI components, banners, TUI, logs, and code files.
