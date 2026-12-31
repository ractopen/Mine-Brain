use crate::astar::{MoveConfig, MoveKind, PathError, find_path, has_headroom};
use crate::cache::WorldCache;
use mb_protocol::types::BlockPos;

#[test]
fn pathfinder_walks_slabs_and_avoids_pressure_plates() {
    let mut w = WorldCache::new();
    for x in 0..=4 {
        for z in -1..=1 {
            w.set_block(BlockPos::new(x, 63, z), "minecraft:stone_slab");
        }
    }
    w.set_block(BlockPos::new(2, 64, 0), "minecraft:stone_pressure_plate");
    let cfg = MoveConfig {
        allow_mine: false,
        goal_radius: 0,
        ..Default::default()
    };
    let path = find_path(&w, BlockPos::new(0, 64, 0), BlockPos::new(4, 64, 0), &cfg)
        .expect("path over slabs around pressure plate");
    assert!(!path.steps.iter().any(|s| s.pos == BlockPos::new(2, 64, 0)));
}

#[test]
fn pathfinder_walks_over_carpet_and_snow_layers() {
    let mut w = WorldCache::new();
    for x in 0..=3 {
        w.set_block(BlockPos::new(x, 63, 0), "minecraft:stone");
    }
    w.set_block(BlockPos::new(1, 64, 0), "minecraft:red_carpet");
    w.set_block(BlockPos::new(2, 64, 0), "minecraft:snow");
    let cfg = MoveConfig {
        allow_mine: false,
        goal_radius: 0,
        ..Default::default()
    };
    let path = find_path(&w, BlockPos::new(0, 64, 0), BlockPos::new(3, 64, 0), &cfg)
        .expect("walk through carpet and 1-layer snow");
    assert_eq!(path.steps.len(), 3);
}

#[test]
fn pillar_rejects_overhang_at_y3_and_nether_ceiling() {
    let mut w = WorldCache::new();
    w.set_block(BlockPos::new(0, 63, 0), "minecraft:stone");
    w.set_block(BlockPos::new(0, 67, 0), "minecraft:stone");
    let cfg = MoveConfig {
        allow_mine: false,
        allow_pillar: true,
        goal_radius: 0,
        ..Default::default()
    };
    assert!(!has_headroom(&w, BlockPos::new(0, 64, 0), 4));
    let res = find_path(&w, BlockPos::new(0, 64, 0), BlockPos::new(0, 66, 0), &cfg);
    assert!(matches!(res, Err(PathError::NoPath)));

    let mut nether = WorldCache::new();
    nether.set_block(BlockPos::new(0, 119, 0), "minecraft:netherrack");
    let ok = find_path(
        &nether,
        BlockPos::new(0, 120, 0),
        BlockPos::new(0, 122, 0),
        &cfg,
    );
    assert!(matches!(ok, Err(PathError::NoPath)));

    let mut open = WorldCache::new();
    open.set_block(BlockPos::new(0, 118, 0), "minecraft:netherrack");
    let p = find_path(
        &open,
        BlockPos::new(0, 119, 0),
        BlockPos::new(0, 121, 0),
        &cfg,
    )
    .expect("y=119 can pillar once to y=120");
    assert_eq!(p.steps[0].kind, MoveKind::Pillar);
}

#[test]
fn bridge_requires_solid_support_and_non_hazard_below() {
    let mut w = WorldCache::new();
    w.set_block(BlockPos::new(0, 63, 0), "minecraft:stone");
    w.set_block(BlockPos::new(2, 63, 0), "minecraft:stone");
    w.set_block(BlockPos::new(1, 63, 0), "minecraft:lava[level=0]");
    for x in -1..=3 {
        for y in 64..=67 {
            for z in [-1, 1] {
                w.set_block(BlockPos::new(x, y, z), "minecraft:bedrock");
            }
            if x == -1 || x == 3 {
                w.set_block(BlockPos::new(x, y, 0), "minecraft:bedrock");
            }
        }
    }
    let cfg = MoveConfig {
        allow_mine: false,
        allow_bridge: true,
        goal_radius: 0,
        ..Default::default()
    };
    let blocked = find_path(&w, BlockPos::new(0, 64, 0), BlockPos::new(2, 64, 0), &cfg);
    assert!(matches!(blocked, Err(PathError::NoPath)));

    w.clear_block(BlockPos::new(1, 63, 0));
    let bridged = find_path(&w, BlockPos::new(0, 64, 0), BlockPos::new(2, 64, 0), &cfg)
        .expect("bridge across air gap");
    assert_eq!(bridged.steps[0].kind, MoveKind::Bridge);
}

#[test]
fn partial_fallback_requires_meaningful_progress() {
    let mut w = WorldCache::new();
    w.set_block(BlockPos::new(0, 63, 0), "minecraft:stone");
    w.set_block(BlockPos::new(1, 63, 0), "minecraft:stone");
    let cfg = MoveConfig {
        allow_mine: false,
        goal_radius: 0,
        ..Default::default()
    };
    // Only 1.0 block progress (< 1.5) must return Err(NoPath) instead of oscillating.
    let res = find_path(&w, BlockPos::new(0, 64, 0), BlockPos::new(5, 64, 0), &cfg);
    assert!(matches!(res, Err(PathError::NoPath)));
}

#[test]
fn coarse_surface_y_tol_reaches_lower_terrain_waypoint() {
    let mut w = WorldCache::new();
    for x in 0..=4 {
        w.set_block(BlockPos::new(x, 70 - x * 2, 0), "minecraft:grass_block");
    }
    let cfg = MoveConfig {
        allow_mine: false,
        goal_radius: 1,
        y_tol: 10,
        ..Default::default()
    };
    let path = find_path(&w, BlockPos::new(0, 71, 0), BlockPos::new(4, 71, 0), &cfg)
        .expect("descend slope to reach coarse surface waypoint");
    assert_eq!(
        path.steps.last().map(|s| s.pos),
        Some(BlockPos::new(3, 65, 0))
    );
}
