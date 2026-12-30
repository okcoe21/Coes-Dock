use std::path::{Path, PathBuf};
use std::process::Command;
use tiny_skia::Color;

#[allow(dead_code)]
#[derive(Clone, Debug)]
pub struct NeobrutalistPalette {
    pub tab_bg: Color,
    pub tab_border: Color,
    pub tab_shadow: Color,
    pub card_border: Color,
    pub card_shadow: Color,
    pub accent_primary: Color,
    pub accent_secondary: Color,
    pub item_colors: Vec<Color>,
}

impl Default for NeobrutalistPalette {
    fn default() -> Self {
        Self {
            // Material You Frost Platinum Default
            tab_bg: Color::from_rgba8(18, 20, 26, 246),
            tab_border: Color::from_rgba8(218, 226, 238, 255), // Matches accent_primary
            tab_shadow: Color::from_rgba8(0, 0, 0, 100),
            card_border: Color::from_rgba8(255, 255, 255, 25),
            card_shadow: Color::from_rgba8(0, 0, 0, 80),
            accent_primary: Color::from_rgba8(218, 226, 238, 255),
            accent_secondary: Color::from_rgba8(148, 156, 172, 255),
            item_colors: vec![
                Color::from_rgba8(218, 226, 238, 255),
                Color::from_rgba8(195, 205, 222, 255),
                Color::from_rgba8(175, 188, 208, 255),
                Color::from_rgba8(155, 170, 192, 255),
                Color::from_rgba8(140, 155, 178, 255),
                Color::from_rgba8(125, 140, 165, 255),
                Color::from_rgba8(110, 125, 150, 255),
                Color::from_rgba8(95, 110, 135, 255),
            ],
        }
    }
}

fn decode_uri(s: &str) -> String {
    s.replace("%20", " ")
        .replace("%28", "(")
        .replace("%29", ")")
        .replace("%26", "&")
        .replace("%2B", "+")
}

/// Resolve the active desktop wallpaper across KDE Plasma, Hyprland, Sway/Niri (swww), GNOME, and XFCE.
pub fn get_system_wallpaper() -> Option<PathBuf> {
    // 1. swww (common on Hyprland, Sway, Niri, River)
    if let Ok(out) = Command::new("swww").arg("query").output() {
        if out.status.success() {
            let stdout = String::from_utf8_lossy(&out.stdout);
            for line in stdout.lines() {
                if let Some((_, rest)) = line.split_once("image:") {
                    let p = PathBuf::from(rest.trim());
                    if p.is_file() {
                        return Some(p);
                    }
                }
            }
        }
    }

    // 2. hyprpaper (Hyprland)
    if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some() {
        if let Ok(out) = Command::new("hyprctl").args(["hyprpaper", "listactive"]).output() {
            if out.status.success() {
                let stdout = String::from_utf8_lossy(&out.stdout);
                for line in stdout.lines() {
                    if let Some((_, rest)) = line.split_once('=') {
                        let p = PathBuf::from(rest.trim());
                        if p.is_file() {
                            return Some(p);
                        }
                    }
                }
            }
        }
    }

    // 3. KDE Plasma
    if let Some(p) = get_kde_wallpaper() {
        return Some(p);
    }

    // 4. GNOME / Cinnamon / Budgie via gsettings
    for key in ["picture-uri-dark", "picture-uri"] {
        if let Ok(out) = Command::new("gsettings")
            .args(["get", "org.gnome.desktop.background", key])
            .output()
        {
            if out.status.success() {
                let s = String::from_utf8_lossy(&out.stdout);
                let trimmed = s.trim().trim_matches('\'');
                let raw = trimmed.strip_prefix("file://").unwrap_or(trimmed);
                let decoded = decode_uri(raw);
                let p = PathBuf::from(decoded);
                if p.is_file() {
                    return Some(p);
                }
            }
        }
    }

    // 5. XFCE via xfconf-query
    if let Ok(out) = Command::new("xfconf-query")
        .args(["-c", "xfce4-desktop", "-l"])
        .output()
    {
        if out.status.success() {
            let list = String::from_utf8_lossy(&out.stdout);
            for prop in list.lines().filter(|l| l.ends_with("/last-image")) {
                if let Ok(val) = Command::new("xfconf-query")
                    .args(["-c", "xfce4-desktop", "-p", prop.trim()])
                    .output()
                {
                    if val.status.success() {
                        let p = PathBuf::from(String::from_utf8_lossy(&val.stdout).trim());
                        if p.is_file() {
                            return Some(p);
                        }
                    }
                }
            }
        }
    }

    None
}

pub fn get_kde_wallpaper() -> Option<PathBuf> {
    // 1. Fast path: Parse plasma-org.kde.plasma.desktop-appletsrc directly (0 child processes)
    if let Ok(home) = std::env::var("HOME") {
        let cfg_path = PathBuf::from(home).join(".config/plasma-org.kde.plasma.desktop-appletsrc");
        if let Ok(content) = std::fs::read_to_string(&cfg_path) {
            let mut last_valid_path = None;
            for line in content.lines() {
                if let Some(uri_path) = line.trim().strip_prefix("Image=file://") {
                    let decoded = decode_uri(uri_path.trim());
                    let path = PathBuf::from(decoded);
                    if path.exists() {
                        last_valid_path = Some(path);
                    }
                }
            }
            if let Some(p) = last_valid_path {
                return Some(p);
            }
        }
    }

    // 2. Fallback: Query PlasmaShell via qdbus6
    let script = r#"var d = desktops(); for (var i = 0; i < d.length; i++) { d[i].currentConfigGroup = Array("Wallpaper", d[i].wallpaperPlugin, "General"); print(d[i].readConfig("Image") + "\n"); }"#;

    if let Ok(output) = Command::new("qdbus6")
        .args(["org.kde.plasmashell", "/PlasmaShell", "org.kde.PlasmaShell.evaluateScript", script])
        .output()
    {
        if output.status.success() {
            let out_str = String::from_utf8_lossy(&output.stdout);
            for line in out_str.lines() {
                let trimmed = line.trim();
                if let Some(uri_path) = trimmed.strip_prefix("file://") {
                    let decoded = decode_uri(uri_path.trim());
                    let path = PathBuf::from(decoded);
                    if path.exists() {
                        return Some(path);
                    }
                }
            }
        }
    }

    None
}

// Convert RGB to HSL
fn rgb_to_hsl(r: u8, g: u8, b: u8) -> (f32, f32, f32) {
    let rf = r as f32 / 255.0;
    let gf = g as f32 / 255.0;
    let bf = b as f32 / 255.0;

    let max = rf.max(gf).max(bf);
    let min = rf.min(gf).min(bf);
    let delta = max - min;

    let l = (max + min) / 2.0;

    if delta == 0.0 {
        return (0.0, 0.0, l);
    }

    let s = if l > 0.5 {
        delta / (2.0 - max - min)
    } else {
        delta / (max + min)
    };

    let mut h = if max == rf {
        (gf - bf) / delta + (if gf < bf { 6.0 } else { 0.0 })
    } else if max == gf {
        (bf - rf) / delta + 2.0
    } else {
        (rf - gf) / delta + 4.0
    };
    h *= 60.0;

    (h, s, l)
}

fn hsl_to_rgb_f32(h: f32, s: f32, l: f32) -> (f32, f32, f32) {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let hp = (h.rem_euclid(360.0)) / 60.0;
    let x = c * (1.0 - (hp % 2.0 - 1.0).abs());
    let m = l - c / 2.0;

    let (rf, gf, bf) = match hp as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    (rf + m, gf + m, bf + m)
}

fn hsl_to_color_raw(h: f32, s: f32, l: f32, alpha: u8) -> Color {
    let (rf, gf, bf) = hsl_to_rgb_f32(h, s, l);
    let r = (rf * 255.0).round().clamp(0.0, 255.0) as u8;
    let g = (gf * 255.0).round().clamp(0.0, 255.0) as u8;
    let b = (bf * 255.0).round().clamp(0.0, 255.0) as u8;
    Color::from_rgba8(r, g, b, alpha)
}

pub fn extract_wallpaper_palette(path: &Path) -> NeobrutalistPalette {
    let mut default = NeobrutalistPalette::default();

    let reader = match image::ImageReader::open(path) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("[THEME] Failed to open wallpaper {}: {e}", path.display());
            return default;
        }
    };

    let img = match reader.decode() {
        Ok(i) => i.to_rgb8(),
        Err(e) => {
            eprintln!("[THEME] Failed to decode wallpaper image: {e}");
            return default;
        }
    };

    let width = img.width();
    let height = img.height();

    // Fast sampling: ~160x160 sample grid (<4ms execution time)
    let step_x = (width / 160).max(1);
    let step_y = (height / 160).max(1);

    let mut total_r: u64 = 0;
    let mut total_g: u64 = 0;
    let mut total_b: u64 = 0;
    let mut sample_count: u64 = 0;

    let mut chromatic_samples: Vec<(f32, f32, f32)> = Vec::with_capacity(1200);

    for y in (0..height).step_by(step_y as usize) {
        for x in (0..width).step_by(step_x as usize) {
            let pixel = img.get_pixel(x, y);
            let (h, s, l) = rgb_to_hsl(pixel[0], pixel[1], pixel[2]);

            total_r += pixel[0] as u64;
            total_g += pixel[1] as u64;
            total_b += pixel[2] as u64;
            sample_count += 1;

            // Chromatic threshold: s >= 0.12 and not pure black/white
            if s >= 0.12 && l >= 0.15 && l <= 0.90 {
                chromatic_samples.push((h, s, l));
            }
        }
    }

    if sample_count == 0 {
        return default;
    }

    let avg_r = (total_r / sample_count) as f32;
    let avg_g = (total_g / sample_count) as f32;
    let avg_b = (total_b / sample_count) as f32;

    if chromatic_samples.len() < (sample_count as usize / 60).max(15) {
        // MONOCHROME / GRAYSCALE WALLPAPER (e.g. Apollo IE / Black & White photography)
        // Material You Monochrome Scheme: Frost Platinum and Deep Obsidian Glass
        println!("[THEME] Material You: Detected Monochrome/Moody Wallpaper. Applying Frost Platinum palette.");

        let accent = Color::from_rgba8(218, 226, 238, 255);
        default.accent_primary = accent;
        default.tab_border = accent;
        default.accent_secondary = Color::from_rgba8(148, 156, 172, 255);

        // Tone 10 Obsidian Glass background
        let bg_r = (16.0 * 0.80 + avg_r * 0.20).clamp(12.0, 36.0) as u8;
        let bg_g = (18.0 * 0.80 + avg_g * 0.20).clamp(14.0, 38.0) as u8;
        let bg_b = (24.0 * 0.80 + avg_b * 0.20).clamp(18.0, 44.0) as u8;
        default.tab_bg = Color::from_rgba8(bg_r, bg_g, bg_b, 246);

        default.item_colors = vec![
            Color::from_rgba8(235, 240, 248, 255),
            Color::from_rgba8(218, 226, 238, 255),
            Color::from_rgba8(200, 210, 225, 255),
            Color::from_rgba8(180, 190, 208, 255),
            Color::from_rgba8(160, 172, 192, 255),
            Color::from_rgba8(145, 156, 178, 255),
            Color::from_rgba8(130, 142, 165, 255),
            Color::from_rgba8(115, 128, 150, 255),
        ];

        return default;
    }

    // COLORFUL WALLPAPER: Material You Dominant Hue Clustering
    let mut hue_buckets: [Vec<(f32, f32, f32)>; 36] = std::array::from_fn(|_| Vec::new());
    for (h, s, l) in chromatic_samples {
        let b = ((h / 10.0) as usize).min(35);
        hue_buckets[b].push((h, s, l));
    }

    // Score buckets: count * sqrt(avg_saturation)
    let mut scored_buckets: Vec<(f32, usize)> = hue_buckets
        .iter()
        .enumerate()
        .filter(|(_, list)| !list.is_empty())
        .map(|(idx, list)| {
            let count = list.len() as f32;
            let avg_s = list.iter().map(|s| s.1).sum::<f32>() / count;
            let score = count * avg_s.sqrt();
            (score, idx)
        })
        .collect();

    scored_buckets.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));

    let top_bucket_idx = scored_buckets[0].1;
    let mut top_samples = hue_buckets[top_bucket_idx].clone();
    top_samples.sort_by(|a, b| (b.1 * b.2).partial_cmp(&(a.1 * a.2)).unwrap_or(std::cmp::Ordering::Equal));

    let seed_idx = top_samples.len() / 4;
    let (dom_h, dom_s, _) = top_samples[seed_idx];

    // Material You Dark Theme Tonal Mapping:
    // Tone 74-76 Primary Accent: Luminous, elegant, refined
    let m_s = dom_s.clamp(0.46, 0.74);
    let m_l = 0.74;
    let primary_accent = hsl_to_color_raw(dom_h, m_s, m_l, 255);

    println!(
        "[THEME] Material You: Extracted dominant hue {:.1}° (Sat: {:.2}). Accent: {:?}",
        dom_h, m_s, primary_accent
    );

    default.accent_primary = primary_accent;
    default.tab_border = primary_accent; // EXACT sync with border & handlebar

    // Tone 65 Secondary Accent (harmonious analogous shift)
    let sec_h = (dom_h + 28.0) % 360.0;
    default.accent_secondary = hsl_to_color_raw(sec_h, m_s * 0.85, 0.65, 255);

    // Tone 10 Tinted Translucent Glass (Infused with wallpaper hue)
    let (bg_rf, bg_gf, bg_bf) = hsl_to_rgb_f32(dom_h, m_s * 0.35, 0.09);
    let tab_r = (16.0 * 0.50 + bg_rf * 255.0 * 0.50) as u8;
    let tab_g = (18.0 * 0.50 + bg_gf * 255.0 * 0.50) as u8;
    let tab_b = (24.0 * 0.50 + bg_bf * 255.0 * 0.50) as u8;
    default.tab_bg = Color::from_rgba8(tab_r, tab_g, tab_b, 246);

    // Material You Harmonious Item Tonal Family
    let mut item_colors = Vec::new();
    for i in 0..8 {
        let item_h = (dom_h + (i as f32) * 25.0 - 50.0).rem_euclid(360.0);
        let item_l = (0.72 - (i as f32) * 0.02).clamp(0.58, 0.76);
        let item_s = (m_s * 0.90).clamp(0.40, 0.75);
        item_colors.push(hsl_to_color_raw(item_h, item_s, item_l, 255));
    }
    default.item_colors = item_colors;

    default
}

fn parse_hex_color(hex: &str, alpha: u8) -> Option<Color> {
    let s = hex.trim().strip_prefix('#')?;
    if s.len() != 6 {
        return None;
    }
    let r = u8::from_str_radix(&s[0..2], 16).ok()?;
    let g = u8::from_str_radix(&s[2..4], 16).ok()?;
    let b = u8::from_str_radix(&s[4..6], 16).ok()?;
    Some(Color::from_rgba8(r, g, b, alpha))
}

pub fn sys_theme_json_path() -> Option<PathBuf> {
    let home = std::env::var("HOME").ok()?;
    let p = PathBuf::from(home).join(".config/sys_theme_0.json");
    if p.exists() { Some(p) } else { None }
}

/// Load live Material You palette generated by `sys-theme-engine` (`~/.config/sys_theme_0.json`).
pub fn load_sys_theme_palette() -> Option<NeobrutalistPalette> {
    let path = sys_theme_json_path()?;
    let raw = std::fs::read_to_string(&path).ok()?;
    let val: serde_json::Value = serde_json::from_str(&raw).ok()?;

    let accent_hex = val.get("accent")?.as_str()?;
    let accent = parse_hex_color(accent_hex, 255)?;
    let bg = val
        .get("bg")
        .and_then(|v| v.as_str())
        .and_then(|s| parse_hex_color(s, 246))
        .unwrap_or_else(|| Color::from_rgba8(18, 20, 26, 246));
    let subtext = val
        .get("subtext")
        .and_then(|v| v.as_str())
        .and_then(|s| parse_hex_color(s, 255))
        .unwrap_or(accent);
    let border = val
        .get("border")
        .and_then(|v| v.as_str())
        .and_then(|s| parse_hex_color(s, 255))
        .unwrap_or(accent);

    let (dom_h, dom_s, _) = rgb_to_hsl(
        (accent.red() * 255.0) as u8,
        (accent.green() * 255.0) as u8,
        (accent.blue() * 255.0) as u8,
    );
    let m_s = if dom_s < 0.15 {
        dom_s
    } else {
        dom_s.clamp(0.35, 0.78)
    };

    let mut item_colors = Vec::with_capacity(8);
    for i in 0..8 {
        let item_h = (dom_h + (i as f32) * 25.0 - 50.0).rem_euclid(360.0);
        let item_l = (0.74 - (i as f32) * 0.02).clamp(0.58, 0.78);
        let item_s = (m_s * 0.90).clamp(0.32, 0.75);
        item_colors.push(hsl_to_color_raw(item_h, item_s, item_l, 255));
    }

    let mut palette = NeobrutalistPalette::default();
    palette.tab_bg = bg;
    palette.tab_border = border;
    palette.accent_primary = accent;
    palette.accent_secondary = subtext;
    palette.item_colors = item_colors;
    Some(palette)
}
