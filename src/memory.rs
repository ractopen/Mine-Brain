//! Persistent per-world memory (`~/.local/state/horizon-mine/world_memory.json`).

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BreakStat {
    pub avg_ticks: f64,
    pub samples: u32,
    pub got_drop: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct WorldData {
    #[serde(default)]
    pub break_stats: HashMap<String, BreakStat>,
    #[serde(default)]
    pub stations: HashMap<String, [i32; 3]>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct WorldMemory {
    #[serde(flatten)]
    pub worlds: HashMap<String, WorldData>,
}

impl WorldMemory {
    pub fn default_path() -> PathBuf {
        let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
        PathBuf::from(home).join(".local/state/horizon-mine/world_memory.json")
    }

    pub fn load(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let text = serde_json::to_string_pretty(&self.worlds)?;
        std::fs::write(path, format!("{text}\n"))
    }

    pub fn record_break(&mut self, world: &str, block: &str, tool: &str, ticks: f64, got_drop: bool) {
        let w = self.worlds.entry(world.to_string()).or_default();
        let key = format!("{block}:{tool}");
        let entry = w.break_stats.entry(key).or_default();
        let n = entry.samples as f64;
        entry.avg_ticks = ((entry.avg_ticks * n + ticks) / (n + 1.0) * 10.0).round() / 10.0;
        entry.samples += 1;
        entry.got_drop = got_drop;
    }
}
