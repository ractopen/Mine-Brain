//! Baritone `ToolSet`-style tool selection, durability filtering, and cost-benefit crafting logic.

use crate::memory::WorldMemory;
use crate::types::{InventorySlot, Preset, effective_durability, strip_mc_prefix};

pub const PICKAXES: &[&str] = &[
    "netherite_pickaxe",
    "diamond_pickaxe",
    "iron_pickaxe",
    "copper_pickaxe",
    "stone_pickaxe",
    "golden_pickaxe",
    "wooden_pickaxe",
];
pub const AXES: &[&str] = &[
    "netherite_axe",
    "diamond_axe",
    "iron_axe",
    "copper_axe",
    "stone_axe",
    "golden_axe",
    "wooden_axe",
];
pub const SHOVELS: &[&str] = &[
    "netherite_shovel",
    "diamond_shovel",
    "iron_shovel",
    "copper_shovel",
    "stone_shovel",
    "golden_shovel",
    "wooden_shovel",
];
pub const SWORDS: &[&str] = &[
    "netherite_sword",
    "diamond_sword",
    "iron_sword",
    "copper_sword",
    "stone_sword",
    "golden_sword",
    "wooden_sword",
];

pub fn tiers_for(tool_type: &str) -> &'static [&'static str] {
    match tool_type {
        "pickaxe" => PICKAXES,
        "axe" => AXES,
        "shovel" => SHOVELS,
        "sword" => SWORDS,
        _ => &[],
    }
}

/// Pick the best healthy tool in hotbar (0..8) for `tool_type`, factoring in tier, efficiency/fortune, and unbreaking durability.
pub fn pick_best_tool_in_hotbar<'a>(
    slots: &'a [InventorySlot],
    tool_type: &str,
) -> Option<&'a str> {
    let tiers = tiers_for(tool_type);
    let mut candidates: Vec<(i32, &InventorySlot)> = Vec::new();
    for (rank, &tier) in tiers.iter().enumerate() {
        for s in slots
            .iter()
            .filter(|s| (0..=8).contains(&s.slot) && s.item == tier)
        {
            let eff_dur = effective_durability(s).unwrap_or(999);
            let tier_score = ((tiers.len() - rank) as i32) * 100;
            let ench_bonus: i32 = s
                .enchantments
                .iter()
                .map(|(n, lvl)| match strip_mc_prefix(n) {
                    "efficiency" => lvl * 15,
                    "fortune" => lvl * 20,
                    "mending" => 25,
                    "unbreaking" => lvl * 10,
                    _ => 0,
                })
                .sum();
            let health_bonus = if eff_dur <= 2 { -1000 } else { 0 };
            candidates.push((tier_score + ench_bonus + health_bonus, s));
        }
    }
    candidates.sort_by_key(|c| std::cmp::Reverse(c.0));
    candidates.first().map(|(_, s)| s.item.as_str())
}

/// Return true if the active tool in `slots` has low effective durability (`<= threshold`) and no healthy spare exists.
pub fn tool_will_break_soon(slots: &[InventorySlot], tool_type: &str, threshold: i32) -> bool {
    let tiers = tiers_for(tool_type);
    let mut best_dur: Option<i32> = None;
    for &tier in tiers {
        for s in slots
            .iter()
            .filter(|s| (0..=35).contains(&s.slot) && s.item == tier)
        {
            let d = effective_durability(s).unwrap_or(999);
            best_dur = Some(best_dur.map_or(d, |cur| cur.max(d)));
        }
    }
    matches!(best_dur, Some(d) if d <= threshold)
}

/// Determine optimal tool category for a specific MC 26.3 block.
pub fn tool_type_for_block<'a>(block_name: &str, default_tool: &'a str) -> &'a str {
    let clean = strip_mc_prefix(block_name);
    if matches!(
        clean,
        "dirt"
            | "grass_block"
            | "coarse_dirt"
            | "rooted_dirt"
            | "podzol"
            | "mycelium"
            | "sand"
            | "red_sand"
            | "gravel"
            | "clay"
            | "soul_sand"
            | "soul_soil"
            | "mud"
            | "muddy_mangrove_roots"
            | "snow"
            | "snow_block"
            | "powder_snow"
    ) {
        "shovel"
    } else if clean.ends_with("_log")
        || clean.ends_with("_wood")
        || clean.ends_with("_planks")
        || clean.ends_with("_stem")
        || clean.ends_with("_hyphae")
        || clean.ends_with("_door")
    {
        "axe"
    } else if clean == "cobweb" {
        "sword"
    } else {
        default_tool
    }
}

/// Cost-benefit check: should we craft a missing tool or just break with fist/fallback?
pub fn should_craft_tool(
    preset: &Preset,
    memory: &WorldMemory,
    world_key: &str,
    tool_type: &str,
    remaining_blocks: i32,
) -> bool {
    if !(preset.auto_craft_tools && preset.auto_inventory) {
        return false;
    }
    let is_primary = tool_type == preset.tool_type;
    match tool_type {
        "pickaxe" => remaining_blocks >= 1,
        "axe" => (is_primary && remaining_blocks >= 2) || remaining_blocks >= 4,
        "shovel" => {
            if let Some(w) = memory.worlds.get(world_key) {
                for blk in &preset.blocks {
                    let key = format!("{}:fist", strip_mc_prefix(blk));
                    if let Some(st) = w.break_stats.get(&key)
                        && (st.avg_ticks >= 25.0 || !st.got_drop)
                    {
                        return remaining_blocks >= 2;
                    }
                }
            }
            (is_primary && remaining_blocks >= 4) || remaining_blocks >= 8
        }
        _ => false,
    }
}

pub const FOODS: &[&str] = &[
    "cooked_beef",
    "cooked_porkchop",
    "cooked_mutton",
    "cooked_chicken",
    "cooked_salmon",
    "cooked_cod",
    "bread",
    "baked_potato",
    "golden_carrot",
    "apple",
    "carrot",
    "melon_slice",
];

/// Return true if any configured food is present in the player's inventory/hotbar.
pub fn has_food_in_inventory(slots: &[InventorySlot]) -> bool {
    slots
        .iter()
        .any(|s| (0..=35).contains(&s.slot) && FOODS.contains(&s.item.as_str()))
}

/// Hunger-aware sprint calculator: conserves hunger when food is low and no spare food is carried.
pub fn should_sprint(
    food: i32,
    health: f64,
    has_food_in_bag: bool,
    distance: f64,
    auto_sprint: bool,
) -> bool {
    if !auto_sprint || food <= 6 || distance <= 2.0 {
        return false;
    }
    if !has_food_in_bag && (food <= 10 || (health < 16.0 && food <= 12)) {
        return false;
    }
    true
}

/// Hunger-aware sprint-jump calculator: avoids burning last hunger points on jumps.
pub fn should_sprint_jump(
    food: i32,
    health: f64,
    has_food_in_bag: bool,
    auto_sprint: bool,
) -> bool {
    if !auto_sprint || food <= 7 {
        return false;
    }
    if !has_food_in_bag && (food <= 12 || (health < 18.0 && food <= 14)) {
        return false;
    }
    true
}

/// Estimate remaining task duration in seconds based on mode, tool tier, and average target distance.
pub fn estimate_task_seconds(
    remaining_blocks: i32,
    avg_dist: f64,
    mode: &str,
    tool_name: Option<&str>,
    sprint: bool,
) -> u64 {
    if remaining_blocks <= 0 {
        return 0;
    }
    let speed_bps = if sprint { 5.4 } else { 4.1 };
    let break_s = match tool_name.map(strip_mc_prefix).unwrap_or("fist") {
        t if t.starts_with("netherite_") || t.starts_with("diamond_") => 0.45,
        t if t.starts_with("iron_") || t.starts_with("copper_") => 0.65,
        t if t.starts_with("stone_") => 0.95,
        t if t.starts_with("wooden_") => 1.35,
        _ => 2.5,
    };
    let per_block_overhead = if mode == "xray_tunnel" { 3.2 } else { 0.8 };
    let walk_s = (avg_dist.max(1.0) / speed_bps).min(8.0);
    let total = (remaining_blocks as f64) * (break_s + per_block_overhead + walk_s * 0.5);
    total.round().max(1.0) as u64
}

/// Format seconds into a compact human-readable ETA (e.g. `~45s` or `~2m 15s`).
pub fn format_eta(seconds: u64) -> String {
    if seconds < 60 {
        format!("~{seconds}s")
    } else {
        format!("~{}m {}s", seconds / 60, seconds % 60)
    }
}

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
