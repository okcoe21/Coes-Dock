use std::path::PathBuf;

pub fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .filter(|h| !h.is_empty())
        .map(PathBuf::from)
}

pub fn config_dir() -> PathBuf {
    if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME").filter(|p| !p.is_empty()) {
        PathBuf::from(xdg).join("coes-dock")
    } else if let Some(home) = home_dir() {
        home.join(".config/coes-dock")
    } else {
        PathBuf::from("/tmp/coes-dock/config")
    }
}

pub fn config_path() -> PathBuf {
    config_dir().join("config.json")
}

/// User-overridable icon directory (`$XDG_CONFIG_HOME/coes-dock/icons`).
/// Dropping `<name>.svg` or `<name>.png` here overrides any dock/app icon.
pub fn icons_dir() -> PathBuf {
    config_dir().join("icons")
}

/// Resolve a font file across common distro paths, falling back to `fc-match`.
pub fn resolve_font_bytes(candidates: &[&str], fc_patterns: &[&str]) -> Option<Vec<u8>> {
    for path in candidates {
        if let Ok(bytes) = std::fs::read(path) {
            return Some(bytes);
        }
    }
    for pattern in fc_patterns {
        if let Ok(out) = std::process::Command::new("fc-match")
            .args(["-f", "%{file}", pattern])
            .output()
        {
            if out.status.success() {
                let file_path = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if !file_path.is_empty() {
                    if let Ok(bytes) = std::fs::read(&file_path) {
                        return Some(bytes);
                    }
                }
            }
        }
    }
    None
}

#[allow(dead_code)]
pub fn menu_apps_path() -> PathBuf {
    config_dir().join("menu_apps.json")
}

pub fn data_dir() -> PathBuf {
    if let Some(xdg) = std::env::var_os("XDG_DATA_HOME").filter(|p| !p.is_empty()) {
        PathBuf::from(xdg).join("coes-dock")
    } else if let Some(home) = home_dir() {
        home.join(".local/share/coes-dock")
    } else {
        PathBuf::from("/tmp/coes-dock/data")
    }
}

pub fn state_path() -> PathBuf {
    data_dir().join("state.json")
}

pub fn weather_cache_path() -> PathBuf {
    data_dir().join("weather.json")
}

pub fn notifications_path() -> PathBuf {
    data_dir().join("notifications.json")
}

pub fn scores_path() -> PathBuf {
    data_dir().join("scores.json")
}

pub fn tasks_path() -> PathBuf {
    data_dir().join("tasks.json")
}

/// Resolve a bundled helper script (e.g. `get_windows.js`) without hardcoded user paths.
pub fn resolve_script_path(name: &str) -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("scripts").join(name));
            // FHS layout: <prefix>/bin/coes-dock -> <prefix>/share/coes-dock/scripts/<name>
            if let Some(prefix) = dir.parent() {
                candidates.push(prefix.join("share/coes-dock/scripts").join(name));
            }
        }
    }
    candidates.push(data_dir().join("scripts").join(name));
    candidates.push(PathBuf::from("/usr/share/coes-dock/scripts").join(name));
    if let Ok(cwd) = std::env::current_dir() {
        candidates.push(cwd.join("scripts").join(name));
    }
    #[cfg(debug_assertions)]
    {
        candidates.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("scripts").join(name));
    }
    candidates.into_iter().find(|p| p.is_file())
}

pub fn ensure_config_dir() -> std::io::Result<PathBuf> {
    let dir = config_dir();
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

pub fn ensure_data_dir() -> std::io::Result<PathBuf> {
    let dir = data_dir();
    std::fs::create_dir_all(&dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let perms = std::fs::Permissions::from_mode(0o700);
        let _ = std::fs::set_permissions(&dir, perms);
    }
    Ok(dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_paths_resolution() {
        let cfg = config_path();
        assert!(cfg.ends_with(".config/coes-dock/config.json") || cfg.ends_with("coes-dock/config.json"));
        let st = state_path();
        assert!(st.ends_with(".local/share/coes-dock/state.json") || st.ends_with("coes-dock/state.json"));
        let w = weather_cache_path();
        assert!(w.ends_with(".local/share/coes-dock/weather.json") || w.ends_with("coes-dock/weather.json"));
        let n = notifications_path();
        assert!(n.ends_with(".local/share/coes-dock/notifications.json") || n.ends_with("coes-dock/notifications.json"));
    }
}
