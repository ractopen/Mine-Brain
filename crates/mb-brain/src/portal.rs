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
use mb_world::blocks::{is_air_like, is_hazard, is_liquid, is_unbreakable};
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
        for w in sources
            .into_iter()
            .filter(|w| (w.y - cur.y).abs() <= 24)
            .take(8)
        {
            let nav_s = ((bb.snap.state.block_pos.dist(w) * 1.8) as u64).clamp(15, 35);
            if !navigate_step_blocking(ctl, bb, w.offset(0, 1, 0), 1, nav_s)? {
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

fn mine_safe_local_obsidian(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
    target: i32,
) -> CtlResult<i32> {
    bb.refresh(ctl)?;
    let cur = bb.snap.state.block_pos;
    let _ = bb.world.sync_box(ctl, cur, 8, 4);
    let mut mined = 0;

    // Pass 1: If standing on DRY ground next to water-covered obsidian (e.g. 2-deep lava lake),
    // mine reachable water-topped obsidian first — flowing water instantly quenches any lava below!
    let player_dry = !bb.world.name_at(cur).contains("water")
        && !bb.world.name_at(cur.offset(0, 1, 0)).contains("water");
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
                if bb.world.name_at(now).contains("water") || now.dist(pos) > 3.6 {
                    continue;
                }
                let head_blk = pos.offset(0, 2, 0);
                if !is_air_like(bb.world.name_at(head_blk))
                    && !is_liquid(bb.world.name_at(head_blk))
                    && bb.world.is_safe_break(head_blk)
                {
                    let _ = crate::action::break_block_cached(ctl, bb, head_blk, 4);
                }
                let _ = select_or_swap(ctl, bb, "diamond_pickaxe");
                if crate::action::break_block_cached(ctl, bb, pos, 18) {
                    mined += 1;
                    let _ = ctl.run_raw(&["wait", "6"]);
                    let _ = ctl.collect(4);
                    bb.refresh(ctl)?;
                }
            }
        }
    }

    // Pass 2: Reclaim water source cleanly, sync cache, and harvest any dry lava-free obsidian.
    reclaim_nearby_water(ctl, bb);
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
        }
        let _ = ctl.select("diamond_pickaxe");
        if crate::action::break_block_cached(ctl, bb, pos, 18) {
            mined += 1;
            let (dry, _) = bb.world.safe_step_info(pos);
            if dry {
                let _ = ctl.goto(pos, 0.45, false, 4);
            }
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
        let _ = mine_safe_local_obsidian(ctl, bb, target)?;
        if bb.count("obsidian") >= target {
            return Ok(true);
        }
        let cur = bb.snap.state.block_pos;
        let nearby_obs = bb
            .world
            .find_named(&["obsidian"], cur, 18.0)
            .into_iter()
            .find(|&p| bb.world.is_safe_obsidian(p))
            .or_else(|| {
                ctl.find_block("obsidian", 48)
                    .ok()
                    .and_then(|v| v.into_iter().next())
            });
        if let Some(opos) = nearby_obs {
            let _ = navigate_step_blocking(ctl, bb, opos, 2, 28)?;
            let _ = bb.world.sync_box(ctl, opos, 6, 4);
            if try_repair_and_enter_ruined_portal(ctl, bb)? {
                return Ok(true);
            }
            let _ = mine_safe_local_obsidian(ctl, bb, target)?;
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
            let _ = ctl.look_at(
                pour_at.x as f64 + 0.5,
                pour_at.y as f64 + 1.0,
                pour_at.z as f64 + 0.5,
            );
            let _ = ctl.use_item();
            // Let water spread 4-5 blocks across the lava lake before scooping back up.
            let _ = ctl.run_raw(&["wait", "24"]);
            let _ = bb.world.sync_box(ctl, stand, 10, 5);
        }
        let mined = mine_safe_local_obsidian(ctl, bb, target)?;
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
        // Scan cached 10m ring for a real solid column past cave roof; else march +10m out (no 3x3 loop!).
        let mut dest = None;
        'ring: for r in [3_i32, 6, 9] {
            for (dx, dz) in [(r, 0), (0, r), (-r, 0), (0, -r), (r, r), (-r, r)] {
                let cand = cur.offset(dx, 0, dz);
                if col_ok(bb, cand) {
                    dest = Some(cand);
                    break 'ring;
                }
            }
        }
        let goal = dest.unwrap_or_else(|| {
            let (dx, dz) = [(12, 0), (0, 12), (12, 12)][sidestep % 3];
            sidestep += 1;
            cur.offset(dx, 0, dz)
        });
        let _ = navigate_step_blocking(ctl, bb, goal, 1, 20)?;
        let _ = bb.world.sync_box(ctl, bb.snap.state.block_pos, 6, 8);
    }
    Ok(bb.snap.state.block_pos.y <= target_y)
}
