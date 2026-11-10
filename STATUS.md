# Project Status: curved-sidebar

## Overview
Added the **Notification History Card** with a two-step Clear All action to the **Tools Page** of `curved-sidebar`, alongside non-invasive D-Bus method call eavesdropping that never registers or replaces KDE Plasma's notification server (`org.freedesktop.Notifications`).

1. **Notification History Card (`src/widgets/cards/notifications.rs`)**:
   - Displays incoming system notifications up to 5 visible rows, followed by a `+N more` line when more than 5 items exist.
   - Clean empty state: displays `"No notifications"` when history is empty.
   - Two-step Clear All: first click switches button label to `[CONFIRM]` for 3 seconds; a second click before timeout clears all notifications.
   - Explicit dismiss button: `[x]` hit area of 20x20px (>= 18px minimum requirement) per row. Clicking row body does nothing.
   - Truncated text with ellipsis based on measured width using `FontEngine`.
   - Dynamic height integration: responds smoothly with scrolling and page layout.
   - Tools tab strip badge: shows unread notification count capped at `"9+"` (held in memory only), cleared when viewing Tools page or on Clear All.

2. **D-Bus Eavesdropping & Supervisor (`src/services.rs`)**:
   - Capture Method: Selected `busctl --user monitor --json=short --match="type='method_call',interface='org.freedesktop.Notifications',member='Notify'"` as primary with fallback to `dbus-monitor`. `busctl` outputs single-line structured JSON parsed with `serde_json`, eliminating string-splitting and text scraping vulnerabilities.
   - Child Process Lifecycle: Spawned with `prctl(PR_SET_PDEATHSIG, SIGTERM)` via `pre_exec` to guarantee immediate kernel termination if `curved-sidebar` exits or crashes. Tested with `kill -9` with zero orphan children. Reader thread terminates upon EOF/kill. Restart backoff resets after 60s of stable running. If binary is not found (`ENOENT`), the feature disables permanently and the card hides cleanly.
   - Plasma Coexistence: Captures method calls delivered to the session bus without owning `org.freedesktop.Notifications` (which is owned by `plasmashell`). Popups on Plasma desktop continue appearing normally.
   - Privacy Disclosure: History file (`~/.local/share/curved-sidebar/notifications.json`) can contain sensitive personal content (e.g. message bodies, private communications). Permissions are strictly restricted to mode `0600` on the file and `0700` on the parent directory. Setting `notif.persist: false` in `~/.config/curved-sidebar/config.json` keeps history strictly in-memory without disk writes. Summary and body text are never logged.
   - Updates & Deduplication: Updates entries in-place when `replaces_id != 0` for the same application within 10 minutes. Drops duplicates with identical `app + summary + body` within 5 seconds. Skips items with empty summary and empty body.
   - Own Notifications: Filters out any notification sent with app name `"curved-sidebar"`. Note for Prompt 11: any sidebar-generated `notify-send` invocation must pass `-a curved-sidebar`.
   - Burst Rate Limiting: Drops excess incoming items if rate exceeds 50/sec. Coalesces redraws to a maximum of 1 per 100ms when drawer is visible.

## Metrics & Health
- **Cargo Build (Release):** Clean (exit code 0)
- **Cargo Clippy:** Clean (0 warnings with `-D warnings`)
- **Unit & Integration Tests:** 63/63 passing (including adversarial parser tests, dupe/update rules, sanitizer boundary checks, mode 0600 permissions, max age expiration, notification card hit testing, two-step clear all, Tools tab badge, and Controls golden render verification)
- **Golden Comparison:** 0 pixels difference against Controls snapshot (`tests/golden/controls.png`)
- **Idle CPU (Main Process):** 0.0% - 0.4% CPU
- **Idle CPU (Monitor Child `busctl`):** 0.0% CPU
- **Memory (RSS):**
  - `curved-sidebar`: 22.9 MB
  - `busctl`: 5.4 MB
  - Total cgroup memory: 19.0 MB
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
