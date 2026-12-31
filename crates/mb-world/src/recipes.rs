//! 2x2 and 3x3 crafting recipe grid definitions.

use crate::rules::{ALL_LOGS, ALL_PLANKS, STONE_MATS};

pub type RecipeSlot = (i32, &'static [&'static str]);
pub type RecipeGrid = (bool, Vec<RecipeSlot>);

/// Crafting grid definition (`(is_3x3, Vec<(slot_id, accepted_items)>)`):
/// Verified Horizon slots: 2x2 uses `100..=103`, 3x3 uses `100..=108`, result slot is ALWAYS `200`.
pub fn recipe_grid(name: &str) -> Option<RecipeGrid> {
    let (is_3x3, grid): RecipeGrid = match name {
        "planks" => (false, vec![(100, ALL_LOGS)]),
        "sticks" => (false, vec![(100, ALL_PLANKS), (102, ALL_PLANKS)]),
        "crafting_table" => (
            false,
            vec![
                (100, ALL_PLANKS),
                (101, ALL_PLANKS),
                (102, ALL_PLANKS),
                (103, ALL_PLANKS),
            ],
        ),
        "torch" => (false, vec![(100, &["coal", "charcoal"]), (102, &["stick"])]),
        "flint_and_steel" => (false, vec![(100, &["iron_ingot"]), (103, &["flint"])]),
        "blaze_powder" => (false, vec![(100, &["blaze_rod"])]),
        "ender_eye" => (
            false,
            vec![(100, &["ender_pearl"]), (101, &["blaze_powder"])],
        ),
        "wooden_pickaxe" => (
            true,
            vec![
                (100, ALL_PLANKS),
                (101, ALL_PLANKS),
                (102, ALL_PLANKS),
                (104, &["stick"]),
                (107, &["stick"]),
            ],
        ),
        "stone_pickaxe" => (
            true,
            vec![
                (100, STONE_MATS),
                (101, STONE_MATS),
                (102, STONE_MATS),
                (104, &["stick"]),
                (107, &["stick"]),
            ],
        ),
        "stone_axe" => (
            true,
            vec![
                (100, STONE_MATS),
                (101, STONE_MATS),
                (103, STONE_MATS),
                (104, &["stick"]),
                (107, &["stick"]),
            ],
        ),
        "stone_sword" => (
            true,
            vec![(101, STONE_MATS), (104, STONE_MATS), (107, &["stick"])],
        ),
        "stone_shovel" => (
            true,
            vec![(101, STONE_MATS), (104, &["stick"]), (107, &["stick"])],
        ),
        "furnace" => (
            true,
            vec![
                (100, STONE_MATS),
                (101, STONE_MATS),
                (102, STONE_MATS),
                (103, STONE_MATS),
                (105, STONE_MATS),
                (106, STONE_MATS),
                (107, STONE_MATS),
                (108, STONE_MATS),
            ],
        ),
        "iron_pickaxe" => (
            true,
            vec![
                (100, &["iron_ingot"]),
                (101, &["iron_ingot"]),
                (102, &["iron_ingot"]),
                (104, &["stick"]),
                (107, &["stick"]),
            ],
        ),
        "iron_sword" => (
            true,
            vec![
                (101, &["iron_ingot"]),
                (104, &["iron_ingot"]),
                (107, &["stick"]),
            ],
        ),
        "iron_axe" => (
            true,
            vec![
                (100, &["iron_ingot"]),
                (101, &["iron_ingot"]),
                (103, &["iron_ingot"]),
                (104, &["stick"]),
                (107, &["stick"]),
            ],
        ),
        "iron_helmet" => (
            true,
            vec![
                (100, &["iron_ingot"]),
                (101, &["iron_ingot"]),
                (102, &["iron_ingot"]),
                (103, &["iron_ingot"]),
                (105, &["iron_ingot"]),
            ],
        ),
        "iron_chestplate" => (
            true,
            vec![
                (100, &["iron_ingot"]),
                (102, &["iron_ingot"]),
                (103, &["iron_ingot"]),
                (104, &["iron_ingot"]),
                (105, &["iron_ingot"]),
                (106, &["iron_ingot"]),
                (107, &["iron_ingot"]),
                (108, &["iron_ingot"]),
            ],
        ),
        "iron_leggings" => (
            true,
            vec![
                (100, &["iron_ingot"]),
                (101, &["iron_ingot"]),
                (102, &["iron_ingot"]),
                (103, &["iron_ingot"]),
                (105, &["iron_ingot"]),
                (106, &["iron_ingot"]),
                (108, &["iron_ingot"]),
            ],
        ),
        "iron_boots" => (
            true,
            vec![
                (103, &["iron_ingot"]),
                (105, &["iron_ingot"]),
                (106, &["iron_ingot"]),
                (108, &["iron_ingot"]),
            ],
        ),
        "shears" => (false, vec![(101, &["iron_ingot"]), (102, &["iron_ingot"])]),
        "iron_ingot_from_nuggets" => (
            true,
            (100..=108).map(|s| (s, &["iron_nugget"][..])).collect(),
        ),
        "bread" => (
            true,
            vec![(103, &["wheat"]), (104, &["wheat"]), (105, &["wheat"])],
        ),
        "diamond_pickaxe" => (
            true,
            vec![
                (100, &["diamond"]),
                (101, &["diamond"]),
                (102, &["diamond"]),
                (104, &["stick"]),
                (107, &["stick"]),
            ],
        ),
        "diamond_sword" => (
            true,
            vec![(101, &["diamond"]), (104, &["diamond"]), (107, &["stick"])],
        ),
        "diamond_helmet" => (
            true,
            vec![
                (100, &["diamond"]),
                (101, &["diamond"]),
                (102, &["diamond"]),
                (103, &["diamond"]),
                (105, &["diamond"]),
            ],
        ),
        "diamond_chestplate" => (
            true,
            vec![
                (100, &["diamond"]),
                (102, &["diamond"]),
                (103, &["diamond"]),
                (104, &["diamond"]),
                (105, &["diamond"]),
                (106, &["diamond"]),
                (107, &["diamond"]),
                (108, &["diamond"]),
            ],
        ),
        "diamond_leggings" => (
            true,
            vec![
                (100, &["diamond"]),
                (101, &["diamond"]),
                (102, &["diamond"]),
                (103, &["diamond"]),
                (105, &["diamond"]),
                (106, &["diamond"]),
                (108, &["diamond"]),
            ],
        ),
        "golden_boots" => (
            true,
            vec![
                (103, &["gold_ingot"]),
                (105, &["gold_ingot"]),
                (106, &["gold_ingot"]),
                (108, &["gold_ingot"]),
            ],
        ),
        "gold_ingot_from_nuggets" => (
            true,
            vec![
                (100, &["gold_nugget"]),
                (101, &["gold_nugget"]),
                (102, &["gold_nugget"]),
                (103, &["gold_nugget"]),
                (104, &["gold_nugget"]),
                (105, &["gold_nugget"]),
                (106, &["gold_nugget"]),
                (107, &["gold_nugget"]),
                (108, &["gold_nugget"]),
            ],
        ),
        "bucket" => (
            true,
            vec![
                (103, &["iron_ingot"]),
                (105, &["iron_ingot"]),
                (107, &["iron_ingot"]),
            ],
        ),
        "chest" => (
            true,
            vec![
                (100, ALL_PLANKS),
                (101, ALL_PLANKS),
                (102, ALL_PLANKS),
                (103, ALL_PLANKS),
                (105, ALL_PLANKS),
                (106, ALL_PLANKS),
                (107, ALL_PLANKS),
                (108, ALL_PLANKS),
            ],
        ),
        "shield" => (
            true,
            vec![
                (100, ALL_PLANKS),
                (101, &["iron_ingot"]),
                (102, ALL_PLANKS),
                (103, ALL_PLANKS),
                (104, ALL_PLANKS),
                (105, ALL_PLANKS),
                (107, ALL_PLANKS),
            ],
        ),
        "bow" => (
            true,
            vec![
                (101, &["stick"]),
                (102, &["string"]),
                (103, &["stick"]),
                (105, &["string"]),
                (107, &["stick"]),
                (108, &["string"]),
            ],
        ),
        "arrow" => (
            true,
            vec![(101, &["flint"]), (104, &["stick"]), (107, &["feather"])],
        ),
        "white_bed" | "bed" => (
            true,
            vec![
                (103, &["white_wool"]),
                (104, &["white_wool"]),
                (105, &["white_wool"]),
                (106, ALL_PLANKS),
                (107, ALL_PLANKS),
                (108, ALL_PLANKS),
            ],
        ),
        "light_gray_bed" => (
            true,
            vec![
                (103, &["light_gray_wool"]),
                (104, &["light_gray_wool"]),
                (105, &["light_gray_wool"]),
                (106, ALL_PLANKS),
                (107, ALL_PLANKS),
                (108, ALL_PLANKS),
            ],
        ),
        "gray_bed" => (
            true,
            vec![
                (103, &["gray_wool"]),
                (104, &["gray_wool"]),
                (105, &["gray_wool"]),
                (106, ALL_PLANKS),
                (107, ALL_PLANKS),
                (108, ALL_PLANKS),
            ],
        ),
        "black_bed" => (
            true,
            vec![
                (103, &["black_wool"]),
                (104, &["black_wool"]),
                (105, &["black_wool"]),
                (106, ALL_PLANKS),
                (107, ALL_PLANKS),
                (108, ALL_PLANKS),
            ],
        ),
        "brown_bed" => (
            true,
            vec![
                (103, &["brown_wool"]),
                (104, &["brown_wool"]),
                (105, &["brown_wool"]),
                (106, ALL_PLANKS),
                (107, ALL_PLANKS),
                (108, ALL_PLANKS),
            ],
        ),
        _ => return None,
    };
    Some((is_3x3, grid))
}
