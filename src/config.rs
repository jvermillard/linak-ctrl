use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Bluetooth address of the desk ("AA:BB:CC:DD:EE:FF"). Auto-detected when absent.
    pub address: Option<String>,
    /// Height in mm when the desk reports raw 0. Adjust after measuring with a tape.
    pub height_offset_mm: u32,
    /// Labels of the desk's three memory slots.
    pub preset_names: [String; 3],
    /// Distance moved per mouse-wheel notch over the tray icon, in mm. 0 disables it.
    pub scroll_step_mm: u32,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            address: None,
            height_offset_mm: 620,
            preset_names: ["Sit".into(), "Stand".into(), "Memory 3".into()],
            scroll_step_mm: 5,
        }
    }
}

pub fn path() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("linak-ctrl")
        .join("config.toml")
}

/// Loads the config, writing the defaults on first run so the user can edit them.
pub fn load() -> Config {
    let path = path();
    match std::fs::read_to_string(&path) {
        Ok(text) => toml::from_str(&text).unwrap_or_else(|e| {
            log::error!("{}: {e} — using defaults", path.display());
            Config::default()
        }),
        Err(_) => {
            let cfg = Config::default();
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            if let Ok(text) = toml::to_string_pretty(&cfg) {
                let _ = std::fs::write(&path, text);
            }
            cfg
        }
    }
}
