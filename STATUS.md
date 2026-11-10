# Project Status: curved-sidebar

## Overview
Refactored monolithic `src/widgets.rs` into a modular, card-based architecture with a single shared layout pass and decoupled state updates (`tick`) from frame rendering (`render`).

## Metrics & Health
- **Cargo Build (Release):** Clean (exit code 0)
- **Cargo Clippy:** Clean (0 warnings with `-D warnings`)
- **Unit & Integration Tests:** 12/12 passing (including pixel-by-pixel golden render verification)
- **Golden Comparison:** 0 pixels difference against pre-refactor snapshot (`tests/golden/drawer_golden.png`)
- **Idle CPU:** 0.0% CPU
- **Memory (RSS):** 22.2 MB (vs baseline 26.0 MB)

## Changes
- Modularized `src/widgets/`:
  - `card.rs`: `Card` trait, `RenderCtx`, `WidgetAction`, `ButtonPressState`.
  - `layout.rs`: Single vertical layout pass (`Layout::compute`) computing card rectangles once per frame.
  - `draw.rs`: Geometric drawing helpers, `SliderBar` reusable component, `FontEngine`, vector icons.
  - `cards/`: `ClockCard`, `QuickActionsCard`, `MediaCard`, `SystemMonitorCard`, `VolumeCard`.
  - `mod.rs`: `WidgetsDrawer` coordinator with dynamically sized `card_progress: Vec<f32>`.
- Removed old `src/widgets.rs` completely.
- Gated state updates with `progress >= 0.01` in `sidebar.widgets.tick()`, decoupling synchronous subprocess spawning (`wpctl`, `playerctl`) from frame drawing.
- Preserved exact update throttle intervals: SysStats (750ms), Volume (800ms), Media (750ms).
- Added `AGENTS.md` and `STATUS.md` documenting architecture and strict panel rules.

## Dependency Audit
No new dependencies added. Existing dependencies retained:
- `smithay-client-toolkit` 0.21
- `wayland-client` 0.31
- `tiny-skia` 0.12
- `image` 0.25
- `serde` / `serde_json` 1.0
- `libc` 0.2
- `resvg` 0.48.1
- `fontdue` 0.9
