//! JSON theme loading and `egui::Visuals` conversion (`themes/*.json`).

use eframe::egui::{Color32, Context, Visuals};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

/// Serializable color theme loaded from `themes/<name>.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GuiTheme {
    pub name: String,
    pub dark: bool,
    pub bg: [u8; 3],
    pub panel: [u8; 3],
    pub accent: [u8; 3],
    pub text: [u8; 3],
}

impl Default for GuiTheme {
    fn default() -> Self {
        Self {
            name: "Obsidian Dark".into(),
            dark: true,
            bg: [18, 20, 28],
            panel: [26, 29, 40],
            accent: [78, 242, 232],
            text: [232, 236, 245],
        }
    }
}

impl GuiTheme {
    /// Parse a theme JSON document.
    pub fn parse(raw: &str) -> Result<Self, String> {
        let t: Self = serde_json::from_str(raw).map_err(|e| format!("parse theme: {e}"))?;
        if t.name.trim().is_empty() {
            return Err("theme name must not be empty".into());
        }
        Ok(t)
    }

    /// Apply this theme to an `egui::Context`.
    pub fn apply(&self, ctx: &Context) {
        let mut visuals = if self.dark {
            Visuals::dark()
        } else {
            Visuals::light()
        };
        let bg = Color32::from_rgb(self.bg[0], self.bg[1], self.bg[2]);
        let panel = Color32::from_rgb(self.panel[0], self.panel[1], self.panel[2]);
        let accent = Color32::from_rgb(self.accent[0], self.accent[1], self.accent[2]);
        let text = Color32::from_rgb(self.text[0], self.text[1], self.text[2]);
        visuals.window_fill = bg;
        visuals.panel_fill = panel;
        visuals.override_text_color = Some(text);
        visuals.selection.bg_fill = accent;
        ctx.set_visuals(visuals);
    }
}

/// Candidate directories containing `themes/*.json`.
pub fn theme_dirs() -> Vec<PathBuf> {
    let mut dirs = vec![PathBuf::from("themes")];
    if let Ok(home) = std::env::var("HOME") {
        dirs.push(PathBuf::from(home).join(".config/minebrain/themes"));
    }
    dirs.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../themes"));
    dirs
}

/// Load all valid `.json` themes found across `dirs`; falls back to the built-in default.
pub fn load_themes_from(dirs: &[PathBuf]) -> Vec<GuiTheme> {
    let mut found = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for dir in dirs {
        if let Ok(entries) = fs::read_dir(dir) {
            let mut paths: Vec<PathBuf> = entries
                .filter_map(|e| e.ok().map(|x| x.path()))
                .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("json"))
                .collect();
            paths.sort();
            for p in paths {
                if let Some(t) = load_theme_file(&p)
                    && seen.insert(t.name.clone())
                {
                    found.push(t);
                }
            }
        }
    }
    if found.is_empty() {
        found.push(GuiTheme::default());
    }
    found
}

fn load_theme_file(path: &Path) -> Option<GuiTheme> {
    let raw = fs::read_to_string(path).ok()?;
    GuiTheme::parse(&raw).ok()
}
