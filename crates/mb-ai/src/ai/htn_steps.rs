//! Declarative, cross-platform JSON task engine (`tasks/*.json`) with `if`/`else` branching,
//! `skip_if` guards, Baritone + `horizon-ctl` execution, and full telemetry logging.
//! (data model and JSON loaders; execution lives in `htn_runner.rs`).

use crate::ctl::{CtlError, CtlResult};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskSpec {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub next: Option<String>,
    #[serde(default)]
    pub skip_if: Option<Condition>,
    pub steps: Vec<Step>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Condition {
    ItemSumGte { items: Vec<String>, count: i32 },
    ItemSumLt { items: Vec<String>, count: i32 },
    DimensionIs(String),
    HasOffhand(String),
    HasFullArmorTier(String),
    BlockNearby { block: String, radius: i32 },
    CheatLocateEnabled(bool),
    IsDaytime,
    IsNighttime,
    All(Vec<Condition>),
    Any(Vec<Condition>),
    Not(Box<Condition>),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Step {
    Branch {
        #[serde(rename = "if")]
        cond: Condition,
        then: Vec<Step>,
        #[serde(default, rename = "else")]
        otherwise: Vec<Step>,
    },
    Action(ActionStep),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum ActionStep {
    CloseScreen,
    Organize,
    ClearDeathWp,
    ConfigureSurvival {
        #[serde(default)]
        legit_mine: bool,
    },
    ConfigureNether,
    Baritone {
        cmd: String,
    },
    Surface {
        #[serde(default = "default_surface_y")]
        min_y: i32,
        #[serde(default = "default_timeout")]
        timeout_s: u64,
    },
    Descend {
        #[serde(default = "default_descend_y")]
        max_y: i32,
        #[serde(default = "default_timeout")]
        timeout_s: u64,
    },
    Bmine {
        target_count: i32,
        count_items: Vec<String>,
        blocks: Vec<String>,
        #[serde(default = "default_timeout")]
        timeout_s: u64,
    },
    Bgoto {
        x: i32,
        y: i32,
        z: i32,
        #[serde(default = "default_timeout")]
        timeout_s: u64,
    },
    Craft {
        recipe: String,
        #[serde(default = "default_one")]
        repeat: usize,
    },
    Smelt {
        item: String,
        #[serde(default = "default_smelt_wait")]
        wait_s: u64,
    },
    HuntUntil {
        mobs: Vec<String>,
        count_items: Vec<String>,
        target_count: i32,
        #[serde(default = "default_attempts")]
        max_attempts: usize,
    },
    LocateAndGoto {
        kind: String,
        target: String,
        #[serde(default = "default_timeout")]
        timeout_s: u64,
    },
    Collect {
        #[serde(default = "default_collect_radius")]
        radius: i32,
    },
    BuildNetherPortal,
    UseItem {
        item: String,
    },
    StashValuables {
        #[serde(default = "default_risk")]
        risk: String,
        #[serde(default = "default_chest_label")]
        label: String,
    },
    WithdrawItem {
        item: String,
        #[serde(default = "default_one_i32")]
        count: i32,
    },
    LootNearbyStructures {
        #[serde(default = "default_low_risk")]
        max_risk: String,
        #[serde(default = "default_loot_dist")]
        max_distance: i32,
        #[serde(default = "default_loot_timeout")]
        timeout_s: u64,
    },
    LogNote {
        message: String,
    },
}

fn default_timeout() -> u64 {
    360
}
fn default_surface_y() -> i32 {
    63
}
fn default_descend_y() -> i32 {
    58
}
fn default_one() -> usize {
    1
}
fn default_one_i32() -> i32 {
    1
}
fn default_risk() -> String {
    "high".into()
}
fn default_low_risk() -> String {
    "low".into()
}
fn default_loot_dist() -> i32 {
    120
}
fn default_loot_timeout() -> u64 {
    90
}
fn default_chest_label() -> String {
    "base".into()
}
fn default_smelt_wait() -> u64 {
    45
}
fn default_attempts() -> usize {
    15
}
fn default_collect_radius() -> i32 {
    10
}

/// Discover the `tasks/` directory (relative to current dir, exe dir, or build-time manifest dir).
pub fn find_tasks_dir() -> PathBuf {
    let candidates = [
        PathBuf::from("tasks"),
        std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.join("tasks")))
            .unwrap_or_default(),
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tasks"),
    ];
    for c in candidates {
        if c.is_dir() {
            return c;
        }
    }
    PathBuf::from("tasks")
}

/// List all `.json` task specs sorted by filename.
pub fn list_json_tasks(dir: &Path) -> Vec<TaskSpec> {
    let Ok(rd) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut paths: Vec<PathBuf> = rd
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("json"))
        .collect();
    paths.sort();
    paths
        .into_iter()
        .filter_map(|p| fs::read_to_string(p).ok())
        .filter_map(|raw| serde_json::from_str::<TaskSpec>(&raw).ok())
        .collect()
}

/// Load a task JSON by exact id, filename, or prefix (e.g. `"00"`, `"00_get_wood"`, `"get_wood"`).
pub fn load_task_spec(dir: &Path, query: &str) -> CtlResult<TaskSpec> {
    let clean = query.trim_end_matches(".json");
    let tasks = list_json_tasks(dir);
    tasks
        .iter()
        .find(|t| t.id == clean)
        .or_else(|| {
            tasks
                .iter()
                .find(|t| t.id.starts_with(clean) || t.id.contains(clean))
        })
        .cloned()
        .ok_or_else(|| {
            CtlError(format!(
                "JSON task '{query}' not found in {}",
                dir.display()
            ))
        })
}
