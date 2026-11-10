# AGENTS.md

## Project Context
`curved-sidebar` is a native Wayland layer-shell desktop UI client built in Rust for KDE Plasma 6. It renders an auto-hiding curved application dock along the left screen bezel with an expandable widgets drawer containing modular cards (Clock, Quick Actions, Media Player, System Monitor, Volume/Microphone).

## Panel Rules
- No new dependencies without a justification line in STATUS.md; prefer std, existing crates, and CLI tools already on the system.
- Nothing polls, animates, or runs timers while the drawer is hidden or the card's page is hidden (the existing dock window tracker is the only exception).
- Command spawning, D-Bus, and file IO never run on the render/main thread (enforced from Prompt 4).
- All coordinates come from the layout pass; hit-testing and clicks use the same rects as render.
- Settings live in ~/.config/curved-sidebar/config.json with defaults and clamping; app data lives under ~/.local/share/curved-sidebar/.
- Missing hardware or services: hide the card and note it in STATUS.md; never fake data.
- No blur, shadows, or GPU/new rendering backends.
- Every prompt ends with: cargo build --release, cargo test, cargo clippy clean, idle CPU/RSS recorded (baseline 0.0% CPU / 26 MB RSS), STATUS.md updated, and its own git commit.
- Don't touch dock rendering or behavior unless the prompt says so.

## Architecture
- `src/main.rs`: Wayland event loop (`smithay-client-toolkit`), window tracking via KWin script, curved dock surface, input regions.
- `src/theme.rs`: Dynamic wallpaper color extraction, HSL sampling, dominant hue clustering, Neobrutalist palette generation.
- `src/widgets/`: Modular card-based drawer:
  - `mod.rs`: `WidgetsDrawer` coordinator, animation state, event routing.
  - `card.rs`: `Card` trait, `RenderCtx`, `WidgetAction`, `ButtonPressState`.
  - `layout.rs`: Single vertical layout pass (`Layout::compute`) establishing source-of-truth rects.
  - `draw.rs`: Geometric drawing helpers, `SliderBar` component, `FontEngine`, vector icons.
  - `cards/`: Individual card implementations (`clock.rs`, `quick_actions.rs`, `media.rs`, `system_monitor.rs`, `volume.rs`).
