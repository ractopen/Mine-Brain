//! Compact Minecraft 1.21-26.4 item, harvest-tier, tool, food, wood, and recipe tables.

use mb_protocol::types::{InventorySlot, clean_block_name, strip_mc_prefix};

/// All 9 vanilla overworld log types (prevents Savanna/Jungle/Cherry/Mangrove/Pale Garden soft-locks).
pub const ALL_LOGS: &[&str] = &[
    "oak_log",
    "birch_log",
    "spruce_log",
    "dark_oak_log",
    "acacia_log",
    "jungle_log",
    "cherry_log",
    "mangrove_log",
    "pale_oak_log",
    "stripped_oak_log",
    "stripped_birch_log",
    "stripped_spruce_log",
    "stripped_oak_wood",
    "stripped_birch_wood",
    "stripped_spruce_wood",
];

pub const ALL_PLANKS: &[&str] = &[
    "oak_planks",
    "birch_planks",
    "spruce_planks",
    "dark_oak_planks",
    "acacia_planks",
    "jungle_planks",
    "cherry_planks",
    "mangrove_planks",
    "pale_oak_planks",
];

pub const STONE_MATS: &[&str] = &["cobblestone", "cobbled_deepslate", "blackstone"];

pub const FUELS: &[&str] = &[
    "coal",
    "charcoal",
    "oak_planks",
    "birch_planks",
    "spruce_planks",
    "dark_oak_planks",
    "acacia_planks",
    "jungle_planks",
    "cherry_planks",
    "mangrove_planks",
    "pale_oak_planks",
    "oak_log",
    "birch_log",
    "spruce_log",
    "dark_oak_log",
    "acacia_log",
    "jungle_log",
    "cherry_log",
    "mangrove_log",
    "pale_oak_log",
    "stick",
];

/// Cooked / high-saturation foods ranked strictly above raw foods.
pub const COOKED_FOODS: &[&str] = &[
    "golden_carrot",
    "cooked_beef",
    "cooked_porkchop",
    "cooked_mutton",
    "cooked_salmon",
    "cooked_chicken",
    "cooked_cod",
    "baked_potato",
    "bread",
    "cooked_rabbit",
    "golden_apple",
    "apple",
    "melon_slice",
    "sweet_berries",
    "carrot",
];

pub const RAW_MEATS: &[&str] = &["beef", "porkchop", "mutton", "chicken", "rabbit"];

pub const THROWAWAY_BLOCKS: &[&str] = &[
    "cobblestone",
    "cobbled_deepslate",
    "netherrack",
    "dirt",
    "stone",
    "deepslate",
    "tuff",
    "andesite",
    "diorite",
    "granite",
];

const TIER3_BLOCKS: &str = "diamond_ore deepslate_diamond_ore diamond_block gold_ore \
    deepslate_gold_ore gold_block raw_gold_block redstone_ore deepslate_redstone_ore \
    emerald_ore deepslate_emerald_ore emerald_block";

const TIER2_BLOCKS: &str = "iron_ore deepslate_iron_ore iron_block raw_iron_block lapis_ore \
    deepslate_lapis_ore lapis_block copper_ore deepslate_copper_ore copper_block \
    raw_copper_block";

const TIER1_BLOCKS: &str = "stone cobblestone deepslate cobbled_deepslate granite diorite \
    andesite tuff calcite basalt smooth_basalt polished_basalt blackstone gilded_blackstone \
    chiseled_polished_blackstone sandstone red_sandstone dripstone_block coal_ore \
    deepslate_coal_ore coal_block redstone_block bone_block furnace netherrack stone_bricks \
    iron_bars spawner lantern soul_lantern";

const HOE_BLOCKS: &str =
    "nether_wart_block warped_wart_block shroomlight hay_block dried_kelp_block";

const SHOVEL_BLOCKS: &str = "dirt grass_block sand red_sand gravel clay soul_sand soul_soil \
    mud mycelium podzol snow_block";

/// Max durability for vanilla Minecraft tools (`0` if item is not a damageable tool).
pub fn tool_max_damage(item: &str) -> i32 {
    let b = strip_mc_prefix(item);
    if b == "shears" {
        return 238;
    }
    match b.split('_').next().unwrap_or("") {
        "wooden" => 59,
        "golden" => 32,
        "stone" => 131,
        "copper" => 190,
        "iron" => 250,
        "diamond" => 1561,
        "netherite" => 2031,
        _ => 0,
    }
}

fn remaining_durability(s: &InventorySlot) -> i32 {
    let max_d = tool_max_damage(&s.item);
    if max_d > 0 {
        max_d - s.damage
    } else {
        i32::MAX
    }
}

/// Pickaxe harvest tier (`0` = none, `1` = wood/gold, `2` = stone/copper, `3` = iron, `4` = diamond/netherite).
pub fn pickaxe_tier(item: &str) -> u8 {
    match strip_mc_prefix(item) {
        "netherite_pickaxe" | "diamond_pickaxe" => 4,
        "iron_pickaxe" => 3,
        "stone_pickaxe" | "copper_pickaxe" => 2,
        "wooden_pickaxe" | "golden_pickaxe" => 1,
        _ => 0,
    }
}

pub fn required_pickaxe_tier(block: &str) -> u8 {
    let b = clean_block_name(block);
    let has = |list: &str| list.split_whitespace().any(|w| w == b);
    if matches!(
        b,
        "obsidian" | "crying_obsidian" | "ancient_debris" | "respawn_anchor" | "netherite_block"
    ) {
        4
    } else if has(TIER3_BLOCKS) {
        3
    } else if has(TIER2_BLOCKS) {
        2
    } else if has(TIER1_BLOCKS)
        || b == "terracotta"
        || b.ends_with("_terracotta")
        || b.ends_with("_concrete")
        || b.ends_with("_bricks")
        || b.ends_with("_wall")
        || b.starts_with("polished_")
        || b.starts_with("cracked_polished_blackstone")
        || b.starts_with("smooth_")
        || b.starts_with("mossy_")
        || b.starts_with("prismarine")
        || b.starts_with("quartz_")
        || b.contains("nether_brick")
        || b.starts_with("end_stone")
        || matches!(
            b,
            "bricks"
                | "magma_block"
                | "nether_gold_ore"
                | "nether_quartz_ore"
                | "amethyst_block"
                | "packed_ice"
                | "blue_ice"
        )
    {
        1
    } else {
        0
    }
}

/// Hardline rule: returns `true` only if `slots` contain a pickaxe capable of dropping `block`.
pub fn can_harvest(block: &str, slots: &[InventorySlot]) -> bool {
    let req = required_pickaxe_tier(block);
    let best = slots
        .iter()
        .filter(|s| s.count > 0)
        .map(|s| pickaxe_tier(&s.item))
        .max()
        .unwrap_or(0);
    req == 0 || best >= req
}

/// Best tool class (`"pickaxe"`, `"axe"`, `"shovel"`, `"sword"`, `"hoe"`) for mining `block`.
pub fn tool_kind_for_block(block: &str) -> Option<&'static str> {
    let b = clean_block_name(block);
    if b == "cobweb" {
        Some("sword")
    } else if HOE_BLOCKS.split_whitespace().any(|w| w == b) {
        Some("hoe")
    } else if SHOVEL_BLOCKS.split_whitespace().any(|w| w == b) {
        Some("shovel")
    } else if b.ends_with("_log")
        || b.ends_with("_planks")
        || b.ends_with("_wood")
        || matches!(
            b,
            "crafting_table" | "chest" | "barrel" | "oak_fence" | "bookshelf" | "melon"
        )
    {
        Some("axe")
    } else if required_pickaxe_tier(b) > 0
        || b.contains("blackstone")
        || b.contains("quartz")
        || b.contains("deepslate")
        || b.contains("sulfur")
        || b.contains("cinnabar")
        || b.ends_with("_wall")
        || matches!(b, "magma_block" | "nether_quartz_ore" | "nether_gold_ore")
    {
        Some("pickaxe")
    } else {
        None
    }
}

/// Pick the optimal tool in `slots` for `block`, conserving `diamond_pickaxe` on `netherrack`
/// (or when `damage >= 900` on tier <= 2 blocks) if a healthy `stone_pickaxe`/`iron_pickaxe`
/// (`remaining >= 8`) exists, and skipping `remaining <= 2` tools when another valid tool exists.
pub fn best_tool_for_block(block: &str, slots: &[InventorySlot]) -> Option<String> {
    let kind = tool_kind_for_block(block)?;
    let b = clean_block_name(block);
    let req = required_pickaxe_tier(b);
    let dia_dmg = slots
        .iter()
        .any(|s| s.count > 0 && strip_mc_prefix(&s.item) == "diamond_pickaxe" && s.damage >= 900);
    let healthy_alt = slots.iter().any(|s| {
        s.count > 0
            && matches!(strip_mc_prefix(&s.item), "stone_pickaxe" | "iron_pickaxe")
            && remaining_durability(s) >= 8
    });
    let conserve = (b == "netherrack" || dia_dmg) && healthy_alt;
    let mats: &[&str] = match kind {
        "pickaxe" if req >= 4 => &["netherite", "diamond"],
        "pickaxe" if req == 3 => &["netherite", "diamond", "iron"],
        "pickaxe" if req == 2 && conserve => &["netherite", "stone", "iron", "copper", "diamond"],
        "pickaxe" if req == 2 => &["netherite", "diamond", "stone", "iron", "copper"],
        "pickaxe" if conserve || dia_dmg => {
            &["netherite", "stone", "iron", "copper", "wooden", "diamond"]
        }
        "pickaxe" => &["netherite", "diamond", "stone", "iron", "copper", "wooden"],
        _ => &["netherite", "diamond", "iron", "stone", "wooden"],
    };
    let mut cands: Vec<String> = mats.iter().map(|m| format!("{m}_{kind}")).collect();
    if kind == "sword" {
        cands.push("shears".into());
    }
    for min_rem in [3, i32::MIN] {
        for tool in &cands {
            if slots.iter().any(|s| {
                strip_mc_prefix(&s.item) == tool
                    && s.count > 0
                    && remaining_durability(s) >= min_rem
            }) {
                return Some(tool.clone());
            }
        }
    }
    None
}

pub use crate::recipes::recipe_grid;

#[cfg(test)]
mod tests {
    use super::*;

    fn slot(item: &str, damage: i32) -> InventorySlot {
        InventorySlot {
            slot: 0,
            item: item.into(),
            count: 1,
            damage,
        }
    }

    fn check(b: &str, s: &[InventorySlot], exp: &str) {
        assert_eq!(best_tool_for_block(b, s).as_deref(), Some(exp));
    }

    #[test]
    fn terracotta_and_masonry_require_pickaxe_tier_1() {
        assert_eq!(required_pickaxe_tier("terracotta"), 1);
        assert_eq!(required_pickaxe_tier("orange_terracotta"), 1);
        assert_eq!(required_pickaxe_tier("red_concrete"), 1);
        assert!(!can_harvest("terracotta", &[]));
        assert!(!can_harvest("orange_terracotta", &[]));
    }

    #[test]
    fn harvest_rules_block_illegal_ores() {
        let wood = vec![slot("wooden_pickaxe", 0)];
        assert!(!can_harvest("diamond_ore", &wood));
        assert!(!can_harvest("iron_ore", &wood));
        assert!(can_harvest("stone", &wood));
        assert!(can_harvest("gilded_blackstone", &wood));
        assert!(can_harvest("cracked_nether_bricks", &wood));
        assert!(!can_harvest("respawn_anchor", &wood));
        assert_eq!(tool_kind_for_block("cobweb"), Some("sword"));
        assert_eq!(tool_kind_for_block("shroomlight"), Some("hoe"));
    }

    #[test]
    fn nether_brick_fence_uses_pickaxe_not_sword() {
        let slots = [slot("stone_pickaxe", 0)];
        check("minecraft:nether_brick_fence", &slots, "stone_pickaxe");
    }

    #[test]
    fn strongest_tool_picks_diamond_over_iron_and_logs_are_fuel() {
        let slots = vec![slot("iron_pickaxe", 0), slot("diamond_pickaxe", 0)];
        check("deepslate", &slots, "diamond_pickaxe");
        let low = vec![slot("diamond_pickaxe", 1360), slot("stone_pickaxe", 0)];
        check("minecraft:netherrack", &low, "stone_pickaxe");
        check("minecraft:obsidian", &low, "diamond_pickaxe");
        assert!(FUELS.contains(&"oak_log"));
    }

    #[test]
    fn netherrack_prefers_stone_pickaxe_to_conserve_diamond() {
        let slots = vec![slot("diamond_pickaxe", 0), slot("stone_pickaxe", 0)];
        check("minecraft:netherrack", &slots, "stone_pickaxe");
        check("deepslate", &slots, "diamond_pickaxe");
        let near = vec![slot("diamond_pickaxe", 1559), slot("iron_pickaxe", 0)];
        check("minecraft:diamond_ore", &near, "iron_pickaxe");
        let last = [slot("diamond_pickaxe", 1559)];
        check("minecraft:obsidian", &last, "diamond_pickaxe");
        assert_eq!(tool_max_damage("minecraft:diamond_pickaxe"), 1561);
        assert_eq!(tool_max_damage("stone_pickaxe"), 131);
    }

    #[test]
    fn storage_blocks_require_matching_pickaxe_or_tool() {
        for (blk, bad_pick, ok_pick) in [
            ("diamond_block", Some("stone_pickaxe"), "iron_pickaxe"),
            ("iron_block", Some("wooden_pickaxe"), "stone_pickaxe"),
            ("coal_block", None, "wooden_pickaxe"),
            ("netherite_block", Some("iron_pickaxe"), "diamond_pickaxe"),
        ] {
            let bad: Vec<_> = bad_pick.into_iter().map(|p| slot(p, 0)).collect();
            let ok = vec![slot(ok_pick, 0)];
            assert!(!can_harvest(blk, &[]));
            assert!(!can_harvest(blk, &bad));
            assert!(can_harvest(blk, &ok));
            check(blk, &ok, ok_pick);
        }
        assert_eq!(tool_kind_for_block("hay_block"), Some("hoe"));
        assert_eq!(tool_kind_for_block("dried_kelp_block"), Some("hoe"));
        assert_eq!(tool_kind_for_block("melon"), Some("axe"));
    }
}
