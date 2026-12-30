# Coes-Dock

A native Rust Wayland auto-hiding curved dock and widgets drawer built directly on `smithay-client-toolkit`, `wlr-layer-shell`, `tiny-skia`, `resvg`, and `fontdue`.

No Electron, no GTK/GJS runtime overhead, and click-through input regions so transparent areas pass straight to your windows.

## Compositor Compatibility

| Compositor | Layer-Shell Dock | Window Tracking | Wallpaper Theme Detection |
|---|---|---|---|
| KDE Plasma 6 (KWin Wayland) | Yes | Yes (`kdotool`) | Yes (config + `qdbus6`) |
| Hyprland | Yes | Yes (`hyprctl`) | Yes (`swww` / `hyprpaper`) |
| Sway | Yes | Yes (`swaymsg`) | Yes (`swww`) |
| Niri | Yes | Yes (`niri msg`) | Yes (`swww`) |
| River / Labwc / COSMIC | Yes | Launcher mode | Yes (`swww` / fallback) |
| Stock GNOME Wayland | No (no `wlr-layer-shell`) | — | — |

## Features

- **Curved auto-hiding dock** along the left screen edge with spring physics and dynamic input region.
- **Widgets drawer** with pages for controls, stats, media (MPRIS), clipboard, notifications, tasks, pomodoro, weather, and more.
- **Dynamic wallpaper palette** with graceful default fallback.
- **Embedded arcade minigames** (Snake, 2048, Memory Match, Reaction Time, Runner, Flappy, Minesweeper, Tetris, Tic-Tac-Toe).
- **Drop-in replaceable icons and pinned apps** with zero recompilation.
- **Cross-distro fonts** via standard Arch/Debian/Ubuntu/Fedora/openSUSE paths plus `fc-match` fallback.

## Build & Install

### Dependencies
- Rust toolchain (edition 2024)
- `wayland`, `libxkbcommon`, `pkg-config`
- Optional runtime tools: `kdotool` (KDE), `playerctl` (MPRIS), `wpctl` (PipeWire audio), `wl-paste` (clipboard), `brightnessctl` (backlight), `fontconfig` (`fc-match`).

### Quick Install
```bash
git clone <repo-url>
cd coes-dock
chmod +x install.sh
./install.sh
```

To enable as a systemd user service:
```bash
systemctl --user enable --now coes-dock
```

Or run manually:
```bash
cargo build --release
./target/release/coes-dock
```

## Customization

### Replace Pinned Applications
Edit `~/.config/coes-dock/config.json` (see [config.example.json](config.example.json)):

```json
{
  "pinned_apps": [
    {
      "id": "browser",
      "name": "Browser",
      "icon": "firefox",
      "command": ["firefox"],
      "classes": ["firefox", "org.mozilla.firefox"]
    }
  ]
}
```

If `pinned_apps` is omitted or empty, installed browser/file-manager/terminal/settings apps are auto-detected.

### Replace Any Icon
Drop a `<name>.svg`, `<name>.png`, `<name>.jpg`, `<name>.jpeg`, or `<name>.ico` file into:

```text
~/.config/coes-dock/icons/
```

Files in this directory take priority over all system icon themes (`XDG_DATA_HOME`, Flatpak exports, `XDG_DATA_DIRS`, `hicolor`, `breeze`, `Adwaita`, `Papirus`).

You can also choose how dock icons are styled in `config.json`:

```json
{
  "ui": {
    "icon_style": "dynamic"
  }
}
```

- `"dynamic"` *(default)* — real app icons dynamically tinted to match your active wallpaper palette.
- `"system"` — real app icons in full original color.
- `"vector"` — legacy minimalist line-art glyphs for pinned apps.

## Data & Config Locations

- Config: `$XDG_CONFIG_HOME/coes-dock/config.json` (default `~/.config/coes-dock/config.json`)
- Icon overrides: `$XDG_CONFIG_HOME/coes-dock/icons/`
- Runtime data (state, weather cache, notifications, tasks, scores): `$XDG_DATA_HOME/coes-dock/`

## License

Licensed under the **PolyForm Noncommercial License 1.0.0**. See [LICENSE](LICENSE).
