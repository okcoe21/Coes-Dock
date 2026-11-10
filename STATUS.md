# Project Status: curved-sidebar

## Overview
Added a 4-page drawer (`Controls`, `Stats`, `Tools`, `Fun`) with smooth wheel/smooth scrolling, pinned mode, dynamic layout-driven height, and viewport clipping with `tiny-skia::Mask` and fontdue glyph clipping.

## Metrics & Health
- **Cargo Build (Release):** Clean (exit code 0)
- **Cargo Clippy:** Clean (0 warnings with `-D warnings`)
- **Unit & Integration Tests:** 18/18 passing (including pixel-by-pixel golden render verification, clipped render test, and clipped click rejection)
- **Golden Comparison:** 0 pixels difference against Controls snapshot (`tests/golden/controls_golden.png`)
- **Idle CPU:** 0.0% CPU
- **Memory (RSS):** 21.8 MB (vs baseline 26.0 MB)

## Features & Implementation
- **4-Page Drawer (`Page::Controls`, `Page::Stats`, `Page::Tools`, `Page::Fun`):**
  - Controls: Clock, Quick Actions, Media, Volume.
  - Stats: System Monitor.
  - Tools & Fun: Clean neobrutalist placeholder cards with `[COMING SOON]` badges.
  - Page tab strip positioned at bottom of drawer with 4 crisp vector icons + 1 pin button.
  - Smooth page crossfade animation.
  - Hidden pages never tick, poll, or render.
- **Scrolling & Viewport Clipping:**
  - Forwarded `PointerEventKind::Axis` from Wayland layer-shell pointer frame into `handle_scroll`.
  - Scroll offset clamped between `0.0` and `max_scroll = (content_h - viewport_h).max(0.0)`.
  - Smooth scroll easing converging to target within an epsilon before settling to idle.
  - Viewport clipping via `tiny-skia::Mask` and explicit glyph boundary clipping in `FontEngine::draw_text`.
  - Slim accent-tinted scrollbar fades in while scrolling and fades out after an idle timeout.
  - Hit testing and hover discard coordinates outside the viewport rect; clipped card content cannot be clicked.
- **Dynamic Drawer Height:**
  - Controls content height: `10 + 66 + 8 + 62 + 8 + 120 + 8 + 78 = 360px`.
  - `MIN_DRAWER_HEIGHT` set to Controls page total height (`360 + 8 + 38 + 10 = 416px`).
  - Drawer does not shrink below `MIN_DRAWER_HEIGHT` when switching to shorter pages, preventing tab strip jump.
  - Drawer expands dynamically for taller pages up to `screen_height - 40px`.
  - Layer-shell input region updated dynamically from `drawer_bounds`.
- **Pinned Mode:**
  - Small pin button (~36px) integrated into the right end of the tab strip.
  - When pinned, dock and drawer bypass `RETRACT_DELAY_MS` and stay extended.
  - Pinned drawer closes only via pin button (unpin) or dock item 0 (menu icon).
  - Clicking other dock items while pinned does not close the drawer.
- **Design Rules:**
  - Strictly zero emojis in GUI, TUI, CLI, and code.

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
