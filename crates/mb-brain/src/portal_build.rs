//! Horizon-Native 10-obsidian 4x5 Nether Portal builder (X+Z axis scan, 3-step stair, verified placement).

use crate::action::{NavCheck, break_batch_continuous, break_block_cached};
use crate::blackboard::Blackboard;
use crate::nav::navigate_step_blocking;
use crate::nav_walk::check_loop_reflex;
use crate::portal::safe_dig_down_to;
use crate::portal_ignite::{find_deep_lava_lake, ignite_and_enter, place_verified};
use mb_protocol::client::HorizonClient;
use mb_protocol::types::{BlockPos, CtlError, CtlResult};
use mb_world::blocks::{is_air_like, is_hazard, is_liquid, is_passable};
use std::collections::HashSet;

pub use crate::portal_ruined::try_repair_and_enter_ruined_portal;

/// Scan `WorldCache` for an existing 4x5 unlit obsidian frame on BOTH X and Z axes.
/// Returns `(interior, stand_pos, is_z_axis)`.
pub fn find_existing_unlit_frame(bb: &Blackboard) -> Option<(BlockPos, BlockPos, bool)> {
    const REL: [(i32, i32); 9] = [
        (1, 0),
        (-1, 1),
        (-1, 2),
        (-1, 3),
        (2, 1),
        (2, 2),
        (2, 3),
        (0, 4),
        (1, 4),
    ];
    let cur = bb.snap.state.block_pos;
    for p in bb.world.find_named(&["obsidian"], cur, 12.0) {
        if REL
            .iter()
            .all(|&(d, dy)| bb.world.name_at(p.offset(d, dy, 0)) == "obsidian")
        {
            return Some((p.offset(0, 1, 0), p.offset(0, 0, -1), false));
        }
        if REL
            .iter()
            .all(|&(d, dy)| bb.world.name_at(p.offset(0, dy, d)) == "obsidian")
        {
            return Some((p.offset(0, 1, 0), p.offset(-1, 0, 0), true));
        }
    }
    None
}

/// Build, ignite, and enter a 4x5 portal to the Nether.
pub fn build_and_enter_nether_portal(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
) -> CtlResult<bool> {
    build_and_enter_portal_to(ctl, bb, true)
}

/// Dimension-aware 4x5 portal builder: `target_nether = true` enters Nether, `false` returns to Overworld.
pub fn build_and_enter_portal_to(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
    target_nether: bool,
) -> CtlResult<bool> {
    let in_target = |b: &Blackboard| {
        if target_nether {
            b.snap.state.is_nether()
        } else {
            b.snap.state.is_overworld()
        }
    };
    if in_target(bb) {
        return Ok(true);
    }
    if let Some(&p) = ctl
        .find_block("nether_portal", 24)
        .unwrap_or_default()
        .first()
    {
        let _ = navigate_step_blocking(ctl, bb, p, 1, 25);
        let _ = ctl.goto(p, 0.35, false, 6);
        bb.refresh(ctl)?;
        if in_target(bb) {
            return Ok(true);
        }
    }
    if let Some((interior, stand, is_z_axis)) = find_existing_unlit_frame(bb) {
        return ignite_and_enter(ctl, bb, interior, stand, is_z_axis, target_nether);
    }
    if bb.count("obsidian") < 10 || bb.count("flint_and_steel") < 1 {
        return Err(CtlError("Need >= 10 obsidian and flint_and_steel".into()));
    }
    let scaff = bb
        .throwaway_block()
        .unwrap_or_else(|| "cobblestone".to_string());
    let bp = BlockPos::new;
    bb.refresh(ctl)?;
    let _ = bb.world.sync_box(ctl, bb.snap.state.block_pos, 8, 6);
    let chamber_has_liquid = |b: &Blackboard, s: BlockPos| -> bool {
        let (ox, oy, oz) = (s.x - 1, s.y, s.z + 2);
        ((ox - 1)..=(ox + 4)).any(|x| {
            ((oz - 2)..=(oz + 1))
                .any(|z| ((oy - 1)..=(oy + 4)).any(|y| is_liquid(b.world.name_at(bp(x, y, z)))))
        })
    };
    if chamber_has_liquid(bb, bb.snap.state.block_pos) {
        let cur = bb.snap.state.block_pos;
        let _ = bb.world.sync_box(ctl, cur, 12, 6);
        let dry_goal = [(0, -8), (8, 0), (-8, 0), (0, 8), (6, -6), (-6, -6)]
            .into_iter()
            .map(|(dx, dz)| bp(cur.x + dx, cur.y.max(-53), cur.z + dz))
            .find(|&cand| !chamber_has_liquid(bb, cand))
            .unwrap_or_else(|| bp(cur.x, cur.y + 4, cur.z - 6));
        let _ = navigate_step_blocking(ctl, bb, dry_goal, 1, 35)?;
        bb.refresh(ctl)?;
        let _ = bb.world.sync_box(ctl, bb.snap.state.block_pos, 8, 6);
    }
    let st = bb.snap.state.block_pos;
    let (ox, oy, oz) = (st.x - 1, st.y, st.z + 2);
    let x_order = [ox + 1, ox + 2, ox, ox + 3];
    for z in (oz - 2)..=oz {
        for &x in &x_order {
            bb.refresh(ctl)?;
            if check_loop_reflex(ctl, bb)? != NavCheck::Clear {
                return Ok(false);
            }
            let col_base = bp(x, oy, z);
            if bb.snap.state.block_pos.y != oy || bb.snap.state.block_pos.dist(col_base) > 3.5 {
                let _ = navigate_step_blocking(ctl, bb, bp(x, oy, (z - 1).max(oz - 2)), 1, 14)?;
                bb.refresh(ctl)?;
            }
            let flr = bp(x, oy - 1, z);
            if is_air_like(bb.world.name_at(flr)) || is_liquid(bb.world.name_at(flr)) {
                let _ = place_verified(ctl, bb, flr, &scaff);
            }
            let mut body = Vec::with_capacity(2);
            for y in [oy + 1, oy] {
                let p = bp(x, y, z);
                if is_liquid(bb.world.name_at(p)) {
                    let _ = place_verified(ctl, bb, p, &scaff);
                }
                let b2 = bb.world.name_at(p);
                if !is_air_like(b2)
                    && !is_passable(b2)
                    && b2 != "obsidian"
                    && bb.world.is_safe_break(p)
                {
                    body.push(p);
                }
            }
            if !body.is_empty() {
                let _ = break_batch_continuous(ctl, bb, &body, false, 4500);
            }
            let _ = navigate_step_blocking(ctl, bb, col_base, 0, 8);
            bb.refresh(ctl)?;
            let mut overhead = Vec::with_capacity(3);
            for y in (oy + 2)..=(oy + 4) {
                let p = bp(x, y, z);
                if is_liquid(bb.world.name_at(p)) {
                    let _ = place_verified(ctl, bb, p, &scaff);
                }
                let b2 = bb.world.name_at(p);
                if !is_air_like(b2)
                    && !is_passable(b2)
                    && b2 != "obsidian"
                    && bb.world.is_safe_break(p)
                {
                    overhead.push(p);
                }
            }
            if !overhead.is_empty() {
                let _ = break_batch_continuous(ctl, bb, &overhead, false, 4500);
            }
        }
    }
    let frame = [
        bp(ox + 1, oy, oz),
        bp(ox + 2, oy, oz),
        bp(ox, oy + 1, oz),
        bp(ox, oy + 2, oz),
        bp(ox, oy + 3, oz),
        bp(ox + 3, oy + 1, oz),
        bp(ox + 3, oy + 2, oz),
        bp(ox + 3, oy + 3, oz),
        bp(ox + 1, oy + 4, oz),
        bp(ox + 2, oy + 4, oz),
    ];
    for _pass in 0..2 {
        let _ = ctl.goto(bp(ox + 1, oy, oz - 1), 0.4, false, 4);
        let _ = place_verified(ctl, bb, bp(ox, oy, oz), &scaff);
        let _ = place_verified(ctl, bb, bp(ox + 1, oy, oz), "obsidian");
        let _ = place_verified(ctl, bb, bp(ox, oy + 1, oz), "obsidian");
        let _ = place_verified(ctl, bb, bp(ox, oy + 2, oz), "obsidian");
        let _ = ctl.goto(bp(ox + 2, oy, oz - 1), 0.4, false, 4);
        let _ = place_verified(ctl, bb, bp(ox + 3, oy, oz), &scaff);
        let _ = place_verified(ctl, bb, bp(ox + 2, oy, oz), "obsidian");
        let _ = place_verified(ctl, bb, bp(ox + 3, oy + 1, oz), "obsidian");
        let _ = place_verified(ctl, bb, bp(ox + 3, oy + 2, oz), "obsidian");

        let _ = ctl.goto(bp(ox + 2, oy, oz - 2), 0.4, false, 4);
        let _ = place_verified(ctl, bb, bp(ox, oy, oz - 2), &scaff);
        for (px, py) in [
            (ox + 1, oy),
            (ox + 1, oy + 1),
            (ox + 2, oy),
            (ox + 2, oy + 1),
        ] {
            let _ = place_verified(ctl, bb, bp(px, py, oz - 1), &scaff);
        }
        let _ = ctl.goto(bp(ox, oy + 1, oz - 2), 0.45, false, 4);
        let _ = ctl.goto(bp(ox + 1, oy + 2, oz - 1), 0.45, false, 4);
        let _ = place_verified(ctl, bb, bp(ox, oy + 3, oz), "obsidian");
        let _ = place_verified(ctl, bb, bp(ox, oy + 4, oz), &scaff);
        let _ = place_verified(ctl, bb, bp(ox + 1, oy + 4, oz), "obsidian");
        let _ = ctl.goto(bp(ox + 2, oy + 2, oz - 1), 0.45, false, 4);
        let _ = place_verified(ctl, bb, bp(ox + 3, oy + 3, oz), "obsidian");
        let _ = place_verified(ctl, bb, bp(ox + 3, oy + 4, oz), &scaff);
        let _ = place_verified(ctl, bb, bp(ox + 2, oy + 4, oz), "obsidian");
        let _ = ctl.goto(bp(ox + 1, oy, oz - 2), 0.45, false, 4);
        let _ = break_batch_continuous(
            ctl,
            bb,
            &[bp(ox + 1, oy + 1, oz - 1), bp(ox + 1, oy, oz - 1)],
            false,
            3000,
        );
        if frame
            .iter()
            .all(|&p| ctl.block(p).ok().as_deref() == Some("obsidian"))
        {
            break;
        }
    }
    if !frame
        .iter()
        .all(|&p| ctl.block(p).ok().as_deref() == Some("obsidian"))
    {
        return Ok(false);
    }
    for x in (ox + 1)..=(ox + 2) {
        for y in (oy + 1)..=(oy + 3) {
            let p = bp(x, y, oz);
            if !is_air_like(bb.world.name_at(p)) {
                let _ = break_block_cached(ctl, bb, p, 4);
            }
        }
    }
    let wid = bb.world_id().to_string();
    if target_nether {
        bb.run_state
            .set_overworld_portal(&wid, bp(ox + 1, oy + 1, oz));
    } else {
        bb.run_state.set_nether_portal(&wid, bp(ox + 1, oy + 1, oz));
    }
    bb.save_run_state();
    ignite_and_enter(
        ctl,
        bb,
        bp(ox + 1, oy + 1, oz),
        bp(ox + 1, oy, oz - 1),
        false,
        target_nether,
    )
}

pub(crate) fn find_pour_spot(
    bb: &Blackboard,
    lavas: &[BlockPos],
    bad_lava: &HashSet<BlockPos>,
) -> Option<(BlockPos, BlockPos)> {
    for (dry_below, open_stand) in [(true, true), (true, false), (false, true), (false, false)] {
        for &lp in lavas.iter().filter(|p| !bad_lava.contains(p)).take(120) {
            if (dry_below && is_liquid(bb.world.name_at(lp.offset(0, -1, 0))))
                || !is_air_like(bb.world.name_at(lp.offset(0, 1, 0)))
            {
                continue;
            }
            for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                let (edge, stand) = (lp.offset(dx, 0, dz), lp.offset(dx, 1, dz));
                let (eb, sb, hb) = (
                    bb.world.name_at(edge),
                    bb.world.name_at(stand),
                    bb.world.name_at(stand.offset(0, 1, 0)),
                );
                let stand_ok = if open_stand {
                    is_air_like(sb) && is_air_like(hb)
                } else {
                    !is_liquid(sb) && !is_hazard(sb) && !is_liquid(hb) && !is_hazard(hb)
                };
                if !is_air_like(eb) && !is_liquid(eb) && !is_hazard(eb) && stand_ok {
                    return Some((lp, stand));
                }
            }
        }
    }
    None
}

pub(crate) fn seek_lava_fallback(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
    cur: BlockPos,
    bad_lava: &mut HashSet<BlockPos>,
    explore_dir: &mut usize,
) -> CtlResult<()> {
    if let Some(lake) = find_deep_lava_lake(ctl, cur, bad_lava) {
        if cur.y > lake.y + 6 {
            let _ = safe_dig_down_to(ctl, bb, lake.y + 2, 90, false)?;
        }
        if bb.snap.state.block_pos.dist(lake) > 10.0 {
            let _ = navigate_step_blocking(ctl, bb, lake.offset(0, 2, 0), 5, 60)?;
            let _ = bb.world.sync_box(ctl, lake, 14, 6);
        } else {
            bad_lava.insert(lake);
        }
        return Ok(());
    }
    if let Some(far) = ctl.find_block("lava", 96).ok().and_then(|v| {
        v.into_iter()
            .find(|p| !bad_lava.iter().any(|b| b.dist(*p) < 16.0))
    }) {
        if cur.y > far.y + 6 {
            let _ = safe_dig_down_to(ctl, bb, far.y + 2, 90, false)?;
        }
        if bb.snap.state.block_pos.dist(far) > 10.0 {
            let _ = navigate_step_blocking(ctl, bb, far.offset(0, 2, 0), 6, 40)?;
            let _ = bb.world.sync_box(ctl, far, 12, 8);
        } else {
            bad_lava.insert(far);
        }
        return Ok(());
    }
    if cur.y > -46 {
        let _ = safe_dig_down_to(ctl, bb, (cur.y - 24).max(-52), 60, false)?;
        return Ok(());
    }
    let (dx, dz) = [(36, 0), (0, 36), (36, 36)][*explore_dir % 3];
    *explore_dir += 1;
    let _ = navigate_step_blocking(ctl, bb, cur.offset(dx, 0, dz), 3, 45)?;
    Ok(())
}
