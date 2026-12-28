//! Compact Minecraft 1.21-26.3 item, harvest-tier, tool, food, wood, and recipe tables.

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
    match clean_block_name(block) {
        "obsidian" | "crying_obsidian" | "ancient_debris" => 4,
        "diamond_ore"
        | "deepslate_diamond_ore"
        | "gold_ore"
        | "deepslate_gold_ore"
        | "redstone_ore"
        | "deepslate_redstone_ore"
        | "emerald_ore"
        | "deepslate_emerald_ore" => 3,
        "iron_ore"
        | "deepslate_iron_ore"
        | "lapis_ore"
        | "deepslate_lapis_ore"
        | "copper_ore"
        | "deepslate_copper_ore" => 2,
        "stone" | "cobblestone" | "deepslate" | "cobbled_deepslate" | "granite" | "diorite"
        | "andesite" | "tuff" | "calcite" | "basalt" | "blackstone" | "sandstone"
        | "red_sandstone" | "dripstone_block" | "coal_ore" | "deepslate_coal_ore" | "furnace"
        | "netherrack" | "nether_bricks" | "stone_bricks" | "iron_bars" | "end_stone" => 1,
        _ => 0,
    }
}

/// Hardline rule: returns `true` only if `slots` contain a pickaxe capable of dropping `block`.
pub fn can_harvest(block: &str, slots: &[InventorySlot]) -> bool {
    let req = required_pickaxe_tier(block);
    if req == 0 {
        return true;
    }
    let best = slots
        .iter()
        .filter(|s| s.count > 0)
        .map(|s| pickaxe_tier(&s.item))
        .max()
        .unwrap_or(0);
    best >= req
}

/// Best tool class (`"pickaxe"`, `"axe"`, `"shovel"`) for mining `block` at full speed.
pub fn tool_kind_for_block(block: &str) -> Option<&'static str> {
    let b = clean_block_name(block);
    if matches!(
        b,
        "dirt"
            | "grass_block"
            | "sand"
            | "red_sand"
            | "gravel"
            | "clay"
            | "soul_sand"
            | "soul_soil"
            | "mud"
            | "mycelium"
            | "podzol"
            | "snow_block"
    ) {
        Some("shovel")
    } else if b.ends_with("_log")
        || b.ends_with("_planks")
        || b.ends_with("_wood")
        || matches!(
            b,
            "crafting_table" | "chest" | "barrel" | "oak_fence" | "bookshelf"
        )
    {
        Some("axe")
    } else if required_pickaxe_tier(b) > 0
        || b.contains("nether_brick")
        || b.contains("blackstone")
        || b.contains("quartz")
        || b.contains("deepslate")
        || b.contains("sulfur")
        || b.contains("cinnabar")
        || b.ends_with("_wall")
        || matches!(
            b,
            "andesite"
                | "diorite"
                | "granite"
                | "tuff"
                | "calcite"
                | "blackstone"
                | "basalt"
                | "spawner"
                | "magma_block"
                | "nether_quartz_ore"
                | "nether_gold_ore"
        )
    {
        Some("pickaxe")
    } else {
        None
    }
}

/// Pick the optimal tool in `slots` for `block`:
/// - Uses `netherite`/`diamond` pickaxe on everything while healthy; once `diamond_pickaxe` drops
///   below ~410 durability (`damage >= 1150`), switches to `stone_pickaxe`/`iron_pickaxe` on
///   tier <= 2 blocks (`netherrack`, `stone`) so `diamond_pickaxe` never breaks mid-run!
/// - Before diamonds, preserves `iron_pickaxe` (250 durability) for tier-3 ores when `stone_pickaxe` exists.
pub fn best_tool_for_block(block: &str, slots: &[InventorySlot]) -> Option<String> {
    let kind = tool_kind_for_block(block)?;
    let req = required_pickaxe_tier(block);
    let dia_low = slots
        .iter()
        .any(|s| s.count > 0 && s.item == "diamond_pickaxe" && s.damage >= 1150);
    let order: &[&str] = match kind {
        "pickaxe" if req >= 4 => &["netherite_pickaxe", "diamond_pickaxe"],
        "pickaxe" if req == 3 => &["netherite_pickaxe", "diamond_pickaxe", "iron_pickaxe"],
        "pickaxe" if req == 2 && dia_low => &[
            "netherite_pickaxe",
            "stone_pickaxe",
            "iron_pickaxe",
            "diamond_pickaxe",
        ],
        "pickaxe" if req == 2 => &[
            "netherite_pickaxe",
            "diamond_pickaxe",
            "stone_pickaxe",
            "iron_pickaxe",
        ],
        "pickaxe" if dia_low => &[
            "netherite_pickaxe",
            "stone_pickaxe",
            "iron_pickaxe",
            "wooden_pickaxe",
            "diamond_pickaxe",
        ],
        "pickaxe" => &[
            "netherite_pickaxe",
            "diamond_pickaxe",
            "stone_pickaxe",
            "iron_pickaxe",
            "wooden_pickaxe",
        ],
        "axe" => &[
            "netherite_axe",
            "diamond_axe",
            "iron_axe",
            "stone_axe",
            "wooden_axe",
        ],
        "shovel" => &[
            "netherite_shovel",
            "diamond_shovel",
            "iron_shovel",
            "stone_shovel",
            "wooden_shovel",
        ],
        _ => return None,
    };
    for &tool in order {
        if slots.iter().any(|s| s.item == tool && s.count > 0) {
            return Some(tool.to_string());
        }
    }
    None
}

pub use crate::recipes::recipe_grid;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn harvest_rules_block_illegal_ores() {
        let wood = vec![InventorySlot {
            slot: 0,
            item: "wooden_pickaxe".into(),
            count: 1,
            damage: 0,
        }];
        assert!(!can_harvest("diamond_ore", &wood));
        assert!(!can_harvest("iron_ore", &wood));
        assert!(can_harvest("stone", &wood));
    }

    #[test]
    fn nether_brick_fence_uses_pickaxe_not_sword() {
        let slots = vec![InventorySlot {
            slot: 0,
            item: "stone_pickaxe".into(),
            count: 1,
            damage: 0,
        }];
        assert_eq!(
            best_tool_for_block("minecraft:nether_brick_fence", &slots).as_deref(),
            Some("stone_pickaxe")
        );
    }

    #[test]
    fn strongest_tool_picks_diamond_over_iron_and_logs_are_fuel() {
        let slots = vec![
            InventorySlot {
                slot: 0,
                item: "iron_pickaxe".into(),
                count: 1,
                damage: 0,
            },
            InventorySlot {
                slot: 1,
                item: "diamond_pickaxe".into(),
                count: 1,
                damage: 0,
            },
        ];
        assert_eq!(
            best_tool_for_block("deepslate", &slots).as_deref(),
            Some("diamond_pickaxe")
        );
        let low_dia = vec![
            InventorySlot {
                slot: 0,
                item: "diamond_pickaxe".into(),
                count: 1,
                damage: 1360,
            },
            InventorySlot {
                slot: 1,
                item: "stone_pickaxe".into(),
                count: 1,
                damage: 0,
            },
        ];
        assert_eq!(
            best_tool_for_block("minecraft:netherrack", &low_dia).as_deref(),
            Some("stone_pickaxe")
        );
        assert_eq!(
            best_tool_for_block("minecraft:obsidian", &low_dia).as_deref(),
            Some("diamond_pickaxe")
        );
        assert!(FUELS.contains(&"oak_log"));
    }
}
