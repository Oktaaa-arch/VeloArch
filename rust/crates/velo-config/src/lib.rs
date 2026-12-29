pub mod theme;

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

pub use theme::{indexed_color, resolve_theme, CursorStyle, ThemePalette};

pub const MIN_FONT_SIZE: f32 = 8.0;
pub const MAX_FONT_SIZE: f32 = 36.0;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct VeloConfig {
    pub theme: String,
    pub font_size: f32,
    pub line_height: f32,
    pub font_path: Option<String>,
    pub fps_cap: u32,
    pub scrollback_lines: usize,
    pub cursor_style: CursorStyle,
    pub shell: String,
    pub parallel_downloads: usize,
    pub wakelock_default: bool,
    pub extra_keys: Vec<Vec<String>>,
}

impl Default for VeloConfig {
    fn default() -> Self {
        Self {
            theme: "ayu".to_string(),
            font_size: 14.0,
            line_height: 1.15,
            font_path: None,
            fps_cap: 120,
            scrollback_lines: 10_000,
            cursor_style: CursorStyle::Underline,
            shell: "/bin/bash".to_string(),
            parallel_downloads: 8,
            wakelock_default: false,
            extra_keys: default_extra_keys(),
        }
    }
}

pub fn default_extra_keys() -> Vec<Vec<String>> {
    vec![
        vec!["ESC", "/", "-", "HOME", "UP", "END", "PGUP"]
            .into_iter()
            .map(String::from)
            .collect(),
        vec!["TAB", "CTRL", "ALT", "LEFT", "DOWN", "RIGHT", "PGDN"]
            .into_iter()
            .map(String::from)
            .collect(),
    ]
}

impl VeloConfig {
    pub fn sanitize(mut self) -> Self {
        self.theme = resolve_theme(&self.theme).name.to_string();
        if !self.font_size.is_finite() {
            self.font_size = 14.0;
        }
        self.font_size = self.font_size.clamp(MIN_FONT_SIZE, MAX_FONT_SIZE);
        if !self.line_height.is_finite() {
            self.line_height = 1.15;
        }
        self.line_height = self.line_height.clamp(0.9, 2.0);
        self.fps_cap = if self.fps_cap <= 60 { 60 } else { 120 };
        self.scrollback_lines = self.scrollback_lines.clamp(500, 100_000);
        self.parallel_downloads = self.parallel_downloads.clamp(1, 32);
        if self.shell.trim().is_empty() {
            self.shell = "/bin/bash".to_string();
        }
        if self.extra_keys.is_empty() {
            self.extra_keys = default_extra_keys();
        }
        self
    }

    pub fn palette(&self) -> &'static ThemePalette {
        resolve_theme(&self.theme)
    }

    pub fn to_toml_string(&self) -> Result<String, toml::ser::Error> {
        toml::to_string_pretty(self)
    }

    pub fn from_toml_str(raw: &str) -> Result<Self, toml::de::Error> {
        let cfg: Self = toml::from_str(raw)?;
        Ok(cfg.sanitize())
    }
}

pub fn load_or_create(path: &Path) -> VeloConfig {
    if let Ok(content) = fs::read_to_string(path) {
        if let Ok(cfg) = VeloConfig::from_toml_str(&content) {
            return cfg;
        }
        // Corrupt file: fall back to defaults without clobbering user's broken draft.
        return VeloConfig::default();
    }
    let cfg = VeloConfig::default();
    let _ = save(path, &cfg);
    cfg
}

pub fn save(path: &Path, cfg: &VeloConfig) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let clean = cfg.clone().sanitize();
    let serialized = clean
        .to_toml_string()
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    let tmp = path.with_extension("toml.tmp");
    fs::write(&tmp, serialized)?;
    fs::rename(&tmp, path)?;
    Ok(())
}

/// Lightweight mtime-based watcher for hot-reloading `config.toml` without extra threads.
pub struct ConfigWatcher {
    path: PathBuf,
    last_mtime: Option<SystemTime>,
    last_len: u64,
}

impl ConfigWatcher {
    pub fn new(path: PathBuf) -> Self {
        let (last_mtime, last_len) = Self::stat(&path);
        Self {
            path,
            last_mtime,
            last_len,
        }
    }

    fn stat(path: &Path) -> (Option<SystemTime>, u64) {
        match fs::metadata(path) {
            Ok(meta) => (meta.modified().ok(), meta.len()),
            Err(_) => (None, 0),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Returns `Some(config)` only when the file's mtime or size changed since the last check.
    pub fn poll(&mut self) -> Option<VeloConfig> {
        let (mtime, len) = Self::stat(&self.path);
        if mtime == self.last_mtime && len == self.last_len {
            return None;
        }
        self.last_mtime = mtime;
        self.last_len = len;
        let content = fs::read_to_string(&self.path).ok()?;
        VeloConfig::from_toml_str(&content).ok()
    }

    /// Forces a fresh read and syncs the internal stat marker.
    pub fn force_reload(&mut self) -> VeloConfig {
        let (mtime, len) = Self::stat(&self.path);
        self.last_mtime = mtime;
        self.last_len = len;
        load_or_create(&self.path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, UNIX_EPOCH};

    fn temp_config_path(name: &str) -> PathBuf {
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or(Duration::ZERO)
            .as_nanos();
        std::env::temp_dir().join(format!("velo_cfg_test_{name}_{ts}.toml"))
    }

    #[test]
    fn roundtrip_and_sanitize() {
        let cfg = VeloConfig {
            theme: "Catppuccin".into(),
            font_size: 99.0,
            fps_cap: 90,
            parallel_downloads: 0,
            cursor_style: CursorStyle::Beam,
            ..VeloConfig::default()
        };
        let s = cfg.to_toml_string().expect("serialize");
        let parsed = VeloConfig::from_toml_str(&s).expect("deserialize");
        assert_eq!(parsed.theme, "catppuccin");
        assert_eq!(parsed.font_size, MAX_FONT_SIZE);
        assert_eq!(parsed.fps_cap, 120);
        assert_eq!(parsed.parallel_downloads, 1);
        assert_eq!(parsed.cursor_style, CursorStyle::Beam);
    }

    #[test]
    fn invalid_partial_fields_fallback() {
        let raw = r#"
theme = "unknown-theme"
font_size = 16.5
"#;
        let parsed = VeloConfig::from_toml_str(raw).expect("parse partial");
        assert_eq!(parsed.theme, "ayu");
        assert_eq!(parsed.font_size, 16.5);
        assert_eq!(parsed.cursor_style, CursorStyle::Underline);
        assert_eq!(parsed.shell, "/bin/bash");
        assert_eq!(parsed.extra_keys.len(), 2);
    }

    #[test]
    fn all_four_themes_distinct() {
        let ayu = resolve_theme("ayu");
        let tn = resolve_theme("tokyonight");
        let cp = resolve_theme("catppuccin");
        let gb = resolve_theme("gruvbox");
        assert_eq!(ayu.name, "ayu");
        assert_eq!(tn.name, "tokyonight");
        assert_eq!(cp.name, "catppuccin");
        assert_eq!(gb.name, "gruvbox");
        assert_ne!(ayu.background, tn.background);
        assert_ne!(tn.background, cp.background);
        assert_ne!(cp.background, gb.background);
        assert_ne!(indexed_color(196, tn), indexed_color(232, tn));
    }

    #[test]
    fn load_or_create_and_watcher() {
        let path = temp_config_path("watch");
        let cfg = load_or_create(&path);
        assert!(path.exists());
        assert_eq!(cfg.theme, "ayu");
        assert_eq!(cfg.cursor_style, CursorStyle::Underline);

        let mut watcher = ConfigWatcher::new(path.clone());
        assert!(watcher.poll().is_none());

        let updated = VeloConfig {
            theme: "gruvbox".into(),
            font_size: 18.0,
            ..cfg
        };
        save(&path, &updated).expect("save");
        let reloaded = watcher.force_reload();
        assert_eq!(reloaded.theme, "gruvbox");
        assert_eq!(reloaded.font_size, 18.0);
        let _ = fs::remove_file(&path);
    }
}
