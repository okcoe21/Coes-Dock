# Project Status: curved-sidebar

## Overview
Added the **Fun Page Game Framework** and implemented **2048** in `curved-sidebar`, featuring full CPU rasterization via tiny-skia, configurable frame caps (30/60 fps), an explicit pure-function pin/focus state machine, persistent high scores, deterministic tile generation, swipe/keyboard navigation, and responsive focus fallback handling.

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
Render benchmarks were conducted in `release` build measuring full-surface (340x1080px) CPU rasterization with 2048 actively animating across all 16 tile slots with continuous merges:

### Benchmark Measurements
| Metric | 60 FPS Cap (`frame_cap = 60`, ~16.6ms loop) | 30 FPS Cap (`frame_cap = 30`, ~33.3ms loop) |
|---|---|---|
| **Sample Count (n)** | 120 frames | 120 frames |
| **Minimum Frame Time** | 1.002 ms | 0.999 ms |
| **Maximum Frame Time** | 2.251 ms | 1.363 ms |
| **Average Frame Time** | **1.084 ms** | **1.065 ms** |
| **p95 Frame Time** | **1.202 ms** | **1.194 ms** |

### Damage-Limited Rendering Decision
- **Threshold**: The approved criterion specifies implementing damage-limited rendering (`damage = union(current frame, previous frame)`) only if average frame time exceeds ~4.0 ms.
- **Conclusion**: With average render time measured at **1.08 ms** and p95 at **1.20 ms**, the tiny-skia CPU rasterizer operates nearly **4x faster than the 4.0 ms threshold**, consuming less than 7% of a 60 FPS frame budget (16.6 ms). Full-surface redraw is retained as optimal and damage-limiting is not required.

---

## 5. KWin Wayland Focus Investigation
- **Environment**: KDE Plasma 6 (Wayland session on CachyOS Linux) using `zwlr_layer_shell_v1`.
- **Observed Behavior on Game Launch**:
  - When the user clicks the 2048 launcher card from an unpinned drawer, the drawer sets `is_pinned = true` and requests `KeyboardInteractivity::OnDemand`.
  - In KWin Wayland, because the initial pointer click began while the layer surface had `interactivity = none`, KWin does NOT deliver a `wl_keyboard.enter` event on that initial launch click.
  - The game is therefore launched into an active view prior to receiving keyboard focus.
- **Focus Fallback Handling**:
  - `GameHostCard` and `Game2048` render a subtle `"click to enable keys"` hint badge over the upper board area whenever `!has_keyboard_focus`.
  - Pointer gestures (clicking and swiping) work immediately even without keyboard focus.
  - A single subsequent click anywhere inside the surface causes KWin to dispatch `wl_keyboard.enter`.
  - Upon receiving `wl_keyboard.enter`, `has_keyboard_focus` flips to `true` and the hint banner disappears instantly.
  - When the drawer was already pinned prior to launching 2048, keyboard interactivity was already granted and focus is immediate.

---

## 6. Metrics & Health
- **Cargo Build (Release):** Clean (exit code 0)
- **Cargo Clippy:** Clean (0 warnings with `-D warnings`)
- **Unit & Integration Tests:** 82/82 passing (100% pass rate)
  - 2048 move & merge rules, deterministic RNG, animation interruption, game-over detection, no-spawn when unchanged
  - Pure pin/focus state machine transitions and dt clamping
  - Scores higher/lower is better, atomic save, corrupt resilience
  - Controls golden render: 0 pixels difference against golden snapshot
- **Idle CPU (Main Process):** 0.0% - 0.4% CPU (zero polling when idle or waiting for input)
- **Memory (RSS):**
  - `curved-sidebar`: 19.2 MB - 23.8 MB
- **Zero Emojis:** Strictly verified across all GUI components, banners, TUI, logs, and code files.
