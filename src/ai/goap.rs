//! Goal-Oriented Action Planning (GOAP) backward-chaining lowest-cost planner (`rules/goap_actions.json`).
//! Given current live inventory/world state + any target goal (e.g. `iron_armor`, `diamond_pickaxe`, `dragon_defeated`),
//! dynamically computes the minimum-time-cost sequence of actions to reach the goal!

use crate::types::InventorySlot;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GoapAction {
    pub id: String,
    pub cost_s: u32,
    #[serde(default)]
    pub requires: HashMap<String, i32>,
    #[serde(default)]
    pub consumes: HashMap<String, i32>,
    #[serde(default)]
    pub produces: HashMap<String, i32>,
    #[serde(default)]
    pub exec: serde_json::Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GoapLibrary {
    pub schema_version: u32,
    pub mc_version: String,
    pub actions: Vec<GoapAction>,
}

#[derive(Debug, Clone)]
pub struct PlannedStep {
    pub action_id: String,
    pub repeat: u32,
    pub total_cost_s: u32,
}

#[derive(Debug, Clone)]
pub struct GoapPlan {
    pub goal: String,
    pub total_cost_s: u32,
    pub steps: Vec<PlannedStep>,
}

impl GoapLibrary {
    pub fn load_default() -> Result<Self, String> {
        let rel = "rules/mc-26.3/goap_actions.json";
        let candidates = [
            PathBuf::from(rel),
            std::env::current_exe()
                .ok()
                .and_then(|p| p.parent().map(|d| d.join(rel)))
                .unwrap_or_default(),
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(rel),
        ];
        for p in candidates {
            if p.is_file() {
                let raw =
                    fs::read_to_string(&p).map_err(|e| format!("read {}: {e}", p.display()))?;
                return serde_json::from_str(&raw)
                    .map_err(|e| format!("parse {}: {e}", p.display()));
            }
        }
        Err(format!("{rel} not found"))
    }

    /// Build normalized GOAP world state from live `InventorySlot`s + armor + offhand.
    pub fn state_from_inventory(
        slots: &[InventorySlot],
        armor: &[(i32, Option<String>)],
        offhand: Option<&str>,
    ) -> BTreeMap<String, i32> {
        let mut state: BTreeMap<String, i32> = BTreeMap::new();
        for s in slots {
            let key = if s.item.ends_with("_log") {
                "oak_log".to_string()
            } else if s.item.ends_with("_planks") {
                "oak_planks".to_string()
            } else if s.item == "cobbled_deepslate" {
                "cobblestone".to_string()
            } else if s.item == "water_bucket" {
                "bucket".to_string()
            } else {
                s.item.clone()
            };
            *state.entry(key).or_insert(0) += s.count;

            if let Some(prefix) = s.item.strip_suffix("_pickaxe") {
                let tier = match prefix {
                    "netherite" => 5,
                    "diamond" => 4,
                    "iron" => 3,
                    "stone" | "copper" => 2,
                    "wooden" | "golden" => 1,
                    _ => 0,
                };
                for t in 1..=tier {
                    *state.entry(format!("pick_tier_{t}")).or_insert(0) = 1;
                }
            }
        }
        if offhand == Some("shield") {
            *state.entry("shield".into()).or_insert(0) += 1;
        }
        let iron_or_better_armor = [500, 501, 502, 503].iter().all(|slot| {
            armor
                .iter()
                .find(|(s, _)| s == slot)
                .and_then(|(_, it)| it.as_deref())
                .map(|it| it.contains("iron") || it.contains("diamond") || it.contains("netherite"))
                .unwrap_or(false)
        });
        if iron_or_better_armor {
            state.insert("iron_armor".into(), 1);
        }
        state
    }

    /// Dynamically plan the lowest-cost sequence of actions from `initial_state` to satisfy `goal_item >= goal_count`.
    pub fn plan(
        &self,
        initial_state: &BTreeMap<String, i32>,
        goal_item: &str,
        goal_count: i32,
    ) -> Result<GoapPlan, String> {
        let mut state = initial_state.clone();
        let mut raw_steps: Vec<(String, u32)> = Vec::new();
        let mut guard = 0;

        self.satisfy(
            &mut state,
            goal_item,
            goal_count,
            &mut raw_steps,
            &mut guard,
        )?;

        // Coalesce consecutive identical actions into `(action_id, repeat, total_cost_s)`.
        let mut steps: Vec<PlannedStep> = Vec::new();
        let mut total_cost_s = 0;
        for (aid, cost) in raw_steps {
            total_cost_s += cost;
            if let Some(last) = steps.last_mut().filter(|s| s.action_id == aid) {
                last.repeat += 1;
                last.total_cost_s += cost;
            } else {
                steps.push(PlannedStep {
                    action_id: aid,
                    repeat: 1,
                    total_cost_s: cost,
                });
            }
        }
        Ok(GoapPlan {
            goal: format!("{goal_item} x{goal_count}"),
            total_cost_s,
            steps,
        })
    }

    fn satisfy(
        &self,
        state: &mut BTreeMap<String, i32>,
        item: &str,
        needed: i32,
        out: &mut Vec<(String, u32)>,
        guard: &mut usize,
    ) -> Result<(), String> {
        while state.get(item).copied().unwrap_or(0) < needed {
            *guard += 1;
            if *guard > 160 {
                return Err(format!(
                    "GOAP planner exceeded step budget solving '{item} >= {needed}'"
                ));
            }
            // Pick the lowest-cost action that produces `item`.
            let Some(best_action) = self
                .actions
                .iter()
                .filter(|a| a.produces.get(item).copied().unwrap_or(0) > 0)
                .min_by_key(|a| a.cost_s)
            else {
                return Err(format!("No GOAP action produces '{item}'"));
            };

            // Recursively satisfy all preconditions (ordered deterministically).
            let mut reqs: Vec<(&String, &i32)> = best_action.requires.iter().collect();
            reqs.sort_by_key(|(k, _)| *k);
            for (req_item, &req_cnt) in reqs {
                if state.get(req_item).copied().unwrap_or(0) < req_cnt {
                    self.satisfy(state, req_item, req_cnt, out, guard)?;
                }
            }

            // Apply consumes & produces to simulated state.
            for (c_item, &c_cnt) in &best_action.consumes {
                let entry = state.entry(c_item.clone()).or_insert(0);
                *entry = (*entry - c_cnt).max(0);
            }
            for (p_item, &p_cnt) in &best_action.produces {
                *state.entry(p_item.clone()).or_insert(0) += p_cnt;
            }
            out.push((best_action.id.clone(), best_action.cost_s));
        }
        Ok(())
    }
}
