//! Horizon-Native surfacing (2x1 upward staircase to open sky), ore vein routing via `mb-pathfinder`,
//! and surface chunk exploration — zero `baritone-rs` or Mors dependency.

use super::horizon_native::{
    check_native_safety, count_items_in_inv, is_air_like, is_open_sky, native_mine_nearby_vein,
};
use super::horizon_path::{
    clear_if_solid, hotbar_throwaway, is_passable_non_solid, native_navigate_to,
};
use crate::ctl::{CtlClient, CtlResult};
use crate::types::{BlockPos, strip_mc_prefix};
use std::collections::HashSet;
use std::time::{Duration, Instant};

/// Horizon-Native surfacing: carves a safe dry 2x1 upward staircase (0ms shovel/pickaxe swap)
/// until `y >= min_y` AND `sky_light >= 12` (genuinely outside under open sky).
pub fn native_surface_to_sky(
    ctl: &dyn CtlClient,
    min_y: i32,
    timeout_s: u64,
    min_hp: f64,
) -> CtlResult<bool> {
    let start = Instant::now();
    let deadline = Duration::from_secs(timeout_s.max(20));
    let st0 = ctl.state()?;
    if st0.block_pos.y >= min_y && is_open_sky(ctl, st0.block_pos) {
        return Ok(true);
    }
    println!("[Native] Surfacing via safe 2x1 staircase (y >= {min_y} & sky_light >= 12)");
    let dirs = [(1, 0), (0, 1), (-1, 0), (0, -1)];
    let mut dir_idx = 0usize;

    while start.elapsed() < deadline {
        check_native_safety(ctl, min_hp)?;
        let cur = ctl.state()?.block_pos;
        if cur.y >= min_y && is_open_sky(ctl, cur) {
            return Ok(true);
        }
        let min_b = BlockPos {
            x: cur.x - 3,
            y: cur.y - 1,
            z: cur.z - 3,
        };
        let max_b = BlockPos {
            x: cur.x + 3,
            y: cur.y + 5,
            z: cur.z + 3,
        };
        let mut world = ctl.blocks_box(min_b, max_b)?;
        let (dx, dz) = dirs[dir_idx % 4];
        let nx = cur.x + dx;
        let nz = cur.z + dz;
        let ok = clear_if_solid(
            ctl,
            &mut world,
            BlockPos {
                x: cur.x,
                y: cur.y + 2,
                z: cur.z,
            },
        ) && clear_if_solid(
            ctl,
            &mut world,
            BlockPos {
                x: nx,
                y: cur.y + 2,
                z: nz,
            },
        ) && clear_if_solid(
            ctl,
            &mut world,
            BlockPos {
                x: nx,
                y: cur.y + 1,
                z: nz,
            },
        );
        if !ok {
            dir_idx += 1;
            continue;
        }
        let step_floor = BlockPos {
            x: nx,
            y: cur.y,
            z: nz,
        };
        let floor_blk = world
            .get(&step_floor)
            .cloned()
            .unwrap_or_else(|| ctl.block(step_floor).unwrap_or_default());
        if (is_air_like(&floor_blk) || is_passable_non_solid(&floor_blk))
            && let Some(blk) = hotbar_throwaway(ctl)
        {
            let _ = ctl.select(&blk);
            let _ = ctl.place(step_floor, Some(&blk), false);
        }
        let next_pos = BlockPos {
            x: nx,
            y: cur.y + 1,
            z: nz,
        };
        if ctl.goto(next_pos, 0.3, false, 5).is_err()
            || ctl.state().map(|s| s.block_pos.y <= cur.y).unwrap_or(true)
        {
            dir_idx += 1;
        }
    }
    let cur = ctl.state()?.block_pos;
    Ok(cur.y >= min_y && is_open_sky(ctl, cur))
}

/// Horizon-Native ore/block hunter: combines local `11x7x11` vein mining with `find_block(48)` +
/// 3D `mb-pathfinder` tunneling (`native_navigate_to`) — zero Baritone needed.
pub fn native_mine_ore_targets(
    ctl: &dyn CtlClient,
    target_count: i32,
    count_items: &[String],
    blocks: &[String],
    timeout_s: u64,
    min_hp: f64,
) -> CtlResult<bool> {
    let start = Instant::now();
    let deadline = Duration::from_secs(timeout_s.max(30));
    let mut bad: HashSet<BlockPos> = HashSet::new();

    while start.elapsed() < deadline {
        check_native_safety(ctl, min_hp)?;
        if count_items_in_inv(ctl, count_items)? >= target_count {
            let _ = ctl.collect(8);
            return Ok(true);
        }
        if native_mine_nearby_vein(ctl, blocks, count_items, target_count, min_hp)? {
            return Ok(true);
        }
        let cur = ctl.state()?.block_pos;
        let mut best: Option<(f64, BlockPos)> = None;
        for blk in blocks {
            if let Ok(hits) = ctl.find_block(strip_mc_prefix(blk), 48) {
                for p in hits {
                    if bad.contains(&p) || p.y < -58 {
                        continue;
                    }
                    let d = cur.dist2(p);
                    if best.is_none_or(|(bd, _)| d < bd) {
                        best = Some((d, p));
                    }
                }
            }
        }
        let Some((_, target)) = best else {
            return Ok(false);
        };
        println!(
            "[Native] Tunneling via mb-pathfinder to {:?} at ({},{},{})",
            blocks, target.x, target.y, target.z
        );
        if !native_navigate_to(ctl, target, 2, 28, min_hp)? {
            bad.insert(target);
            if bad.len() >= 6 {
                return Ok(false);
            }
        }
        let _ = native_mine_nearby_vein(ctl, blocks, count_items, target_count, min_hp)?;
    }
    Ok(count_items_in_inv(ctl, count_items)? >= target_count)
}

/// Horizon-Native chunk explorer for `HuntUntil` (walks 16 blocks along rotating headings, zero Baritone).
pub fn native_explore_step(ctl: &dyn CtlClient, idx: usize) {
    const DIRS: [(i32, i32); 8] = [
        (16, 0),
        (0, 16),
        (-16, 0),
        (0, -16),
        (14, 14),
        (-14, 14),
        (-14, -14),
        (14, -14),
    ];
    if let Ok(st) = ctl.state() {
        let (dx, dz) = DIRS[idx % DIRS.len()];
        let dst = BlockPos {
            x: st.block_pos.x + dx,
            y: st.block_pos.y,
            z: st.block_pos.z + dz,
        };
        let _ = ctl.goto(dst, 3.0, st.food > 12, 6);
    }
}
