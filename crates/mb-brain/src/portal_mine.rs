//! Shoreline dry-obsidian casting and watched obsidian harvesting (`kind == "mob"` safety check).

use crate::action::NavCheck;
use crate::blackboard::Blackboard;
use crate::inventory::{prune_clutter, select_or_swap};
use crate::nav::navigate_step_blocking;
use crate::nav_walk::check_loop_reflex;
use crate::portal::{
    ensure_water_bucket, find_fluid_sources, is_obsidian_mob_threat, is_on_edge,
    reclaim_nearby_water, safe_dig_down_to,
};
use crate::portal_build::{
    find_existing_unlit_frame, find_pour_spot, seek_lava_fallback,
    try_repair_and_enter_ruined_portal,
};
use crate::portal_ignite::{cast_water_and_reclaim, safe_pickup_obsidian, sweep_obsidian_drops};
use crate::trace;
use mb_protocol::client::HorizonClient;
use mb_protocol::types::{BlockPos, CtlError, CtlResult};
use mb_world::blocks::{is_air_like, is_hazard, is_liquid, is_passable};
use std::collections::HashSet;
use std::time::{Duration, Instant};

pub(crate) use crate::portal_ignite::dam_nearby_water;

fn dry_or_dammed(ctl: &dyn HorizonClient, bb: &mut Blackboard, cur: BlockPos) -> bool {
    (!bb.world.name_at(cur).contains("water")
        && !bb.world.name_at(cur.offset(0, 1, 0)).contains("water")
        && bb.snap.state.on_ground)
        || dam_nearby_water(ctl, bb)
}

fn hold_mine(ctl: &dyn HorizonClient, pos: BlockPos, sneak: bool, down: bool) {
    if down {
        let _ = ctl.look_at(pos.x as f64 + 0.5, pos.y as f64 + 0.5, pos.z as f64 + 0.5);
        if sneak {
            let _ = ctl.run_raw(&["key", "shift", "down"]);
        }
        let _ = ctl.run_raw(&["mouse", "left", "down"]);
    } else {
        let _ = ctl.run_raw(&["mouse", "left", "up"]);
        if sneak {
            let _ = ctl.run_raw(&["key", "shift", "up"]);
        }
    }
}

/// Interruptible, edge-safe obsidian mining checking live `e.kind == "mob"` entities & takeover.
pub(crate) fn mine_obsidian_watched(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
    pos: BlockPos,
) -> CtlResult<bool> {
    bb.refresh(ctl)?;
    let cur = bb.snap.state.block_pos;
    if cur.dist(pos) > 3.6 {
        return Ok(false);
    }
    let (foot_live, head_live) = (
        ctl.block(cur).unwrap_or_default(),
        ctl.block(cur.offset(0, 1, 0)).unwrap_or_default(),
    );
    if (foot_live.contains("water") || head_live.contains("water") || !bb.snap.state.on_ground)
        && !dam_nearby_water(ctl, bb)
    {
        return Ok(false);
    }
    if bb.snap.state.block_pos.dist(pos) > 3.6 || !select_or_swap(ctl, bb, "diamond_pickaxe")? {
        return Ok(false);
    }
    let sneak = is_on_edge(bb, bb.snap.state.block_pos);
    hold_mine(ctl, pos, sneak, true);
    let (t0, limit, mut broken, mut occ) =
        (Instant::now(), Duration::from_millis(13_500), false, 0u8);
    while t0.elapsed() < limit {
        if ctl
            .block(pos)
            .is_ok_and(|live| is_air_like(&live) || is_passable(&live))
        {
            broken = true;
            break;
        }
        if ctl
            .state()
            .ok()
            .is_some_and(|st| st.looking_at_block.is_some_and(|(bp, _, _)| bp != pos))
        {
            occ += 1;
            if occ >= 4 {
                break;
            }
        } else {
            occ = 0;
        }
        bb.refresh(ctl)?;
        if bb.snap.state.user_takeover_active {
            break;
        }
        let now = bb.snap.state.block_pos;
        let danger = bb.damage_taken.is_some()
            || bb.snap.state.air <= 120
            || bb.snap.state.health <= bb.params.min_hp
            || is_hazard(bb.world.name_at(now))
            || is_hazard(bb.world.name_at(now.offset(0, -1, 0)))
            || bb.snap.entities.iter().any(|e| {
                e.kind == "mob" && e.distance <= 12.0 && is_obsidian_mob_threat(&e.mob_type)
            });
        if danger {
            hold_mine(ctl, pos, sneak, false);
            if check_loop_reflex(ctl, bb)? != NavCheck::Clear
                || bb.snap.state.block_pos.dist(pos) > 3.6
            {
                return Ok(false);
            }
            let _ = ctl.select("diamond_pickaxe");
            hold_mine(ctl, pos, sneak, true);
            continue;
        }
        if ctl.block(now).unwrap_or_default().contains("water")
            || !bb.snap.state.on_ground
            || now.dist(pos) > 3.8
        {
            hold_mine(ctl, pos, sneak, false);
            let _ = dam_nearby_water(ctl, bb);
            return Ok(false);
        }
        std::thread::sleep(Duration::from_millis(180));
    }
    hold_mine(ctl, pos, sneak, false);
    if broken {
        bb.world.clear_block(pos);
    }
    trace::break_event(bb, broken, pos, "obsidian");
    Ok(broken)
}

fn harvest_obs_list(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
    list: &[BlockPos],
    target: i32,
    quenched_mode: bool,
) -> CtlResult<i32> {
    if list.is_empty() || !select_or_swap(ctl, bb, "diamond_pickaxe")? {
        return Ok(0);
    }
    let _ = prune_clutter(ctl, bb, 6);
    bb.refresh(ctl)?;
    if !select_or_swap(ctl, bb, "diamond_pickaxe")? {
        return Ok(0);
    }
    let mut mined = 0;
    for &pos in list {
        if bb.count("obsidian") >= target || check_loop_reflex(ctl, bb)? != NavCheck::Clear {
            break;
        }
        let now = bb.snap.state.block_pos;
        if quenched_mode {
            if bb.world.name_at(now).contains("water") || now.dist(pos) > 4.2 {
                continue;
            }
            let head = pos.offset(0, 2, 0);
            let hn = bb.world.name_at(head);
            if !is_air_like(hn) && !is_liquid(hn) && bb.world.is_safe_break(head) {
                let _ = crate::action::break_block_cached(ctl, bb, head, 4);
            }
        } else if now.dist(pos) > 3.5 {
            let _ = navigate_step_blocking(ctl, bb, pos.offset(0, 1, 0), 1, 14);
            bb.refresh(ctl)?;
        }
        if bb.snap.state.block_pos.dist(pos) <= 3.6 && mine_obsidian_watched(ctl, bb, pos)? {
            mined += 1;
            if quenched_mode {
                let _ = ctl.run_raw(&["wait", "6"]);
            }
            safe_pickup_obsidian(ctl, bb, pos);
            bb.refresh(ctl)?;
        }
    }
    Ok(mined)
}

fn mine_safe_local_obsidian(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
    target: i32,
) -> CtlResult<i32> {
    bb.refresh(ctl)?;
    let cur = bb.snap.state.block_pos;
    let _ = bb.world.sync_box(ctl, cur, 8, 4);
    sweep_obsidian_drops(ctl, bb)?;
    if bb.count("obsidian") >= target {
        return Ok(0);
    }
    let mut mined = 0;
    let dry = dry_or_dammed(ctl, bb, cur);
    let cur = bb.snap.state.block_pos;
    if dry && bb.count("obsidian") < target {
        let mut quenched: Vec<BlockPos> = bb
            .world
            .find_named(&["obsidian"], cur, 4.0)
            .into_iter()
            .filter(|&p| {
                p != cur.offset(0, -1, 0)
                    && p.dist(cur) <= 3.5
                    && bb.world.name_at(p.offset(0, 1, 0)).contains("water")
            })
            .collect();
        quenched.sort_by(|a, b| a.dist2(cur).total_cmp(&b.dist2(cur)));
        mined += harvest_obs_list(ctl, bb, &quenched, target, true)?;
    }
    let _ = dam_nearby_water(ctl, bb);
    bb.refresh(ctl)?;
    if bb.count("obsidian") >= target {
        return Ok(mined);
    }
    let cur = bb.snap.state.block_pos;
    let _ = bb.world.sync_box(ctl, cur, 8, 4);
    let obs: Vec<BlockPos> = bb
        .world
        .find_named(&["obsidian"], cur, 8.0)
        .into_iter()
        .filter(|&p| bb.world.is_safe_obsidian(p))
        .collect();
    mined += harvest_obs_list(ctl, bb, &obs, target, false)?;
    Ok(mined)
}

/// Gather `target` obsidian cleanly, yielding on user takeover or survival reflexes.
pub fn gather_obsidian(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
    target: i32,
    timeout_s: u64,
) -> CtlResult<bool> {
    let _ = bb.world.sync_box(ctl, bb.snap.state.block_pos, 8, 6);
    if let Some(&p) = ctl
        .find_block("nether_portal", 128)
        .unwrap_or_default()
        .first()
        && crate::portal_ignite::enter_lit_portal(ctl, bb, p, true)?
    {
        return Ok(true);
    }
    if find_existing_unlit_frame(bb).is_some() || try_repair_and_enter_ruined_portal(ctl, bb)? {
        return Ok(true);
    }
    let (start, deadline) = (Instant::now(), Duration::from_secs(timeout_s.max(60)));
    let (mut bad_lava, mut bad_obs, mut explore_dir) = (HashSet::new(), HashSet::new(), 0usize);
    while start.elapsed() < deadline {
        bb.refresh(ctl)?;
        match check_loop_reflex(ctl, bb)? {
            NavCheck::YieldUser => return Ok(false),
            NavCheck::Handled => continue,
            _ => {}
        }
        let wait_night = bb.snap.state.is_overworld()
            && !bb.snap.state.is_daytime()
            && bb.snap.state.block_pos.y >= 52
            && bb.has_any_bed();
        if wait_night || bb.count("obsidian") >= target {
            return Ok(bb.count("obsidian") >= target);
        }
        if let Some(&p) = ctl
            .find_block("nether_portal", 128)
            .unwrap_or_default()
            .first()
            && crate::portal_ignite::enter_lit_portal(ctl, bb, p, true)?
        {
            return Ok(true);
        }
        if bb.count("water_bucket") == 0 && bb.count("bucket") >= 1 {
            reclaim_nearby_water(ctl, bb);
            if bb.count("water_bucket") == 0 {
                let _ = ensure_water_bucket(ctl, bb);
            }
        }
        let _ = mine_safe_local_obsidian(ctl, bb, target)?;
        if bb.count("obsidian") >= target {
            return Ok(true);
        }
        let cur = bb.snap.state.block_pos;
        let is_pillar = |p: BlockPos| {
            ctl.block(p.offset(0, 1, 0))
                .is_ok_and(|b| b.contains("obsidian"))
                || ctl
                    .block(p.offset(0, -1, 0))
                    .is_ok_and(|b| b.contains("obsidian"))
        };
        let nearby_obs = bb
            .world
            .find_named(&["obsidian"], cur, 18.0)
            .into_iter()
            .find(|&p| !bad_obs.contains(&p) && bb.world.is_safe_obsidian(p) && !is_pillar(p))
            .or_else(|| {
                ctl.find_block("obsidian", 48).ok().and_then(|v| {
                    v.into_iter().find(|p| {
                        !bad_obs.contains(p)
                            && (bb.world.name_at(*p) != "obsidian" || bb.world.is_safe_obsidian(*p))
                            && !is_pillar(*p)
                    })
                })
            });
        if let Some(opos) = nearby_obs {
            if cur.y > opos.y + 5 {
                let _ = crate::portal::safe_dig_down_to(ctl, bb, opos.y + 1, 60, false)?;
                bb.refresh(ctl)?;
            }
            let _ = navigate_step_blocking(ctl, bb, opos, 2, 28)?;
            let _ = bb.world.sync_box(ctl, opos, 6, 4);
            if try_repair_and_enter_ruined_portal(ctl, bb)? {
                return Ok(true);
            }
            if mine_safe_local_obsidian(ctl, bb, target)? == 0 {
                bad_obs.insert(opos);
            }
            continue;
        }
        if !ensure_water_bucket(ctl, bb)? {
            return Err(CtlError(
                "Cannot fill water_bucket for obsidian casting".into(),
            ));
        }
        let lavas = find_fluid_sources(ctl, bb, "lava");
        let Some((lpos, stand)) = find_pour_spot(bb, &lavas, &bad_lava) else {
            seek_lava_fallback(ctl, bb, cur, &mut bad_lava, &mut explore_dir)?;
            continue;
        };
        if cur.y > stand.y + 6 {
            let _ = safe_dig_down_to(ctl, bb, stand.y + 1, 90, false)?;
            let _ = bb.world.sync_box(ctl, stand, 10, 6);
        }
        let _ = navigate_step_blocking(ctl, bb, stand, 1, 35)?;
        bb.refresh(ctl)?;
        if bb.snap.state.block_pos.dist(stand.offset(0, -1, 0)) > 3.6 {
            bad_lava.insert(lpos);
            continue;
        }
        cast_water_and_reclaim(ctl, bb, lpos, stand)?;
        let mined = mine_safe_local_obsidian(ctl, bb, target)?;
        if bb.count("bucket") >= 1 && bb.count("water_bucket") == 0 {
            reclaim_nearby_water(ctl, bb);
        }
        if mined == 0 {
            bad_lava.insert(lpos);
        }
    }
    Ok(bb.count("obsidian") >= target)
}
