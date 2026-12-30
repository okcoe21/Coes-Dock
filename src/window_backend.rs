use serde::Deserialize;
use std::path::PathBuf;
use std::process::Command;

/// Normalized window snapshot shared across all compositor backends.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct RawWindow {
    pub wid: String,
    pub class: String,
    pub active: bool,
    #[serde(default)]
    pub minimized: bool,
    #[serde(default)]
    pub title: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowBackend {
    KWin,
    Hyprland,
    Sway,
    Niri,
    None,
}

/// Check whether an executable exists on `$PATH`.
pub fn command_exists(name: &str) -> bool {
    let Some(path_var) = std::env::var_os("PATH") else {
        return false;
    };
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(name);
        if candidate.is_file() {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                if let Ok(meta) = candidate.metadata() {
                    if meta.permissions().mode() & 0o111 != 0 {
                        return true;
                    }
                }
            }
            #[cfg(not(unix))]
            {
                return true;
            }
        }
    }
    false
}

impl WindowBackend {
    /// Auto-detect the active Wayland compositor and matching CLI backend.
    pub fn detect() -> Self {
        if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some() && command_exists("hyprctl") {
            return Self::Hyprland;
        }
        if std::env::var_os("SWAYSOCK").is_some() && command_exists("swaymsg") {
            return Self::Sway;
        }
        if std::env::var_os("NIRI_SOCKET").is_some() && command_exists("niri") {
            return Self::Niri;
        }

        let desktop = std::env::var("XDG_CURRENT_DESKTOP")
            .unwrap_or_default()
            .to_lowercase();
        let is_kde =
            desktop.contains("kde") || std::env::var_os("KDE_FULL_SESSION").is_some();
        if is_kde && command_exists("kdotool") {
            return Self::KWin;
        }

        // Fallback probe in case session env vars are stripped (e.g. systemd user service)
        if command_exists("kdotool") && desktop.is_empty() {
            return Self::KWin;
        }
        Self::None
    }

    pub fn name(&self) -> &'static str {
        match self {
            Self::KWin => "kwin (kdotool)",
            Self::Hyprland => "hyprland (hyprctl)",
            Self::Sway => "sway (swaymsg)",
            Self::Niri => "niri (niri msg)",
            Self::None => "none",
        }
    }

    /// Query the compositor for all normal user windows.
    pub fn list_windows(&self, kwin_script: Option<&PathBuf>) -> Result<Vec<RawWindow>, String> {
        match self {
            Self::KWin => {
                let script = kwin_script
                    .and_then(|p| p.to_str())
                    .ok_or_else(|| "scripts/get_windows.js not found".to_string())?;
                let out = Command::new("kdotool")
                    .args(["kwinscript", "--file", script])
                    .output()
                    .map_err(|e| format!("kdotool spawn error: {e}"))?;
                if !out.status.success() {
                    return Err(format!(
                        "kdotool failed: status={:?}, stderr={}",
                        out.status,
                        String::from_utf8_lossy(&out.stderr)
                    ));
                }
                serde_json::from_slice::<Vec<RawWindow>>(&out.stdout)
                    .map_err(|e| format!("kdotool JSON parse error: {e}"))
            }
            Self::Hyprland => {
                let out = Command::new("hyprctl")
                    .args(["clients", "-j"])
                    .output()
                    .map_err(|e| format!("hyprctl spawn error: {e}"))?;
                if !out.status.success() {
                    return Err(format!("hyprctl failed: status={:?}", out.status));
                }
                let active_addr = Command::new("hyprctl")
                    .args(["activewindow", "-j"])
                    .output()
                    .ok()
                    .filter(|o| o.status.success())
                    .and_then(|o| serde_json::from_slice::<serde_json::Value>(&o.stdout).ok())
                    .and_then(|v| v.get("address").and_then(|a| a.as_str()).map(String::from));
                parse_hyprland_clients(&out.stdout, active_addr.as_deref())
            }
            Self::Sway => {
                let out = Command::new("swaymsg")
                    .args(["-t", "get_tree"])
                    .output()
                    .map_err(|e| format!("swaymsg spawn error: {e}"))?;
                if !out.status.success() {
                    return Err(format!("swaymsg failed: status={:?}", out.status));
                }
                parse_sway_tree(&out.stdout)
            }
            Self::Niri => {
                let out = Command::new("niri")
                    .args(["msg", "-j", "windows"])
                    .output()
                    .map_err(|e| format!("niri msg spawn error: {e}"))?;
                if !out.status.success() {
                    return Err(format!("niri msg failed: status={:?}", out.status));
                }
                parse_niri_windows(&out.stdout)
            }
            Self::None => Ok(Vec::new()),
        }
    }

    pub fn activate_command(&self, wid: &str) -> Option<Command> {
        match self {
            Self::KWin => {
                let mut cmd = Command::new("kdotool");
                cmd.args(["windowactivate", wid]);
                Some(cmd)
            }
            Self::Hyprland => {
                let mut cmd = Command::new("hyprctl");
                cmd.args(["dispatch", "focuswindow", &format!("address:{wid}")]);
                Some(cmd)
            }
            Self::Sway => {
                let mut cmd = Command::new("swaymsg");
                cmd.arg(format!("[con_id={wid}] focus"));
                Some(cmd)
            }
            Self::Niri => {
                let mut cmd = Command::new("niri");
                cmd.args(["msg", "action", "focus-window", "--id", wid]);
                Some(cmd)
            }
            Self::None => None,
        }
    }

    pub fn minimize_command(&self, wid: &str) -> Option<Command> {
        match self {
            Self::KWin => {
                let mut cmd = Command::new("kdotool");
                cmd.args(["windowminimize", wid]);
                Some(cmd)
            }
            // Hyprland, Sway, and Niri do not have a universal taskbar minimize action.
            _ => None,
        }
    }

    pub fn close_command(&self, wid: &str) -> Option<Command> {
        match self {
            Self::KWin => {
                let mut cmd = Command::new("kdotool");
                cmd.args(["windowclose", wid]);
                Some(cmd)
            }
            Self::Hyprland => {
                let mut cmd = Command::new("hyprctl");
                cmd.args(["dispatch", "closewindow", &format!("address:{wid}")]);
                Some(cmd)
            }
            Self::Sway => {
                let mut cmd = Command::new("swaymsg");
                cmd.arg(format!("[con_id={wid}] kill"));
                Some(cmd)
            }
            Self::Niri => {
                let mut cmd = Command::new("niri");
                cmd.args(["msg", "action", "close-window", "--id", wid]);
                Some(cmd)
            }
            Self::None => None,
        }
    }
}

pub fn parse_hyprland_clients(data: &[u8], active_addr: Option<&str>) -> Result<Vec<RawWindow>, String> {
    let val: serde_json::Value =
        serde_json::from_slice(data).map_err(|e| format!("hyprctl JSON parse error: {e}"))?;
    let Some(arr) = val.as_array() else {
        return Ok(Vec::new());
    };
    let mut wins = Vec::new();
    for item in arr {
        let Some(addr) = item.get("address").and_then(|v| v.as_str()) else {
            continue;
        };
        let class = item
            .get("class")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .or_else(|| item.get("initialClass").and_then(|v| v.as_str()))
            .unwrap_or("")
            .to_string();
        if class.is_empty() || class == "curved-sidebar" {
            continue;
        }
        let mapped = item.get("mapped").and_then(|v| v.as_bool()).unwrap_or(true);
        if !mapped {
            continue;
        }
        let title = item
            .get("title")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let hidden = item.get("hidden").and_then(|v| v.as_bool()).unwrap_or(false);
        let active = active_addr.map_or(false, |a| a == addr);
        wins.push(RawWindow {
            wid: addr.to_string(),
            class,
            title,
            active,
            minimized: hidden,
        });
    }
    Ok(wins)
}

pub fn parse_sway_tree(data: &[u8]) -> Result<Vec<RawWindow>, String> {
    let val: serde_json::Value =
        serde_json::from_slice(data).map_err(|e| format!("swaymsg JSON parse error: {e}"))?;
    let mut wins = Vec::new();
    collect_sway_nodes(&val, &mut wins);
    Ok(wins)
}

fn collect_sway_nodes(node: &serde_json::Value, out: &mut Vec<RawWindow>) {
    let node_type = node.get("type").and_then(|v| v.as_str()).unwrap_or("");
    let app_id = node
        .get("app_id")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .or_else(|| {
            node.get("window_properties")
                .and_then(|p| p.get("class"))
                .and_then(|v| v.as_str())
        });

    if (node_type == "con" || node_type == "floating_con") && app_id.is_some() {
        let class = app_id.unwrap_or("").to_string();
        if !class.is_empty() && class != "curved-sidebar" {
            let wid = node
                .get("id")
                .and_then(|v| v.as_i64())
                .map(|id| id.to_string())
                .unwrap_or_default();
            let title = node
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let active = node.get("focused").and_then(|v| v.as_bool()).unwrap_or(false);
            if !wid.is_empty() {
                out.push(RawWindow {
                    wid,
                    class,
                    title,
                    active,
                    minimized: false,
                });
            }
        }
    }

    for key in ["nodes", "floating_nodes"] {
        if let Some(children) = node.get(key).and_then(|v| v.as_array()) {
            for child in children {
                collect_sway_nodes(child, out);
            }
        }
    }
}

pub fn parse_niri_windows(data: &[u8]) -> Result<Vec<RawWindow>, String> {
    let val: serde_json::Value =
        serde_json::from_slice(data).map_err(|e| format!("niri JSON parse error: {e}"))?;
    let Some(arr) = val.as_array() else {
        return Ok(Vec::new());
    };
    let mut wins = Vec::new();
    for item in arr {
        let Some(id) = item.get("id").and_then(|v| v.as_u64()) else {
            continue;
        };
        let class = item
            .get("app_id")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        if class.is_empty() || class == "curved-sidebar" {
            continue;
        }
        let title = item
            .get("title")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let active = item.get("is_focused").and_then(|v| v.as_bool()).unwrap_or(false);
        wins.push(RawWindow {
            wid: id.to_string(),
            class,
            title,
            active,
            minimized: false,
        });
    }
    Ok(wins)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_hyprland_clients() {
        let json = br#"[
            {"address":"0xabc","class":"firefox","title":"Docs","mapped":true,"hidden":false,"at":[10,20],"size":[800,600]},
            {"address":"0xdef","class":"curved-sidebar","title":"","mapped":true,"hidden":false,"at":[0,0],"size":[340,1080]},
            {"address":"0x123","class":"kitty","title":"zsh","mapped":false,"hidden":false,"at":[0,0],"size":[400,300]}
        ]"#;
        let wins = parse_hyprland_clients(json, Some("0xabc")).unwrap();
        assert_eq!(wins.len(), 1);
        assert_eq!(wins[0].wid, "0xabc");
        assert_eq!(wins[0].class, "firefox");
        assert!(wins[0].active);
        assert!(!wins[0].minimized);
    }

    #[test]
    fn test_parse_sway_tree() {
        let json = br#"{
            "type": "root",
            "nodes": [{
                "type": "output",
                "nodes": [{
                    "type": "workspace",
                    "nodes": [
                        {"type":"con","id":42,"app_id":"org.gnome.Nautilus","name":"Files","focused":true,"rect":{"x":0,"y":0,"width":960,"height":1080}},
                        {"type":"con","id":43,"app_id":"curved-sidebar","name":"","focused":false,"rect":{"x":0,"y":0,"width":340,"height":1080}}
                    ],
                    "floating_nodes": [
                        {"type":"floating_con","id":99,"window_properties":{"class":"Alacritty"},"name":"term","focused":false,"rect":{"x":100,"y":100,"width":600,"height":400}}
                    ]
                }]
            }]
        }"#;
        let wins = parse_sway_tree(json).unwrap();
        assert_eq!(wins.len(), 2);
        assert_eq!(wins[0].wid, "42");
        assert_eq!(wins[0].class, "org.gnome.Nautilus");
        assert!(wins[0].active);
        assert_eq!(wins[1].wid, "99");
        assert_eq!(wins[1].class, "Alacritty");
    }

    #[test]
    fn test_parse_niri_windows() {
        let json = br#"[
            {"id":7,"app_id":"firefox","title":"Tab","is_focused":true},
            {"id":8,"app_id":"curved-sidebar","title":"","is_focused":false}
        ]"#;
        let wins = parse_niri_windows(json).unwrap();
        assert_eq!(wins.len(), 1);
        assert_eq!(wins[0].wid, "7");
        assert_eq!(wins[0].class, "firefox");
        assert!(wins[0].active);
    }
}
