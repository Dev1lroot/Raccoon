// SPDX-License-Identifier: AGPL-3.0-or-later
//! Plugins: user scripts that run in matching pages.
//!
//! A plugin is a directory `<config>/plugins/<id>/` holding
//!
//! ```text
//! plugin.conf   name = ..., description = ..., matches = example.com, *.org or *
//! content.js    runs in every matching page after its DOM is ready
//! ```
//!
//! Plugin files are not trusted by themselves. The list of enabled plugins
//! and the SHA-256 of each plugin's files at the moment it was enabled are
//! kept inside the encrypted profile (`plugins.enc`). At unlock time every
//! enabled plugin is hashed again and its script is kept in memory only if
//! the hash matches. A plugin that was modified, replaced or added by other
//! software therefore never runs, and its new files are not read again for
//! the rest of the session. Without an unlocked profile no plugin runs.

use std::sync::Arc;

use raccoon_net::Url;

const MAX_PLUGIN_BYTES: u64 = 4 * 1024 * 1024;

#[derive(Debug, Clone)]
pub struct PluginInfo {
    pub id: String,
    pub name: String,
    pub description: String,
    pub matches: Vec<String>,
    pub hash: String,
    script: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// Enabled and its files match the recorded hash.
    Enabled,
    /// Enabled, but its files changed since; it does not run.
    Modified,
    Disabled,
}

/// A verified plugin script, ready to be injected.
#[derive(Debug, Clone)]
pub struct ActivePlugin {
    pub id: String,
    pub matches: Vec<String>,
    pub script: Arc<str>,
}

impl ActivePlugin {
    pub fn applies_to(&self, url: &Url) -> bool {
        if !matches!(url.scheme(), "http" | "https") {
            return false;
        }
        let host = url.host_str().unwrap_or("");
        self.matches.iter().any(|m| {
            let m = m.trim();
            let d = m.trim_start_matches("*.");
            m == "*" || host == d || host.ends_with(&format!(".{d}"))
        })
    }
}

fn read_plugin(dir: &std::path::Path) -> Option<PluginInfo> {
    let id = dir.file_name()?.to_str()?.to_owned();
    if !crate::profile::valid_name(&id) {
        return None;
    }
    let mut files = Vec::new();
    let mut total = 0u64;
    for e in std::fs::read_dir(dir).ok()?.flatten() {
        let ft = e.file_type().ok()?;
        // Links could point anywhere; plugins are plain files only.
        if !ft.is_file() {
            continue;
        }
        let name = e.file_name().into_string().ok()?;
        total += e.metadata().ok()?.len();
        if total > MAX_PLUGIN_BYTES {
            return None;
        }
        files.push((name, std::fs::read(e.path()).ok()?));
    }
    let conf = files.iter().find(|(n, _)| n == "plugin.conf").map(|(_, b)| String::from_utf8_lossy(b).into_owned())?;
    let mut name = id.clone();
    let mut description = String::new();
    let mut matches = Vec::new();
    for line in conf.lines() {
        let Some((k, v)) = line.split_once('=') else { continue };
        match k.trim() {
            "name" => name = v.trim().to_owned(),
            "description" => description = v.trim().to_owned(),
            "matches" => matches = v.split(',').map(|s| s.trim().to_owned()).filter(|s| !s.is_empty()).collect(),
            _ => {}
        }
    }
    let script = files.iter().find(|(n, _)| n == "content.js").map(|(_, b)| String::from_utf8_lossy(b).into_owned());
    let hash = crate::profile::hash_files(&files);
    Some(PluginInfo { id, name, description, matches, hash, script })
}

/// Every plugin installed on disk.
pub fn discover() -> Vec<PluginInfo> {
    let Some(dir) = crate::profile::plugins_dir() else { return Vec::new() };
    let mut v: Vec<PluginInfo> = std::fs::read_dir(dir).into_iter().flatten().flatten().filter_map(|e| read_plugin(&e.path())).collect();
    v.sort_by(|a, b| a.name.cmp(&b.name));
    v
}

pub fn find(id: &str) -> Option<PluginInfo> {
    crate::profile::plugins_dir().and_then(|d| read_plugin(&d.join(id)))
}

/// Verify the enabled plugins against the hashes stored in the profile.
pub fn verify(enabled: &[(String, String)]) -> (Vec<ActivePlugin>, Vec<(PluginInfo, Status)>) {
    let mut active = Vec::new();
    let mut all = Vec::new();
    for p in discover() {
        let status = match enabled.iter().find(|(id, _)| *id == p.id) {
            Some((_, h)) if *h == p.hash => Status::Enabled,
            Some(_) => Status::Modified,
            None => Status::Disabled,
        };
        if status == Status::Enabled {
            if let Some(s) = &p.script {
                active.push(ActivePlugin { id: p.id.clone(), matches: p.matches.clone(), script: Arc::from(s.as_str()) });
            }
        } else if status == Status::Modified {
            eprintln!("raccoon: plugin \"{}\" changed since it was enabled; it will not run", p.id);
        }
        all.push((p, status));
    }
    (active, all)
}
