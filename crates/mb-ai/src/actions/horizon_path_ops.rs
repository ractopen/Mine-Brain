//! Horizon-Native zero-pause surfacing (2x1 upward staircase with cached `VoxelCache` + `ToolCache`),
//! ore vein routing via `mb-pathfinder`, and surface chunk exploration — zero Baritone/Mors dependency.

use super::horizon_native::{
    SafetyClock, ToolCache, count_items_in_inv, is_air_like, is_open_sky, is_safe_voxel_break,
    native_mine_nearby_vein,
};
use super::horizon_path::{is_passable_non_solid, native_navigate_to};
use super::horizon_planner::{TargetQueue, safe_collect};
use crate::combat::BLOCK_OFF_ITEMS;
use crate::ctl::{CtlClient, CtlResult};
use crate::types::{BlockPos, strip_mc_prefix};
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

/// Cached local `blocks_box` so tunneling/surfacing doesn't re-query Horizon every single block.
pub struct VoxelCache {
    pub center: BlockPos,
    pub half_xz: i32,
    pub half_y: i32,
    pub world: HashMap<BlockPos, String>,
}

impl VoxelCache {
    pub fn load(
        ctl: &dyn CtlClient,
        center: BlockPos,
        half_xz: i32,
        half_y: i32,
    ) -> CtlResult<Self> {
        let bp = |x, y, z| BlockPos { x, y, z };
        let world = ctl.blocks_box(
            bp(center.x - half_xz, center.y - half_y, center.z - half_xz),
            bp(center.x + half_xz, center.y + half_y, center.z + half_xz),
        )?;
        Ok(Self {
            center,
            half_xz,
            half_y,
            world,
        })
    }

    pub fn ensure_near(&mut self, ctl: &dyn CtlClient, pos: BlockPos) -> CtlResult<()> {
        let margin_xz = (self.half_xz - 4).max(3);
        let margin_y = (self.half_y - 4).max(3);
        if (pos.x - self.center.x).abs() >= margin_xz
            || (pos.z - self.center.z).abs() >= margin_xz
            || (pos.y - self.center.y).abs() >= margin_y
        {
            *self = Self::load(ctl, pos, self.half_xz, self.half_y)?;
        }
        Ok(())
    }
}

pub fn hotbar_throwaway(ctl: &dyn CtlClient) -> Option<String> {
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

pub fn clear_if_solid_fast(
    ctl: &dyn CtlClient,
    world: &mut HashMap<BlockPos, String>,
    tools: &mut ToolCache,
    pos: BlockPos,
) -> bool {
    let Some(blk) = world.get(&pos).cloned() else {
        return true;
    };
    if is_air_like(&blk) || is_passable_non_solid(&blk) {
        return true;
    }
    if !is_safe_voxel_break(world, pos) {
        return false;
    }
    let is_falling = matches!(blk.as_str(), "gravel" | "sand" | "red_sand");
    if tools.break_block_fast(ctl, pos, &blk) {
        world.remove(&pos);
        // Gravity blocks (gravel/sand) fall straight back into `pos` — drain the column until clear!
        if is_falling {
            for _ in 0..8 {
                std::thread::sleep(Duration::from_millis(260));
                let Ok(cur_b) = ctl.block(pos) else { break };
                if is_air_like(&cur_b) || is_passable_non_solid(&cur_b) {
                    break;
                }
                if !tools.break_block_fast(ctl, pos, &cur_b) {
                    return false;
                }
            }
        }
        true
    } else {
        false
    }
}

/// Score a cardinal staircase direction: prefer zero liquids and fewest solid blocks along the next 8 steps.
fn best_stair_dir_index(vcache: &VoxelCache, cur: BlockPos) -> usize {
    const DIRS: [(i32, i32); 4] = [(1, 0), (0, 1), (-1, 0), (0, -1)];
    let mut best_i = 0usize;
    let mut best_score = i32::MAX;
    for (idx, &(dx, dz)) in DIRS.iter().enumerate() {
        let mut score = 0i32;
        for step in 1..=8 {
            let x = cur.x + dx * step;
            let y = cur.y + step;
            let z = cur.z + dz * step;
            for dy in [0, 1] {
                let p = BlockPos { x, y: y + dy, z };
                if !is_safe_voxel_break(&vcache.world, p) {
                    score += 1000;
                } else if let Some(b) = vcache.world.get(&p)
                    && !is_air_like(b)
                    && !is_passable_non_solid(b)
                {
                    score += 1;
                }
            }
        }
        if score < best_score {
            best_score = score;
            best_i = idx;
        }
    }
    best_i
}

/// Horizon-Native surfacing: uses ONE cached `VoxelCache` + `ToolCache` to carve a smooth, continuous
/// 2x1 upward staircase (zero per-block `blocks_box`/`inventory`/`state` pauses) until `y >= min_y` & `sky_light >= 12`.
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
    println!("[Native] Fast cached 2x1 staircase surfacing (y >= {min_y} & sky_light >= 12)");
    const DIRS: [(i32, i32); 4] = [(1, 0), (0, 1), (-1, 0), (0, -1)];
    let mut tools = ToolCache::sync(ctl);
    let mut safety = SafetyClock::new(1800);
    let mut vcache = VoxelCache::load(ctl, st0.block_pos, 12, 12)?;
    let mut dir_idx = best_stair_dir_index(&vcache, st0.block_pos);
    let mut throwaway = hotbar_throwaway(ctl);
    let mut cur = st0.block_pos;
    let mut stuck_turns = 0u32;

    while start.elapsed() < deadline {
        safety.tick(ctl, min_hp, false)?;
        if cur.y >= min_y && is_open_sky(ctl, cur) {
            return Ok(true);
        }
        vcache.ensure_near(ctl, cur)?;
        let (dx, dz) = DIRS[dir_idx % 4];
        let nx = cur.x + dx;
        let nz = cur.z + dz;
        // Break in line-of-sight order: overhead (cur.y+2) -> forward face (nx,cur.y+1) -> forward ceiling (nx,cur.y+2).
        let bp = |x, y, z| BlockPos { x, y, z };
        let ok =
            clear_if_solid_fast(
                ctl,
                &mut vcache.world,
                &mut tools,
                bp(cur.x, cur.y + 2, cur.z),
            ) && clear_if_solid_fast(ctl, &mut vcache.world, &mut tools, bp(nx, cur.y + 1, nz))
                && clear_if_solid_fast(ctl, &mut vcache.world, &mut tools, bp(nx, cur.y + 2, nz));
        if !ok {
            dir_idx += 1;
            stuck_turns += 1;
            if stuck_turns == 4 || stuck_turns == 7 {
                native_explore_step(ctl, stuck_turns as usize);
                cur = ctl.state()?.block_pos;
            }
            if stuck_turns >= 10 {
                return Ok(false);
            }
            continue;
        }
        let step_floor = bp(nx, cur.y, nz);
        if vcache
            .world
            .get(&step_floor)
            .is_none_or(|b| is_air_like(b) || is_passable_non_solid(b))
        {
            if throwaway.is_none() {
                throwaway = hotbar_throwaway(ctl);
            }
            if let Some(blk) = throwaway.as_deref() {
                if tools.held.as_deref() != Some(blk) {
                    let _ = ctl.select(blk);
                    tools.held = Some(blk.to_string());
                }
                let place_ok = ctl.place(step_floor, Some(blk), false).is_ok()
                    || (ctl.place(bp(nx, cur.y - 1, nz), Some(blk), false).is_ok()
                        && ctl.place(step_floor, Some(blk), false).is_ok());
                if place_ok {
                    vcache.world.insert(step_floor, blk.to_string());
                }
            }
        }
        let moved = ctl.goto(bp(nx, cur.y + 1, nz), 0.3, false, 4).is_ok();
        let after = ctl.state()?.block_pos;
        if !moved || after.y <= cur.y {
            dir_idx += 1;
            stuck_turns += 1;
            cur = after;
            if stuck_turns >= 4 {
                // Dodge horizontally around overhead water pockets or dense tree canopies.
                native_explore_step(ctl, stuck_turns as usize);
                cur = ctl.state()?.block_pos;
                if stuck_turns >= 10 {
                    return Ok(cur.y >= min_y && is_open_sky(ctl, cur));
                }
            }
        } else {
            stuck_turns = 0;
            cur = after;
        }
    }
    Ok(cur.y >= min_y && is_open_sky(ctl, cur))
}

/// Horizon-Native ore/block hunter: combines local `11x7x11` burst vein mining with `find_block(48)` +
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
    let mut queue = TargetQueue::new(25);
    let mut relocates = 0usize;
    let mut safety = SafetyClock::new(1500);
    let relocate = |cur: BlockPos,
                    rel: &mut usize,
                    bad: &mut HashSet<BlockPos>,
                    q: &mut TargetQueue|
     -> bool {
        if *rel >= 4 {
            return false;
        }
        let (dx, dz) = [(10, 0), (0, 10), (-10, 0), (0, -10)][*rel % 4];
        *rel += 1;
        bad.clear();
        q.clear();
        let esc = BlockPos {
            x: cur.x + dx,
            y: cur.y,
            z: cur.z + dz,
        };
        println!(
            "[Native] Auto-guard: relocating to ({},{},{})",
            esc.x, esc.y, esc.z
        );
        let _ = native_navigate_to(ctl, esc, 2, 16, min_hp);
        true
    };

    while start.elapsed() < deadline {
        safety.tick(ctl, min_hp, false)?;
        let cur = ctl.state()?.block_pos;
        if count_items_in_inv(ctl, count_items)? >= target_count {
            safe_collect(ctl, cur, 8);
            return Ok(true);
        }
        let (met, _) = native_mine_nearby_vein(ctl, blocks, count_items, target_count, min_hp)?;
        if met {
            return Ok(true);
        }
        let cur = ctl.state()?.block_pos;
        if queue.is_stale() {
            let mut cands = Vec::new();
            for blk in blocks {
                if let Ok(hits) = ctl.find_block(strip_mc_prefix(blk), 48) {
                    cands.extend(hits.into_iter().filter(|p| !bad.contains(p) && p.y >= -58));
                }
            }
            queue.refill(cur, cands, 16);
        }
        let Some(target) = queue.pop_valid(&bad) else {
            if !relocate(cur, &mut relocates, &mut bad, &mut queue) {
                return Ok(false);
            }
            continue;
        };
        println!(
            "[Native] Pre-queued route to {:?} at ({},{},{})",
            blocks, target.x, target.y, target.z
        );
        let nav_ok = native_navigate_to(ctl, target, 1, 28, min_hp)?;
        let (met2, mined2) =
            native_mine_nearby_vein(ctl, blocks, count_items, target_count, min_hp)?;
        if met2 {
            return Ok(true);
        }
        if !nav_ok || mined2 == 0 {
            bad.insert(target);
            if bad.len() >= 5 && !relocate(cur, &mut relocates, &mut bad, &mut queue) {
                return Ok(false);
            }
        }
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
        let (dx, dz) = DIRS[idx % 8];
        let _ = ctl.goto(
            BlockPos {
                x: st.block_pos.x + dx,
                y: st.block_pos.y,
                z: st.block_pos.z + dz,
            },
            3.0,
            st.food > 12,
            6,
        );
    }
}
