use crate::models::Settings;
use std::fs;
use std::path::PathBuf;

pub fn data_dir() -> PathBuf {
    let base = dirs::data_local_dir().unwrap_or_else(std::env::temp_dir);
    let dir = base.join("AnyVideo");
    let _ = fs::create_dir_all(&dir);
    dir
}

pub fn tools_dir_auto() -> PathBuf {
    data_dir().join("bin")
}

pub fn settings_path() -> PathBuf {
    data_dir().join("settings.json")
}

pub fn history_path() -> PathBuf {
    data_dir().join("history.json")
}

pub fn load_settings() -> Settings {
    fs::read_to_string(settings_path())
        .ok()
        .and_then(|t| serde_json::from_str::<Settings>(&t).ok())
        .unwrap_or_default()
}

pub fn save_settings(s: &Settings) {
    let path = settings_path();
    if let Some(p) = path.parent() {
        let _ = fs::create_dir_all(p);
    }
    if let Ok(text) = serde_json::to_string_pretty(s) {
        let _ = fs::write(path, text);
    }
}
