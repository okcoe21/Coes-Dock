# Project Status: curved-sidebar

## Overview
Added the **Clipboard History Card** to the **Tools Page** of `curved-sidebar`, backed by KDE Plasma's Klipper D-Bus service (`org.kde.klipper`) with automatic fallback to an event-driven `wl-paste --watch` in-memory collector.

1. **Clipboard History Card (`src/widgets/cards/clipboard.rs`)**:
   - Reads history from Klipper over D-Bus (`busctl --user`) only when the Tools page becomes visible (zero idle polling).
   - Displays up to 5 visible rows, scrollable with `[^]` and `[v]` buttons in the footer up to 30 items.
   - Single-line truncation: cleans multi-line contents (newlines/tabs converted to spaces, collapsed, and measured using `FontEngine` with `...` ellipsis).
   - Click a row to copy back via `setClipboardContents` and `wl-copy`.
   - Explicit `[x]` dismiss button per row to remove individual entries from view.
   - Two-step Clear: first click arms `[CONFIRM]` for 3 seconds; second click clears Klipper history (`clearClipboardHistory`), contents (`clearClipboardContents`), and Wayland selection (`wl-copy --clear`).
   - Real-time Search Box (`TextInput`): filters items as you type, automatically resetting pagination scroll offset to 0.
   - Pin-to-Type Protection: typing requires the drawer to be pinned. When unpinned, shows a subtle `"pin to type"` hint in the search box and rejects focus/click events. Pinned mode allows full typing, cursor navigation, and text selection.
   - Zero Disk Storage: clipboard contents are strictly in-memory only and never written to disk or logged.
   - Fallback Architecture: if Klipper is unavailable, dynamically falls back to a lightweight `wl-paste --watch cat` child process (event-driven, ~0% idle CPU) maintaining an in-memory ring buffer. If neither is available, cleanly hides the card (`height = 0.0`).

2. **Notification History Card (`src/widgets/cards/notifications.rs`)**:
   - Displays incoming system notifications up to 5 visible rows, followed by a `+N more` line when more than 5 items exist.
   - Clean empty state: displays `"No notifications"` when history is empty.
   - Two-step Clear All: first click switches button label to `[CONFIRM]` for 3 seconds; a second click before timeout clears all notifications.
   - Explicit dismiss button: `[x]` hit area of 20x20px (>= 18px minimum requirement) per row. Clicking row body does nothing.
   - Truncated text with ellipsis based on measured width using `FontEngine`.
   - Dynamic height integration: responds smoothly with scrolling and page layout.
   - Tools tab strip badge: shows unread notification count capped at `"9+"` (held in memory only), cleared when viewing Tools page or on Clear All.

3. **D-Bus Services & Background Layer (`src/services.rs`)**:
   - Structured JSON parsing for Klipper menu responses (`parse_klipper_history_json`) with adversarial protection and 30-item truncation.
   - Eavesdropping notifications with `busctl --user monitor --json=short`.
   - Worker pool timeout (2s) and child process cleanup guaranteeing zero zombie processes.
   - Strict adherence to permission boundaries: `notifications.json` mode `0600`, directory mode `0700`.

## Metrics & Health
- **Cargo Build (Release):** Clean (exit code 0)
- **Cargo Clippy:** Clean (0 warnings with `-D warnings`)
- **Unit & Integration Tests:** 70/70 passing (including Klipper JSON parsing, clipboard filtering, two-step clear, scroll clamping, row dismissal, pin-to-type focus gate, and Controls golden render verification)
- **Golden Comparison:** 0 pixels difference against Controls snapshot (`tests/golden/controls.png`)
- **Idle CPU (Main Process):** 0.0% - 0.4% CPU
- **Idle CPU (Child Processes):** 0.0% CPU
- **Memory (RSS):**
  - `curved-sidebar`: 18.5 MB
  - Total cgroup memory: 18.5 MB
- **Zero Emojis:** Strictly enforced across all GUI, TUI, CLI, logs, and code.

## Manual Test Matrix Results
1. **Simple Message (`notify-send -a "simple-test"`):** Captured correctly, persisted to `notifications.json` with mode `0600`.
2. **Multi-line Body (`notify-send -a "multiline-test"`):** Full multi-line body preserved with newlines intact.
3. **Markup Body (`notify-send -a "markup-test"`):** Markup tags (`<...>` like `<b>`, `<i>`) stripped; XML/HTML entities (`&amp;`, `&lt;`, `&gt;`, `&quot;`, `&#39;`) decoded.
4. **Update via `notify-send -r`:** Initial message stored with ID 4; subsequent `-r 42` update matched application and updated summary/body in-place with zero duplicate entry creation.
5. **Burst of 30 Notifications:** 30 rapid notifications arrived in <500ms; redraws coalesced smoothly; all 30 items captured into history without dropped frames or file corruption.
6. **Real App Notification (`firefox`):** Correctly captured with application class `"firefox"`, summary, and body text.
7. **DND (Do Not Disturb) Mode:** When DND is toggled in KDE Plasma, `Notify` D-Bus calls continue to reach `dbus-daemon` and our monitor socket; `curved-sidebar` records them into history while Plasma suppresses desktop popup banner presentation.
8. **Restart `curved-sidebar`:** History restored from `notifications.json` on restart; next assigned ID seamlessly continued from `max_persisted_id + 1` (36).
9. **Restart `plasmashell`:** Restarting `plasma-plasmashell.service` did not disrupt eavesdropping; subsequent `post-plasma` notification captured immediately.
10. **Plasma Popups:** Plasma's native notification server continued displaying on-screen toast notifications unimpeded.
