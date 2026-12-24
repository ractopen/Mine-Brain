//! Layer-0 hardline game rules (`rules.json`): tool tiers, harvest laws, mob profiles, reflex thresholds.

use mb_core::types::{InventorySlot, strip_mc_prefix};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HarvestRule {
    pub blocks: Vec<String>,
    pub tool_kind: String,
    pub min_tier: String,
    #[serde(default)]
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MobProfile {
    pub sight_m: f64,
    pub threat: f64,
    pub shielded_threat: f64,
    pub ranged_or_blast: bool,
    pub avoid_only: bool,
    #[serde(default)]
    pub counter: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReflexThresholds {
    pub min_hp_abort: f64,
    pub eat_food_at: i32,
    pub eat_hp_at: f64,
    pub creeper_evade_dist: f64,
    pub creeper_ambush_dist: f64,
    pub win_power_ratio: f64,
    pub flee_power_ratio: f64,
    pub nether_evaporates_water: bool,
    pub piglin_pacify_armor: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GameRules {
    pub schema_version: u32,
    pub mc_version: String,
    pub tool_tiers: HashMap<String, u8>,
    pub harvest_rules: Vec<HarvestRule>,
    pub mob_profiles: HashMap<String, MobProfile>,
    pub reflex_thresholds: ReflexThresholds,
}

impl GameRules {
    /// Load hardline rules for the active Minecraft version.
    pub fn load_default() -> Result<Self, String> {
        crate::load_rules(&crate::active_version())
    }

    /// Structural validation of a parsed rule pack.
    pub fn validate(&self) -> Result<(), String> {
        if self.tool_tiers.is_empty() {
            return Err("rules have no tool_tiers".into());
        }
        for r in &self.harvest_rules {
            if r.blocks.is_empty() {
                return Err("harvest rule with no blocks".into());
            }
            if r.tool_kind == "pickaxe" && !self.tool_tiers.contains_key(&r.min_tier) {
                return Err(format!("unknown min_tier '{}'", r.min_tier));
            }
        }
        Ok(())
    }

    pub fn tier_rank(&self, tier_name: &str) -> u8 {
        self.tool_tiers.get(tier_name).copied().unwrap_or(0)
    }

    /// Return the highest pickaxe tier currently present in inventory (`0..35`).
    pub fn best_inventory_pickaxe_tier(&self, slots: &[InventorySlot]) -> u8 {
        let mut best = 0u8;
        for s in slots {
            if let Some(prefix) = s.item.strip_suffix("_pickaxe") {
                best = best.max(self.tier_rank(prefix));
            }
        }
        best
    }

    /// HARDLINE LAW CHECK: Verify whether current inventory is legally allowed to harvest `block`.
    /// Prevents ever mining `diamond_ore` with wood/stone, `iron_ore` with wood, `obsidian` without diamond, etc.
    pub fn check_can_harvest(&self, block: &str, slots: &[InventorySlot]) -> Result<(), String> {
        let clean = strip_mc_prefix(block);
        let Some(rule) = self
            .harvest_rules
            .iter()
            .find(|r| r.blocks.iter().any(|b| b == clean))
        else {
            return Ok(());
        };
        let req_rank = self.tier_rank(&rule.min_tier);
        if req_rank == 0 || rule.tool_kind != "pickaxe" {
            return Ok(());
        }
        let have_rank = self.best_inventory_pickaxe_tier(slots);
        if have_rank < req_rank {
            return Err(format!(
                "HARDLINE RULE BLOCKED: cannot harvest '{clean}' (requires {}_pickaxe, tier {req_rank}; inventory best tier={have_rank}) — {}",
                rule.min_tier, rule.reason
            ));
        }
        Ok(())
    }
}
