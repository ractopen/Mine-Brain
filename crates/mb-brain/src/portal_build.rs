//! Horizon-Native 10-obsidian 4x5 Nether Portal builder (X+Z axis scan, 3-step stair, `interact up`).

use crate::action::{break_batch_continuous, break_block_cached, navigate_step_blocking};
use crate::blackboard::Blackboard;
use crate::inventory::select_or_swap;
use mb_protocol::client::HorizonClient;
use mb_protocol::types::{BlockPos, CtlError, CtlResult};
use mb_world::blocks::{is_air_like, is_liquid, is_passable};
use std::time::{Duration, Instant};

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

fn place_verified(ctl: &dyn HorizonClient, bb: &mut Blackboard, pos: BlockPos, item: &str) -> bool {
    if let Ok(existing) = ctl.block(pos) {
        if existing == item {
            return true;
        }
        if !is_air_like(&existing) && !is_passable(&existing) && !is_liquid(&existing) {
            let _ = break_block_cached(ctl, bb, pos, 5);
        }
    }
    for _ in 0..3 {
        if select_or_swap(ctl, bb, item).unwrap_or(false) {
            bb.snap.state.held = Some(item.to_string());
        }
        if ctl.place(pos, Some(item), false).is_ok() && ctl.block(pos).ok().as_deref() == Some(item)
        {
            bb.world.set_block(pos, format!("minecraft:{item}"));
            return true;
        }
    }
    false
}

fn ignite_and_enter(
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
        let bot = interior.offset(dx, -1, dz);
        let _ = ctl.interact(bot, Some("up"));
        let _ = ctl.run_raw(&["wait", "4"]);
        if !ctl
            .find_block("nether_portal", 10)
            .unwrap_or_default()
            .is_empty()
        {
            lit = true;
            break;
        }
        let _ = ctl.place(interior.offset(dx, 0, dz), Some("flint_and_steel"), false);
        let _ = ctl.run_raw(&["wait", "4"]);
        if !ctl
            .find_block("nether_portal", 10)
            .unwrap_or_default()
            .is_empty()
        {
            lit = true;
            break;
        }
    }
    if !lit {
        // Never walk into unlit interior fire when frame is incomplete!
        for d in [0, 1] {
            let (dx, dz) = if is_z_axis { (0, d) } else { (d, 0) };
            let fp = interior.offset(dx, 0, dz);
            if ctl.block(fp).ok().as_deref() == Some("fire") {
                let _ = ctl.break_block(fp, 2);
            }
        }
        return Ok(false);
    }
    let _ = ctl.goto(interior, 0.35, false, 8);
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_secs(8) {
        bb.refresh(ctl)?;
        let reached = if target_nether {
            bb.snap.state.is_nether()
        } else {
            bb.snap.state.is_overworld()
        };
        if reached {
            return Ok(true);
        }
    }
    Ok(false)
}

/// Repair and ignite any nearby partial Ruined Portal (`>= 4` existing obsidian within 48m)
/// whenever we already hold enough obsidian to fill its missing frame slots + `flint_and_steel`.
pub fn try_repair_and_enter_ruined_portal(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
) -> CtlResult<bool> {
    if bb.snap.state.is_nether() || bb.count("flint_and_steel") == 0 {
        return Ok(false);
    }
    let hits = ctl.find_block("obsidian", 48).unwrap_or_default();
    if hits.len() < 4 {
        return Ok(false);
    }
    let anchor = hits[0];
    let _ = navigate_step_blocking(ctl, bb, anchor, 3, 35)?;
    bb.refresh(ctl)?;
    let _ = bb.world.sync_box(ctl, anchor, 8, 6);

    const FRAME: [(i32, i32); 10] = [
        (0, 0),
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
    let have_obs = bb.count("obsidian") as usize;
    let mut best: Option<(usize, BlockPos, bool, Vec<BlockPos>)> = None;
    let local_obs = bb.world.find_named(&["obsidian"], anchor, 10.0);
    for ob in &local_obs {
        for is_z in [false, true] {
            for &(fd, fdy) in &FRAME {
                let origin = if is_z {
                    ob.offset(0, -fdy, -fd)
                } else {
                    ob.offset(-fd, -fdy, 0)
                };
                let mut missing = Vec::new();
                for &(d, dy) in &FRAME {
                    let p = if is_z {
                        origin.offset(0, dy, d)
                    } else {
                        origin.offset(d, dy, 0)
                    };
                    if bb.world.name_at(p) != "obsidian" {
                        missing.push(p);
                    }
                }
                let present = 10 - missing.len();
                if present >= 4
                    && missing.len() <= have_obs
                    && best
                        .as_ref()
                        .is_none_or(|(bm, _, _, _)| missing.len() < *bm)
                {
                    best = Some((missing.len(), origin, is_z, missing));
                }
            }
        }
    }
    let Some((miss_n, origin, is_z, mut missing)) = best else {
        return Ok(false);
    };
    println!(
        "[Portal] Repairing Ruined Portal at ({},{},{}) — placing {miss_n} obsidian!",
        origin.x, origin.y, origin.z
    );
    // Step 1: Quench ALL Ruined Portal lava into solid obsidian/cobblestone BEFORE breaking/building!
    let nearby_lava = bb.world.find_named(&["lava"], origin, 7.0);
    if !nearby_lava.is_empty() {
        if bb.count("water_bucket") > 0 {
            let mut quenched = false;
            for lp in nearby_lava.iter().take(6) {
                if let Some(edge) = [(1, 0), (-1, 0), (0, 1), (0, -1)]
                    .into_iter()
                    .map(|(dx, dz)| lp.offset(dx, 0, dz))
                    .find(|&e| {
                        let b = bb.world.name_at(e);
                        !is_air_like(b)
                            && !is_liquid(b)
                            && is_air_like(bb.world.name_at(e.offset(0, 1, 0)))
                    })
                {
                    let stand = edge.offset(0, 1, 0);
                    let _ = navigate_step_blocking(ctl, bb, stand, 1, 16);
                    if select_or_swap(ctl, bb, "water_bucket").unwrap_or(false) {
                        let _ = ctl.look_at(
                            edge.x as f64 + 0.5,
                            edge.y as f64 + 1.0,
                            edge.z as f64 + 0.5,
                        );
                        let _ = ctl.use_item();
                        let _ = ctl.run_raw(&["wait", "22"]);
                        let _ = bb.world.sync_box(ctl, origin, 8, 6);
                        // Reclaim water bucket cleanly.
                        if select_or_swap(ctl, bb, "bucket").unwrap_or(false) {
                            let _ = ctl.look_at(
                                stand.x as f64 + 0.5,
                                stand.y as f64 + 0.5,
                                stand.z as f64 + 0.5,
                            );
                            let _ = ctl.use_item();
                            let _ = bb.world.sync_box(ctl, origin, 8, 6);
                        }
                        quenched = true;
                        break;
                    }
                }
            }
            if !quenched {
                return Ok(false);
            }
        } else {
            return Ok(false);
        }
    }
    let scaff = bb
        .throwaway_block()
        .unwrap_or_else(|| "cobblestone".to_string());
    // Step 2: Clear interior 2x3 opening (replace any leftover liquid with scaffold before breaking).
    for dy in 1..=3 {
        for d in 0..=1 {
            bb.refresh(ctl)?;
            if crate::action::handle_nav_reflex(ctl, bb)? {
                return Ok(false);
            }
            let p = if is_z {
                origin.offset(0, dy, d)
            } else {
                origin.offset(d, dy, 0)
            };
            let b = bb.world.name_at(p).to_string();
            if is_liquid(&b) {
                let _ = place_verified(ctl, bb, p, &scaff);
            }
            if !is_air_like(bb.world.name_at(p)) {
                let _ = navigate_step_blocking(ctl, bb, p, 3, 12);
                let _ = break_block_cached(ctl, bb, p, 10);
            }
            if dy <= 2 {
                for side in [-1_i32, 1] {
                    let front = if is_z {
                        p.offset(side, 0, 0)
                    } else {
                        p.offset(0, 0, side)
                    };
                    let fb = bb.world.name_at(front).to_string();
                    if !is_air_like(&fb)
                        && !is_liquid(&fb)
                        && fb != "obsidian"
                        && fb != "nether_portal"
                    {
                        let _ = break_block_cached(ctl, bb, front, 8);
                    }
                }
            }
        }
    }
    missing.sort_by_key(|p| p.y);
    for mpos in missing {
        bb.refresh(ctl)?;
        if crate::action::handle_nav_reflex(ctl, bb)? {
            return Ok(false);
        }
        let _ = navigate_step_blocking(ctl, bb, mpos.offset(0, -1, 0), 3, 16);
        let cur_b = bb.world.name_at(mpos).to_string();
        if !is_air_like(&cur_b) && !is_passable(&cur_b) && cur_b != "obsidian" {
            let _ = break_block_cached(ctl, bb, mpos, 18);
        }
        let has_adj = [
            (1, 0, 0),
            (-1, 0, 0),
            (0, 1, 0),
            (0, -1, 0),
            (0, 0, 1),
            (0, 0, -1),
        ]
        .iter()
        .any(|&(dx, dy, dz)| !is_air_like(bb.world.name_at(mpos.offset(dx, dy, dz))));
        if !has_adj {
            let _ = place_verified(ctl, bb, mpos.offset(0, -1, 0), &scaff);
        }
        if !place_verified(ctl, bb, mpos, "obsidian") {
            return Ok(false);
        }
    }
    let interior = origin.offset(0, 1, 0);
    let stand = if is_z {
        origin.offset(-1, 1, 0)
    } else {
        origin.offset(0, 1, -1)
    };
    ignite_and_enter(ctl, bb, interior, stand, is_z, true)
}

/// Build, ignite via `interact up` on bottom obsidian, and enter a 4x5 portal to the Nether.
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
    // If standing next to the flooded obsidian/lava lake, move 6 blocks into dry solid rock first
    // so water never floods the portal chamber or washes the bot away mid-build!
    let chamber_has_liquid = |b: &Blackboard, s: BlockPos| -> bool {
        let (ox, oy, oz) = (s.x - 1, s.y, s.z + 2);
        for x in (ox - 1)..=(ox + 4) {
            for z in (oz - 2)..=(oz + 1) {
                for y in (oy - 1)..=(oy + 4) {
                    if is_liquid(b.world.name_at(bp(x, y, z))) {
                        return true;
                    }
                }
            }
        }
        false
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
    // Carve the 4x3x5 portal chamber from nearest row (`oz-2`) outward to `oz`, refreshing live
    // position & reflexes on every column so water flow or knockback can never disorient the bot!
    let x_order = [ox + 1, ox + 2, ox, ox + 3];
    for z in (oz - 2)..=oz {
        for &x in &x_order {
            bb.refresh(ctl)?;
            if crate::action::handle_nav_reflex(ctl, bb)? {
                return Ok(false);
            }
            let col_base = bp(x, oy, z);
            if bb.snap.state.block_pos.y != oy || bb.snap.state.block_pos.dist(col_base) > 3.5 {
                let stand_pre = bp(x, oy, (z - 1).max(oz - 2));
                let _ = navigate_step_blocking(ctl, bb, stand_pre, 1, 14)?;
                bb.refresh(ctl)?;
            }
            // Plug floor hazards/liquids before stepping onto this column.
            let flr = bp(x, oy - 1, z);
            if is_air_like(bb.world.name_at(flr)) || is_liquid(bb.world.name_at(flr)) {
                let _ = place_verified(ctl, bb, flr, &scaff);
            }
            // Clear body-height (`oy+1`, `oy`) first so we can walk straight into `(x, oy, z)`.
            let mut body = Vec::with_capacity(2);
            for y in [oy + 1, oy] {
                let p = bp(x, y, z);
                let b = bb.world.name_at(p);
                if is_liquid(b) {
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
            // Step into `(x, oy, z)` and verify we are on `oy` before clearing overhead (`oy+2..=oy+4`).
            let _ = navigate_step_blocking(ctl, bb, col_base, 0, 8);
            bb.refresh(ctl)?;
            let mut overhead = Vec::with_capacity(3);
            for y in (oy + 2)..=(oy + 4) {
                let p = bp(x, y, z);
                let b = bb.world.name_at(p);
                if is_liquid(b) {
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
        // Ground-level placements (`oy`..=`oy+2`): bottom corners, bottom row, lower side pillars.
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

        // Elevated 2-block platform directly in front of the portal (`z = oz - 1`, `ox+1..=ox+2`)
        // so upper side pillars (`oy+3`) and top lintel (`oy+4`) are only 1.4m away with full LOS!
        let _ = ctl.goto(bp(ox + 2, oy, oz - 2), 0.4, false, 4);
        let _ = place_verified(ctl, bb, bp(ox, oy, oz - 2), &scaff);
        let _ = place_verified(ctl, bb, bp(ox + 1, oy, oz - 1), &scaff);
        let _ = place_verified(ctl, bb, bp(ox + 1, oy + 1, oz - 1), &scaff);
        let _ = place_verified(ctl, bb, bp(ox + 2, oy, oz - 1), &scaff);
        let _ = place_verified(ctl, bb, bp(ox + 2, oy + 1, oz - 1), &scaff);
        // Climb onto `(ox+1, oy+2, oz-1)` -> place left upper pillar + left top corner + left lintel.
        let _ = ctl.goto(bp(ox, oy + 1, oz - 2), 0.45, false, 4);
        let _ = ctl.goto(bp(ox + 1, oy + 2, oz - 1), 0.45, false, 4);
        let _ = place_verified(ctl, bb, bp(ox, oy + 3, oz), "obsidian");
        let _ = place_verified(ctl, bb, bp(ox, oy + 4, oz), &scaff);
        let _ = place_verified(ctl, bb, bp(ox + 1, oy + 4, oz), "obsidian");
        // Walk across to `(ox+2, oy+2, oz-1)` -> place right upper pillar + right top corner + right lintel.
        let _ = ctl.goto(bp(ox + 2, oy + 2, oz - 1), 0.45, false, 4);
        let _ = place_verified(ctl, bb, bp(ox + 3, oy + 3, oz), "obsidian");
        let _ = place_verified(ctl, bb, bp(ox + 3, oy + 4, oz), &scaff);
        let _ = place_verified(ctl, bb, bp(ox + 2, oy + 4, oz), "obsidian");
        // Step back to ground and clear the 2-block platform at `(ox+1, oy..=oy+1, oz-1)` to enter.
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
