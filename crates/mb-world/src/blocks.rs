//! MC 1.21-26.3 block semantics: passability, hazard detection (including pressure plates,
//! tripwires, cobwebs, campfires, TNT), slab/stair heights, and safe voxel digging guards.

use mb_protocol::types::clean_block_name;

const PASSABLE_EXACT: &str = "air cave_air void_air leaf_litter wildflowers pink_petals \
    short_grass tall_grass short_dry_grass tall_dry_grass fern large_fern bush firefly_bush \
    dead_bush cactus_flower open_eyeblossom closed_eyeblossom torch wall_torch soul_torch \
    soul_wall_torch snow vine weeping_vines weeping_vines_plant twisting_vines \
    twisting_vines_plant cave_vines cave_vines_plant glow_berries pale_hanging_moss \
    moss_carpet pale_moss_carpet crimson_roots warped_roots nether_sprouts crimson_fungus \
    warped_fungus brown_mushroom red_mushroom glow_lichen hanging_roots sugar_cane dandelion \
    poppy azure_bluet oxeye_daisy cornflower lily_of_the_valley allium lilac rose_bush peony \
    sunflower azalea flowering_azalea torchflower pitcher_plant spore_blossom small_dripleaf \
    big_dripleaf bamboo scaffolding ladder kelp kelp_plant seagrass tall_seagrass rail lever \
    redstone_wire nether_portal end_portal";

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
            | "end_gateway"
            | "barrier"
            | "command_block"
            | "reinforced_deepslate"
    )
}

/// True when `place` can overwrite the block directly without breaking it first.
pub fn is_replaceable_for_place(raw: &str) -> bool {
    let b = clean_block_name(raw);
    if is_air_like(b) || is_liquid(b) {
        return true;
    }
    if b == "snow" {
        return raw
            .split('[')
            .nth(1)
            .and_then(|s| s.strip_suffix(']'))
            .is_none_or(|props| {
                props
                    .split(',')
                    .filter_map(|kv| kv.trim().strip_prefix("layers="))
                    .all(|v| v == "1")
            });
    }
    matches!(
        b,
        "short_grass"
            | "tall_grass"
            | "short_dry_grass"
            | "tall_dry_grass"
            | "fern"
            | "large_fern"
            | "dead_bush"
            | "bush"
            | "firefly_bush"
            | "vine"
            | "glow_lichen"
            | "hanging_roots"
            | "pale_hanging_moss"
            | "crimson_roots"
            | "warped_roots"
            | "nether_sprouts"
            | "seagrass"
            | "tall_seagrass"
            | "leaf_litter"
            | "fire"
            | "soul_fire"
            | "bubble_column"
            | "structure_void"
            | "light"
    )
}

/// True only for full fluid source blocks (`water[level=0]` or `lava[level=0]`).
pub fn is_fluid_source(raw_state: &str) -> bool {
    if !is_liquid(raw_state) {
        return false;
    }
    raw_state
        .split('[')
        .nth(1)
        .and_then(|s| s.strip_suffix(']'))
        .is_some_and(|props| props.split(',').any(|kv| kv.trim() == "level=0"))
}

/// Approximate collision height for slab/stair-aware `mb-world` A* standing checks.
pub fn block_height(raw: &str) -> f32 {
    let b = clean_block_name(raw);
    if b.ends_with("_carpet") {
        0.0625
    } else if b == "snow" {
        0.125
    } else if b.ends_with("_bed") {
        0.5625
    } else if matches!(b, "chest" | "ender_chest" | "trapped_chest") {
        0.875
    } else if b.ends_with("_fence") || b.ends_with("_wall") || b.ends_with("_fence_gate") {
        1.5
    } else if is_air_like(b) || is_passable(b) || is_liquid(b) {
        0.0
    } else if is_slab_or_stair(b) {
        0.5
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

    #[test]
    fn mc264_passables_and_heights() {
        for blk in [
            "minecraft:short_dry_grass",
            "minecraft:tall_dry_grass",
            "minecraft:bush",
            "minecraft:firefly_bush",
            "minecraft:cactus_flower",
            "minecraft:open_eyeblossom",
            "minecraft:closed_eyeblossom",
            "minecraft:moss_carpet",
            "minecraft:pale_moss_carpet",
            "minecraft:pale_hanging_moss",
            "minecraft:cave_vines",
            "minecraft:cave_vines_plant",
            "minecraft:glow_berries",
            "minecraft:scaffolding",
            "minecraft:bamboo",
            "minecraft:ladder",
            "minecraft:small_dripleaf",
            "minecraft:big_dripleaf",
            "minecraft:spore_blossom",
            "minecraft:torchflower",
            "minecraft:pitcher_plant",
            "minecraft:kelp",
            "minecraft:kelp_plant",
            "minecraft:seagrass",
            "minecraft:tall_seagrass",
        ] {
            assert!(is_passable(blk), "expected passable: {blk}");
        }
        assert!(is_unbreakable("minecraft:end_gateway"));
        assert_eq!(block_height("minecraft:red_carpet"), 0.0625);
        assert_eq!(block_height("minecraft:moss_carpet"), 0.0625);
        assert_eq!(block_height("minecraft:snow"), 0.125);
        assert_eq!(block_height("minecraft:white_bed"), 0.5625);
        assert_eq!(block_height("minecraft:chest"), 0.875);
        assert_eq!(block_height("minecraft:ender_chest"), 0.875);
        assert_eq!(block_height("minecraft:oak_fence_gate"), 1.5);
        assert!(is_replaceable_for_place("minecraft:short_dry_grass"));
        assert!(is_replaceable_for_place("minecraft:snow[layers=1]"));
        assert!(!is_replaceable_for_place("minecraft:snow[layers=3]"));
        assert!(!is_replaceable_for_place("minecraft:torch"));
        assert!(is_fluid_source("minecraft:water[level=0]"));
        assert!(is_fluid_source("minecraft:lava[level=0]"));
        assert!(!is_fluid_source("minecraft:water[level=2]"));
        assert!(!is_fluid_source("minecraft:stone"));
    }
}
