//! Tool-aware block-break costs derived from the Layer-0 harvest rules.

use mb_core::types::InventorySlot;
use mb_rules::GameRules;

/// Blocks that can never be broken in survival.
const UNBREAKABLE: &[&str] = &[
    "bedrock",
    "barrier",
    "end_portal_frame",
    "end_portal",
    "nether_portal",
    "command_block",
    "structure_block",
    "jigsaw",
];

/// Decides whether and how expensively a block may be mined with the current inventory.
#[derive(Debug, Clone)]
pub struct MiningPolicy {
    rules: GameRules,
    slots: Vec<InventorySlot>,
    /// Cost assumed for solid blocks whose name is unknown.
    pub default_cost: f64,
}

impl MiningPolicy {
    pub fn new(rules: GameRules, slots: Vec<InventorySlot>) -> Self {
        Self {
            rules,
            slots,
            default_cost: 4.0,
        }
    }

    /// Base effort of breaking a block, before tool bonuses.
    fn base_cost(name: &str) -> f64 {
        match name {
            "dirt" | "grass_block" | "sand" | "gravel" | "clay" | "snow_block" | "netherrack" => {
                1.0
            }
            n if n.ends_with("_leaves") => 0.8,
            n if n.ends_with("_log") || n.ends_with("_planks") => 2.5,
            "obsidian" | "crying_obsidian" | "ancient_debris" => 25.0,
            n if n.ends_with("_ore") => 5.0,
            _ => 3.0,
        }
    }

    /// Cost of mining `name`, or `None` when it is unbreakable or the inventory is not allowed
    /// to harvest it (for example iron ore with a wooden pickaxe).
    pub fn cost(&self, name: Option<&str>) -> Option<f64> {
        let Some(name) = name else {
            return Some(self.default_cost);
        };
        if UNBREAKABLE.contains(&name) {
            return None;
        }
        if self.rules.check_can_harvest(name, &self.slots).is_err() {
            return None;
        }
        let rank = f64::from(self.rules.best_inventory_pickaxe_tier(&self.slots).min(5));
        let base = Self::base_cost(name);
        // Better pickaxes speed up stone-like blocks; soft blocks are unaffected.
        let factor = if base >= 3.0 { 1.0 - 0.1 * rank } else { 1.0 };
        Some((base * factor).max(1.0))
    }
}
