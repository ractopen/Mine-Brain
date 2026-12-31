//! Verified portal block placement, `flint_and_steel` ignition confirmation,
//! water damming, and obsidian/lava-lake helpers.

use crate::action::{NavCheck, break_block_cached};
use crate::blackboard::Blackboard;
use crate::inventory::select_or_swap;
use crate::nav::navigate_step_blocking;
use crate::nav_walk::check_loop_reflex;
use crate::portal::reclaim_nearby_water;
use crate::verify::verify_place;
use mb_protocol::client::HorizonClient;
use mb_protocol::types::{BlockPos, CtlResult};
use mb_world::blocks::{is_air_like, is_hazard, is_liquid, is_passable};
use std::collections::HashSet;
use std::time::{Duration, Instant};

pub(crate) fn place_verified(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
    pos: BlockPos,
    item: &str,
) -> bool {
    if let Ok(existing) = ctl.block(pos) {
        if existing == item {
            bb.world.set_block(pos, format!("minecraft:{item}"));
            return true;
        }
        if !is_air_like(&existing) && !is_passable(&existing) && !is_liquid(&existing) {
            let _ = break_block_cached(ctl, bb, pos, 5);
        }
    }
    for _ in 0..3 {
        if verify_place(ctl, bb, pos, item, Some(&[item]), false, false).unwrap_or(false) {
            return true;
        }
    }
    false
}

/// Ignite a complete 4x5 portal frame via `verify_place` / `interact up`, confirm `nether_portal`
/// exists before stepping in, and wait for dimension transition.
pub fn ignite_and_enter(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
    interior: BlockPos,
    stand: BlockPos,
    is_z_axis: bool,
    target_nether: bool,
) -> CtlResult<bool> {
    let _ = navigate_step_blocking(ctl, bb, stand, 1, 15);
    let _ = select_or_swap(ctl, bb, "flint_and_steel");
    let mut lit = false;
    for d in [0, 1] {
        let (dx, dz) = if is_z_axis { (0, d) } else { (d, 0) };
        let fire_pos = interior.offset(dx, 0, dz);
        let bot = interior.offset(dx, -1, dz);
        let _ = ctl.interact(bot, Some("up"));
        let _ = ctl.run_raw(&["wait", "4"]);
        if ctl.block(fire_pos).ok().as_deref() == Some("nether_portal")
            || !ctl
                .find_block("nether_portal", 10)
                .unwrap_or_default()
                .is_empty()
        {
            lit = true;
            break;
        }
        if verify_place(
            ctl,
            bb,
            fire_pos,
            "flint_and_steel",
            Some(&["fire", "nether_portal"]),
            false,
            false,
        )
        .unwrap_or(false)
        {
            let _ = ctl.run_raw(&["wait", "4"]);
            if ctl.block(fire_pos).ok().as_deref() == Some("nether_portal")
                || !ctl
                    .find_block("nether_portal", 10)
                    .unwrap_or_default()
                    .is_empty()
            {
                lit = true;
                break;
            }
        }
    }
    if !lit {
        for d in [0, 1] {
            let (dx, dz) = if is_z_axis { (0, d) } else { (d, 0) };
            let fp = interior.offset(dx, 0, dz);
            if ctl.block(fp).ok().as_deref() == Some("fire") {
                let _ = ctl.break_block(fp, 2);
            }
        }
        return Ok(false);
    }
    enter_lit_portal(ctl, bb, interior, target_nether)
}

/// Walk cleanly into an already-lit `nether_portal` block: drop to the lowest portal floor Y,
/// clear any non-obsidian scaffold blocks on the player's approach side, bridge any 1-block pit,
/// step directly inside the purple portal blocks, and wait for dimension transition.
pub fn enter_lit_portal(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
    portal_hit: BlockPos,
    target_nether: bool,
) -> CtlResult<bool> {
    let mut floor = portal_hit;
    while floor.y > -60
        && ctl.block(floor.offset(0, -1, 0)).ok().as_deref() == Some("nether_portal")
    {
        floor = floor.offset(0, -1, 0);
    }
    let cur = bb.snap.state.block_pos;
    if cur.dist(floor) > 5.0 {
        if floor.y > cur.y + 4 {
            let _ = crate::nav_vertical::climb_to_y(ctl, bb, floor.y, 120, false)?;
            bb.refresh(ctl)?;
        } else if cur.y > floor.y + 5 {
            let _ = crate::portal::safe_dig_down_to(ctl, bb, floor.y + 1, 90, false)?;
            bb.refresh(ctl)?;
        }
        let now = bb.snap.state.block_pos;
        let nav_t = (now.dist(floor) as u64 + 20).clamp(24, 150);
        let _ = navigate_step_blocking(ctl, bb, floor, 2, nav_t)?;
        bb.refresh(ctl)?;
        if check_loop_reflex(ctl, bb)? == NavCheck::YieldUser {
            return Ok(false);
        }
    }
    let cur = bb.snap.state.block_pos;
    let _ = bb.world.sync_box(ctl, floor, 4, 4);
    let mut approaches = [
        floor.offset(0, 0, -1),
        floor.offset(0, 0, 1),
        floor.offset(-1, 0, 0),
        floor.offset(1, 0, 0),
    ];
    approaches.sort_by(|a, b| a.dist2(cur).total_cmp(&b.dist2(cur)));
    for ap in approaches {
        let b0 = ctl.block(ap).unwrap_or_default();
        if b0 == "obsidian" || b0 == "nether_portal" {
            continue;
        }
        for dy in [1, 0] {
            let p = ap.offset(0, dy, 0);
            if let Ok(bn) = ctl.block(p)
                && !is_air_like(&bn)
                && !is_passable(&bn)
                && !is_liquid(&bn)
                && bn != "obsidian"
            {
                let _ = break_block_cached(ctl, bb, p, 5);
            }
        }
        let sub = ap.offset(0, -1, 0);
        if let Ok(sb) = ctl.block(sub)
            && (is_air_like(&sb) || is_passable(&sb) || is_liquid(&sb))
            && let Some(blk) = bb.throwaway_block()
        {
            let _ = verify_place(ctl, bb, sub, &blk, None, false, false);
        }
        break;
    }
    let _ = navigate_step_blocking(ctl, bb, floor, 1, 16);
    let _ = ctl.goto(floor, 0.25, false, 6);
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_secs(9) {
        bb.refresh(ctl)?;
        if check_loop_reflex(ctl, bb)? == NavCheck::YieldUser {
            return Ok(false);
        }
        if if target_nether {
            bb.snap.state.is_nether()
        } else {
            bb.snap.state.is_overworld()
        } {
            return Ok(true);
        }
        let pos = bb.snap.state.block_pos;
        if ctl.block(pos).ok().as_deref() != Some("nether_portal") {
            let _ = ctl.look_at(
                floor.x as f64 + 0.5,
                floor.y as f64 + 1.0,
                floor.z as f64 + 0.5,
            );
            let _ = ctl.run_raw(&["move", "forward", "0.55"]);
            let _ = ctl.goto(floor, 0.2, false, 3);
        } else {
            std::thread::sleep(Duration::from_millis(250));
        }
    }
    Ok(false)
}

/// Remove nearby water sources and dam adjacent flowing water so obsidian mines dry at full speed.
pub(crate) fn dam_nearby_water(ctl: &dyn HorizonClient, bb: &mut Blackboard) -> bool {
    let cur = bb.snap.state.block_pos;
    let _ = bb.world.sync_box(ctl, cur, 5, 3);
    let any_water = bb.world.name_at(cur).contains("water")
        || bb.world.name_at(cur.offset(0, 1, 0)).contains("water")
        || [(1, 0), (-1, 0), (0, 1), (0, -1)].iter().any(|&(dx, dz)| {
            bb.world.name_at(cur.offset(dx, 0, dz)).contains("water")
                || bb.world.name_at(cur.offset(dx, 1, dz)).contains("water")
        })
        || !bb
            .world
            .find_raw_state("minecraft:water[level=0]", cur, 3.6)
            .is_empty();
    if !any_water
        && !ctl.block(cur).unwrap_or_default().contains("water")
        && bb.snap.state.on_ground
    {
        return true;
    }
    reclaim_nearby_water(ctl, bb);
    let _ = bb.refresh(ctl);
    let cur = bb.snap.state.block_pos;
    let _ = bb.world.sync_box(ctl, cur, 5, 3);
    if let Some(dam_blk) = bb.throwaway_block() {
        for src in bb
            .world
            .find_raw_state("minecraft:water[level=0]", cur, 3.6)
            .into_iter()
            .filter(|&p| p != cur && p != cur.offset(0, 1, 0))
            .take(4)
        {
            if select_or_swap(ctl, bb, &dam_blk).unwrap_or(false)
                && ctl.place(src, Some(&dam_blk), false).is_ok()
            {
                bb.world.set_block(src, format!("minecraft:{dam_blk}"));
            }
        }
        for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            for dy in [0_i32, 1] {
                let adj = cur.offset(dx, dy, dz);
                if bb.world.name_at(adj).contains("water") {
                    let below = bb.world.name_at(adj.offset(0, -1, 0));
                    if !is_air_like(below)
                        && !is_liquid(below)
                        && select_or_swap(ctl, bb, &dam_blk).unwrap_or(false)
                        && ctl.place(adj, Some(&dam_blk), false).is_ok()
                    {
                        bb.world.set_block(adj, format!("minecraft:{dam_blk}"));
                    }
                }
            }
        }
        let _ = ctl.run_raw(&["wait", "8"]);
        let _ = bb.world.sync_box(ctl, cur, 4, 3);
        let _ = bb.refresh(ctl);
    }
    let now = bb.snap.state.block_pos;
    if bb.world.name_at(now).contains("water")
        || bb.world.name_at(now.offset(0, 1, 0)).contains("water")
    {
        'step: for r in [1_i32, 2] {
            for (dx, dz) in [(r, 0), (-r, 0), (0, r), (0, -r)] {
                for dy in [0_i32, 1] {
                    let cand = now.offset(dx, dy, dz);
                    let (dry, _) = bb.world.safe_step_info(cand);
                    let no_lava = [(1, 0), (-1, 0), (0, 1), (0, -1)]
                        .iter()
                        .all(|&(lx, lz)| !is_hazard(bb.world.name_at(cand.offset(lx, 0, lz))));
                    if dry
                        && no_lava
                        && is_air_like(bb.world.name_at(cand.offset(0, 1, 0)))
                        && ctl.goto(cand, 0.4, false, 3).is_ok()
                    {
                        let _ = bb.refresh(ctl);
                        break 'step;
                    }
                }
            }
        }
    }
    let fin = bb.snap.state.block_pos;
    !ctl.block(fin).unwrap_or_default().contains("water")
        && !ctl
            .block(fin.offset(0, 1, 0))
            .unwrap_or_default()
            .contains("water")
        && bb.snap.state.on_ground
}

pub(crate) fn safe_pickup_obsidian(ctl: &dyn HorizonClient, bb: &mut Blackboard, pos: BlockPos) {
    let _ = bb.world.sync_box(ctl, pos, 2, 2);
    let below = bb.world.name_at(pos.offset(0, -1, 0));
    let lava_around = [(0, -1, 0), (1, 0, 0), (-1, 0, 0), (0, 0, 1), (0, 0, -1)]
        .iter()
        .any(|&(dx, dy, dz)| is_hazard(bb.world.name_at(pos.offset(dx, dy, dz))));
    let (dry, _) = bb.world.safe_step_info(pos);
    if dry && !lava_around && !is_air_like(below) && !is_liquid(below) {
        let _ = ctl.goto(pos, 0.45, false, 4);
        return;
    }
    if let Ok(ents) = ctl.entities(8) {
        for e in ents
            .into_iter()
            .filter(|e| e.kind == "item" && e.mob_type == "obsidian" && e.distance <= 6.0)
        {
            let ep = BlockPos::from_f64(e.pos.0, e.pos.1, e.pos.2);
            let eb = bb.world.name_at(ep.offset(0, -1, 0));
            if !bb.world.is_hazard_at(ep) && !is_liquid(eb) && !is_air_like(eb) {
                let _ = ctl.goto(ep, 0.5, false, 3);
                break;
            }
        }
    }
}

pub(crate) fn find_deep_lava_lake(
    ctl: &dyn HorizonClient,
    cur: BlockPos,
    bad_lava: &HashSet<BlockPos>,
) -> Option<BlockPos> {
    const OFFSETS: [(i32, i32); 9] = [
        (0, 0),
        (32, 0),
        (-32, 0),
        (0, 32),
        (0, -32),
        (64, 0),
        (-64, 0),
        (0, 64),
        (0, -64),
    ];
    let mut best: Option<(usize, f64, BlockPos)> = None;
    for (ox, oz) in OFFSETS {
        let (cx, cz) = (cur.x + ox, cur.z + oz);
        let Ok(raw) = ctl.blocks_box_raw(
            BlockPos::new(cx - 15, -56, cz - 15),
            BlockPos::new(cx + 15, -53, cz + 15),
        ) else {
            continue;
        };
        let sources: Vec<BlockPos> = raw
            .into_iter()
            .filter(|(p, s)| {
                s == "minecraft:lava[level=0]" && !bad_lava.iter().any(|b| b.dist(*p) < 16.0)
            })
            .map(|(p, _)| p)
            .collect();
        if sources.len() >= 10 {
            if let Some(&nearest) = sources
                .iter()
                .min_by(|a, b| a.dist2(cur).total_cmp(&b.dist2(cur)))
            {
                let d = nearest.dist(cur);
                if best.is_none_or(|(bn, bd, _)| {
                    sources.len() > bn * 2 || (d < bd && sources.len() >= 20)
                }) {
                    best = Some((sources.len(), d, nearest));
                }
            }
        }
    }
    best.map(|(_, _, p)| p)
}

pub(crate) fn sweep_obsidian_drops(ctl: &dyn HorizonClient, bb: &mut Blackboard) -> CtlResult<()> {
    if let Ok(ents) = ctl.entities(10) {
        for e in ents
            .into_iter()
            .filter(|e| e.kind == "item" && e.mob_type == "obsidian" && e.distance <= 8.0)
        {
            let ep = BlockPos::from_f64(e.pos.0, e.pos.1, e.pos.2);
            let eb = bb.world.name_at(ep.offset(0, -1, 0));
            if !bb.world.is_hazard_at(ep) && !is_liquid(eb) && !is_air_like(eb) {
                let _ = ctl.goto(ep, 0.5, false, 3);
            }
        }
        bb.refresh(ctl)?;
    }
    Ok(())
}

pub(crate) fn cast_water_and_reclaim(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
    lpos: BlockPos,
    stand: BlockPos,
) -> CtlResult<()> {
    let pour_at = stand.offset(0, -1, 0);
    if select_or_swap(ctl, bb, "water_bucket")? {
        let two_deep = is_liquid(bb.world.name_at(lpos.offset(0, -1, 0)));
        let _ = ctl.look_at(
            pour_at.x as f64 + 0.5,
            pour_at.y as f64 + 1.0,
            pour_at.z as f64 + 0.5,
        );
        let _ = ctl.use_item();
        let _ = ctl.run_raw(&["wait", "24"]);
        if !two_deep {
            reclaim_nearby_water(ctl, bb);
            let _ = ctl.run_raw(&["wait", "10"]);
        } else {
            let back = stand.offset((stand.x - lpos.x).signum(), 0, (stand.z - lpos.z).signum());
            if is_air_like(bb.world.name_at(back))
                && is_air_like(bb.world.name_at(back.offset(0, 1, 0)))
                && !is_air_like(bb.world.name_at(back.offset(0, -1, 0)))
                && !is_liquid(bb.world.name_at(back.offset(0, -1, 0)))
            {
                let _ = ctl.goto(back, 0.4, false, 3);
            }
        }
        let _ = bb.world.sync_box(ctl, stand, 10, 5);
    }
    Ok(())
}
