//! Horizon-Native water-bucket sourcing and dry shoreline obsidian casting.

use crate::action::{
    break_batch_continuous, break_block_cached, handle_nav_reflex, navigate_step_blocking,
    surface_to_sky,
};
use crate::blackboard::Blackboard;
use crate::craft::craft_recipe;
use crate::inventory::{prune_clutter, select_or_swap};
use crate::loot::parse_locate_coords;
use crate::trace;
use mb_protocol::client::HorizonClient;
use mb_protocol::types::{BlockPos, CtlError, CtlResult};
use mb_world::blocks::{is_air_like, is_hazard, is_liquid, is_passable, is_unbreakable};
use mb_world::rules::{STONE_MATS, can_harvest};
use std::collections::HashSet;
use std::time::{Duration, Instant};

pub use crate::portal_build::{
    build_and_enter_nether_portal, find_existing_unlit_frame, try_repair_and_enter_ruined_portal,
};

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
    for _pass in 0..2 {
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
                failed_pockets.push(w);
                continue;
            }
            let _ = bb.world.sync_box(ctl, w, 3, 3);
            let pcur = bb.snap.state.block_pos;
            let sx = (w.x - pcur.x).signum();
            let sz = (w.z - pcur.z).signum();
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
        // On open surface with no nearby water source: sprint over hills (`cur2.y`) toward river!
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
                            dest = BlockPos::new(rx, cur2.y.max(66), rz);
                        }
                    }
                }
            }
            let _ = navigate_step_blocking(ctl, bb, dest, 8, 45)?;
        }
    }
    Ok(bb.count("water_bucket") >= 1)
}

fn reclaim_nearby_water(ctl: &dyn HorizonClient, bb: &mut Blackboard) {
    if bb.count("bucket") < 1 {
        return;
    }
    let cur = bb.snap.state.block_pos;
    let _ = bb.world.sync_box(ctl, cur, 6, 3);
    if let Some(&w) = find_fluid_sources(ctl, bb, "water")
        .iter()
        .find(|&&p| p.dist(cur) <= 6.0)
    {
        if w.dist(cur) > 3.5 {
            let _ = navigate_step_blocking(ctl, bb, w, 2, 10);
            let _ = bb.refresh(ctl);
        }
        let now = bb.snap.state.block_pos;
        for b in [
            w.offset(0, 1, 0),
            BlockPos::new(now.x, now.y + 1, w.z),
            BlockPos::new(w.x, now.y + 1, now.z),
            BlockPos::new(now.x, w.y, w.z),
            BlockPos::new(w.x, w.y, now.z),
        ] {
            if b != w
                && !is_air_like(bb.world.name_at(b))
                && !is_liquid(bb.world.name_at(b))
                && bb.world.is_safe_break(b)
                && b.dist(now) <= 3.6
            {
                let _ = crate::action::break_block_cached(ctl, bb, b, 4);
            }
        }
        if select_or_swap(ctl, bb, "bucket").unwrap_or(false) {
            let _ = ctl.look_at(w.x as f64 + 0.5, w.y as f64 + 0.5, w.z as f64 + 0.5);
            let _ = ctl.use_item();
            let _ = bb.refresh(ctl);
            if bb.count("water_bucket") < 1 {
                let _ = ctl.interact(w, Some("up"));
                let _ = bb.refresh(ctl);
            }
        }
    }
}

/// True when standing next to an open drop, water, or lava at foot-floor level (sneak to hold edge).
pub(crate) fn is_on_edge(bb: &Blackboard, cur: BlockPos) -> bool {
    [(1, 0), (-1, 0), (0, 1), (0, -1)].iter().any(|&(dx, dz)| {
        let floor = bb.world.name_at(cur.offset(dx, -1, dz));
        let side = bb.world.name_at(cur.offset(dx, 0, dz));
        is_air_like(floor) || is_liquid(floor) || is_hazard(floor) || is_hazard(side)
    })
}

/// Remove nearby water sources and dam adjacent flowing water so obsidian mines dry at full speed
/// (water contact or floating cuts mining speed 5x and pushes the player into lava).
pub(crate) fn dam_nearby_water(ctl: &dyn HorizonClient, bb: &mut Blackboard) -> bool {
    let cur = bb.snap.state.block_pos;
    let _ = bb.world.sync_box(ctl, cur, 5, 3);
    let any_water_near = bb.world.name_at(cur).contains("water")
        || bb.world.name_at(cur.offset(0, 1, 0)).contains("water")
        || [(1, 0), (-1, 0), (0, 1), (0, -1)].iter().any(|&(dx, dz)| {
            bb.world.name_at(cur.offset(dx, 0, dz)).contains("water")
                || bb.world.name_at(cur.offset(dx, 1, dz)).contains("water")
        })
        || !bb
            .world
            .find_raw_state("minecraft:water[level=0]", cur, 3.6)
            .is_empty();
    if !any_water_near {
        let foot_live = ctl.block(cur).unwrap_or_default();
        if !foot_live.contains("water") && bb.snap.state.on_ground {
            return true;
        }
    }
    reclaim_nearby_water(ctl, bb);
    let _ = bb.refresh(ctl);
    let cur = bb.snap.state.block_pos;
    let _ = bb.world.sync_box(ctl, cur, 5, 3);

    // 1. Plug any remaining [level=0] water source within 3.5m (e.g. cave spring when bucket is full).
    if let Some(dam_blk) = bb.throwaway_block() {
        let sources: Vec<BlockPos> = bb
            .world
            .find_raw_state("minecraft:water[level=0]", cur, 3.6)
            .into_iter()
            .filter(|&p| p != cur && p != cur.offset(0, 1, 0))
            .collect();
        for src in sources.into_iter().take(4) {
            if select_or_swap(ctl, bb, &dam_blk).unwrap_or(false)
                && ctl.place(src, Some(&dam_blk), false).is_ok()
            {
                bb.world.set_block(src, format!("minecraft:{dam_blk}"));
            }
        }
        // 2. Dam any adjacent flowing water cell touching our feet or head so current stops pushing us.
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

    // 3. If our feet are STILL in water, step onto the nearest dry solid non-lava-adjacent block.
    let now = bb.snap.state.block_pos;
    let wet_now = bb.world.name_at(now).contains("water")
        || bb.world.name_at(now.offset(0, 1, 0)).contains("water");
    if wet_now {
        for r in [1_i32, 2] {
            for (dx, dz) in [(r, 0), (-r, 0), (0, r), (0, -r)] {
                for dy in [0_i32, 1] {
                    let cand = now.offset(dx, dy, dz);
                    let (dry, _) = bb.world.safe_step_info(cand);
                    let no_adj_lava = [(1, 0), (-1, 0), (0, 1), (0, -1)]
                        .iter()
                        .all(|&(lx, lz)| !is_hazard(bb.world.name_at(cand.offset(lx, 0, lz))));
                    if dry
                        && no_adj_lava
                        && is_air_like(bb.world.name_at(cand.offset(0, 1, 0)))
                        && ctl.goto(cand, 0.4, false, 3).is_ok()
                    {
                        let _ = bb.refresh(ctl);
                        break;
                    }
                }
            }
        }
    }
    let fin = bb.snap.state.block_pos;
    let foot_live = ctl.block(fin).unwrap_or_default();
    let head_live = ctl.block(fin.offset(0, 1, 0)).unwrap_or_default();
    !foot_live.contains("water") && !head_live.contains("water") && bb.snap.state.on_ground
}

/// Interruptible, surround-aware, edge-safe obsidian mining (~9.4s dry with diamond_pickaxe).
/// Polls every 180ms so creepers, lava, HP drops, or incoming water preempt immediately instead of
/// freezing blind inside a blocking 18s `break_block` call.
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
    // Never slow-mine obsidian (5x penalty!) while touching water or floating.
    let foot_live = ctl.block(cur).unwrap_or_default();
    let head_live = ctl.block(cur.offset(0, 1, 0)).unwrap_or_default();
    if (foot_live.contains("water") || head_live.contains("water") || !bb.snap.state.on_ground)
        && !dam_nearby_water(ctl, bb)
    {
        return Ok(false);
    }
    if bb.snap.state.block_pos.dist(pos) > 3.6 {
        return Ok(false);
    }
    if !select_or_swap(ctl, bb, "diamond_pickaxe")? {
        return Ok(false);
    }
    let sneak = is_on_edge(bb, bb.snap.state.block_pos);
    let _ = ctl.look_at(pos.x as f64 + 0.5, pos.y as f64 + 0.5, pos.z as f64 + 0.5);
    if sneak {
        let _ = ctl.run_raw(&["key", "shift", "down"]);
    }
    let _ = ctl.run_raw(&["mouse", "left", "down"]);
    let t0 = Instant::now();
    let limit = Duration::from_millis(13_500);
    let mut broken = false;
    let mut occluded_ticks = 0u8;
    while t0.elapsed() < limit {
        if let Ok(live) = ctl.block(pos) {
            if is_air_like(&live) || is_passable(&live) {
                broken = true;
                break;
            }
        }
        // Abort if a cobblestone generator / intervening block occludes our crosshair from `pos`.
        let wrong_target = ctl.run_raw(&["state"]).ok().is_some_and(|v| {
            let bp = v
                .get("looking_at")
                .and_then(|la| la.get("block"))
                .and_then(|b| b.get("pos"))
                .and_then(|p| p.as_array());
            bp.is_some_and(|a| {
                a.len() == 3
                    && (a[0].as_i64() != Some(pos.x as i64)
                        || a[1].as_i64() != Some(pos.y as i64)
                        || a[2].as_i64() != Some(pos.z as i64))
            })
        });
        if wrong_target {
            occluded_ticks += 1;
            if occluded_ticks >= 4 {
                break;
            }
        } else {
            occluded_ticks = 0;
        }
        bb.refresh(ctl)?;
        let now = bb.snap.state.block_pos;
        let danger = bb.damage_taken.is_some()
            || bb.snap.state.air <= 120
            || bb.snap.state.health <= bb.params.min_hp
            || is_hazard(bb.world.name_at(now))
            || is_hazard(bb.world.name_at(now.offset(0, -1, 0)))
            || bb
                .snap
                .entities
                .iter()
                .any(|e| e.kind == "hostile" && e.distance <= 12.0);
        if danger {
            let _ = ctl.run_raw(&["mouse", "left", "up"]);
            if sneak {
                let _ = ctl.run_raw(&["key", "shift", "up"]);
            }
            if handle_nav_reflex(ctl, bb)? {
                return Ok(false);
            }
            // Safe (e.g. walled mob): re-check aim/pickaxe and resume holding left click.
            if bb.snap.state.block_pos.dist(pos) > 3.6 {
                return Ok(false);
            }
            let _ = ctl.select("diamond_pickaxe");
            let _ = ctl.look_at(pos.x as f64 + 0.5, pos.y as f64 + 0.5, pos.z as f64 + 0.5);
            if sneak {
                let _ = ctl.run_raw(&["key", "shift", "down"]);
            }
            let _ = ctl.run_raw(&["mouse", "left", "down"]);
            continue;
        }
        // Abort immediately if flowing water reaches our feet, we float, or we drift out of reach.
        let now_foot = ctl.block(now).unwrap_or_default();
        if now_foot.contains("water") || !bb.snap.state.on_ground || now.dist(pos) > 3.8 {
            let _ = ctl.run_raw(&["mouse", "left", "up"]);
            if sneak {
                let _ = ctl.run_raw(&["key", "shift", "up"]);
            }
            let _ = dam_nearby_water(ctl, bb);
            return Ok(false);
        }
        std::thread::sleep(Duration::from_millis(180));
    }
    let _ = ctl.run_raw(&["mouse", "left", "up"]);
    if sneak {
        let _ = ctl.run_raw(&["key", "shift", "up"]);
    }
    if broken {
        bb.world.clear_block(pos);
        trace::break_event(bb, true, pos, "obsidian");
    } else {
        trace::break_event(bb, false, pos, "obsidian");
    }
    Ok(broken)
}

fn safe_pickup_obsidian(ctl: &dyn HorizonClient, bb: &mut Blackboard, pos: BlockPos) {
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

fn mine_safe_local_obsidian(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
    target: i32,
) -> CtlResult<i32> {
    bb.refresh(ctl)?;
    let cur = bb.snap.state.block_pos;
    let _ = bb.world.sync_box(ctl, cur, 8, 4);
    let mut mined = 0;

    // First sweep any already-dropped obsidian items sitting safely on the shelf!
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
        if bb.count("obsidian") >= target {
            return Ok(0);
        }
    }

    // Pass 1: If standing DRY next to water-covered obsidian (e.g. 2-deep lava lake),
    // dam any flow touching our feet first, then mine reachable water-topped obsidian safely!
    let mut player_dry = !bb.world.name_at(cur).contains("water")
        && !bb.world.name_at(cur.offset(0, 1, 0)).contains("water")
        && bb.snap.state.on_ground;
    if !player_dry {
        player_dry = dam_nearby_water(ctl, bb);
    }
    let cur = bb.snap.state.block_pos;
    if player_dry && bb.count("obsidian") < target {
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
        if !quenched.is_empty() && select_or_swap(ctl, bb, "diamond_pickaxe")? {
            let _ = prune_clutter(ctl, bb, 6);
            bb.refresh(ctl)?;
            for pos in quenched {
                if bb.count("obsidian") >= target {
                    break;
                }
                bb.refresh(ctl)?;
                if handle_nav_reflex(ctl, bb)? {
                    break;
                }
                let now = bb.snap.state.block_pos;
                if bb.world.name_at(now).contains("water") || now.dist(pos) > 4.2 {
                    continue;
                }
                let head_blk = pos.offset(0, 2, 0);
                if !is_air_like(bb.world.name_at(head_blk))
                    && !is_liquid(bb.world.name_at(head_blk))
                    && bb.world.is_safe_break(head_blk)
                {
                    let _ = crate::action::break_block_cached(ctl, bb, head_blk, 4);
                }
                if mine_obsidian_watched(ctl, bb, pos)? {
                    mined += 1;
                    let _ = ctl.run_raw(&["wait", "6"]);
                    safe_pickup_obsidian(ctl, bb, pos);
                    bb.refresh(ctl)?;
                }
            }
        }
    }

    // Pass 2: Reclaim water source, dam any leftover flow, sync cache, and harvest dry obsidian.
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
    if obs.is_empty() || !select_or_swap(ctl, bb, "diamond_pickaxe")? {
        return Ok(mined);
    }
    let _ = prune_clutter(ctl, bb, 6);
    bb.refresh(ctl)?;
    if !select_or_swap(ctl, bb, "diamond_pickaxe")? {
        return Ok(mined);
    }
    for pos in obs {
        if bb.count("obsidian") >= target {
            break;
        }
        bb.refresh(ctl)?;
        if handle_nav_reflex(ctl, bb)? {
            break;
        }
        if bb.snap.state.block_pos.dist(pos) > 3.5 {
            let _ = navigate_step_blocking(ctl, bb, pos.offset(0, 1, 0), 1, 14);
            bb.refresh(ctl)?;
        }
        if bb.snap.state.block_pos.dist(pos) > 3.6 {
            continue;
        }
        if mine_obsidian_watched(ctl, bb, pos)? {
            mined += 1;
            safe_pickup_obsidian(ctl, bb, pos);
            bb.refresh(ctl)?;
        }
    }
    Ok(mined)
}

/// Fast 8-probe `Y=-56..-53` scan for a real underground lava lake (`>= 10` `lava[level=0]` blocks).
fn find_deep_lava_lake(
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

/// Gather `target` obsidian: skips if frame/portal exists, harvests lava-free obsidian first,
/// else casts dry obsidian over 1-deep shoreline lava using `water_bucket` + re-scoop.
pub fn gather_obsidian(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
    target: i32,
    timeout_s: u64,
) -> CtlResult<bool> {
    let _ = bb.world.sync_box(ctl, bb.snap.state.block_pos, 8, 6);
    if !ctl
        .find_block("nether_portal", 24)
        .unwrap_or_default()
        .is_empty()
        || find_existing_unlit_frame(bb).is_some()
        || try_repair_and_enter_ruined_portal(ctl, bb)?
    {
        return Ok(true);
    }
    let start = Instant::now();
    let deadline = Duration::from_secs(timeout_s.max(60));
    let mut bad_lava: HashSet<BlockPos> = HashSet::new();
    let mut bad_obs: HashSet<BlockPos> = HashSet::new();
    let mut explore_dir = 0usize;
    while start.elapsed() < deadline {
        bb.refresh(ctl)?;
        if handle_nav_reflex(ctl, bb)? {
            continue;
        }
        if bb.snap.state.is_overworld()
            && !bb.snap.state.is_daytime()
            && bb.snap.state.block_pos.y >= 52
            && bb.has_any_bed()
        {
            return Ok(false);
        }
        if bb.count("obsidian") >= target {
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
        let is_portal_pillar = |p: BlockPos| {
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
            .find(|&p| {
                !bad_obs.contains(&p) && bb.world.is_safe_obsidian(p) && !is_portal_pillar(p)
            })
            .or_else(|| {
                ctl.find_block("obsidian", 48).ok().and_then(|v| {
                    v.into_iter().find(|p| {
                        !bad_obs.contains(p)
                            && (bb.world.name_at(*p) != "obsidian" || bb.world.is_safe_obsidian(*p))
                            && !is_portal_pillar(*p)
                    })
                })
            });
        if let Some(opos) = nearby_obs {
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
        let mut pour_spot = None;
        for (dry_below, open_stand) in [(true, true), (true, false), (false, true), (false, false)]
        {
            for &lp in lavas.iter().filter(|p| !bad_lava.contains(p)).take(120) {
                if dry_below && is_liquid(bb.world.name_at(lp.offset(0, -1, 0))) {
                    continue;
                }
                if !is_air_like(bb.world.name_at(lp.offset(0, 1, 0))) {
                    continue;
                }
                for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                    let edge = lp.offset(dx, 0, dz);
                    let stand = edge.offset(0, 1, 0);
                    let eb = bb.world.name_at(edge);
                    let sb = bb.world.name_at(stand);
                    let hb = bb.world.name_at(stand.offset(0, 1, 0));
                    let stand_ok = if open_stand {
                        is_air_like(sb) && is_air_like(hb)
                    } else {
                        !is_liquid(sb) && !is_hazard(sb) && !is_liquid(hb) && !is_hazard(hb)
                    };
                    if !is_air_like(eb) && !is_liquid(eb) && !is_hazard(eb) && stand_ok {
                        pour_spot = Some((lp, stand));
                        break;
                    }
                }
                if pour_spot.is_some() {
                    break;
                }
            }
            if pour_spot.is_some() {
                break;
            }
        }
        let Some((lpos, stand)) = pour_spot else {
            if let Some(lake) = find_deep_lava_lake(ctl, cur, &bad_lava) {
                if cur.y > lake.y + 6 {
                    let _ = safe_dig_down_to(ctl, bb, lake.y + 2, 90, false)?;
                }
                if bb.snap.state.block_pos.dist(lake) > 10.0 {
                    let _ = navigate_step_blocking(ctl, bb, lake.offset(0, 2, 0), 5, 60)?;
                    let _ = bb.world.sync_box(ctl, lake, 14, 6);
                } else {
                    bad_lava.insert(lake);
                }
                continue;
            }
            if let Some(far_lava) = ctl.find_block("lava", 96).ok().and_then(|v| {
                v.into_iter()
                    .find(|p| !bad_lava.iter().any(|b| b.dist(*p) < 16.0))
            }) {
                if cur.y > far_lava.y + 6 {
                    let _ = safe_dig_down_to(ctl, bb, far_lava.y + 2, 90, false)?;
                }
                if bb.snap.state.block_pos.dist(far_lava) > 10.0 {
                    let _ = navigate_step_blocking(ctl, bb, far_lava.offset(0, 2, 0), 6, 40)?;
                    let _ = bb.world.sync_box(ctl, far_lava, 12, 8);
                } else {
                    bad_lava.insert(far_lava);
                }
                continue;
            }
            if cur.y > -46 {
                let _ = safe_dig_down_to(ctl, bb, (cur.y - 24).max(-52), 60, false)?;
                continue;
            }
            let (dx, dz) = [(36, 0), (0, 36), (36, 36)][explore_dir % 3];
            explore_dir += 1;
            let _ = navigate_step_blocking(ctl, bb, cur.offset(dx, 0, dz), 3, 45)?;
            continue;
        };
        if cur.y > stand.y + 6 {
            let _ = safe_dig_down_to(ctl, bb, stand.y + 1, 90, false)?;
            let _ = bb.world.sync_box(ctl, stand, 10, 6);
        }
        let pour_at = stand.offset(0, -1, 0);
        let _ = navigate_step_blocking(ctl, bb, stand, 1, 35)?;
        bb.refresh(ctl)?;
        if bb.snap.state.block_pos.dist(pour_at) > 3.6 {
            bad_lava.insert(lpos);
            continue;
        }
        if select_or_swap(ctl, bb, "water_bucket")? {
            let is_two_deep = is_liquid(bb.world.name_at(lpos.offset(0, -1, 0)));
            let _ = ctl.look_at(
                pour_at.x as f64 + 0.5,
                pour_at.y as f64 + 1.0,
                pour_at.z as f64 + 0.5,
            );
            let _ = ctl.use_item();
            // Let water spread 4-5 blocks across the lava lake to cast obsidian.
            let _ = ctl.run_raw(&["wait", "24"]);
            if !is_two_deep {
                // 1-deep lava: immediately scoop water back up and let floor drain dry before mining.
                reclaim_nearby_water(ctl, bb);
                let _ = ctl.run_raw(&["wait", "10"]);
            } else {
                // 2-deep lava: step 1 block back onto dry ground away from lava while water quenches below.
                let back =
                    stand.offset((stand.x - lpos.x).signum(), 0, (stand.z - lpos.z).signum());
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

/// Fast voxel-verified 1x1 dig-down to `target_y` (finds solid pillar past cave roofs/aquifers).
pub fn safe_dig_down_to(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
    target_y: i32,
    timeout_s: u64,
    stop_for_diamonds: bool,
) -> CtlResult<bool> {
    let start = Instant::now();
    let deadline = Duration::from_secs(timeout_s.max(30));
    let (mut step_n, mut sidestep, mut last_y, mut same_y) = (0u32, 0usize, i32::MAX, 0u8);
    let col_ok = |b: &Blackboard, p: BlockPos| -> bool {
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
    };
    while start.elapsed() < deadline {
        bb.refresh(ctl)?;
        if handle_nav_reflex(ctl, bb)? {
            continue;
        }
        let cur = bb.snap.state.block_pos;
        if cur.y <= target_y {
            return Ok(true);
        }
        if cur.y < last_y {
            last_y = cur.y;
            same_y = 0;
        } else {
            same_y += 1;
        }
        if bb.free_slots() <= 2 {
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
            // Collect up to 4 safe consecutive blocks straight below feet and mine them in ONE
            // continuous `mouse left down` hold (auto-switching shovel <-> pickaxe on the fly!).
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
        // Scan cached 20m ring for a real solid column past cave roof; else sync wider box & march out.
        let mut dest = None;
        'ring: for r in [3_i32, 6, 9, 14, 20] {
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
                if col_ok(bb, cand) {
                    dest = Some(cand);
                    break 'ring;
                }
            }
        }
        if dest.is_none() {
            let _ = bb.world.sync_box(ctl, cur, 18, 8);
            'ring2: for r in [4_i32, 8, 12, 16] {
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
                    if col_ok(bb, cand) {
                        dest = Some(cand);
                        break 'ring2;
                    }
                }
            }
        }
        let goal = dest.unwrap_or_else(|| {
            let (dx, dz) = [(12, 0), (0, 12), (12, 12)][sidestep % 3];
            sidestep += 1;
            cur.offset(dx, 0, dz)
        });
        if !navigate_step_blocking(ctl, bb, goal, 1, 20)? || bb.snap.state.block_pos == cur {
            // Breakout fallback: carve 2 blocks horizontally toward `goal` if enclosed in 1x1x2.
            let dx = (goal.x - cur.x).signum();
            let dz = if dx == 0 {
                (goal.z - cur.z).signum()
            } else {
                0
            };
            let (dx, dz) = if dx == 0 && dz == 0 { (1, 0) } else { (dx, dz) };
            for dy in [1_i32, 0] {
                let p = cur.offset(dx, dy, dz);
                if let Ok(b) = ctl.block(p) {
                    if !is_air_like(&b) && !is_liquid(&b) && !is_unbreakable(&b) {
                        let _ = break_block_cached(ctl, bb, p, 6);
                    }
                }
            }
            let _ = ctl.goto(cur.offset(dx, 0, dz), 0.4, false, 3);
        }
        let _ = bb.world.sync_box(ctl, bb.snap.state.block_pos, 6, 8);
    }
    Ok(bb.snap.state.block_pos.y <= target_y)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blackboard::Blackboard;

    #[test]
    fn edge_detector_spots_adjacent_lava_or_drop() {
        let mut bb = Blackboard::new(true, 10.0);
        let cur = BlockPos::new(0, -54, 0);
        for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            bb.world
                .set_block(cur.offset(dx, -1, dz), "minecraft:deepslate");
            bb.world.set_block(cur.offset(dx, 0, dz), "minecraft:air");
        }
        assert!(!is_on_edge(&bb, cur));
        // Exposed lava next to our obsidian ledge -> must sneak!
        bb.world
            .set_block(cur.offset(1, -1, 0), "minecraft:lava[level=0]");
        assert!(is_on_edge(&bb, cur));
    }
}
