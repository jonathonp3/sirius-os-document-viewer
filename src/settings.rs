use std::collections::HashMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub page_positions: HashMap<String, usize>,
    pub remember_position: bool,
    pub search_wrap: bool,
    pub recent_documents: Vec<String>,
    pub open_directory: Option<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            page_positions: HashMap::new(),
            remember_position: true,
            search_wrap: true,
            recent_documents: Vec::new(),
            open_directory: None,
        }
    }
}

impl Settings {
    pub fn load() -> Self {
        let Some(path) = config_path() else {
            return Self::default();
        };
        std::fs::read_to_string(path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) {
        let Some(path) = config_path() else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(text) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(path, text + "\n");
        }
    }
}

fn config_path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")))?;
    Some(base.join("columba").join("settings.json"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn older_settings_files_keep_reading_defaults() {
        let settings: Settings = serde_json::from_str("{}").unwrap();
        assert!(settings.remember_position);
        assert!(settings.search_wrap);
        assert!(settings.open_directory.is_none());
    }
}
