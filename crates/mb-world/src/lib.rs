//! Layer 2 (`mb-world`): Shared incremental chunk-indexed `WorldCache`, MC 1.21-26.3 block/rule
//! tables, 2-tier slab/stair-aware A* pathfinder, projectile ballistics, and MLG clutch planner.

pub mod astar;
pub mod ballistics;
pub mod blocks;
pub mod cache;
pub mod mlg;
pub mod recipes;
pub mod rules;
pub mod value;

pub use astar::{
    MoveConfig, MoveKind, Path, PathError, PathStep, coarse_next_waypoint, find_path, has_headroom,
    standable,
};
pub use ballistics::{Projectile, aim_at, flight_ticks, solve_pitch};
pub use blocks::{
    block_height, is_air_like, is_fluid_source, is_hazard, is_liquid, is_passable,
    is_replaceable_for_place, is_slab_or_stair, is_unbreakable, is_utility_station,
};
pub use cache::WorldCache;
pub use mlg::{ClutchConfig, PearlClutch, WaterClutch, plan_pearl_clutch, plan_water_clutch};
pub use recipes::recipe_grid;
pub use rules::{
    ALL_LOGS, ALL_PLANKS, COOKED_FOODS, FUELS, STONE_MATS, best_tool_for_block, can_harvest,
    pickaxe_tier, required_pickaxe_tier, tool_kind_for_block, tool_max_damage,
};
pub use value::{
    MineMode, MineProfile, ResourceCounterpart, block_value_score, is_valuable_block,
    normalize_profile_name, resource_counterpart,
};

#[cfg(test)]
mod astar_tests;
