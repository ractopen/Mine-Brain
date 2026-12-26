//! World-keyed persistent `run_state.json`: stores Overworld & Nether portal coordinates,
//! death recovery waypoints, looted natural chests, scanned origins, and base chest ledger
//! keyed by world ID so new worlds NEVER inherit stale coordinates.

use crate::types::BlockPos;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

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
    pub last_death_ts: Option<u64>,
    #[serde(default)]
    pub looted_chests: HashSet<(i32, i32, i32)>,
    #[serde(default)]
    pub scanned_origins: Vec<(i32, i32)>,
    #[serde(default)]
    pub chests: Vec<ChestRecord>,
}

impl WorldRunState {
    /// True if a saved death waypoint is younger than `max_age_secs` (Minecraft drops despawn at 300s).
    pub fn is_death_fresh(&self, max_age_secs: u64) -> bool {
        if self.last_death.is_none() {
            return false;
        }
        let Some(ts) = self.last_death_ts else {
            return false;
        };
        now_unix_secs().saturating_sub(ts) < max_age_secs
    }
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
        let w = self.world_mut(world_id);
        w.last_death = Some((pos.as_array(), dim.to_string()));
        w.last_death_ts = Some(now_unix_secs());
    }

    pub fn clear_last_death(&mut self, world_id: &str) {
        let w = self.world_mut(world_id);
        w.last_death = None;
        w.last_death_ts = None;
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

    #[test]
    fn death_despawn_timer_rejects_old_deaths() {
        let mut st = RunState::default();
        st.set_last_death("W", BlockPos::new(0, 64, 0), "minecraft:overworld");
        assert!(st.world("W").is_death_fresh(285));
        st.world_mut("W").last_death_ts = Some(now_unix_secs().saturating_sub(310));
        assert!(!st.world("W").is_death_fresh(285));
    }
}
