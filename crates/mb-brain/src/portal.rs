//! Horizon-Native water-bucket sourcing, safe vertical dig-down, and obsidian/portal re-exports.

use crate::action::{NavCheck, break_batch_continuous, break_block_cached};
use crate::blackboard::Blackboard;
use crate::craft::craft_recipe;
use crate::inventory::{prune_clutter, select_or_swap};
use crate::loot::parse_locate_coords;
use crate::nav::navigate_step_blocking;
use crate::nav_vertical::surface_to_sky;
use crate::nav_walk::check_loop_reflex;
use crate::trace;
use mb_protocol::client::HorizonClient;
use mb_protocol::types::{BlockPos, CtlResult};
use mb_world::blocks::{is_air_like, is_hazard, is_liquid, is_unbreakable};
use mb_world::rules::{STONE_MATS, can_harvest};
use std::time::{Duration, Instant};

pub use crate::portal_build::{
    build_and_enter_nether_portal, find_existing_unlit_frame, try_repair_and_enter_ruined_portal,
};
pub use crate::portal_mine::gather_obsidian;
pub(crate) use crate::portal_ruined::reclaim_nearby_water;

pub(crate) fn is_obsidian_mob_threat(mob_type: &str) -> bool {
    const P1: &str = "cow,sheep,pig,chicken,villager,iron_golem,bat,squid,glow_squid,cod,salmon";
    const P2: &str = "horse,donkey,cat,wolf,fox,rabbit,bee,axolotl,turtle,frog,strider,armadillo,sniffer,camel,allay";
    !P1.split(',').chain(P2.split(',')).any(|p| p == mob_type)
}

/// True when standing next to an open drop, water, or lava at foot-floor level.
pub(crate) fn is_on_edge(bb: &Blackboard, cur: BlockPos) -> bool {
    [(1, 0), (-1, 0), (0, 1), (0, -1)].iter().any(|&(dx, dz)| {
        let floor = bb.world.name_at(cur.offset(dx, -1, dz));
        let side = bb.world.name_at(cur.offset(dx, 0, dz));
        is_air_like(floor) || is_liquid(floor) || is_hazard(floor) || is_hazard(side)
    })
}

/// Find exact `[level=0]` fluid source blocks via `WorldCache` + raw `blocks` fallback.
pub fn find_fluid_sources(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
    fluid: &str,
) -> Vec<BlockPos> {
    let want = format!("minecraft:{fluid}[level=0]");
    let cur = bb.snap.state.block_pos;
    let mut hits = bb.world.find_raw_state(&want, cur, 20.0);
    if hits.is_empty() {
        let _ = bb.world.sync_box(ctl, cur, 15, 12);
        hits = bb.world.find_raw_state(&want, cur, 22.0);
    }
    if hits.is_empty() {
        if let Ok(far) = ctl.find_block(fluid, 64) {
            let first = if fluid == "water" && cur.y >= 50 {
                far.iter()
                    .copied()
                    .find(|p| p.y >= 55)
                    .or_else(|| far.first().copied())
            } else {
                far.first().copied()
            };
            let highest = far.iter().copied().max_by_key(|p| p.y);
            for p in [first, highest].into_iter().flatten() {
                let _ = bb.world.sync_box(ctl, p, 12, 10);
            }
            hits = bb.world.find_raw_state(&want, cur, 72.0);
        }
    }
    hits
}

/// Fill an empty `bucket` into `water_bucket` from nearest open `[level=0]` water.
pub fn ensure_water_bucket(ctl: &dyn HorizonClient, bb: &mut Blackboard) -> CtlResult<bool> {
    if bb.count("water_bucket") >= 1 {
        return Ok(true);
    }
    if bb.count("bucket") < 1 {
        return Ok(false);
    }
    for _pass in 0..4 {
        let mut sources = find_fluid_sources(ctl, bb, "water");
        let cur = bb.snap.state.block_pos;
        sources.sort_by(|a, b| {
            let prefer_surf = cur.y >= 40;
            let a_surf =
                prefer_surf && a.y >= 55 && is_air_like(bb.world.name_at(a.offset(0, 1, 0)));
            let b_surf =
                prefer_surf && b.y >= 55 && is_air_like(bb.world.name_at(b.offset(0, 1, 0)));
            let a_open = is_air_like(bb.world.name_at(a.offset(0, 1, 0)));
            let b_open = is_air_like(bb.world.name_at(b.offset(0, 1, 0)));
            b_surf
                .cmp(&a_surf)
                .then_with(|| b_open.cmp(&a_open))
                .then_with(|| a.dist2(cur).total_cmp(&b.dist2(cur)))
        });
        let mut failed_pockets: Vec<BlockPos> = Vec::new();
        for w in sources
            .into_iter()
            .filter(|w| (w.y - cur.y).abs() <= 24)
            .take(12)
        {
            if failed_pockets.iter().any(|p| p.dist(w) <= 5.0) {
                continue;
            }
            let nav_s = ((bb.snap.state.block_pos.dist(w) * 1.4) as u64).clamp(10, 22);
            if !navigate_step_blocking(ctl, bb, w.offset(0, 1, 0), 1, nav_s)? {
                if bb.snap.state.user_takeover_active {
                    return Ok(false);
                }
                failed_pockets.push(w);
                continue;
            }
            let _ = bb.world.sync_box(ctl, w, 3, 3);
            let pcur = bb.snap.state.block_pos;
            let (sx, sz) = ((w.x - pcur.x).signum(), (w.z - pcur.z).signum());
            for open in [
                w.offset(0, 1, 0),
                w.offset(0, 2, 0),
                BlockPos::new(pcur.x + sx, pcur.y, pcur.z + sz),
                BlockPos::new(pcur.x + sx, pcur.y + 1, pcur.z + sz),
                BlockPos::new(pcur.x, pcur.y + 1, w.z),
                BlockPos::new(w.x, pcur.y + 1, pcur.z),
            ] {
                if open != w
                    && !is_air_like(bb.world.name_at(open))
                    && !is_liquid(bb.world.name_at(open))
                    && bb.world.is_safe_break(open)
                {
                    let _ = break_block_cached(ctl, bb, open, 5);
                }
            }
            if bb.world.name_at(w.offset(0, 1, 0)).contains("ice") {
                let _ = break_block_cached(ctl, bb, w.offset(0, 1, 0), 4);
            }
            if !select_or_swap(ctl, bb, "bucket")? {
                return Ok(false);
            }
            let _ = ctl.look_at(w.x as f64 + 0.5, w.y as f64 + 0.5, w.z as f64 + 0.5);
            let _ = ctl.use_item();
            bb.refresh(ctl)?;
            if bb.count("water_bucket") >= 1 {
                return Ok(true);
            }
            let _ = ctl.interact(w, Some("up"));
            bb.refresh(ctl)?;
            if bb.count("water_bucket") >= 1 {
                return Ok(true);
            }
        }
        if bb.snap.state.block_pos.y < 68 && !surface_to_sky(ctl, bb, 68, 120)? {
            break;
        }
        let cur2 = bb.snap.state.block_pos;
        if cur2.y >= 56 {
            let mut dest = cur2.offset(48, 0, 0);
            if bb.cheat_locate {
                if let Ok(v) = ctl.command("locate biome minecraft:river") {
                    if let Some(chat) = v.get("chat").and_then(|c| c.as_array()) {
                        if let Some((rx, rz)) = chat
                            .iter()
                            .filter_map(|l| l.as_str())
                            .find_map(parse_locate_coords)
                        {
                            dest = BlockPos::new(rx, 63, rz);
                        }
                    }
                }
            }
            let nav_t = ((cur2.hdist(dest) * 0.8) as u64).clamp(45, 110);
            let moved = navigate_step_blocking(ctl, bb, dest, 8, nav_t)?;
            bb.refresh(ctl)?;
            if !moved && cur2.y >= 82 && bb.snap.state.block_pos.hdist(cur2) < 8.0 {
                let _ = safe_dig_down_to(ctl, bb, 68, 45, false)?;
            }
        }
    }
    Ok(bb.count("water_bucket") >= 1)
}

fn col_ok(b: &Blackboard, p: BlockPos) -> bool {
    let no_haz = (1..=4).all(|d| {
        let s = b.world.name_at(p.offset(0, -d, 0));
        !is_liquid(s) && !is_hazard(s) && !is_unbreakable(s)
    }) && [(1, 0), (-1, 0), (0, 1), (0, -1)].iter().all(|&(dx, dz)| {
        (1..=2).all(|d| {
            let s = b.world.name_at(p.offset(dx, -d, dz));
            !is_liquid(s) && !is_hazard(s)
        })
    });
    let catch = !is_air_like(b.world.name_at(p.offset(0, -2, 0)))
        || !is_air_like(b.world.name_at(p.offset(0, -3, 0)));
    no_haz && catch
}

fn find_solid_col(
    b: &Blackboard,
    cur: BlockPos,
    radii: &[i32],
    skip: &std::collections::HashSet<BlockPos>,
) -> Option<BlockPos> {
    for &r in radii {
        for (dx, dz) in [
            (r, 0),
            (0, r),
            (-r, 0),
            (0, -r),
            (r, r),
            (-r, r),
            (r, -r),
            (-r, -r),
        ] {
            let cand = cur.offset(dx, 0, dz);
            if !skip.contains(&cand) && col_ok(b, cand) {
                return Some(cand);
            }
        }
    }
    None
}

/// Fast voxel-verified 1x1 dig-down to `target_y` (finds solid pillar past cave roofs/aquifers).
pub fn safe_dig_down_to(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
    target_y: i32,
    timeout_s: u64,
    stop_for_diamonds: bool,
) -> CtlResult<bool> {
    let (start, deadline) = (Instant::now(), Duration::from_secs(timeout_s.max(30)));
    let (mut step_n, mut sidestep, mut last_y, mut same_y) = (0u32, 0usize, i32::MAX, 0u8);
    let mut last_prune = Instant::now() - Duration::from_secs(60);
    let mut tried_cols = std::collections::HashSet::new();
    while start.elapsed() < deadline {
        bb.refresh(ctl)?;
        match check_loop_reflex(ctl, bb)? {
            NavCheck::YieldUser => return Ok(false),
            NavCheck::Handled => continue,
            _ => {}
        }
        let cur = bb.snap.state.block_pos;
        if cur.y <= target_y {
            return Ok(true);
        }
        if cur.y < last_y {
            (last_y, same_y) = (cur.y, 0);
            tried_cols.clear();
        } else {
            same_y += 1;
        }
        if bb.free_slots() <= 2 && last_prune.elapsed() >= Duration::from_secs(20) {
            last_prune = Instant::now();
            let _ = prune_clutter(ctl, bb, 8);
        }
        if bb.count("stone_pickaxe") == 0
            && bb.count("diamond_pickaxe") == 0
            && bb.count_any(STONE_MATS) >= 3
            && bb.wood_plank_equivalents() >= 2
        {
            let _ = craft_recipe(ctl, bb, "stone_pickaxe");
        }
        if step_n % 4 == 0 {
            let _ = bb.world.sync_box(ctl, cur, 6, 8);
            if stop_for_diamonds
                && cur.y <= -16
                && !ctl
                    .find_block("deepslate_diamond_ore", 20)
                    .unwrap_or_default()
                    .is_empty()
            {
                return Ok(true);
            }
        }
        let below = cur.offset(0, -1, 0);
        let bname = bb.world.name_at(below).to_string();
        if same_y < 3
            && col_ok(bb, cur)
            && (is_air_like(&bname) || can_harvest(&bname, &bb.snap.slots))
        {
            if is_air_like(&bname) {
                if same_y > 0 {
                    let _ = ctl.look_at(cur.x as f64 + 0.5, cur.y as f64, cur.z as f64 + 0.5);
                    let _ = ctl.run_raw(&["move", "forward", "0.35"]);
                } else {
                    let _ = ctl.goto(below, 0.2, false, 2);
                }
                step_n += 1;
                continue;
            }
            let (px, _, pz) = bb.snap.state.pos;
            if (px - (cur.x as f64 + 0.5)).abs() > 0.22 || (pz - (cur.z as f64 + 0.5)).abs() > 0.22
            {
                let _ = ctl.goto(cur, 0.2, false, 2);
            }
            let mut down_batch = Vec::with_capacity(4);
            for d in 1..=4_i32 {
                let p = cur.offset(0, -d, 0);
                if p.y < target_y || !col_ok(bb, cur.offset(0, -(d - 1), 0)) {
                    break;
                }
                let bn = bb.world.name_at(p);
                if is_air_like(bn) || !can_harvest(bn, &bb.snap.slots) {
                    break;
                }
                down_batch.push(p);
            }
            if !down_batch.is_empty()
                && break_batch_continuous(ctl, bb, &down_batch, false, 4500) > 0
            {
                step_n += down_batch.len() as u32;
                continue;
            }
        } else if !is_air_like(&bname) && !can_harvest(&bname, &bb.snap.slots) {
            return Ok(false);
        }
        if same_y >= 3 {
            trace::nav_event(bb, "nav_stall", "dig_down_ledge", below, 1.0);
            same_y = 0;
        }
        let dest = find_solid_col(bb, cur, &[1, 2, 3, 5, 8, 12, 16], &tried_cols).or_else(|| {
            let _ = bb.world.sync_box(ctl, cur, 18, 8);
            find_solid_col(bb, cur, &[1, 2, 4, 8, 12, 16], &tried_cols)
        });
        let goal = dest.unwrap_or_else(|| {
            let (dx, dz) = [(8, 0), (0, 8), (-8, 0), (0, -8)][sidestep % 4];
            sidestep += 1;
            cur.offset(dx, 0, dz)
        });
        let reached = navigate_step_blocking(ctl, bb, goal, 0, 16)?;
        let _ = bb.refresh(ctl);
        let now = bb.snap.state.block_pos;
        let _ = bb.world.sync_box(ctl, now, 6, 8);
        if !reached || !col_ok(bb, now) {
            tried_cols.insert(goal);
            let mut dx = (goal.x - now.x).signum();
            let mut dz = if dx == 0 {
                (goal.z - now.z).signum()
            } else {
                0
            };
            if dx == 0 && dz == 0 {
                (dx, dz) = [(1, 0), (0, 1), (-1, 0), (0, -1)][sidestep % 4];
                sidestep += 1;
            }
            for p in [now.offset(dx, 1, dz), now.offset(dx, 0, dz)] {
                if ctl
                    .block(p)
                    .is_ok_and(|b| !is_air_like(&b) && !is_liquid(&b) && !is_unbreakable(&b))
                {
                    let _ = break_block_cached(ctl, bb, p, 6);
                }
            }
            let _ = ctl.goto(now.offset(dx, 0, dz), 0.35, false, 3);
            let _ = bb.world.sync_box(ctl, now.offset(dx, 0, dz), 6, 8);
        }
    }
    Ok(bb.snap.state.block_pos.y <= target_y)
}
