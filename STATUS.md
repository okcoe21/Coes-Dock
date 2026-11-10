# Project Status: curved-sidebar

## Overview
Added on-demand Wayland keyboard focus (`KeyboardInteractivity::OnDemand`), manual key repeat engine driven by compositor `RepeatInfo`, two-stage Escape key navigation, Tab focus cycling, asynchronous Ctrl+V paste, and a modular reusable `TextInput` component with full UTF-8 character boundary handling.

## Metrics & Health
- **Cargo Build (Release):** Clean (exit code 0)
- **Cargo Clippy:** Clean (0 warnings with `-D warnings`)
- **Unit & Integration Tests:** 27/27 passing (including text input typing, multi-byte UTF-8, paste capping & newline cleaning, Ctrl/Alt/control char rejection, caret blink, focus cycling, pure interactivity flip, repeatable key filter, and pixel-by-pixel golden render verification)
- **Golden Comparison:** 0 pixels difference against Controls snapshot (`tests/golden/controls_golden.png`)
- **Idle CPU:** 0.0% CPU
- **Memory (RSS):** 22.2 MB (vs baseline 26.0 MB)

## Features & Implementation
- **On-Demand Keyboard Interactivity:**
  - `KeyboardInteractivity::OnDemand` is requested via `layer.set_keyboard_interactivity()` strictly while the drawer is pinned.
  - Reverts to `KeyboardInteractivity::None` on drawer unpin, retraction, or closing via dock item 0, ensuring the dock never steals keyboard focus from normal application windows.
  - Pure helper function `desired_interactivity(pinned)` verified by unit testing.
- **KWin Wayland Interactivity Verification:**
  - KWin Layer-Shell protocol integration: surface receives keyboard focus on demand when clicked while pinned.
  - Transition back to `KeyboardInteractivity::None` revokes surface focus and restores active window focus cleanly.
  - `wl_keyboard` enter and leave events tracked with timestamps.
- **Client-Side Key Repeat Engine:**
  - Integrates compositor-provided `RepeatInfo` (rate and delay) into the `libc::poll` loop without relying on `calloop`.
  - Clamps poll timeout accurately to the next scheduled synthetic repeat tick.
  - Strictly repeats text keys, Backspace, Delete, Left/Right arrows, Home, and End.
  - Modifiers, Ctrl/Alt shortcuts, Esc, and Tab are never repeated.
  - Re-checks `keyboard_focused` before every synthetic repeat dispatch.
  - Repeat state is immediately cleared on surface `leave`, drawer retraction, unpin, interactivity flip, or release of the repeating key.
- **Two-Stage Escape & Tab Focus Cycling:**
  - Esc pressed while an input is focused: clears input focus only.
  - Esc pressed with no input focused: unpins and closes the widgets drawer.
  - Tab and Shift+Tab cycle focus between focusable cards on the active page via `WidgetsDrawer::cycle_focus()`.
  - Switching pages or clicking outside interactive card inputs automatically calls `unfocus_all()`.
- **Reusable `TextInput` Component (`src/widgets/text_input.rs`):**
  - Character-to-byte and byte-to-character indexing for all string manipulations, guaranteeing safety with multi-byte UTF-8 characters (e.g. accented Latin, CJK).
  - Editing operations: character insertion, Backspace, Delete, Left/Right navigation (with Shift selection extension), Home, End, and Ctrl+A select-all.
  - Ctrl and Alt combinations (outside of Ctrl+A and Ctrl+V) and control characters produce zero text insertion.
  - Asynchronous Ctrl+V paste: spawns a detached worker thread to run `wl-paste -n`, sends results through an `mpsc` channel, drains non-blockingly on the next event loop iteration, normalizes CRLF/newlines to spaces, strips control characters, and caps input at 1024 characters.
  - 500ms caret blink timer with adaptive poll clamping only while focused; reverts to idle timeouts (100ms open, 250ms closed) when unfocused.
- **Design Rules:**
  - Strictly zero emojis in GUI, TUI, CLI, logs, and code.

## Dependency Audit
No new crate dependencies added. Existing dependencies retained:
- `smithay-client-toolkit` 0.21
- `wayland-client` 0.31
- `tiny-skia` 0.12
- `image` 0.25
- `serde` / `serde_json` 1.0
- `libc` 0.2
- `resvg` 0.48.1
- `fontdue` 0.9
