//! What Nagi remembers between launches.

use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::file::write_atomically;
use crate::theme;

pub const ZOOM_STEPS: [f32; 12] = [
    0.5, 0.67, 0.75, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0,
];
pub const COLUMN_DEFAULT: u32 = 65;
const RECENT_MAX: usize = 20;
const COLUMN_MIN: u32 = 40;
const COLUMN_MAX: u32 = 120;
const COLUMN_STEP: u32 = 5;

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Settings {
    pub font: String,
    pub zoom: f32,
    /// Line width in characters.
    pub column: u32,
    pub focus: bool,
    pub status_bar: bool,
    /// Keep the line being written in the middle of the window.
    pub typewriter: bool,
    /// Type the closing half of Markdown pairs and code fences.
    pub auto_pair: bool,
    pub spelling: bool,
    /// A language macOS knows, such as `en` or `de`, or `auto`.
    pub spelling_language: String,
    /// Files opened or saved, the latest first.
    pub recent: Vec<PathBuf>,
    /// Left, top, width and height of the last window.
    pub window: Option<[f32; 4]>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            font: theme::FONT_FAMILY.to_owned(),
            zoom: 1.0,
            column: COLUMN_DEFAULT,
            focus: false,
            status_bar: true,
            typewriter: false,
            auto_pair: true,
            spelling: true,
            spelling_language: "en".to_owned(),
            recent: Vec::new(),
            window: None,
        }
    }
}

/// Beside the recovery drafts, or in `NAGI_STATE_DIR`.
pub fn path() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("NAGI_STATE_DIR") {
        return Some(Path::new(&dir).join("settings.json"));
    }
    let home = std::env::var_os("HOME")?;
    Some(Path::new(&home).join("Library/Application Support/Nagi/settings.json"))
}

impl Settings {
    /// What the file holds, with anything missing or unreadable defaulted.
    pub fn load(path: &Path) -> Self {
        let mut settings: Self = std::fs::read(path)
            .ok()
            .and_then(|json| serde_json::from_slice(&json).ok())
            .unwrap_or_default();
        if !settings.zoom.is_finite() || settings.zoom <= 0. {
            settings.zoom = 1.0;
        }
        settings.zoom = settings
            .zoom
            .clamp(ZOOM_STEPS[0], ZOOM_STEPS[ZOOM_STEPS.len() - 1]);
        settings.column = settings.column.clamp(COLUMN_MIN, COLUMN_MAX);
        settings
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        write_atomically(path, &serde_json::to_vec_pretty(self)?, false)
    }

    pub fn zoom_in(&mut self) {
        if let Some(&next) = ZOOM_STEPS.iter().find(|&&s| s > self.zoom + 0.001) {
            self.zoom = next;
        }
    }

    pub fn zoom_out(&mut self) {
        if let Some(&next) = ZOOM_STEPS.iter().rev().find(|&&s| s < self.zoom - 0.001) {
            self.zoom = next;
        }
    }

    /// English, German, then whatever the text looks like.
    pub fn next_language(&mut self) {
        self.spelling_language = match self.spelling_language.as_str() {
            "en" => "de",
            "de" => "auto",
            _ => "en",
        }
        .to_owned();
    }

    pub fn remember(&mut self, path: &Path) {
        self.recent.retain(|p| p != path);
        self.recent.insert(0, path.to_owned());
        self.recent.truncate(RECENT_MAX);
    }

    pub fn widen(&mut self) {
        self.column = (self.column + COLUMN_STEP).min(COLUMN_MAX);
    }

    pub fn narrow(&mut self) {
        self.column = self.column.saturating_sub(COLUMN_STEP).max(COLUMN_MIN);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::file::tests::Dir;

    #[test]
    fn zoom_and_width_stop_at_their_limits() {
        let mut s = Settings::default();
        for _ in 0..30 {
            s.zoom_in();
            s.widen();
        }
        assert_eq!((s.zoom, s.column), (3.0, 120));
        for _ in 0..30 {
            s.zoom_out();
            s.narrow();
        }
        assert_eq!((s.zoom, s.column), (0.5, 40));
    }

    #[test]
    fn recent_files_lead_with_the_latest_and_never_repeat() {
        let mut s = Settings::default();
        for i in 0..25 {
            s.remember(Path::new(&format!("/{i}.md")));
        }
        s.remember(Path::new("/10.md"));
        assert_eq!(s.recent.len(), 20);
        assert_eq!(s.recent[0], Path::new("/10.md"));
        assert_eq!(s.recent[1], Path::new("/24.md"));
        assert_eq!(s.recent.iter().filter(|p| p.ends_with("10.md")).count(), 1);
    }

    #[test]
    fn survives_a_round_trip_and_a_damaged_file() {
        let dir = Dir::new();
        let path = dir.0.join("settings.json");
        let settings = Settings {
            column: 80,
            focus: true,
            ..Settings::default()
        };
        settings.save(&path).unwrap();
        assert_eq!(Settings::load(&path), settings);

        dir.file("settings.json", r#"{"zoom": 99, "column": 1}"#);
        let loaded = Settings::load(&path);
        assert_eq!((loaded.zoom, loaded.column), (3.0, 40));
        assert!(loaded.status_bar);
        dir.file("settings.json", "{half");
        assert_eq!(Settings::load(&path), Settings::default());
    }
}
