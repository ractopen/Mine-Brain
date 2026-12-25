//! Horizon-Native zero-pause underground digging: safe 2x1 staircase stone dig-down and local ore vein mining.

use super::horizon_native::{
    SafetyClock, ToolCache, count_items_in_inv, is_air_like, is_safe_voxel_break,
};
use super::horizon_planner::{safe_collect, verify_drop_collected};
use crate::baritone::has_any_pickaxe;
use crate::ctl::{CtlClient, CtlResult};
use crate::types::{BlockPos, strip_mc_prefix};
use std::time::{Duration, Instant};

/// True when `pos` has surface sky light (`sky_light >= 8`, covering shaded forest canopies where sky=9..12
/// while excluding caves/tunnels where sky=0..3) AND is not trapped at the bottom of a 1x1 pit.
pub fn is_open_sky(ctl: &dyn CtlClient, pos: BlockPos) -> bool {
    let head = BlockPos {
        y: pos.y + 1,
        ..pos
    };
    if !ctl.sky_light(head).map(|s| s >= 8).unwrap_or(false) {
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

/// Peel 1-2 solid non-liquid blocks occluding line-of-sight between player eye and `target`.
fn peel_occluding_blocks(
    ctl: &dyn CtlClient,
    world: &mut std::collections::HashMap<BlockPos, String>,
    tools: &mut ToolCache,
    cur: BlockPos,
    target: BlockPos,
) -> bool {
    let eye = (cur.x as f64 + 0.5, cur.y as f64 + 1.5, cur.z as f64 + 0.5);
    let dst = (
        target.x as f64 + 0.5,
        target.y as f64 + 0.5,
        target.z as f64 + 0.5,
    );
    let mut peeled = 0u8;
    let mut visited = Vec::new();
    for step in 1..=6 {
        let t = (step as f64) / 7.0;
        let p = BlockPos {
            x: (eye.0 + (dst.0 - eye.0) * t).floor() as i32,
            y: (eye.1 + (dst.1 - eye.1) * t).floor() as i32,
            z: (eye.2 + (dst.2 - eye.2) * t).floor() as i32,
        };
        if p == target
            || p == cur
            || p == (BlockPos {
                y: cur.y + 1,
                ..cur
            })
            || visited.contains(&p)
        {
            continue;
        }
        visited.push(p);
        let Some(blk) = world.get(&p).cloned() else {
            continue;
        };
        if is_air_like(&blk) || super::horizon_path::is_passable_non_solid(&blk) {
            continue;
        }
        if matches!(
            blk.as_str(),
            "furnace" | "blast_furnace" | "smoker" | "crafting_table" | "chest" | "barrel"
        ) || blk.ends_with("_bed")
            || !is_safe_voxel_break(world, p)
        {
            return false;
        }
        if tools.break_block_fast(ctl, p, &blk) {
            world.remove(&p);
            peeled += 1;
            if peeled >= 2 {
                break;
            }
        }
    }
    peeled > 0
}

/// Horizon-Native zero-pause local vein miner with line-of-sight occlusion peeling.
/// Returns `(target_met, blocks_mined)` so callers can blacklist unreachable targets (hysteresis).
pub fn native_mine_nearby_vein(
    ctl: &dyn CtlClient,
    target_blocks: &[String],
    count_items: &[String],
    target_count: i32,
    min_hp: f64,
) -> CtlResult<(bool, i32)> {
    let st = ctl.state()?;
    let mut world = super::horizon_portal_build::box_around(ctl, st.block_pos, 5, 4)?;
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
        return Ok((false, 0));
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
    let before_have = count_items_in_inv(ctl, count_items)?;
    let mut have = before_have;
    let mut mined = 0i32;
    let mut last_mined: Option<BlockPos> = None;

    for (_, pos, blk) in targets {
        if have >= target_count {
            break;
        }
        safety.tick(ctl, min_hp, false)?;
        if cur_pos.dist2(pos) > 14.0 {
            if ctl.goto(pos, 1.8, false, 5).is_err() {
                continue;
            }
            cur_pos = ctl.state()?.block_pos;
        }
        let mut broke = tools.break_block_fast(ctl, pos, &blk);
        // Target ore occluded behind 1-2 wall blocks: peel cover and retry immediately.
        if !broke
            && cur_pos.dist2(pos) <= 18.0
            && peel_occluding_blocks(ctl, &mut world, &mut tools, cur_pos, pos)
        {
            broke = tools.break_block_fast(ctl, pos, &blk);
        }
        if broke {
            world.remove(&pos);
            have += 1;
            mined += 1;
            last_mined = Some(pos);
        }
    }
    if let Some(last_pos) = last_mined {
        // Verify the broken ore actually landed in inventory (walks onto drop without vacuuming trash).
        safe_collect(ctl, last_pos, 8);
        let final_have = verify_drop_collected(ctl, last_pos, count_items, before_have)?;
        return Ok((final_have >= target_count, mined));
    }
    Ok((count_items_in_inv(ctl, count_items)? >= target_count, mined))
}
