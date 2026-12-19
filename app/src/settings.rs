// SPDX-License-Identifier: AGPL-3.0-or-later
//! User settings, shown natively at about:settings and stored as a small
//! `key = value` text file in the platform's config directory.

use std::path::PathBuf;
use std::sync::OnceLock;

#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    /// Run page scripts at all.
    pub javascript: bool,
    /// Heap limit of each page's script sandbox, in MiB.
    pub js_memory_mb: u32,
    /// A single script task (one script, timer or event) that runs longer
    /// than this is stopped, in seconds.
    pub js_time_limit_s: u32,
    /// Pause all script execution in tabs that are not on screen.
    pub freeze_background_tabs: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { javascript: true, js_memory_mb: 256, js_time_limit_s: 10, freeze_background_tabs: true }
    }
}

pub const MEMORY_STEPS_MB: &[u32] = &[32, 64, 128, 256, 512, 1024, 2048, 4096];
pub const TIME_STEPS_S: &[u32] = &[1, 2, 5, 10, 20, 30, 60, 120];

static CONFIG_DIR: OnceLock<PathBuf> = OnceLock::new();

/// Set the config directory explicitly (Android passes its app data path).
pub fn set_config_dir(dir: PathBuf) {
    let _ = CONFIG_DIR.set(dir);
}

fn config_dir() -> Option<PathBuf> {
    if let Some(d) = CONFIG_DIR.get() {
        return Some(d.clone());
    }
    if let Some(d) = std::env::var_os("RACCOON_CONFIG_DIR") {
        return Some(PathBuf::from(d));
    }
    #[cfg(windows)]
    {
        return std::env::var_os("APPDATA").map(|a| PathBuf::from(a).join("Raccoon"));
    }
    #[allow(unreachable_code)]
    {
        if let Some(x) = std::env::var_os("XDG_CONFIG_HOME").filter(|x| !x.is_empty()) {
            return Some(PathBuf::from(x).join("raccoon"));
        }
        std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config").join("raccoon"))
    }
}

fn file() -> Option<PathBuf> {
    config_dir().map(|d| d.join("settings.conf"))
}

impl Settings {
    pub fn load() -> Settings {
        let mut s = Settings::default();
        let Some(text) = file().and_then(|f| std::fs::read_to_string(f).ok()) else { return s };
        for line in text.lines() {
            let line = line.trim();
            if line.starts_with('#') {
                continue;
            }
            let Some((k, v)) = line.split_once('=') else { continue };
            let (k, v) = (k.trim(), v.trim());
            let flag = v == "true";
            match k {
                "javascript" => s.javascript = flag,
                "js_memory_mb" => s.js_memory_mb = v.parse().unwrap_or(s.js_memory_mb).clamp(16, 16384),
                "js_time_limit_s" => s.js_time_limit_s = v.parse().unwrap_or(s.js_time_limit_s).clamp(1, 600),
                "freeze_background_tabs" => s.freeze_background_tabs = flag,
                _ => {}
            }
        }
        s
    }

    pub fn save(&self) -> Result<(), String> {
        let path = file().ok_or("no config directory")?;
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        let text = format!(
            "# Raccoon settings (also editable at about:settings)\n\
             javascript = {}\njs_memory_mb = {}\njs_time_limit_s = {}\nfreeze_background_tabs = {}\n",
            self.javascript, self.js_memory_mb, self.js_time_limit_s, self.freeze_background_tabs
        );
        let tmp = path.with_extension("tmp");
        std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, &path).map_err(|e| e.to_string())
    }

    pub fn path_display() -> String {
        file().map(|p| p.display().to_string()).unwrap_or_else(|| "(not saved)".into())
    }
}

/// Next/previous value in a list of steps.
pub fn step(steps: &[u32], cur: u32, up: bool) -> u32 {
    if up {
        steps.iter().copied().find(|&v| v > cur).unwrap_or(cur)
    } else {
        steps.iter().rev().copied().find(|&v| v < cur).unwrap_or(cur)
    }
}
