use std::collections::HashMap;
use std::fs;
use std::path::Path;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Scores {
    pub best: HashMap<String, u32>,
}

impl Scores {
    pub fn new() -> Self {
        Self {
            best: HashMap::new(),
        }
    }

    /// Submits a score for the given game.
    /// Returns `true` if this is a new best score.
    pub fn submit(&mut self, game: &str, value: u32, lower_is_better: bool) -> bool {
        match self.best.get_mut(game) {
            Some(curr) => {
                let is_new_best = if lower_is_better {
                    value < *curr
                } else {
                    value > *curr
                };
                if is_new_best {
                    *curr = value;
                    true
                } else {
                    false
                }
            }
            None => {
                self.best.insert(game.to_string(), value);
                true
            }
        }
    }

    pub fn get_best(&self, game: &str) -> Option<u32> {
        self.best.get(game).copied()
    }

    pub fn load_or_create(path: &Path) -> Self {
        if !path.exists() {
            return Self::new();
        }
        match fs::read_to_string(path) {
            Ok(content) => match serde_json::from_str::<Scores>(&content) {
                Ok(scores) => scores,
                Err(e) => {
                    eprintln!(
                        "[SCORES] Corrupt scores file at {}: {e}; replacing with empty",
                        path.display()
                    );
                    Self::new()
                }
            },
            Err(e) => {
                eprintln!(
                    "[SCORES] Failed to read scores file at {}: {e}; using empty",
                    path.display()
                );
                Self::new()
            }
        }
    }

    pub fn save_atomic(&self, path: &Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string_pretty(self)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;

        let tmp_path = path.with_extension(format!("tmp.{}", std::process::id()));
        fs::write(&tmp_path, json.as_bytes())?;
        fs::rename(&tmp_path, path)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_scores_higher_is_better() {
        let mut scores = Scores::new();
        assert_eq!(scores.get_best("2048"), None);

        // First submit is always new best
        assert!(scores.submit("2048", 100, false));
        assert_eq!(scores.get_best("2048"), Some(100));

        // Lower score does not overwrite
        assert!(!scores.submit("2048", 50, false));
        assert_eq!(scores.get_best("2048"), Some(100));

        // Equal score does not overwrite
        assert!(!scores.submit("2048", 100, false));
        assert_eq!(scores.get_best("2048"), Some(100));

        // Higher score overwrites
        assert!(scores.submit("2048", 250, false));
        assert_eq!(scores.get_best("2048"), Some(250));
    }

    #[test]
    fn test_scores_lower_is_better() {
        let mut scores = Scores::new();
        assert_eq!(scores.get_best("minesweeper"), None);

        // First submit is always new best
        assert!(scores.submit("minesweeper", 60, true));
        assert_eq!(scores.get_best("minesweeper"), Some(60));

        // Higher value (slower time) does not overwrite
        assert!(!scores.submit("minesweeper", 75, true));
        assert_eq!(scores.get_best("minesweeper"), Some(60));

        // Lower value (faster time) overwrites
        assert!(scores.submit("minesweeper", 42, true));
        assert_eq!(scores.get_best("minesweeper"), Some(42));
    }

    #[test]
    fn test_scores_atomic_save_and_corrupt_resilience() {
        let dir = std::env::temp_dir().join(format!("curved_sidebar_scores_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("scores.json");

        // Save
        let mut scores = Scores::new();
        scores.submit("2048", 1024, false);
        scores.save_atomic(&path).expect("Save atomic failed");

        // Load
        let loaded = Scores::load_or_create(&path);
        assert_eq!(loaded.get_best("2048"), Some(1024));

        // Corrupt file
        fs::write(&path, "not a valid json {[[[").unwrap();
        let corrupt_loaded = Scores::load_or_create(&path);
        assert_eq!(corrupt_loaded.get_best("2048"), None);

        let _ = fs::remove_dir_all(&dir);
    }
}
