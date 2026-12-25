//! Persistent per-world memory (`~/.local/state/horizon-mine/world_memory.json`).
//! Tracks block-break stats, placed stations, and a live Chest Storage Ledger so Mine-Brain
//! always knows what valuables are stored safely in base chests before risky runs.

use crate::types::InventorySlot;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BreakStat {
    pub avg_ticks: f64,
    pub samples: u32,
    pub got_drop: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ChestRecord {
    pub pos: [i32; 3],
    pub dimension: String,
    pub label: String,
    #[serde(default)]
    pub items: BTreeMap<String, i32>,
    #[serde(default)]
    pub updated_unix_s: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct WorldData {
    #[serde(default)]
    pub break_stats: HashMap<String, BreakStat>,
    #[serde(default)]
    pub stations: HashMap<String, [i32; 3]>,
    #[serde(default)]
    pub chests: Vec<ChestRecord>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct WorldMemory {
    #[serde(flatten)]
    pub worlds: HashMap<String, WorldData>,
}

impl WorldMemory {
    pub fn default_path() -> PathBuf {
        if let Ok(custom) = std::env::var("MINEBRAIN_MEMORY_PATH")
            && !custom.trim().is_empty()
        {
            return PathBuf::from(custom.trim());
        }
        let home = std::env::var("HOME")
            .or_else(|_| std::env::var("USERPROFILE"))
            .unwrap_or_else(|_| ".".into());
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

    pub fn record_break(
        &mut self,
        world: &str,
        block: &str,
        tool: &str,
        ticks: f64,
        got_drop: bool,
    ) {
        let w = self.worlds.entry(world.to_string()).or_default();
        let key = format!("{block}:{tool}");
        let entry = w.break_stats.entry(key).or_default();
        let n = entry.samples as f64;
        entry.avg_ticks = ((entry.avg_ticks * n + ticks) / (n + 1.0) * 10.0).round() / 10.0;
        entry.samples += 1;
        entry.got_drop = got_drop;
    }

    /// Upsert a chest's exact item inventory at `pos` in `dimension`.
    pub fn record_chest(
        &mut self,
        world: &str,
        pos: [i32; 3],
        dimension: &str,
        label: &str,
        items: BTreeMap<String, i32>,
    ) {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let w = self.worlds.entry(world.to_string()).or_default();
        if let Some(existing) = w
            .chests
            .iter_mut()
            .find(|c| c.pos == pos && c.dimension == dimension)
        {
            if !label.is_empty() {
                existing.label = label.to_string();
            }
            existing.items = items;
            existing.updated_unix_s = now;
        } else {
            w.chests.push(ChestRecord {
                pos,
                dimension: dimension.to_string(),
                label: label.to_string(),
                items,
                updated_unix_s: now,
            });
        }
    }

    /// Find all tracked chests in `dimension` holding at least 1 of `item` (highest count first).
    pub fn find_chests_with_item(
        &self,
        world: &str,
        dimension: &str,
        item: &str,
    ) -> Vec<&ChestRecord> {
        let Some(w) = self.worlds.get(world) else {
            return Vec::new();
        };
        let mut hits: Vec<&ChestRecord> = w
            .chests
            .iter()
            .filter(|c| c.dimension == dimension && c.items.get(item).copied().unwrap_or(0) > 0)
            .collect();
        hits.sort_by(|a, b| {
            let ca = a.items.get(item).copied().unwrap_or(0);
            let cb = b.items.get(item).copied().unwrap_or(0);
            cb.cmp(&ca)
        });
        hits
    }

    /// Total count of `item` stored across all tracked chests in `world`.
    pub fn total_stored_item(&self, world: &str, item: &str) -> i32 {
        self.worlds
            .get(world)
            .map(|w| {
                w.chests
                    .iter()
                    .map(|c| c.items.get(item).copied().unwrap_or(0))
                    .sum()
            })
            .unwrap_or(0)
    }

    /// Combined count of `item` across live player inventory + all tracked base chests.
    pub fn total_available_item(&self, world: &str, slots: &[InventorySlot], item: &str) -> i32 {
        let inv: i32 = slots
            .iter()
            .filter(|s| s.item == item)
            .map(|s| s.count)
            .sum();
        inv + self.total_stored_item(world, item)
    }
}
