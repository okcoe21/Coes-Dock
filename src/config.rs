use serde::{Deserialize, Serialize};
use std::fs;

use crate::paths::{config_path, ensure_config_dir, state_path};
use crate::widgets::card::Page;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiConfig {
    pub close_after_action: bool,
    /// Icon rendering style: "dynamic" (wallpaper-tinted real icons), "system" (full-color), or "vector" (minimal glyphs for pinned apps).
    pub icon_style: String,
}

impl Default for UiConfig {
    fn default() -> Self {
        Self {
            close_after_action: false,
            icon_style: "dynamic".to_string(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct QuickActionConfig {
    pub icon: String,
    pub label: String,
    pub command: Vec<String>,
}

impl Default for QuickActionConfig {
    fn default() -> Self {
        Self {
            icon: "search".to_string(),
            label: "SEARCH".to_string(),
            command: vec!["krunner".to_string()],
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct QuickConfig {
    pub actions: Vec<QuickActionConfig>,
}

impl Default for QuickConfig {
    fn default() -> Self {
        let pick = |candidates: &[(&str, &str, &[&str])]| -> Option<QuickActionConfig> {
            for (icon, label, cmd) in candidates {
                if let Some(bin) = cmd.first() {
                    if crate::window_backend::command_exists(bin) {
                        return Some(QuickActionConfig {
                            icon: (*icon).to_string(),
                            label: (*label).to_string(),
                            command: cmd.iter().map(|s| (*s).to_string()).collect(),
                        });
                    }
                }
            }
            None
        };

        let mut actions = Vec::new();
        if let Some(a) = pick(&[
            ("screenshot", "SCREENSHOT", &["spectacle", "-r"]),
            ("screenshot", "SCREENSHOT", &["grim"]),
            ("screenshot", "SCREENSHOT", &["flameshot", "gui"]),
            ("screenshot", "SCREENSHOT", &["gnome-screenshot", "-a"]),
        ]) {
            actions.push(a);
        }
        if let Some(a) = pick(&[
            ("search", "LAUNCHER", &["krunner"]),
            ("search", "LAUNCHER", &["fuzzel"]),
            ("search", "LAUNCHER", &["wofi", "--show", "drun"]),
            ("search", "LAUNCHER", &["rofi", "-show", "drun"]),
            ("search", "LAUNCHER", &["tofi-drun"]),
        ]) {
            actions.push(a);
        }
        if let Some(a) = pick(&[
            ("terminal", "TERMINAL", &["konsole"]),
            ("terminal", "TERMINAL", &["kitty"]),
            ("terminal", "TERMINAL", &["alacritty"]),
            ("terminal", "TERMINAL", &["foot"]),
            ("terminal", "TERMINAL", &["wezterm"]),
            ("terminal", "TERMINAL", &["ghostty"]),
            ("terminal", "TERMINAL", &["gnome-terminal"]),
            ("terminal", "TERMINAL", &["xfce4-terminal"]),
        ]) {
            actions.push(a);
        }
        if let Some(a) = pick(&[
            ("lock", "LOCK", &["loginctl", "lock-session"]),
            ("lock", "LOCK", &["hyprlock"]),
            ("lock", "LOCK", &["swaylock"]),
        ]) {
            actions.push(a);
        }
        Self { actions }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CardsConfig {
    pub hidden: Vec<String>,
    pub toggles: Vec<String>,
}

impl Default for CardsConfig {
    fn default() -> Self {
        Self {
            hidden: Vec::new(),
            toggles: vec![
                "wifi".to_string(),
                "bluetooth".to_string(),
                "nightlight".to_string(),
                "airplane".to_string(),
            ],
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LevelThresholds {
    pub elevated: f32,
    pub high: f32,
}

impl Default for LevelThresholds {
    fn default() -> Self {
        Self {
            elevated: 60.0,
            high: 85.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ThresholdsConfig {
    pub cpu: LevelThresholds,
    pub ram: LevelThresholds,
    pub battery: LevelThresholds,
    pub temp: LevelThresholds,
}

impl Default for ThresholdsConfig {
    fn default() -> Self {
        Self {
            cpu: LevelThresholds {
                elevated: 60.0,
                high: 85.0,
            },
            ram: LevelThresholds {
                elevated: 60.0,
                high: 85.0,
            },
            battery: LevelThresholds {
                elevated: 30.0,
                high: 15.0,
            },
            temp: LevelThresholds {
                elevated: 75.0,
                high: 85.0,
            },
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct StatsConfig {
    pub interval_ms: u64,
}

impl Default for StatsConfig {
    fn default() -> Self {
        Self { interval_ms: 1000 }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NotifConfig {
    pub max_history: usize,
    pub persist: bool,
    pub max_age_days: u32,
}

impl Default for NotifConfig {
    fn default() -> Self {
        Self {
            max_history: 50,
            persist: true,
            max_age_days: 7,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WeatherConfig {
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    pub units: String,
    pub location: Option<String>,
}

impl Default for WeatherConfig {
    fn default() -> Self {
        Self {
            latitude: None,
            longitude: None,
            units: "metric".to_string(),
            location: None,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CalendarConfig {
    pub ics_path: Option<String>,
    pub source: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GamesConfig {
    pub frame_cap: u32,
    pub snake_wrap: bool,
}

impl Default for GamesConfig {
    fn default() -> Self {
        Self {
            frame_cap: 30,
            snake_wrap: false,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PinnedAppConfig {
    pub id: String,
    pub name: String,
    pub icon: String,
    pub command: Vec<String>,
    pub classes: Vec<String>,
}

impl Default for PinnedAppConfig {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            icon: String::new(),
            command: Vec::new(),
            classes: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub ui: UiConfig,
    pub quick: QuickConfig,
    pub cards: CardsConfig,
    pub thresholds: ThresholdsConfig,
    pub stats: StatsConfig,
    pub notif: NotifConfig,
    pub weather: WeatherConfig,
    pub calendar: CalendarConfig,
    pub games: GamesConfig,
    pub pinned_apps: Option<Vec<PinnedAppConfig>>,
}

impl Config {
    pub fn from_json_str(json_str: &str) -> Self {
        let value: serde_json::Value = match serde_json::from_str(json_str) {
            Ok(v) => v,
            Err(e) => {
                eprintln!("[CONFIG] Invalid JSON syntax: {e}; falling back to default config");
                let mut def = Config::default();
                def.validate_and_clamp();
                return def;
            }
        };

        let ui: UiConfig = value
            .get("ui")
            .and_then(|v| {
                serde_json::from_value(v.clone())
                    .map_err(|e| eprintln!("[CONFIG] Type error in 'ui' section: {e}; using defaults"))
                    .ok()
            })
            .unwrap_or_default();

        let quick: QuickConfig = value
            .get("quick")
            .and_then(|v| {
                serde_json::from_value(v.clone())
                    .map_err(|e| eprintln!("[CONFIG] Type error in 'quick' section: {e}; using defaults"))
                    .ok()
            })
            .unwrap_or_default();

        let cards: CardsConfig = value
            .get("cards")
            .and_then(|v| {
                serde_json::from_value(v.clone())
                    .map_err(|e| eprintln!("[CONFIG] Type error in 'cards' section: {e}; using defaults"))
                    .ok()
            })
            .unwrap_or_default();

        let thresholds: ThresholdsConfig = value
            .get("thresholds")
            .and_then(|v| {
                serde_json::from_value(v.clone())
                    .map_err(|e| {
                        eprintln!("[CONFIG] Type error in 'thresholds' section: {e}; using defaults")
                    })
                    .ok()
            })
            .unwrap_or_default();

        let stats: StatsConfig = value
            .get("stats")
            .and_then(|v| {
                serde_json::from_value(v.clone())
                    .map_err(|e| eprintln!("[CONFIG] Type error in 'stats' section: {e}; using defaults"))
                    .ok()
            })
            .unwrap_or_default();

        let notif: NotifConfig = value
            .get("notif")
            .and_then(|v| {
                serde_json::from_value(v.clone())
                    .map_err(|e| eprintln!("[CONFIG] Type error in 'notif' section: {e}; using defaults"))
                    .ok()
            })
            .unwrap_or_default();

        let weather: WeatherConfig = value
            .get("weather")
            .and_then(|v| {
                serde_json::from_value(v.clone())
                    .map_err(|e| eprintln!("[CONFIG] Type error in 'weather' section: {e}; using defaults"))
                    .ok()
            })
            .unwrap_or_default();

        let calendar: CalendarConfig = value
            .get("calendar")
            .and_then(|v| {
                serde_json::from_value(v.clone())
                    .map_err(|e| eprintln!("[CONFIG] Type error in 'calendar' section: {e}; using defaults"))
                    .ok()
            })
            .unwrap_or_default();

        let games: GamesConfig = value
            .get("games")
            .and_then(|v| {
                serde_json::from_value(v.clone())
                    .map_err(|e| eprintln!("[CONFIG] Type error in 'games' section: {e}; using defaults"))
                    .ok()
            })
            .unwrap_or_default();

        let pinned_apps: Option<Vec<PinnedAppConfig>> = value
            .get("pinned_apps")
            .filter(|v| !v.is_null())
            .and_then(|v| {
                serde_json::from_value(v.clone())
                    .map_err(|e| {
                        eprintln!("[CONFIG] Type error in 'pinned_apps' section: {e}; using auto-detected defaults")
                    })
                    .ok()
            });

        let mut config = Config {
            ui,
            quick,
            cards,
            thresholds,
            stats,
            notif,
            weather,
            calendar,
            games,
            pinned_apps,
        };
        config.validate_and_clamp();
        config
    }

    pub fn validate_and_clamp(&mut self) {
        if self.games.frame_cap < 45 {
            self.games.frame_cap = 30;
        } else {
            self.games.frame_cap = 60;
        }

        self.stats.interval_ms = self.stats.interval_ms.clamp(250, 10000);
        self.notif.max_history = self.notif.max_history.clamp(0, 100);
        self.notif.max_age_days = self.notif.max_age_days.clamp(0, 90);

        if self.weather.units != "imperial" {
            self.weather.units = "metric".to_string();
        }
        if let Some(lat) = self.weather.latitude {
            self.weather.latitude = Some(lat.clamp(-90.0, 90.0));
        }
        if let Some(lon) = self.weather.longitude {
            self.weather.longitude = Some(lon.clamp(-180.0, 180.0));
        }

        self.thresholds.cpu.elevated = self.thresholds.cpu.elevated.clamp(0.0, 100.0);
        self.thresholds.cpu.high = self
            .thresholds
            .cpu
            .high
            .clamp(self.thresholds.cpu.elevated, 100.0);

        self.thresholds.ram.elevated = self.thresholds.ram.elevated.clamp(0.0, 100.0);
        self.thresholds.ram.high = self
            .thresholds
            .ram
            .high
            .clamp(self.thresholds.ram.elevated, 100.0);

        self.thresholds.battery.elevated = self.thresholds.battery.elevated.clamp(0.0, 100.0);
        self.thresholds.battery.high = self.thresholds.battery.high.clamp(0.0, 100.0);

        self.thresholds.temp.elevated = self.thresholds.temp.elevated.clamp(30.0, 100.0);
        self.thresholds.temp.high = self
            .thresholds
            .temp
            .high
            .clamp(self.thresholds.temp.elevated, 115.0);

        if self.cards.toggles.is_empty() {
            self.cards.toggles = vec![
                "wifi".to_string(),
                "bluetooth".to_string(),
                "nightlight".to_string(),
                "airplane".to_string(),
            ];
        }

        if self.quick.actions.is_empty() {
            self.quick = QuickConfig::default();
        } else if self.quick.actions.len() > 8 {
            self.quick.actions.truncate(8);
        }
    }

    pub fn load_or_create() -> Self {
        let p = config_path();
        if !p.exists() {
            let mut def = Config::default();
            def.validate_and_clamp();
            if ensure_config_dir().is_ok() {
                if let Ok(pretty) = serde_json::to_string_pretty(&def) {
                    let _ = fs::write(&p, pretty);
                    println!("[CONFIG] Created default configuration at {}", p.display());
                }
            }
            return def;
        }

        match fs::read_to_string(&p) {
            Ok(content) => Self::from_json_str(&content),
            Err(e) => {
                eprintln!(
                    "[CONFIG] Failed to read config file at {}: {e}; using defaults",
                    p.display()
                );
                let mut def = Config::default();
                def.validate_and_clamp();
                def
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppState {
    pub last_page: Page,
    pub cards_collapsed: Vec<String>,
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            last_page: Page::Controls,
            cards_collapsed: Vec::new(),
        }
    }
}

impl AppState {
    pub fn load() -> Self {
        #[cfg(test)]
        {
            Self::default()
        }
        #[cfg(not(test))]
        {
            let p = state_path();
            if p.exists() {
                if let Ok(content) = fs::read_to_string(&p) {
                    if let Ok(state) = serde_json::from_str(&content) {
                        return state;
                    }
                }
            }
            Self::default()
        }
    }

    pub fn save_atomic(&self) -> std::io::Result<()> {
        let _ = crate::paths::ensure_data_dir()?;
        let target = state_path();
        let tmp = target.with_extension(format!("tmp.{}", std::process::id()));
        let json = serde_json::to_string_pretty(self)?;
        fs::write(&tmp, json)?;
        fs::rename(&tmp, &target)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_config_defaults_and_clamping() {
        let mut cfg = Config::default();
        cfg.stats.interval_ms = 50; // below 250
        cfg.notif.max_history = 500; // above 100
        cfg.thresholds.cpu.elevated = 150.0;
        cfg.thresholds.cpu.high = 50.0;
        cfg.validate_and_clamp();

        assert_eq!(cfg.stats.interval_ms, 250);
        assert_eq!(cfg.notif.max_history, 100);
        assert_eq!(cfg.thresholds.cpu.elevated, 100.0);
        assert_eq!(cfg.thresholds.cpu.high, 100.0);
        assert!(!cfg.games.snake_wrap);
    }

    #[test]
    fn test_config_section_resilience() {
        // Bad thresholds section, but valid stats
        let bad_json = r#"{
            "stats": { "interval_ms": 2500 },
            "thresholds": "not an object",
            "ui": { "close_after_action": true }
        }"#;

        let cfg = Config::from_json_str(bad_json);
        assert_eq!(cfg.stats.interval_ms, 2500);
        assert!(cfg.ui.close_after_action);
        // Thresholds should fall back to default
        assert_eq!(cfg.thresholds.cpu.elevated, 60.0);
        assert_eq!(cfg.thresholds.cpu.high, 85.0);
    }

    #[test]
    fn test_state_serialization() {
        let mut st = AppState::default();
        st.last_page = Page::Stats;
        st.cards_collapsed.push("media".to_string());

        let json = serde_json::to_string(&st).unwrap();
        let restored: AppState = serde_json::from_str(&json).unwrap();
        assert_eq!(restored.last_page, Page::Stats);
        assert_eq!(restored.cards_collapsed, vec!["media".to_string()]);
    }
}
