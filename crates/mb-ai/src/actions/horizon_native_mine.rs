//! Horizon-Native underground digging: safe 2x1 staircase stone dig-down and local ore vein-mining.

use super::horizon_native::{
    check_native_safety, count_items_in_inv, is_air_like, is_safe_voxel_break,
    select_exact_tool_for_block,
};
use crate::baritone::has_any_pickaxe;
use crate::ctl::{CtlClient, CtlResult};
use crate::types::{BlockPos, strip_mc_prefix};
use std::time::{Duration, Instant};

/// Horizon-Native safe 2x1 staircase dig-down right under the player's feet to gather stone/cobblestone.
/// Uses bulk `blocks_box` to avoid water/lava pockets and selects shovel/pickaxe with 0ms delay per block.
pub fn native_dig_down_for_stone(
    ctl: &dyn CtlClient,
    target_count: i32,
    count_items: &[String],
    timeout_s: u64,
    min_hp: f64,
) -> CtlResult<bool> {
    if !has_any_pickaxe(ctl) {
        return Ok(false);
    }
    let start = Instant::now();
    let deadline = Duration::from_secs(timeout_s.min(90));
    let st0 = ctl.state()?;
    let min_b = BlockPos {
        x: st0.block_pos.x - 4,
        y: st0.block_pos.y - 12,
        z: st0.block_pos.z - 4,
    };
    let max_b = BlockPos {
        x: st0.block_pos.x + 4,
        y: st0.block_pos.y + 3,
        z: st0.block_pos.z + 4,
    };
    let mut world = ctl.blocks_box(min_b, max_b)?;
    let dirs = [(1, 0), (-1, 0), (0, 1), (0, -1)];
    let best_dir = dirs.into_iter().find(|&(dx, dz)| {
        (1..=6).all(|step| {
            (-1..=2).all(|dy| {
                let p = BlockPos {
                    x: st0.block_pos.x + dx * step,
                    y: st0.block_pos.y - step + dy,
                    z: st0.block_pos.z + dz * step,
                };
                is_safe_voxel_break(&world, p)
            })
        })
    });
    let Some((dx, dz)) = best_dir else {
        return Ok(false);
    };
    println!(
        "[Native] Safe 2x1 staircase dig-down dir=({dx},{dz}) for cobblestone >= {target_count}"
    );

    for _step in 0..10 {
        if start.elapsed() >= deadline {
            break;
        }
        check_native_safety(ctl, min_hp)?;
        if count_items_in_inv(ctl, count_items)? >= target_count {
            let _ = ctl.collect(6);
            return Ok(true);
        }
        let cur = ctl.state()?.block_pos;
        let mut mined_local = false;
        for ox in -2..=2 {
            for oy in -1..=2 {
                for oz in -2..=2 {
                    let p = BlockPos {
                        x: cur.x + ox,
                        y: cur.y + oy,
                        z: cur.z + oz,
                    };
                    if world.get(&p).map(String::as_str) == Some("stone")
                        && is_safe_voxel_break(&world, p)
                    {
                        select_exact_tool_for_block(ctl, "stone");
                        if ctl.break_block(p).is_ok() {
                            world.remove(&p);
                            mined_local = true;
                        }
                        if count_items_in_inv(ctl, count_items)? >= target_count {
                            let _ = ctl.collect(6);
                            return Ok(true);
                        }
                    }
                }
            }
        }
        if mined_local {
            let _ = ctl.collect(6);
            if count_items_in_inv(ctl, count_items)? >= target_count {
                return Ok(true);
            }
        }
        let nx = cur.x + dx;
        let nz = cur.z + dz;
        for dy in [1_i32, 0, -1] {
            let p = BlockPos {
                x: nx,
                y: cur.y + dy,
                z: nz,
            };
            let blk = world
                .get(&p)
                .cloned()
                .unwrap_or_else(|| ctl.block(p).unwrap_or_default());
            if is_air_like(&blk) {
                continue;
            }
            if !is_safe_voxel_break(&world, p) {
                return Ok(false);
            }
            select_exact_tool_for_block(ctl, &blk);
            let _ = ctl.break_block(p);
            world.remove(&p);
        }
        let target_step = BlockPos {
            x: nx,
            y: cur.y - 1,
            z: nz,
        };
        let _ = ctl.goto(target_step, 0.85, false, 4);
        let _ = ctl.collect(6);
        if let Ok(fresh) = ctl.blocks_box(
            BlockPos {
                x: nx - 3,
                y: cur.y - 5,
                z: nz - 3,
            },
            BlockPos {
                x: nx + 3,
                y: cur.y + 3,
                z: nz + 3,
            },
        ) {
            world = fresh;
        }
    }
    Ok(count_items_in_inv(ctl, count_items)? >= target_count)
}

/// Horizon-Native local vein miner: scans an `11x7x11` `blocks_box` for safe target ore blocks,
/// walks within reach via native `goto`, selects exact pickaxe/shovel at 0ms, and clears the whole vein.
pub fn native_mine_nearby_vein(
    ctl: &dyn CtlClient,
    target_blocks: &[String],
    count_items: &[String],
    target_count: i32,
    min_hp: f64,
) -> CtlResult<bool> {
    let st = ctl.state()?;
    let min_b = BlockPos {
        x: st.block_pos.x - 5,
        y: st.block_pos.y - 2,
        z: st.block_pos.z - 5,
    };
    let max_b = BlockPos {
        x: st.block_pos.x + 5,
        y: st.block_pos.y + 4,
        z: st.block_pos.z + 5,
    };
    let mut world = ctl.blocks_box(min_b, max_b)?;
    let mut targets: Vec<(f64, BlockPos, String)> = world
        .iter()
        .filter(|(p, b)| {
            target_blocks
                .iter()
                .any(|t| strip_mc_prefix(t) == b.as_str())
                && is_safe_voxel_break(&world, **p)
        })
        .map(|(p, b)| (st.block_pos.dist2(*p), *p, b.clone()))
        .collect();
    if targets.is_empty() {
        return Ok(false);
    }
    targets.sort_by(|a, b| a.0.total_cmp(&b.0));
    println!(
        "[Native] Vein-mining {} nearby {:?} block(s)",
        targets.len(),
        target_blocks
    );

    for (_, pos, blk) in targets {
        check_native_safety(ctl, min_hp)?;
        if count_items_in_inv(ctl, count_items)? >= target_count {
            let _ = ctl.collect(8);
            return Ok(true);
        }
        if ctl.state()?.block_pos.dist2(pos) > 16.0 && ctl.goto(pos, 2.6, false, 6).is_err() {
            continue;
        }
        select_exact_tool_for_block(ctl, &blk);
        if ctl.break_block(pos).is_ok() {
            world.remove(&pos);
        }
    }
    let _ = ctl.collect(8);
    Ok(count_items_in_inv(ctl, count_items)? >= target_count)
}
