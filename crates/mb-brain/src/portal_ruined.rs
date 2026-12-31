//! Ruined-portal repair & ignition (strictly excluding own complete/in-progress 10-obsidian portals).

use crate::action::{NavCheck, break_block_cached};
use crate::blackboard::Blackboard;
use crate::inventory::select_or_swap;
use crate::nav::navigate_step_blocking;
use crate::nav_walk::check_loop_reflex;
use crate::portal_build::find_existing_unlit_frame;
use crate::portal_ignite::{ignite_and_enter, place_verified};
use mb_protocol::client::HorizonClient;
use mb_protocol::types::{BlockPos, CtlResult};
use mb_world::blocks::{is_air_like, is_liquid, is_passable};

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

fn is_own_portal_site(bb: &Blackboard, origin: BlockPos) -> bool {
    let w = bb.run_state.world(bb.world_id());
    [w.overworld_portal, w.nether_portal]
        .into_iter()
        .flatten()
        .any(|arr| BlockPos::from_array(arr).dist(origin) <= 6.0)
}

fn find_ruined_candidate(
    bb: &Blackboard,
    anchor: BlockPos,
    have_obs: usize,
) -> Option<(usize, BlockPos, bool, Vec<BlockPos>)> {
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
                if is_own_portal_site(bb, origin) {
                    continue;
                }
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
                // Complete frames (missing == 0) are NOT ruined portals; ignore them!
                let present = 10 - missing.len();
                if !missing.is_empty()
                    && present >= 4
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
    best
}

/// Repair and ignite a partial Ruined Portal (`4..=9` existing obsidian within 48m) whenever we
/// hold enough obsidian to fill its missing slots + `flint_and_steel`.
/// Own complete 10-obsidian portals (`find_existing_unlit_frame` / `missing.is_empty()`) are NEVER
/// treated as ruined portals.
pub fn try_repair_and_enter_ruined_portal(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
) -> CtlResult<bool> {
    if bb.snap.state.is_nether() || bb.count("flint_and_steel") == 0 {
        return Ok(false);
    }
    if !ctl
        .find_block("nether_portal", 24)
        .unwrap_or_default()
        .is_empty()
        || find_existing_unlit_frame(bb).is_some()
    {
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
    if find_existing_unlit_frame(bb).is_some() {
        return Ok(false);
    }
    let have_obs = bb.count("obsidian") as usize;
    let Some((miss_n, origin, is_z, mut missing)) = find_ruined_candidate(bb, anchor, have_obs)
    else {
        return Ok(false);
    };
    println!(
        "[Portal] Repairing Ruined Portal at ({},{},{}) — placing {miss_n} obsidian!",
        origin.x, origin.y, origin.z
    );
    let nearby_lava = bb.world.find_named(&["lava"], origin, 7.0);
    if !nearby_lava.is_empty() {
        if bb.count("water_bucket") == 0 {
            return Ok(false);
        }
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
    }
    let scaff = bb
        .throwaway_block()
        .unwrap_or_else(|| "cobblestone".to_string());
    for dy in 1..=3 {
        for d in 0..=1 {
            bb.refresh(ctl)?;
            if check_loop_reflex(ctl, bb)? != NavCheck::Clear {
                return Ok(false);
            }
            let p = if is_z {
                origin.offset(0, dy, d)
            } else {
                origin.offset(d, dy, 0)
            };
            if is_liquid(bb.world.name_at(p)) {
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
        if check_loop_reflex(ctl, bb)? != NavCheck::Clear {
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

pub(crate) fn reclaim_nearby_water(ctl: &dyn HorizonClient, bb: &mut Blackboard) {
    if bb.count("bucket") < 1 {
        return;
    }
    let cur = bb.snap.state.block_pos;
    let _ = bb.world.sync_box(ctl, cur, 6, 3);
    if let Some(&w) = crate::portal::find_fluid_sources(ctl, bb, "water")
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
                let _ = break_block_cached(ctl, bb, b, 4);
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

#[cfg(test)]
pub mod tests {
    use super::*;
    use mb_protocol::MockClient;
    use mb_protocol::types::InventorySlot;
    use serde_json::json;

    #[test]
    fn own_complete_portal_not_treated_as_ruined() {
        let mock = MockClient::default();
        let origin = BlockPos::new(10, 64, 10);
        let mut frame_json = Vec::new();
        for &(dx, dy) in &FRAME {
            let p = origin.offset(dx, dy, 0);
            frame_json.push(json!({"pos": [p.x, p.y, p.z]}));
        }
        mock.set_response("find-block obsidian 48", json!({"blocks": frame_json}));
        mock.set_response(
            "state",
            json!({"player": {"pos": [10.5, 64.0, 9.5], "health": 20.0, "food": 20}}),
        );
        let mut bb = Blackboard::new(true, 8.0);
        bb.snap.state.pos = (10.5, 64.0, 9.5);
        bb.snap.state.block_pos = BlockPos::new(10, 64, 9);
        bb.snap.slots.push(InventorySlot {
            slot: 4,
            item: "flint_and_steel".into(),
            count: 1,
            damage: 0,
        });
        for &(dx, dy) in &FRAME {
            bb.world
                .set_block(origin.offset(dx, dy, 0), "minecraft:obsidian");
        }
        assert!(find_existing_unlit_frame(&bb).is_some());
        assert!(find_ruined_candidate(&bb, origin, 4).is_none());
        let res = try_repair_and_enter_ruined_portal(&mock, &mut bb).expect("no error");
        assert!(!res);
    }
}
