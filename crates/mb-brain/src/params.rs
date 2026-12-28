//! Zero-compile hot-reloaded tuning parameters (`params.json`, checked on file `mtime`).

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Params {
    pub tick_ms: u64,
    pub cheat_locate: bool,
    pub min_hp: f64,
    pub creeper_dist: f64,
    pub food_target: i32,
    pub cooked_food_min: i32,
    pub diamond_count: i32,
    pub max_fall: i32,
    pub loot_max_dist: i32,
    /// Save a world checkpoint automatically before dangerous tasks (obsidian lava, Nether, Fortress, End).
    pub auto_checkpoint: bool,
    /// Automatically restore the latest pre-risk checkpoint on unrecoverable death instead of restarting from scratch.
    pub auto_restore_checkpoint: bool,
    /// Horizon world folder name under `~/.local/share/horizon/saves/` used for checkpoints (e.g. `"DragonTest_WS2"`).
    pub checkpoint_world: String,
}

impl Default for Params {
    fn default() -> Self {
        Self {
            tick_ms: 50,
            cheat_locate: true,
            min_hp: 8.0,
            creeper_dist: 6.5,
            food_target: 12,
            cooked_food_min: 8,
            diamond_count: 5,
            max_fall: 3,
            loot_max_dist: 80,
            auto_checkpoint: false,
            auto_restore_checkpoint: true,
            checkpoint_world: String::new(),
        }
    }
}

pub struct ParamWatcher {
    path: PathBuf,
    last_mtime: Option<SystemTime>,
    pub current: Params,
}

impl ParamWatcher {
    pub fn load_default() -> Self {
        let path = std::env::var("MINEBRAIN_PARAMS")
            .map(PathBuf::from)
            .ok()
            .filter(|p| p.is_file())
            .or_else(|| {
                let local = PathBuf::from("params.json");
                local.is_file().then_some(local)
            })
            .or_else(|| {
                std::env::var("HOME")
                    .ok()
                    .map(|h| PathBuf::from(h).join(".config/minebrain/params.json"))
                    .filter(|p| p.is_file())
            })
            .unwrap_or_else(|| PathBuf::from("params.json"));
        Self::load(path)
    }

    pub fn load(path: PathBuf) -> Self {
        let mtime = fs::metadata(&path).and_then(|m| m.modified()).ok();
        let current = read_params(&path).unwrap_or_default();
        Self {
            path,
            last_mtime: mtime,
            current,
        }
    }

    /// Check file `mtime` (~1us syscall); hot-reloads `params.json` with 0ms compile time on edit!
    pub fn reload_if_changed(&mut self) -> bool {
        let Ok(mtime) = fs::metadata(&self.path).and_then(|m| m.modified()) else {
            return false;
        };
        if self.last_mtime == Some(mtime) {
            return false;
        }
        if let Some(p) = read_params(&self.path) {
            self.last_mtime = Some(mtime);
            self.current = p;
            println!(
                "[Params] Hot-reloaded {} (0ms compile)",
                self.path.display()
            );
            return true;
        }
        false
    }
}

fn read_params(path: &Path) -> Option<Params> {
    let raw = fs::read_to_string(path).ok()?;
    serde_json::from_str(&raw).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn params_parse_partial_json_with_defaults() {
        let p: Params = serde_json::from_str(
            r#"{"diamond_count": 5, "min_hp": 10.0, "auto_checkpoint": true, "checkpoint_world": "TestWorld"}"#,
        )
        .expect("partial params parse");
        assert_eq!(p.diamond_count, 5);
        assert_eq!(p.min_hp, 10.0);
        assert_eq!(p.food_target, 12);
        assert!(p.auto_checkpoint);
        assert!(p.auto_restore_checkpoint);
        assert_eq!(p.checkpoint_world, "TestWorld");
    }
}
