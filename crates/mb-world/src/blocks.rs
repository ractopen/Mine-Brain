//! MC 1.21-26.3 block semantics: passability, hazard detection (including pressure plates,
//! tripwires, cobwebs, campfires, TNT), slab/stair heights, and safe voxel digging guards.

use mb_protocol::types::clean_block_name;

const PASSABLE_EXACT: &str = "air cave_air void_air leaf_litter wildflowers pink_petals \
    short_grass tall_grass fern large_fern bush firefly_bush dead_bush torch wall_torch \
    soul_torch soul_wall_torch snow vine weeping_vines weeping_vines_plant twisting_vines \
    twisting_vines_plant crimson_roots warped_roots nether_sprouts crimson_fungus warped_fungus \
    brown_mushroom red_mushroom glow_lichen hanging_roots sugar_cane dandelion poppy azure_bluet \
    oxeye_daisy cornflower lily_of_the_valley allium lilac rose_bush peony sunflower azalea \
    flowering_azalea rail lever redstone_wire nether_portal end_portal";

pub fn is_air_like(raw: &str) -> bool {
    matches!(clean_block_name(raw), "" | "air" | "cave_air" | "void_air")
}

pub fn is_liquid(raw: &str) -> bool {
    let b = clean_block_name(raw);
    b.contains("water") || b.contains("lava")
}

/// Non-solid passable blocks — deliberately EXCLUDES pressure plates & tripwires (hazards!).
pub fn is_passable(raw: &str) -> bool {
    let b = clean_block_name(raw);
    if b.is_empty() || is_hazard(b) {
        return false;
    }
    b.ends_with("_sapling")
        || b.ends_with("_carpet")
        || b.ends_with("_tulip")
        || b.ends_with("_button")
        || b.ends_with("_sign")
        || PASSABLE_EXACT.split_whitespace().any(|w| w == b)
}

/// Blocks that A* and reflexes must NEVER step onto or path through blindly.
pub fn is_hazard(raw: &str) -> bool {
    let b = clean_block_name(raw);
    is_liquid(b)
        || b.ends_with("_pressure_plate")
        || matches!(
            b,
            "fire"
                | "soul_fire"
                | "magma_block"
                | "cactus"
                | "sweet_berry_bush"
                | "powder_snow"
                | "tripwire"
                | "tripwire_hook"
                | "cobweb"
                | "campfire"
                | "soul_campfire"
                | "wither_rose"
                | "tnt"
                | "pointed_dripstone"
        )
}

pub fn is_slab_or_stair(raw: &str) -> bool {
    let b = clean_block_name(raw);
    b.ends_with("_slab") || b.ends_with("_stairs") || b == "farmland" || b == "dirt_path"
}

pub fn is_utility_station(raw: &str) -> bool {
    let b = clean_block_name(raw);
    matches!(
        b,
        "furnace"
            | "blast_furnace"
            | "smoker"
            | "crafting_table"
            | "chest"
            | "barrel"
            | "ender_chest"
    ) || b.ends_with("_bed")
}

pub fn is_unbreakable(raw: &str) -> bool {
    matches!(
        clean_block_name(raw),
        "bedrock"
            | "end_portal_frame"
            | "end_portal"
            | "barrier"
            | "command_block"
            | "reinforced_deepslate"
    )
}

/// Approximate collision height for slab/stair-aware `mb-world` A* standing checks.
pub fn block_height(raw: &str) -> f32 {
    let b = clean_block_name(raw);
    if is_air_like(b) || is_passable(b) || is_liquid(b) {
        0.0
    } else if is_slab_or_stair(b) {
        0.5
    } else if b.ends_with("_fence") || b.ends_with("_wall") {
        1.5
    } else {
        1.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pressure_plates_are_hazards_and_slabs_have_half_height() {
        assert!(is_hazard("minecraft:stone_pressure_plate"));
        assert!(!is_passable("minecraft:stone_pressure_plate"));
        assert!(is_hazard("tripwire_hook"));
        assert!(is_passable("minecraft:leaf_litter"));
        assert!(is_passable("minecraft:crimson_roots"));
        assert!(is_passable("minecraft:warped_roots"));
        assert!(is_passable("minecraft:nether_portal"));
        assert_eq!(block_height("minecraft:crimson_roots"), 0.0);
        assert_eq!(block_height("minecraft:nether_brick_stairs"), 0.5);
        assert_eq!(block_height("minecraft:stone_slab"), 0.5);
        assert_eq!(block_height("minecraft:stone"), 1.0);
    }
}
