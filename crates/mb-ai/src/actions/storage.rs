//! Risk-aware chest storage & persistent base inventory ledger.
//!
//! Before high-risk operations (deep cave mining Y < 0, Nether entry, Blaze/Enderman hunting,
//! End Dragon combat), Mine-Brain deposits spare valuables into a safe chest and records its
//! exact coordinates + item counts in `WorldMemory` so items are never lost to lava/void and
//! can be withdrawn later instead of re-mined from scratch.

use crate::ctl::{CtlClient, CtlError, CtlResult};
use crate::types::{InventorySlot, strip_mc_prefix};
use std::collections::BTreeMap;
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum RiskLevel {
    Low,
    Medium,
    High,
    Extreme,
}

impl RiskLevel {
    pub fn parse(raw: &str) -> Self {
        match raw.to_lowercase().as_str() {
            "low" => Self::Low,
            "medium" | "med" => Self::Medium,
            "extreme" | "boss" | "suicide" => Self::Extreme,
            _ => Self::High,
        }
    }
}

/// Items that are valuable to preserve in safe chests before risky runs.
pub(super) const HIGH_VALUE_MATERIALS: &[&str] = &[
    "diamond",
    "diamond_block",
    "emerald",
    "ancient_debris",
    "netherite_scrap",
    "netherite_ingot",
    "gold_ingot",
    "raw_gold",
    "iron_ingot",
    "raw_iron",
    "blaze_rod",
    "blaze_powder",
    "ender_pearl",
    "ender_eye",
    "obsidian",
    "lapis_lazuli",
    "redstone",
    "ghast_tear",
    "gold_nugget",
    "iron_nugget",
];

pub(super) const MEDIUM_VALUE_MATERIALS: &[&str] = &[
    "diamond",
    "diamond_block",
    "emerald",
    "ancient_debris",
    "netherite_scrap",
    "netherite_ingot",
    "lapis_lazuli",
    "redstone",
];

pub(super) fn tool_tier_score(item: &str) -> i32 {
    if item.starts_with("netherite_") {
        6
    } else if item.starts_with("diamond_") {
        5
    } else if item.starts_with("iron_") {
        4
    } else if item.starts_with("stone_") || item.starts_with("copper_") {
        3
    } else if item.starts_with("golden_") {
        2
    } else if item.starts_with("wooden_") {
        1
    } else {
        0
    }
}

/// Pure, unit-testable risk-based stash selector.
/// Returns `(slot, item, count)` entries to deposit into a safe chest while ALWAYS keeping
/// active combat/survival essentials (best sword, best pickaxe, best axe, shield, food,
/// water bucket, flint_and_steel, bow/arrows, bed, torches, 1 stack of blocks).
pub fn select_items_to_stash(slots: &[InventorySlot], risk: RiskLevel) -> Vec<(i32, String, i32)> {
    if risk == RiskLevel::Low {
        return Vec::new();
    }

    // Identify the single best active pickaxe, sword, and axe so we NEVER stash our active tools.
    let best_pick_slot = slots
        .iter()
        .filter(|s| s.item.ends_with("_pickaxe"))
        .max_by_key(|s| {
            (
                tool_tier_score(&s.item),
                s.remaining_durability.unwrap_or(0),
            )
        })
        .map(|s| s.slot);
    let best_sword_slot = slots
        .iter()
        .filter(|s| s.item.ends_with("_sword"))
        .max_by_key(|s| {
            (
                tool_tier_score(&s.item),
                s.remaining_durability.unwrap_or(0),
            )
        })
        .map(|s| s.slot);
    let best_axe_slot = slots
        .iter()
        .filter(|s| s.item.ends_with("_axe"))
        .max_by_key(|s| {
            (
                tool_tier_score(&s.item),
                s.remaining_durability.unwrap_or(0),
            )
        })
        .map(|s| s.slot);

    let mut out = Vec::new();
    for s in slots {
        if !(0..=35).contains(&s.slot) || s.count <= 0 {
            continue;
        }
        // Keep active primary tools unless Extreme reset.
        if risk != RiskLevel::Extreme
            && (Some(s.slot) == best_pick_slot
                || Some(s.slot) == best_sword_slot
                || Some(s.slot) == best_axe_slot)
        {
            continue;
        }
        // Always keep core survival utilities on hand (unless Extreme).
        let is_core_utility = matches!(
            s.item.as_str(),
            "water_bucket"
                | "bucket"
                | "flint_and_steel"
                | "shield"
                | "golden_boots"
                | "bow"
                | "arrow"
                | "torch"
                | "white_bed"
                | "bed"
        );
        if is_core_utility && risk != RiskLevel::Extreme {
            continue;
        }

        let is_spare_gear = (s.item.ends_with("_pickaxe")
            || s.item.ends_with("_sword")
            || s.item.ends_with("_axe")
            || s.item.ends_with("_helmet")
            || s.item.ends_with("_chestplate")
            || s.item.ends_with("_leggings")
            || s.item.ends_with("_boots"))
            && tool_tier_score(&s.item) >= 4;

        let should_stash = match risk {
            RiskLevel::Low => false,
            RiskLevel::Medium => MEDIUM_VALUE_MATERIALS.contains(&s.item.as_str()) || is_spare_gear,
            RiskLevel::High => HIGH_VALUE_MATERIALS.contains(&s.item.as_str()) || is_spare_gear,
            RiskLevel::Extreme => {
                HIGH_VALUE_MATERIALS.contains(&s.item.as_str())
                    || is_spare_gear
                    || s.item.ends_with("_pickaxe")
                    || s.item.ends_with("_sword")
                    || s.item.ends_with("_axe")
                    || is_core_utility
            }
        };

        if should_stash {
            out.push((s.slot, s.item.clone(), s.count));
        }
    }
    out
}

/// Read container slots (`slot >= 300` or `is_player == false`) from the currently open chest/barrel screen.
pub fn read_open_container_slots(ctl: &dyn CtlClient) -> Vec<(i32, String, i32)> {
    let mut out = Vec::new();
    let raw = ctl
        .run_raw(&["screen"])
        .ok()
        .and_then(|v| v.get("slots").cloned())
        .or_else(|| {
            ctl.run_raw(&["menu"])
                .ok()
                .and_then(|v| v.get("slots").cloned())
        });
    let Some(arr) = raw.and_then(|v| v.as_array().cloned()) else {
        return out;
    };
    for entry in arr {
        let Some(sid) = entry.get("slot").and_then(|x| x.as_i64()) else {
            continue;
        };
        let is_container =
            sid >= 300 || entry.get("is_player").and_then(|x| x.as_bool()) == Some(false);
        if !is_container {
            continue;
        }
        let Some(item_raw) = entry
            .get("item")
            .or_else(|| entry.get("id"))
            .and_then(|x| x.as_str())
        else {
            continue;
        };
        if item_raw.is_empty() || item_raw == "air" || item_raw == "minecraft:air" {
            continue;
        }
        let count = entry.get("count").and_then(|x| x.as_i64()).unwrap_or(1) as i32;
        out.push((sid as i32, strip_mc_prefix(item_raw).to_string(), count));
    }
    out
}

pub(super) fn summarize_container(slots: &[(i32, String, i32)]) -> BTreeMap<String, i32> {
    let mut map = BTreeMap::new();
    for (_, item, count) in slots {
        *map.entry(item.clone()).or_insert(0) += *count;
    }
    map
}

pub(super) fn wait_container_open(ctl: &dyn CtlClient) -> CtlResult<()> {
    for _ in 0..20 {
        let sc = ctl.screen().unwrap_or_else(|_| "playing".into());
        if sc != "playing" {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(75));
    }
    Err(CtlError(
        "Timed out waiting for chest screen to open".into(),
    ))
}

pub use super::storage_stash_valuables_for_risk::*;
