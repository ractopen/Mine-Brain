//! Step 2 — 100% Horizon-Native 3D A* pathfinding & cached voxel execution
//! powered by `horizon-ctl blocks` + `mb-pathfinder` (zero `baritone-rs` or Mors dependency).

use super::horizon_native::{SafetyClock, ToolCache, is_air_like, is_liquid};
use crate::ctl::{CtlClient, CtlResult};
use crate::types::BlockPos;
use mb_pathfinder::{MiningPolicy, MoveConfig, MoveKind, PathGrid, SearchConfig, find_path};
use std::collections::HashMap;
use std::time::{Duration, Instant};

pub use super::horizon_path_ops::{
    VoxelCache, clear_if_solid_fast, hotbar_throwaway, native_explore_step,
    native_mine_ore_targets, native_surface_to_sky,
};

const PASSABLE_EXACT: &str = "leaf_litter wildflowers pink_petals short_grass tall_grass fern \
    large_fern bush firefly_bush dead_bush torch wall_torch snow vine sugar_cane dandelion poppy \
    azure_bluet oxeye_daisy cornflower lily_of_the_valley allium lilac rose_bush peony sunflower \
    azalea flowering_azalea rail lever";

pub(super) fn is_passable_non_solid(blk: &str) -> bool {
    blk.ends_with("_sapling")
        || blk.ends_with("_carpet")
        || blk.ends_with("_tulip")
        || blk.ends_with("_button")
        || blk.ends_with("_pressure_plate")
        || blk.ends_with("_sign")
        || PASSABLE_EXACT.split_whitespace().any(|w| w == blk)
}

fn is_hazard_block(blk: &str) -> bool {
    is_liquid(blk)
        || matches!(
            blk,
            "fire" | "soul_fire" | "magma_block" | "cactus" | "sweet_berry_bush" | "powder_snow"
        )
}

/// Convert a bulk `horizon-ctl blocks` snapshot into an `mb-pathfinder` `PathGrid`.
/// MC 26.3 ground cover (`leaf_litter`, `wildflowers`, `bush`, etc.) is natively passable;
/// water/lava/fire/cactus are marked as hazards so A* routes safely around them.
pub fn build_path_grid(world: &HashMap<BlockPos, String>) -> PathGrid {
    let mut grid = PathGrid::new();
    for (p, blk) in world {
        if is_air_like(blk) || is_passable_non_solid(blk) {
            continue;
        }
        if is_hazard_block(blk) {
            grid.set_hazard((p.x, p.y, p.z));
        } else {
            grid.set_named((p.x, p.y, p.z), blk);
        }
    }
    grid
}

/// Navigate from current position to `goal` using Horizon's native `goto` for open terrain
/// and `mb-pathfinder` + cached `VoxelCache` + `ToolCache` for smooth 3D tunneling, pillaring, and bridging.
pub fn native_navigate_to(
    ctl: &dyn CtlClient,
    goal: BlockPos,
    goal_radius: i32,
    timeout_s: u64,
    min_hp: f64,
) -> CtlResult<bool> {
    let start = Instant::now();
    let deadline = Duration::from_secs(timeout_s.max(8));
    let mut stalled_iters = 0u32;
    let mut no_place = false;
    let mut tools = ToolCache::sync(ctl);
    let mut safety = SafetyClock::new(1500);
    let rules = crate::brain::GameRules::load_default().ok();
    let st0 = ctl.state()?;
    let mut vcache = VoxelCache::load(ctl, st0.block_pos, 12, 10)?;

    while start.elapsed() < deadline {
        safety.tick(ctl, min_hp, false)?;
        let st = ctl.state()?;
        let cur = st.block_pos;
        if (cur.x - goal.x).abs() <= goal_radius
            && (cur.z - goal.z).abs() <= goal_radius
            && (cur.y - goal.y).abs() <= 2
        {
            return Ok(true);
        }
        let sprint = st.food > 6;
        let hdist = (cur.x - goal.x).abs().max((cur.z - goal.z).abs());
        // Fast continuous straight-lane sprint hop (direct to goal if <= 24m, else 18m lane chunk).
        if (cur.y - goal.y).abs() <= 10 {
            let hop = if hdist <= 24 {
                goal
            } else {
                let scale = 18.0 / (hdist as f64);
                BlockPos {
                    x: cur.x + ((goal.x - cur.x) as f64 * scale).round() as i32,
                    y: cur.y,
                    z: cur.z + ((goal.z - cur.z) as f64 * scale).round() as i32,
                }
            };
            let near = if hdist <= 24 {
                (goal_radius.max(2)) as f64
            } else {
                2.2
            };
            if ctl.goto(hop, near, sprint, 6).is_ok() {
                let after = ctl.state()?.block_pos;
                if after.dist2(goal) + 2.0 < cur.dist2(goal) {
                    stalled_iters = 0;
                    continue;
                }
            }
        }
        vcache.ensure_near(ctl, cur)?;
        let sub = BlockPos {
            x: cur.x + (goal.x - cur.x).clamp(-11, 11),
            y: cur.y + (goal.y - cur.y).clamp(-6, 6),
            z: cur.z + (goal.z - cur.z).clamp(-11, 11),
        };
        let grid = build_path_grid(&vcache.world);
        let slots = ctl.inventory().map(|(s, _, _)| s).unwrap_or_default();
        let throwaway = hotbar_throwaway(ctl);
        let allow_mine = rules.is_some();
        let moves = MoveConfig {
            max_gap: 1,
            max_fall: 3,
            allow_diagonals: true,
            mining: rules.clone().map(|r| MiningPolicy::new(r, slots)),
            // Prefer reliable Walk+Mine over brittle Pillar/Bridge whenever we have a pickaxe!
            pillar: throwaway.is_some() && !no_place && !allow_mine,
            bridge: throwaway.is_some() && !no_place && !allow_mine,
        };
        let cfg = SearchConfig {
            moves,
            max_nodes: 25_000,
            goal_radius: goal_radius.max(1),
        };
        let path = match find_path(&grid, (cur.x, cur.y, cur.z), (sub.x, sub.y, sub.z), &cfg) {
            Ok(p) => p,
            Err(_) if allow_mine && throwaway.is_some() && !no_place => {
                let mut fb = cfg;
                fb.moves.pillar = true;
                fb.moves.bridge = true;
                let Ok(p) = find_path(&grid, (cur.x, cur.y, cur.z), (sub.x, sub.y, sub.z), &fb)
                else {
                    stalled_iters += 1;
                    if stalled_iters >= 3 {
                        return Ok(false);
                    }
                    continue;
                };
                p
            }
            Err(_) => {
                stalled_iters += 1;
                if stalled_iters >= 3 {
                    return Ok(false);
                }
                continue;
            }
        };
        let mut prev = cur;
        let mut i = 0;
        let max_steps = path.steps.len().min(20);
        while i < max_steps && start.elapsed() < deadline {
            let step = path.steps[i];
            let dst = BlockPos {
                x: step.pos.0,
                y: step.pos.1,
                z: step.pos.2,
            };
            match step.kind {
                MoveKind::Walk
                | MoveKind::Diagonal
                | MoveKind::StepUp
                | MoveKind::Fall
                | MoveKind::Jump => {
                    let mut j = i;
                    while j + 1 < max_steps
                        && (j - i) < 16
                        && matches!(
                            path.steps[j + 1].kind,
                            MoveKind::Walk
                                | MoveKind::Diagonal
                                | MoveKind::StepUp
                                | MoveKind::Fall
                                | MoveKind::Jump
                        )
                    {
                        j += 1;
                    }
                    let batch_dst = BlockPos {
                        x: path.steps[j].pos.0,
                        y: path.steps[j].pos.1,
                        z: path.steps[j].pos.2,
                    };
                    // Keep sprint momentum through intermediate walk waypoints instead of braking to 0.35m!
                    let near = if j + 1 < max_steps { 0.9 } else { 0.35 };
                    let _ = ctl.goto(batch_dst, near, sprint, 6);
                    prev = batch_dst;
                    i = j + 1;
                }
                MoveKind::Mine => {
                    if dst.y > prev.y {
                        clear_if_solid_fast(
                            ctl,
                            &mut vcache.world,
                            &mut tools,
                            BlockPos {
                                y: prev.y + 2,
                                ..prev
                            },
                        );
                    } else if dst.y < prev.y {
                        // Clear head-height block above downward step so player walks down smoothly!
                        clear_if_solid_fast(
                            ctl,
                            &mut vcache.world,
                            &mut tools,
                            BlockPos {
                                y: dst.y + 2,
                                ..dst
                            },
                        );
                    }
                    let ok1 = clear_if_solid_fast(
                        ctl,
                        &mut vcache.world,
                        &mut tools,
                        BlockPos {
                            y: dst.y + 1,
                            ..dst
                        },
                    );
                    let ok2 = clear_if_solid_fast(ctl, &mut vcache.world, &mut tools, dst);
                    if !ok1 || !ok2 {
                        return Ok(false);
                    }
                    let _ = ctl.goto(dst, 0.3, false, 4);
                    prev = dst;
                    i += 1;
                }
                MoveKind::Pillar => {
                    let Some(blk) = throwaway.as_deref() else {
                        return Ok(false);
                    };
                    if !clear_if_solid_fast(
                        ctl,
                        &mut vcache.world,
                        &mut tools,
                        BlockPos {
                            y: prev.y + 2,
                            ..prev
                        },
                    ) {
                        return Ok(false);
                    }
                    let _ = ctl.select(blk);
                    tools.held = Some(blk.to_string());
                    let _ = ctl.run_raw(&["key", "space", "down"]);
                    crate::tick::wait(Duration::from_millis(200));
                    let placed = ctl.place(prev, Some(blk), false).is_ok();
                    let _ = ctl.run_raw(&["key", "space", "up"]);
                    if !placed {
                        no_place = true;
                        break;
                    }
                    vcache.world.insert(prev, blk.to_string());
                    prev = dst;
                    i += 1;
                }
                MoveKind::Bridge => {
                    let Some(blk) = throwaway.as_deref() else {
                        no_place = true;
                        break;
                    };
                    let floor = BlockPos {
                        y: dst.y - 1,
                        ..dst
                    };
                    let _ = ctl.select(blk);
                    tools.held = Some(blk.to_string());
                    if ctl.place(floor, Some(blk), true).is_err() {
                        no_place = true;
                        break;
                    }
                    vcache.world.insert(floor, blk.to_string());
                    let _ = ctl.goto(dst, 0.3, false, 4);
                    prev = dst;
                    i += 1;
                }
            }
        }
        let after = ctl.state()?.block_pos;
        if after == cur {
            stalled_iters += 1;
            // Re-center hitbox off any block lip and refresh VoxelCache from ground truth.
            let _ = ctl.goto(after, 0.2, false, 2);
            if let Ok(fresh) = VoxelCache::load(ctl, after, 12, 12) {
                vcache = fresh;
            }
            if stalled_iters == 2 {
                super::horizon_path_ops::native_explore_step(ctl, 2);
            }
            if stalled_iters >= 3 {
                return Ok(false);
            }
        } else {
            stalled_iters = 0;
        }
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_grid_treats_mc26_leaf_litter_as_passable_and_water_as_hazard() {
        let mut world = HashMap::new();
        world.insert(BlockPos { x: 0, y: 69, z: 0 }, "grass_block".into());
        world.insert(BlockPos { x: 0, y: 70, z: 0 }, "leaf_litter".into());
        world.insert(BlockPos { x: 1, y: 69, z: 0 }, "grass_block".into());
        world.insert(BlockPos { x: 1, y: 70, z: 0 }, "wildflowers".into());
        world.insert(BlockPos { x: 2, y: 69, z: 0 }, "water".into());

        let grid = build_path_grid(&world);
        let cfg = SearchConfig::default();
        let path = find_path(&grid, (0, 70, 0), (1, 70, 0), &cfg);
        assert!(path.is_ok(), "leaf_litter & wildflowers must be passable");
        assert!(mb_pathfinder::Terrain::is_hazard(&grid, 2, 69, 0));
    }
}
