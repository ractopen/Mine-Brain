//! Horizon-Native zero-pause underground digging: safe 2x1 staircase stone dig-down and local ore vein mining.

use super::horizon_native::{
    SafetyClock, ToolCache, count_items_in_inv, is_air_like, is_safe_voxel_break,
};
use crate::baritone::has_any_pickaxe;
use crate::ctl::{CtlClient, CtlResult};
use crate::types::{BlockPos, strip_mc_prefix};
use std::time::{Duration, Instant};

/// True when `pos` has open sky overhead (`sky_light >= 12`) AND is not trapped at the bottom of a 1x1 pit
/// (at least 1 cardinal neighbor has clear body space at `y` and `y+1`, or is a 1-block step-up).
pub fn is_open_sky(ctl: &dyn CtlClient, pos: BlockPos) -> bool {
    let head = BlockPos {
        y: pos.y + 1,
        ..pos
    };
    if !ctl.sky_light(head).map(|s| s >= 12).unwrap_or(false) {
        return false;
    }
    let Ok(box_map) = ctl.blocks_box(
        BlockPos {
            x: pos.x - 1,
            y: pos.y,
            z: pos.z - 1,
        },
        BlockPos {
            x: pos.x + 1,
            y: pos.y + 2,
            z: pos.z + 1,
        },
    ) else {
        return true;
    };
    let is_clear = |p: BlockPos| {
        box_map
            .get(&p)
            .map(|b| is_air_like(b) || super::horizon_path::is_passable_non_solid(b))
            .unwrap_or(true)
    };
    [(1, 0), (-1, 0), (0, 1), (0, -1)].iter().any(|&(dx, dz)| {
        let nx = pos.x + dx;
        let nz = pos.z + dz;
        let flat = is_clear(BlockPos {
            x: nx,
            y: pos.y,
            z: nz,
        }) && is_clear(BlockPos {
            x: nx,
            y: pos.y + 1,
            z: nz,
        });
        let step_up = is_clear(BlockPos {
            x: nx,
            y: pos.y + 1,
            z: nz,
        }) && is_clear(BlockPos {
            x: nx,
            y: pos.y + 2,
            z: nz,
        });
        flat || step_up
    })
}

/// Horizon-Native safe 2x1 staircase dig-down right under the player's feet to gather stone/cobblestone.
/// Uses ONE cached `blocks_box` + `ToolCache` for back-to-back 0ms shovel/pickaxe digging.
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
    let mut tools = ToolCache::sync(ctl);
    let mut safety = SafetyClock::new(1500);
    let mut cache_center = st0.block_pos;
    let mut world = ctl.blocks_box(
        BlockPos {
            x: cache_center.x - 10,
            y: cache_center.y - 14,
            z: cache_center.z - 10,
        },
        BlockPos {
            x: cache_center.x + 10,
            y: cache_center.y + 4,
            z: cache_center.z + 10,
        },
    )?;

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

    for _step in 0..12 {
        if start.elapsed() >= deadline {
            break;
        }
        safety.tick(ctl, min_hp, false)?;
        let mut have = count_items_in_inv(ctl, count_items)?;
        if have >= target_count {
            let _ = ctl.collect(6);
            return Ok(true);
        }
        let cur = ctl.state()?.block_pos;
        if (cur.x - cache_center.x).abs() > 6
            || (cur.z - cache_center.z).abs() > 6
            || (cur.y - cache_center.y).abs() > 8
        {
            cache_center = cur;
            if let Ok(fresh) = ctl.blocks_box(
                BlockPos {
                    x: cur.x - 10,
                    y: cur.y - 12,
                    z: cur.z - 10,
                },
                BlockPos {
                    x: cur.x + 10,
                    y: cur.y + 4,
                    z: cur.z + 10,
                },
            ) {
                world = fresh;
            }
        }
        // Burst-mine all safe exposed stone within 3 blocks without pausing between blocks.
        let mut mined_local = 0i32;
        let need = target_count - have;
        let mut local_stone: Vec<(f64, BlockPos)> = Vec::new();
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
                        local_stone.push((cur.dist2(p), p));
                    }
                }
            }
        }
        local_stone.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (_, p) in local_stone {
            if mined_local >= need {
                break;
            }
            if tools.break_block_fast(ctl, p, "stone") {
                world.remove(&p);
                mined_local += 1;
            }
        }
        if mined_local > 0 {
            let _ = ctl.collect(6);
            have = count_items_in_inv(ctl, count_items)?;
            if have >= target_count {
                return Ok(true);
            }
        }
        // Carve one 2x1 downward stair step back-to-back with ToolCache.
        let nx = cur.x + dx;
        let nz = cur.z + dz;
        for dy in [1_i32, 0, -1] {
            let p = BlockPos {
                x: nx,
                y: cur.y + dy,
                z: nz,
            };
            let blk = world.get(&p).cloned().unwrap_or_default();
            if is_air_like(&blk) {
                continue;
            }
            if !is_safe_voxel_break(&world, p) {
                return Ok(false);
            }
            if tools.break_block_fast(ctl, p, &blk) {
                world.remove(&p);
            }
        }
        let target_step = BlockPos {
            x: nx,
            y: cur.y - 1,
            z: nz,
        };
        let _ = ctl.goto(target_step, 0.35, false, 4);
    }
    let _ = ctl.collect(6);
    Ok(count_items_in_inv(ctl, count_items)? >= target_count)
}

/// Horizon-Native zero-pause local vein miner: scans an `11x7x11` `blocks_box` for safe target ore blocks,
/// burst-mines all reachable blocks back-to-back with `ToolCache`, and collects once.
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
    let mut tools = ToolCache::sync(ctl);
    let mut safety = SafetyClock::new(1500);
    let mut cur_pos = st.block_pos;
    let mut have = count_items_in_inv(ctl, count_items)?;

    for (_, pos, blk) in targets {
        if have >= target_count {
            break;
        }
        safety.tick(ctl, min_hp, false)?;
        if cur_pos.dist2(pos) > 16.0 {
            if ctl.goto(pos, 2.5, false, 6).is_err() {
                continue;
            }
            cur_pos = ctl.state()?.block_pos;
        }
        if tools.break_block_fast(ctl, pos, &blk) {
            world.remove(&pos);
            have += 1;
        }
    }
    let _ = ctl.collect(8);
    Ok(count_items_in_inv(ctl, count_items)? >= target_count)
}
