use std::path::PathBuf;

pub fn config_dir() -> PathBuf {
    if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME") {
        PathBuf::from(xdg).join("curved-sidebar")
    } else if let Some(home) = std::env::var_os("HOME") {
        PathBuf::from(home).join(".config/curved-sidebar")
    } else {
        PathBuf::from("/tmp/curved-sidebar/config")
    }
}

pub fn config_path() -> PathBuf {
    config_dir().join("config.json")
}

pub fn data_dir() -> PathBuf {
    if let Some(xdg) = std::env::var_os("XDG_DATA_HOME") {
        PathBuf::from(xdg).join("curved-sidebar")
    } else if let Some(home) = std::env::var_os("HOME") {
        PathBuf::from(home).join(".local/share/curved-sidebar")
    } else {
        PathBuf::from("/tmp/curved-sidebar/data")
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
        assert!(cfg.ends_with(".config/curved-sidebar/config.json") || cfg.ends_with("curved-sidebar/config.json"));
        let st = state_path();
        assert!(st.ends_with(".local/share/curved-sidebar/state.json") || st.ends_with("curved-sidebar/state.json"));
        let w = weather_cache_path();
        assert!(w.ends_with(".local/share/curved-sidebar/weather.json") || w.ends_with("curved-sidebar/weather.json"));
        let n = notifications_path();
        assert!(n.ends_with(".local/share/curved-sidebar/notifications.json") || n.ends_with("curved-sidebar/notifications.json"));
    }
}
