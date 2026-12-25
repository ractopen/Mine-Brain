//! Step 2 — 100% Horizon-Native 3D A* pathfinding & voxel grid execution
//! powered by `horizon-ctl blocks` + `mb-pathfinder` (zero `baritone-rs` or Mors dependency).

use super::horizon_native::{
    check_native_safety, is_air_like, is_liquid, is_safe_voxel_break, select_exact_tool_for_block,
};
use crate::combat::BLOCK_OFF_ITEMS;
use crate::ctl::{CtlClient, CtlResult};
use crate::types::BlockPos;
use mb_pathfinder::{MiningPolicy, MoveConfig, MoveKind, PathGrid, SearchConfig, find_path};
use std::collections::HashMap;
use std::time::{Duration, Instant};

pub use super::horizon_path_ops::{
    native_explore_step, native_mine_ore_targets, native_surface_to_sky,
};

pub(super) fn is_passable_non_solid(blk: &str) -> bool {
    blk.ends_with("_sapling")
        || blk.ends_with("_carpet")
        || blk.ends_with("_tulip")
        || blk.ends_with("_button")
        || blk.ends_with("_pressure_plate")
        || blk.ends_with("_sign")
        || matches!(
            blk,
            "leaf_litter"
                | "wildflowers"
                | "pink_petals"
                | "short_grass"
                | "tall_grass"
                | "fern"
                | "large_fern"
                | "bush"
                | "firefly_bush"
                | "dead_bush"
                | "torch"
                | "wall_torch"
                | "snow"
                | "vine"
                | "sugar_cane"
                | "dandelion"
                | "poppy"
                | "azure_bluet"
                | "oxeye_daisy"
                | "cornflower"
                | "lily_of_the_valley"
                | "allium"
                | "lilac"
                | "rose_bush"
                | "peony"
                | "sunflower"
                | "azalea"
                | "flowering_azalea"
                | "rail"
                | "lever"
        )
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

pub(super) fn hotbar_throwaway(ctl: &dyn CtlClient) -> Option<String> {
    let (slots, _, _) = ctl.inventory().ok()?;
    for &cand in BLOCK_OFF_ITEMS {
        if slots
            .iter()
            .any(|s| (0..=8).contains(&s.slot) && s.item == cand && s.count >= 1)
        {
            return Some(cand.to_string());
        }
    }
    None
}

pub(super) fn clear_if_solid(
    ctl: &dyn CtlClient,
    world: &mut HashMap<BlockPos, String>,
    pos: BlockPos,
) -> bool {
    let blk = world
        .get(&pos)
        .cloned()
        .unwrap_or_else(|| ctl.block(pos).unwrap_or_default());
    if is_air_like(&blk) || is_passable_non_solid(&blk) {
        return true;
    }
    if !is_safe_voxel_break(world, pos) {
        return false;
    }
    select_exact_tool_for_block(ctl, &blk);
    if ctl.break_block(pos).is_ok() {
        world.remove(&pos);
        true
    } else {
        false
    }
}

/// Navigate from current position to `goal` using Horizon's native `goto` for open terrain
/// and `mb-pathfinder` + `blocks_box` for 3D tunneling, pillaring, and bridging.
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

    while start.elapsed() < deadline {
        check_native_safety(ctl, min_hp)?;
        let st = ctl.state()?;
        let cur = st.block_pos;
        if (cur.x - goal.x).abs() <= goal_radius
            && (cur.z - goal.z).abs() <= goal_radius
            && (cur.y - goal.y).abs() <= 2
        {
            return Ok(true);
        }
        let hdist = (cur.x - goal.x).abs().max((cur.z - goal.z).abs());
        if hdist <= 24 && (cur.y - goal.y).abs() <= 6 {
            let sprint = st.food > 12;
            if ctl
                .goto(goal, (goal_radius.max(2)) as f64, sprint, 6)
                .is_ok()
            {
                let after = ctl.state()?.block_pos;
                if after.dist2(goal) + 1.0 < cur.dist2(goal) {
                    stalled_iters = 0;
                    continue;
                }
            }
        }
        let sub = BlockPos {
            x: cur.x + (goal.x - cur.x).clamp(-10, 10),
            y: cur.y + (goal.y - cur.y).clamp(-6, 6),
            z: cur.z + (goal.z - cur.z).clamp(-10, 10),
        };
        let min_b = BlockPos {
            x: cur.x.min(sub.x) - 3,
            y: cur.y.min(sub.y) - 3,
            z: cur.z.min(sub.z) - 3,
        };
        let max_b = BlockPos {
            x: cur.x.max(sub.x) + 3,
            y: cur.y.max(sub.y) + 4,
            z: cur.z.max(sub.z) + 3,
        };
        let mut world = ctl.blocks_box(min_b, max_b)?;
        let grid = build_path_grid(&world);
        let rules = crate::brain::GameRules::load_default().ok();
        let slots = ctl.inventory().map(|(s, _, _)| s).unwrap_or_default();
        let throwaway = hotbar_throwaway(ctl);
        let moves = MoveConfig {
            max_gap: 1,
            max_fall: 3,
            allow_diagonals: true,
            mining: rules.map(|r| MiningPolicy::new(r, slots)),
            pillar: throwaway.is_some(),
            bridge: throwaway.is_some(),
        };
        let cfg = SearchConfig {
            moves,
            max_nodes: 25_000,
            goal_radius: goal_radius.max(1),
        };
        let Ok(path) = find_path(&grid, (cur.x, cur.y, cur.z), (sub.x, sub.y, sub.z), &cfg) else {
            stalled_iters += 1;
            if stalled_iters >= 3 {
                return Ok(false);
            }
            continue;
        };
        let mut prev = cur;
        let mut i = 0;
        let max_steps = path.steps.len().min(10);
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
                        && (j - i) < 5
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
                    let _ = ctl.goto(batch_dst, 0.9, st.food > 12, 5);
                    prev = batch_dst;
                    i = j + 1;
                }
                MoveKind::Mine => {
                    if dst.y > prev.y {
                        clear_if_solid(
                            ctl,
                            &mut world,
                            BlockPos {
                                y: prev.y + 2,
                                ..prev
                            },
                        );
                    }
                    let ok1 = clear_if_solid(
                        ctl,
                        &mut world,
                        BlockPos {
                            y: dst.y + 1,
                            ..dst
                        },
                    );
                    let ok2 = clear_if_solid(ctl, &mut world, dst);
                    if !ok1 || !ok2 {
                        return Ok(false);
                    }
                    let _ = ctl.goto(dst, 0.85, false, 4);
                    prev = dst;
                    i += 1;
                }
                MoveKind::Pillar => {
                    let Some(blk) = hotbar_throwaway(ctl) else {
                        return Ok(false);
                    };
                    if !clear_if_solid(
                        ctl,
                        &mut world,
                        BlockPos {
                            y: prev.y + 2,
                            ..prev
                        },
                    ) {
                        return Ok(false);
                    }
                    let _ = ctl.select(&blk);
                    let _ = ctl.run_raw(&["key", "space", "down"]);
                    crate::tick::wait(Duration::from_millis(200));
                    let _ = ctl.place(prev, Some(&blk), false);
                    let _ = ctl.run_raw(&["key", "space", "up"]);
                    prev = dst;
                    i += 1;
                }
                MoveKind::Bridge => {
                    let Some(blk) = hotbar_throwaway(ctl) else {
                        return Ok(false);
                    };
                    let _ = ctl.select(&blk);
                    let _ = ctl.place(
                        BlockPos {
                            y: dst.y - 1,
                            ..dst
                        },
                        Some(&blk),
                        true,
                    );
                    let _ = ctl.goto(dst, 0.85, false, 4);
                    prev = dst;
                    i += 1;
                }
            }
        }
        let after = ctl.state()?.block_pos;
        if after == cur {
            stalled_iters += 1;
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
