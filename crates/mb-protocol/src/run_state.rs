//! World-keyed persistent `run_state.json`: stores Overworld & Nether portal coordinates,
//! death recovery waypoints, looted natural chests, scanned origins, and base chest ledger
//! keyed by world ID so new worlds NEVER inherit stale coordinates.

use crate::types::BlockPos;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ChestRecord {
    pub pos: [i32; 3],
    pub dimension: String,
    pub label: String,
    #[serde(default)]
    pub items: BTreeMap<String, i32>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct WorldRunState {
    #[serde(default)]
    pub overworld_portal: Option<[i32; 3]>,
    #[serde(default)]
    pub nether_portal: Option<[i32; 3]>,
    #[serde(default)]
    pub last_death: Option<([i32; 3], String)>,
    #[serde(default)]
    pub looted_chests: HashSet<(i32, i32, i32)>,
    #[serde(default)]
    pub scanned_origins: Vec<(i32, i32)>,
    #[serde(default)]
    pub chests: Vec<ChestRecord>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RunState {
    #[serde(flatten)]
    pub worlds: HashMap<String, WorldRunState>,
}

impl RunState {
    pub fn default_path() -> PathBuf {
        if let Ok(p) = std::env::var("MINEBRAIN_MEMORY_PATH") {
            let trimmed = p.trim();
            if !trimmed.is_empty() {
                return PathBuf::from(trimmed);
            }
        }
        let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
        PathBuf::from(home).join(".local/state/horizon-mine/run_state.json")
    }

    pub fn load(path: &Path) -> Self {
        fs::read_to_string(path)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) {
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(raw) = serde_json::to_string_pretty(&self.worlds) {
            let _ = fs::write(path, raw);
        }
    }

    pub fn world(&self, world_id: &str) -> WorldRunState {
        self.worlds.get(world_id).cloned().unwrap_or_default()
    }

    pub fn world_mut(&mut self, world_id: &str) -> &mut WorldRunState {
        self.worlds.entry(world_id.to_string()).or_default()
    }

    pub fn set_nether_portal(&mut self, world_id: &str, pos: BlockPos) {
        self.world_mut(world_id).nether_portal = Some(pos.as_array());
    }

    pub fn set_overworld_portal(&mut self, world_id: &str, pos: BlockPos) {
        self.world_mut(world_id).overworld_portal = Some(pos.as_array());
    }

    pub fn set_last_death(&mut self, world_id: &str, pos: BlockPos, dim: &str) {
        self.world_mut(world_id).last_death = Some((pos.as_array(), dim.to_string()));
    }

    pub fn clear_last_death(&mut self, world_id: &str) {
        self.world_mut(world_id).last_death = None;
    }

    pub fn mark_chest_looted(&mut self, world_id: &str, pos: BlockPos) {
        self.world_mut(world_id)
            .looted_chests
            .insert((pos.x, pos.y, pos.z));
    }

    pub fn is_chest_looted(&self, world_id: &str, pos: BlockPos) -> bool {
        self.worlds
            .get(world_id)
            .is_some_and(|w| w.looted_chests.contains(&(pos.x, pos.y, pos.z)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn world_keyed_state_isolates_worlds() {
        let mut st = RunState::default();
        let p = BlockPos::new(10, 64, -20);
        st.mark_chest_looted("WorldA", p);
        assert!(st.is_chest_looted("WorldA", p));
        assert!(!st.is_chest_looted("WorldB", p));
    }
}
