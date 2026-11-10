# Project Status: curved-sidebar

## Overview
Added the **Tools Page** data cards:
1. **Weather Card**: Fetches from Open-Meteo via `curl -s` without API keys using latitude/longitude and units from config (`weather.latitude`, `weather.longitude`, `weather.units`). Displays temperature, custom vector condition icons drawn with `tiny-skia` paths (`Sun`, `Cloud`, `Rain`, `Snow`; strictly no emoji fonts), and today's high/low. Persists cache to `~/.local/share/curved-sidebar/weather.json`. Refetches only on drawer open when the cache is older than 30 minutes; displays an "Updated X min ago (offline)" note when offline. If location is unconfigured, displays a clean "Set location in config.json" hint card.
2. **Next Event Card**: Reads a configurable `.ics` file (`calendar.ics_path`) or interfaces with `khal list` (`calendar.source = "khal"`). Displays the next upcoming event title and relative time (e.g. `in 45m`, `in 2h`, `tomorrow`). Cleanly hides (`height: 0.0`, `is_visible: false`) when unconfigured.

Sampling and fetching run asynchronously on worker threads in `src/services.rs` with zero background timers while hidden.

## Metrics & Health
- **Cargo Build (Release):** Clean (exit code 0)
- **Cargo Clippy:** Clean (0 warnings with `-D warnings`)
- **Unit & Integration Tests:** 55/55 passing (including weather card hint rendering, weather vector icons, offline cache handling, .ics parsing, relative time calculation, next event unconfigured hiding, Stats page lifecycle, and Controls golden render verification)
- **Golden Comparison:** 0 pixels difference against Controls snapshot (`tests/golden/controls_golden.png`)
- **Idle CPU (Main Process):** 0.0% - 0.2% CPU
- **Memory (RSS):** 22.6 MB (peak 48.2 MB)
- **Zero Emojis:** Strictly enforced across all GUI, TUI, CLI, logs, and code.

## Tools Page Features & Implementation
- **Weather Card (`src/widgets/cards/weather.rs`):**
  - Instant load: reads `~/.local/share/curved-sidebar/weather.json` immediately at startup.
  - Open-Meteo endpoint: requests `current=temperature_2m,weather_code` and `daily=temperature_2m_max,temperature_2m_min` via `curl -s` on worker pool.
  - Vector Condition Icons (`src/widgets/draw.rs`):
    - `Sun`: warm gold center disc (`#f5c32d`) with 8 radial rays.
    - `Cloud`: layered puffs and flat pill base in soft sky-blue (`#d2e1f0`).
    - `Rain`: cloud with angled rain streaks in saturated blue (`#55a0ff`).
    - `Snow`: cloud with snowflake dots in frosty white (`#ebf5ff`).
  - Stale & Offline resilience: when offline or curl fails, loads cache and presents "Updated Xm ago (offline)" badge.
  - Zero timer invariant: refetch checks trigger only on drawer open (`visible`), refreshing if cache age >= 30 minutes.
- **Next Event Card (`src/widgets/cards/next_event.rs`):**
  - Parsing: parses RFC 5545 `.ics` `VEVENT` blocks (`SUMMARY`, `DTSTART` with UTC/local/date timestamps) or invokes `khal list`.
  - Relative time formats: `now`, `in Xm`, `in Xh`, `tomorrow`, `in Xd`.
  - Clean hiding: reports `height: 0.0` and `is_visible: false` when `calendar.ics_path` is not set and `calendar.source != "khal"`.
  - Layout pass skips unconfigured card with zero gap or stagger allocation.
