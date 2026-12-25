//! tools (continued): items split to keep files small.

use super::tools::*;
use crate::types::{InventorySlot, effective_durability, strip_mc_prefix};

/// Score-based pickaxe decision calculator: balances mining speed against durability & material scarcity.
/// - In X-Ray / fast-burn mode (`xray_fast_burn = true`), iron & diamonds are cheap to replenish, so ALWAYS use
///   the fastest valid pickaxe (`diamond_pickaxe` -> `iron_pickaxe`) with zero scarcity penalty!
/// - In legit mode (`xray_fast_burn = false`), preserves nearly-worn diamond/iron picks when replacement mats are scarce.
pub fn pick_economical_pickaxe<'a>(
    slots: &'a [InventorySlot],
    block_name: &str,
    spare_iron: i32,
    spare_diamonds: i32,
    xray_fast_burn: bool,
) -> Option<&'a str> {
    let clean = strip_mc_prefix(block_name);
    let min_tier: u8 = if matches!(
        clean,
        "obsidian" | "crying_obsidian" | "ancient_debris" | "respawn_anchor"
    ) {
        4 // diamond+
    } else if clean.contains("diamond_ore")
        || clean.contains("gold_ore")
        || clean.contains("emerald_ore")
        || clean.contains("redstone_ore")
    {
        3 // iron+
    } else if clean.contains("iron_ore")
        || clean.contains("copper_ore")
        || clean.contains("lapis_ore")
    {
        2 // stone+
    } else {
        1 // wooden+
    };

    let mut best: Option<(f64, &'a str)> = None;
    for s in slots
        .iter()
        .filter(|s| (0..=8).contains(&s.slot) && PICKAXES.contains(&s.item.as_str()))
    {
        let (tier, speed): (u8, f64) = match s.item.as_str() {
            "netherite_pickaxe" => (5, 9.0),
            "diamond_pickaxe" => (4, 8.0),
            "iron_pickaxe" => (3, 6.0),
            "copper_pickaxe" => (2, 5.0),
            "stone_pickaxe" => (2, 4.0),
            "golden_pickaxe" => (1, 12.0),
            "wooden_pickaxe" => (1, 2.0),
            _ => continue,
        };
        if tier < min_tier {
            continue;
        }
        let dur = effective_durability(s).unwrap_or(999);
        if dur <= 2 {
            continue;
        }
        let ench_speed: f64 = s
            .enchantments
            .iter()
            .filter(|(n, _)| strip_mc_prefix(n) == "efficiency")
            .map(|(_, lvl)| (*lvl * *lvl + 1) as f64 * 0.4)
            .sum();

        let scarcity_penalty = if xray_fast_burn {
            if s.item == "golden_pickaxe" {
                10.0
            } else {
                0.0
            }
        } else {
            match s.item.as_str() {
                "diamond_pickaxe" | "netherite_pickaxe"
                    if min_tier < 4 && dur <= 120 && spare_diamonds < 3 =>
                {
                    6.0
                }
                "iron_pickaxe" if min_tier < 3 && dur <= 40 && spare_iron < 3 => 3.5,
                "golden_pickaxe" => 10.0,
                _ => 0.0,
            }
        };

        let score = speed + ench_speed - scarcity_penalty;
        if best.is_none_or(|(bs, _)| score > bs) {
            best = Some((score, s.item.as_str()));
        }
    }
    best.map(|(_, name)| name)
        .or_else(|| pick_best_tool_in_hotbar(slots, "pickaxe"))
}

/// Return true if upgrading/crafting an iron tool is estimated faster than finishing with `current_tool`.
pub fn should_upgrade_to_iron(
    remaining_blocks: i32,
    mode: &str,
    current_tool: Option<&str>,
    iron_ingots: i32,
    raw_iron: i32,
    sprint: bool,
) -> bool {
    let cur = current_tool.map(strip_mc_prefix).unwrap_or("fist");
    if cur.starts_with("iron_") || cur.starts_with("diamond_") || cur.starts_with("netherite_") {
        return false;
    }
    if iron_ingots < 3 && (iron_ingots + raw_iron) < 3 {
        return false;
    }
    let upgrade_cost_s: u64 = if iron_ingots >= 3 { 5 } else { 35 };
    let eta_cur = estimate_task_seconds(remaining_blocks, 8.0, mode, Some(cur), sprint);
    let eta_iron = estimate_task_seconds(remaining_blocks, 8.0, mode, Some("iron_pickaxe"), sprint)
        + upgrade_cost_s;
    eta_iron < eta_cur
}

/// Select the right hotbar tool for the currently looked-at block (`shovel`/`axe`/`pickaxe`),
/// falling back to `fallback_kind` when `looking_at` is empty or hand-breakable.
/// Preserves throwaway building blocks when Baritone is not actively mining (so pillaring/bridging works).
pub fn select_tool_for_looking(
    ctl: &dyn crate::ctl::CtlClient,
    slots: &[InventorySlot],
    fallback_kind: Option<&str>,
) {
    let Ok(st) = ctl.state() else {
        return;
    };
    let held_is_building_block = st.held.as_deref().is_some_and(|h| {
        matches!(
            h,
            "cobblestone"
                | "cobbled_deepslate"
                | "dirt"
                | "netherrack"
                | "stone"
                | "sandstone"
                | "andesite"
                | "diorite"
                | "granite"
                | "tuff"
                | "oak_planks"
                | "birch_planks"
                | "spruce_planks"
        )
    });
    if held_is_building_block && !st.mining {
        return;
    }
    let target_kind = ctl
        .looking_at()
        .ok()
        .flatten()
        .map(|(_, blk)| tool_type_for_block(&blk, "hand"))
        .filter(|&k| k != "hand")
        .or(fallback_kind);
    let Some(kind) = target_kind else {
        return;
    };
    let Some(best) = pick_best_tool_in_hotbar(slots, kind) else {
        return;
    };
    if st.held.as_deref() != Some(best) {
        let _ = ctl.select(best);
    }
}
