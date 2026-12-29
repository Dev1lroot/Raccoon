// SPDX-License-Identifier: AGPL-3.0-or-later
//! User settings, shown natively at about:settings and stored as a small
//! `key = value` text file in the platform's config directory.

use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::Duration;

pub use raccoon_net::privacy::{Identity, Level as PrivacyLevel};

/// Light or dark browser interface (and what pages are told they prefer).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Appearance {
    /// Follow the desktop's light/dark preference.
    System,
    Light,
    Dark,
}

impl Appearance {
    pub const ALL: [Appearance; 3] = [Appearance::System, Appearance::Light, Appearance::Dark];

    pub fn name(self) -> &'static str {
        match self {
            Appearance::System => "System",
            Appearance::Light => "Light",
            Appearance::Dark => "Dark",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Appearance::System => "system",
            Appearance::Light => "light",
            Appearance::Dark => "dark",
        }
    }

    pub fn from_key(s: &str) -> Option<Appearance> {
        Appearance::ALL.into_iter().find(|a| a.key() == s)
    }
}

/// Whether the desktop prefers a dark scheme, when the window system does
/// not say: GNOME / GTK settings on Linux, the registry on Windows.
pub fn desktop_prefers_dark() -> bool {
    if let Ok(t) = std::env::var("GTK_THEME") {
        if t.to_ascii_lowercase().contains("dark") {
            return true;
        }
    }
    #[cfg(all(unix, not(target_os = "android"), not(target_os = "macos")))]
    {
        let run = |args: &[&str]| std::process::Command::new("gsettings").args(args).output().ok().map(|o| String::from_utf8_lossy(&o.stdout).to_ascii_lowercase());
        if run(&["get", "org.gnome.desktop.interface", "color-scheme"]).map_or(false, |v| v.contains("dark")) {
            return true;
        }
        if run(&["get", "org.gnome.desktop.interface", "gtk-theme"]).map_or(false, |v| v.contains("dark")) {
            return true;
        }
        // KDE writes the colour scheme name to kdeglobals.
        if let Some(h) = std::env::var_os("HOME") {
            if let Ok(t) = std::fs::read_to_string(PathBuf::from(h).join(".config/kdeglobals")) {
                if let Some(l) = t.lines().find(|l| l.starts_with("ColorScheme=")) {
                    return l.to_ascii_lowercase().contains("dark");
                }
            }
        }
    }
    #[cfg(windows)]
    {
        let out = std::process::Command::new("reg")
            .args(["query", r"HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize", "/v", "AppsUseLightTheme"])
            .output()
            .ok()
            .map(|o| String::from_utf8_lossy(&o.stdout).to_string());
        if let Some(o) = out {
            return o.contains("0x0");
        }
    }
    false
}

/// Render quality presets, from "runs on anything" to "looks best".
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum RenderQuality {
    Potato = 0,
    Low = 1,
    Medium = 2,
    High = 3,
    Ultra = 4,
}

impl RenderQuality {
    pub const ALL: [RenderQuality; 5] = [RenderQuality::Potato, RenderQuality::Low, RenderQuality::Medium, RenderQuality::High, RenderQuality::Ultra];

    pub fn name(self) -> &'static str {
        match self {
            RenderQuality::Potato => "Potato",
            RenderQuality::Low => "Low",
            RenderQuality::Medium => "Medium",
            RenderQuality::High => "High",
            RenderQuality::Ultra => "Ultra",
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            RenderQuality::Potato => "potato",
            RenderQuality::Low => "low",
            RenderQuality::Medium => "medium",
            RenderQuality::High => "high",
            RenderQuality::Ultra => "ultra",
        }
    }

    pub fn from_key(s: &str) -> Option<RenderQuality> {
        RenderQuality::ALL.into_iter().find(|q| q.key().eq_ignore_ascii_case(s.trim()))
    }

    /// What media playback may use at this setting.
    pub fn media_limits(self) -> crate::media::Limits {
        use crate::media::Limits;
        match self {
            RenderQuality::Potato => Limits { max_height: 240, max_fps: 30, display_fps: 15, video_bytes: 6 << 20, audio_bytes: 1 << 20, frame_edge: 426 },
            RenderQuality::Low => Limits { max_height: 360, max_fps: 30, display_fps: 25, video_bytes: 12 << 20, audio_bytes: 2 << 20, frame_edge: 640 },
            RenderQuality::Medium => Limits { max_height: 720, max_fps: 30, display_fps: 30, video_bytes: 32 << 20, audio_bytes: 4 << 20, frame_edge: 1024 },
            RenderQuality::High => Limits { max_height: 1080, max_fps: 60, display_fps: 60, video_bytes: 64 << 20, audio_bytes: 8 << 20, frame_edge: 1920 },
            RenderQuality::Ultra => Limits { max_height: 2160, max_fps: 60, display_fps: 60, video_bytes: 128 << 20, audio_bytes: 12 << 20, frame_edge: 2048 },
        }
    }

    pub fn describe(self) -> &'static str {
        match self {
            RenderQuality::Potato => "No images, shadows or gradients; 15 frames per second; video up to 240p. For 512 MB boards.",
            RenderQuality::Low => "Small images, no shadows; 30 frames per second; video up to 360p.",
            RenderQuality::Medium => "Images up to 1024 px, shadows on; 60 frames per second; video up to 720p.",
            RenderQuality::High => "Images up to 2048 px and sharp SVG; video up to 1080p60.",
            RenderQuality::Ultra => "Full-size images and the largest glyph atlas; video up to 4K.",
        }
    }

    pub fn gfx(self) -> raccoon_gfx::quality::Quality {
        use raccoon_gfx::quality::Quality;
        match self {
            RenderQuality::Potato => Quality { max_image_edge: 256, atlas_image_edge: 256, atlas_size: 1024, shadows: false, gradients: false, svg_density: 1.0, images: false, web_fonts: 0 },
            RenderQuality::Low => Quality { max_image_edge: 512, atlas_image_edge: 384, atlas_size: 1024, shadows: false, gradients: true, svg_density: 1.0, images: true, web_fonts: 2 },
            RenderQuality::Medium => Quality { max_image_edge: 1024, atlas_image_edge: 768, atlas_size: 2048, shadows: true, gradients: true, svg_density: 1.5, images: true, web_fonts: 6 },
            RenderQuality::High => Quality { max_image_edge: 2048, atlas_image_edge: 1024, atlas_size: 2048, shadows: true, gradients: true, svg_density: 2.0, images: true, web_fonts: 12 },
            RenderQuality::Ultra => Quality { max_image_edge: 4096, atlas_image_edge: 2048, atlas_size: 4096, shadows: true, gradients: true, svg_density: 3.0, images: true, web_fonts: 24 },
        }
    }

    /// Minimum time between animation frames.
    pub fn frame_interval(self) -> Duration {
        match self {
            RenderQuality::Potato => Duration::from_millis(66),
            RenderQuality::Low => Duration::from_millis(33),
            _ => Duration::from_millis(16),
        }
    }

    /// Minimum time between relayouts while a page is loading.
    pub fn relayout_interval(self) -> Duration {
        match self {
            RenderQuality::Potato => Duration::from_millis(500),
            RenderQuality::Low => Duration::from_millis(250),
            _ => Duration::from_millis(120),
        }
    }
}

/// Total physical memory in MiB, if known.
pub fn total_memory_mb() -> Option<u64> {
    let text = std::fs::read_to_string("/proc/meminfo").ok()?;
    meminfo_field(&text, "MemTotal:").map(|kb| kb / 1024)
}

pub(crate) fn meminfo_field(text: &str, name: &str) -> Option<u64> {
    text.lines().find(|l| l.starts_with(name))?.split_whitespace().nth(1)?.parse().ok()
}

/// Machines with this much RAM or less get the low-memory defaults.
pub const SMALL_MACHINE_MB: u64 = 1024;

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
    pub render: RenderQuality,
    pub privacy: PrivacyLevel,
    /// The browser that sites are told this is (independent of `privacy`).
    pub identity: Identity,
    /// The user agent for `Identity::Custom`.
    pub custom_user_agent: String,
    pub appearance: Appearance,
    /// Remember passwords and form entries in the (encrypted) profile.
    pub save_form_data: bool,
    /// Cookies and storage of sites outlive the session (in the profile).
    pub keep_site_data: bool,
    /// Open the tabs of the last session when a profile is unlocked.
    pub restore_tabs: bool,
    /// When free memory runs low, move background tabs to disk.
    pub memory_saver: bool,
    /// The AdBlock plugin.
    pub adblock: bool,
    /// Let pages draw 3D graphics with WebGL.
    pub webgl: bool,
    /// "latitude, longitude" told to sites that may know the location.
    pub location: String,
    /// Who finds the addresses of sites: "" (the system), a key of
    /// `raccoon_net::dns::SERVERS`, or "custom".
    pub dns: String,
    /// https://... (DoH) or tls://... (DoT), for "custom".
    pub custom_dns: String,
    /// "" (none), a key of `raccoon_net::route::PROXIES`, or "custom".
    pub proxy: String,
    /// For "custom": socks5://..., socks4://..., http://... or "pool NAME" (see
    /// [`crate::proxies`]), and " > " between those of a chain.
    pub custom_proxy: String,
    /// The tabs, or the address field and its buttons, are below the page.
    pub tabs_below: bool,
    pub address_below: bool,
}

/// The `webgl` setting, for the pages' threads.
pub static WEBGL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);

impl Default for Settings {
    fn default() -> Self {
        let small = total_memory_mb().map_or(false, |m| m <= SMALL_MACHINE_MB);
        Settings {
            javascript: true,
            js_memory_mb: default_js_memory_mb(),
            js_time_limit_s: 10,
            freeze_background_tabs: true,
            render: if small { RenderQuality::Low } else { RenderQuality::High },
            privacy: PrivacyLevel::Enhanced,
            identity: Identity::Auto,
            custom_user_agent: String::new(),
            appearance: Appearance::System,
            save_form_data: true,
            keep_site_data: true,
            restore_tabs: false,
            memory_saver: true,
            adblock: true,
            webgl: true,
            location: String::new(),
            dns: String::new(),
            custom_dns: String::new(),
            proxy: String::new(),
            custom_proxy: String::new(),
            tabs_below: false,
            address_below: false,
        }
    }
}

pub const MEMORY_STEPS_MB: &[u32] = &[32, 64, 128, 256, 512, 1024, 2048, 4096];
pub const TIME_STEPS_S: &[u32] = &[1, 2, 5, 10, 20, 30, 60, 120];

static CONFIG_DIR: OnceLock<PathBuf> = OnceLock::new();

/// Set the config directory explicitly (Android passes its app data path).
pub fn set_config_dir(dir: PathBuf) {
    let _ = CONFIG_DIR.set(dir);
}

pub fn config_dir() -> Option<PathBuf> {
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

/// Replace a file of the configuration. It may hold passwords (of proxies),
/// so other users cannot read it.
pub fn write_private(path: &std::path::Path, text: &str) -> Result<(), String> {
    use std::io::Write;
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    let tmp = path.with_extension("tmp");
    // (one left behind would keep its permissions)
    let _ = std::fs::remove_file(&tmp);
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
    o.open(&tmp).and_then(|mut f| f.write_all(text.as_bytes())).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, path).map_err(|e| e.to_string())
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
                "render" => s.render = RenderQuality::from_key(v).unwrap_or(s.render),
                "privacy" => s.privacy = PrivacyLevel::from_key(v).unwrap_or(s.privacy),
                "user_agent" => s.identity = Identity::from_key(v).unwrap_or(s.identity),
                "user_agent_custom" => s.custom_user_agent = v.trim().to_owned(),
                "appearance" => s.appearance = Appearance::from_key(v).unwrap_or(s.appearance),
                "save_form_data" => s.save_form_data = flag,
                "keep_site_data" => s.keep_site_data = flag,
                "restore_tabs" => s.restore_tabs = flag,
                "memory_saver" => s.memory_saver = flag,
                "adblock" => s.adblock = flag,
                "webgl" => s.webgl = flag,
                "location" => s.location = v.to_owned(),
                "dns" => s.dns = if v == "system" { String::new() } else { v.to_owned() },
                "dns_custom" => s.custom_dns = v.to_owned(),
                "proxy" => s.proxy = if v == "none" { String::new() } else { v.to_owned() },
                "proxy_custom" => s.custom_proxy = v.to_owned(),
                "tabs" => s.tabs_below = v == "bottom",
                "address_bar" => s.address_below = v == "bottom",
                _ => {}
            }
        }
        // An address may also stand in the place of a name.
        for (choice, custom) in [(&mut s.dns, &mut s.custom_dns), (&mut s.proxy, &mut s.custom_proxy)] {
            if choice.contains("://") {
                *custom = std::mem::replace(choice, "custom".into());
            }
        }
        s
    }

    pub fn save(&self) -> Result<(), String> {
        let path = file().ok_or("no config directory")?;
        let text = format!(
            "# Raccoon settings (also editable at about:settings)\n\
             javascript = {}\njs_memory_mb = {}\njs_time_limit_s = {}\nfreeze_background_tabs = {}\n\
             render = {}\nprivacy = {}\nuser_agent = {}\nuser_agent_custom = {}\nappearance = {}\nsave_form_data = {}\nkeep_site_data = {}\nrestore_tabs = {}\nmemory_saver = {}\nadblock = {}\nwebgl = {}\nlocation = {}\n\
             dns = {}\ndns_custom = {}\nproxy = {}\nproxy_custom = {}\n\
             tabs = {}\naddress_bar = {}\n",
            self.javascript,
            self.js_memory_mb,
            self.js_time_limit_s,
            self.freeze_background_tabs,
            self.render.key(),
            self.privacy.key(),
            self.identity.key(),
            self.custom_user_agent,
            self.appearance.key(),
            self.save_form_data,
            self.keep_site_data,
            self.restore_tabs,
            self.memory_saver,
            self.adblock,
            self.webgl,
            self.location,
            if self.dns.is_empty() { "system" } else { &self.dns },
            self.custom_dns,
            if self.proxy.is_empty() { "none" } else { &self.proxy },
            self.custom_proxy,
            if self.tabs_below { "bottom" } else { "top" },
            if self.address_below { "bottom" } else { "top" }
        );
        write_private(&path, &text)
    }

    /// Push the process-wide parts (privacy, render quality) to the
    /// network and graphics layers.
    pub fn apply_global(&self) {
        raccoon_net::privacy::set_level(self.privacy);
        let pick = |choice: &str, custom: &str| if choice == "custom" { custom.to_owned() } else { choice.to_owned() };
        let proxy = if self.proxy == "custom" { crate::proxies::get().resolve(&crate::proxies::read_way(&self.custom_proxy)) } else { Ok(self.proxy.clone()) };
        let set = proxy.and_then(|p| raccoon_net::route::set(&pick(&self.dns, &self.custom_dns), &p)).inspect_err(|e| raccoon_net::route::block(e));
        if let Err(e) = set {
            eprintln!("raccoon: {e}; nothing is loaded until this is changed");
        }
        raccoon_net::cache::set_memory(if total_memory_mb().is_some_and(|m| m <= SMALL_MACHINE_MB) { 6 << 20 } else { 32 << 20 });
        raccoon_net::privacy::set_custom_user_agent(&self.custom_user_agent);
        raccoon_net::privacy::set_identity(self.identity);
        WEBGL.store(self.webgl, std::sync::atomic::Ordering::Relaxed);
        raccoon_gfx::quality::set(&self.render.gfx());
    }

    /// The place sites are told, if one is set.
    pub fn place(&self) -> Option<(f64, f64)> {
        let (a, b) = self.location.split_once(',')?;
        let (a, b): (f64, f64) = (a.trim().parse().ok()?, b.trim().parse().ok()?);
        (a.abs() <= 90.0 && b.abs() <= 180.0).then_some((a, b))
    }

    pub fn path_display() -> String {
        file().map(|p| p.display().to_string()).unwrap_or_else(|| "(not saved)".into())
    }
}

/// Next/previous value in a list of steps.
/// Script memory per page by default: about a third of the machine's RAM,
/// 64 MB to 1 GB (large sites such as YouTube need 200-300 MB).
pub fn default_js_memory_mb() -> u32 {
    let want = (total_memory_mb().unwrap_or(2048) / 3) as u32;
    MEMORY_STEPS_MB.iter().rev().copied().find(|&s| s <= want).unwrap_or(64).clamp(64, 1024)
}

pub fn step(steps: &[u32], cur: u32, up: bool) -> u32 {
    if up {
        steps.iter().copied().find(|&v| v > cur).unwrap_or(cur)
    } else {
        steps.iter().rev().copied().find(|&v| v < cur).unwrap_or(cur)
    }
}
