//! 100% Horizon-Native Endgame Stages (`08_Stronghold` & `09_EnderDragon`):
//! - Stronghold: portal-room 10x5x10 scan for all 12 frames, 3x3 lava-pit guard, capped bed retry.
//! - End Dragon: buried-in-endstone vs void-floating spawn platform handling, caged crystal blast
//!   cover, `area_effect_cloud` guard, and perch-immunity bow lock.

use crate::action::{ActiveAction, break_block_cached, navigate_step_blocking};
use crate::blackboard::Blackboard;
use crate::inventory::select_or_swap;
use crate::loot::parse_locate_coords;
use crate::nav::climb_to_y;
use crate::reflex::pick_safe_escape_bearing;
use crate::verify::verify_place;
use mb_protocol::client::HorizonClient;
use mb_protocol::types::{BlockPos, CtlError, CtlResult};
use mb_world::blocks::{is_air_like, is_hazard, is_liquid};

pub(crate) fn is_dragon_perched(dpos: (f64, f64, f64), fountain: BlockPos) -> bool {
    dpos.0.hypot(dpos.2) <= 9.0 && dpos.1 <= (fountain.y as f64) + 7.0
}

pub(crate) fn is_end_platform_buried(bb: &Blackboard, cur: BlockPos) -> bool {
    let over = (1..=4).any(|dy| bb.world.name_at(cur.offset(0, dy, 0)) == "end_stone");
    let w = [(1, 0), (-1, 0), (0, 1), (0, -1)]
        .into_iter()
        .filter(|&(x, z)| bb.world.name_at(cur.offset(x, 1, z)) == "end_stone")
        .count();
    over || w >= 2
}

pub(crate) fn safe_frame_stand_spot(bb: &Blackboard, fpos: BlockPos) -> Option<BlockPos> {
    const D8: [(i32, i32); 8] = [
        (1, 0),
        (-1, 0),
        (0, 1),
        (0, -1),
        (1, 1),
        (-1, 1),
        (1, -1),
        (-1, -1),
    ];
    D8.into_iter()
        .map(|(dx, dz)| fpos.offset(dx, 0, dz))
        .find(|&p| {
            let (below, b) = (p.offset(0, -1, 0), bb.world.name_at(p));
            (is_air_like(b) || b == "end_portal_frame")
                && !is_hazard(b)
                && !bb.world.is_hazard_at(below)
                && !is_liquid(bb.world.name_at(below))
                && bb.world.height_at(below) >= 0.5
        })
}

fn try_place_stronghold_bed(ctl: &dyn HorizonClient, bb: &mut Blackboard) {
    const BEDS: [&str; 5] = [
        "white_bed",
        "light_gray_bed",
        "gray_bed",
        "black_bed",
        "brown_bed",
    ];
    let Some(bed) = BEDS.into_iter().find(|&b| bb.count(b) > 0) else {
        return;
    };
    let solid_air = |w: &mb_world::cache::WorldCache, p: BlockPos| {
        is_air_like(w.name_at(p))
            && w.height_at(p.offset(0, -1, 0)) >= 1.0
            && !w.is_hazard_at(p.offset(0, -1, 0))
    };
    let base = bb.snap.state.block_pos;
    let mut retries = 0u8;
    for dx in -2_i32..=2 {
        for dz in -2_i32..=2 {
            if retries >= 3 {
                return;
            }
            let p1 = base.offset(dx, 0, dz);
            if !solid_air(&bb.world, p1) {
                continue;
            }
            if [(1, 0), (-1, 0), (0, 1), (0, -1)]
                .into_iter()
                .any(|(ox, oz)| solid_air(&bb.world, p1.offset(ox, 0, oz)))
            {
                retries += 1;
                if verify_place(ctl, bb, p1, bed, Some(&[bed]), false, false).unwrap_or(false) {
                    let _ = ctl.interact(p1, None);
                    return;
                }
            }
        }
    }
}

fn enter_end_portal_if_safe(ctl: &dyn HorizonClient, bb: &mut Blackboard) -> bool {
    let Some(&portal) = ctl.find_block("end_portal", 14).unwrap_or_default().first() else {
        return false;
    };
    if bb.world.is_hazard_at(portal) {
        return false;
    }
    println!(
        "[Stronghold] Enter End Portal ({},{},{})",
        portal.x, portal.y, portal.z
    );
    let _ = navigate_step_blocking(ctl, bb, portal, 1, 20);
    let _ = ctl.goto(portal, 0.35, false, 6);
    true
}

/// Stage 08: Locate Stronghold, spiral-descend to portal room, clear spawner, set Bed, fill Eyes.
pub fn step_stronghold(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
) -> CtlResult<Option<ActiveAction>> {
    if bb.snap.state.is_end() || enter_end_portal_if_safe(ctl, bb) {
        return Ok(None);
    }
    let mut frames = ctl.find_block("end_portal_frame", 48).unwrap_or_default();
    if frames.is_empty() {
        let reply = ctl.command("locate structure minecraft:stronghold")?;
        let (sx, sz) = parse_locate_coords(&reply.to_string())
            .ok_or_else(|| CtlError("Failed to locate minecraft:stronghold".into()))?;
        let cur = bb.snap.state.block_pos;
        if ((sx - cur.x) as f64).hypot((sz - cur.z) as f64) > 28.0 {
            println!("[Stronghold] Located ({sx}, {sz}); routing");
            let _ = navigate_step_blocking(ctl, bb, BlockPos::new(sx, cur.y.max(63), sz), 16, 240)?;
        }
        for leg_i in 0..16 {
            frames = ctl.find_block("end_portal_frame", 48).unwrap_or_default();
            if !frames.is_empty() {
                break;
            }
            let bricks = ctl.find_block("stone_bricks", 20).unwrap_or_default();
            if let Some(&sb) = bricks.first()
                && sb.dist(bb.snap.state.block_pos) > 4.0
            {
                let _ = navigate_step_blocking(ctl, bb, sb, 2, 18);
            }
            let p = bb.snap.state.block_pos;
            let (dx, dz) = [(6, 0), (0, 6), (-6, 0), (0, -6)][leg_i % 4];
            let next_y = if p.y > 10 { p.y - 6 } else { p.y };
            let _ =
                navigate_step_blocking(ctl, bb, BlockPos::new(p.x + dx, next_y, p.z + dz), 2, 25);
        }
    }
    if frames.is_empty() {
        return Err(CtlError("Stronghold portal room not found yet".into()));
    }
    let anchor = frames[0];
    let _ = bb.world.sync_box(ctl, anchor, 10, 5);
    let stand = safe_frame_stand_spot(bb, anchor).unwrap_or(anchor);
    let _ = navigate_step_blocking(ctl, bb, stand, 2, 45);
    let _ = bb.world.sync_box(ctl, anchor, 10, 5);
    if let Some(&spawner) = ctl.find_block("spawner", 12).unwrap_or_default().first() {
        let _ = navigate_step_blocking(ctl, bb, spawner, 2, 12);
        let _ = break_block_cached(ctl, bb, spawner, 10);
    }
    try_place_stronghold_bed(ctl, bb);
    for p in bb.world.find_named(&["end_portal_frame"], anchor, 12.0) {
        if !frames.contains(&p) {
            frames.push(p);
        }
    }
    for fpos in frames {
        let unlit = bb
            .world
            .raw_at(fpos)
            .is_some_and(|r| r.contains("eye=false"));
        if !unlit || bb.count("ender_eye") < 1 {
            continue;
        }
        let tgt = safe_frame_stand_spot(bb, fpos).unwrap_or(fpos);
        if bb.world.is_hazard_at(tgt) || bb.world.is_hazard_at(tgt.offset(0, -1, 0)) {
            continue;
        }
        let _ = navigate_step_blocking(ctl, bb, tgt, 1, 12);
        if select_or_swap(ctl, bb, "ender_eye")? {
            let (fx, fy, fz) = (
                fpos.x as f64 + 0.5,
                fpos.y as f64 + 0.8,
                fpos.z as f64 + 0.5,
            );
            let _ = ctl.look_at(fx, fy, fz);
            let _ = ctl.interact(fpos, Some("up"));
            bb.refresh(ctl)?;
        }
    }
    let _ = enter_end_portal_if_safe(ctl, bb);
    Ok(None)
}

/// Stage 09: End arrival -> buried/floating spawn exit -> Crystals -> Perched Melee -> Exit Portal.
pub fn step_ender_dragon(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
) -> CtlResult<(Option<ActiveAction>, bool)> {
    let cur = bb.snap.state.block_pos;
    if cur.hdist(BlockPos::new(0, cur.y, 0)) > 65.0 {
        let _ = bb.world.sync_box(ctl, cur, 6, 5);
        if is_end_platform_buried(bb, cur) {
            println!("[End] Buried ({},{},{}); climbing", cur.x, cur.y, cur.z);
            let _ = climb_to_y(ctl, bb, cur.y + 8, 45, false)?;
        } else {
            println!("[End] Floating ({},{},{}); bridging", cur.x, cur.y, cur.z);
            let _ = navigate_step_blocking(ctl, bb, BlockPos::new(0, cur.y.max(60), 0), 20, 60);
        }
        return Ok((None, false));
    }
    if let Some(&exit) = ctl.find_block("end_portal", 32).unwrap_or_default().first() {
        println!("[End] Exit Portal ({},{},{})", exit.x, exit.y, exit.z);
        let _ = navigate_step_blocking(ctl, bb, exit, 1, 25);
        let _ = ctl.goto(exit, 0.35, false, 6);
        return Ok((None, true));
    }
    let draw = |target| ActiveAction::DrawBow {
        target,
        started: std::time::Instant::now(),
        holding: false,
    };
    if let Some(crystal) = bb.nearest_entity(&["end_crystal"], 96.0) {
        let (cid, cpos, cdist) = (crystal.id.clone(), crystal.pos, crystal.distance);
        let cblock = BlockPos::from_f64(cpos.0, cpos.1, cpos.2);
        let _ = bb.world.sync_box(ctl, cblock, 3, 3);
        let bars = bb.world.find_named(&["iron_bars"], cblock, 3.5);
        let caged = bars.first().copied();
        if bb.count("bow") > 0 && bb.count("arrow") > 0 && caged.is_none() && cdist <= 72.0 {
            return Ok((Some(draw([cpos.0, cpos.1 + 0.5, cpos.2])), false));
        }
        if let Some(bar) = caged {
            let _ = navigate_step_blocking(ctl, bb, bar.offset(1, -1, 0), 2, 45);
            let _ = break_block_cached(ctl, bb, bar, 6);
        } else {
            let _ = navigate_step_blocking(ctl, bb, cblock.offset(2, -1, 0), 2, 45);
        }
        if bb.snap.state.block_pos.dist(cblock) <= 5.0 {
            let me = bb.snap.state.block_pos;
            let shield_pos = me.offset((cblock.x - me.x).signum(), 0, (cblock.z - me.z).signum());
            if let Some(blk) = bb.throwaway_block() {
                let _ = verify_place(ctl, bb, shield_pos, &blk, None, false, false);
            }
            let _ = ctl.attack(&cid);
        }
        return Ok((None, false));
    }

    if let Some(cloud) = bb.nearest_entity(&["area_effect_cloud"], 5.0) {
        let (ax, az) = pick_safe_escape_bearing(bb, cloud.pos);
        let _ = ctl.look_at(ax, bb.snap.state.pos.1 + 1.0, az);
        let _ = ctl.run_raw(&["move", "forward", "0.8", "--sprint", "--jump"]);
        return Ok((None, false));
    }
    let fountain = BlockPos::new(0, cur.y.clamp(58, 72), 0);
    if let Some(dragon) = bb.nearest_entity(&["ender_dragon"], 96.0) {
        let (did, dpos, ddist) = (dragon.id.clone(), dragon.pos, dragon.distance);
        let perched = is_dragon_perched(dpos, fountain);
        if ddist <= 6.5 {
            if let Some(w) = bb.best_weapon() {
                let _ = select_or_swap(ctl, bb, &w);
            }
            let _ = ctl.look_at(dpos.0, dpos.1 + 1.5, dpos.2);
            let _ = ctl.run_raw(&["jump"]);
            let _ = ctl.attack(&did);
            return Ok((None, false));
        }
        if perched || dpos.1 <= (cur.y as f64) + 8.0 {
            let _ =
                navigate_step_blocking(ctl, bb, BlockPos::from_f64(dpos.0, dpos.1, dpos.2), 4, 8);
            return Ok((None, false));
        }
        if bb.count("bow") > 0 && bb.count("arrow") > 0 && ddist <= 48.0 {
            return Ok((Some(draw([dpos.0, dpos.1 + 1.5, dpos.2])), false));
        }
    }
    if cur.hdist(fountain) > 8.0 {
        let _ = navigate_step_blocking(ctl, bb, fountain, 6, 12);
    }
    Ok((None, false))
}

#[cfg(test)]
mod tests {
    use super::*;
    use mb_protocol::MockClient;
    use mb_protocol::types::{EntityInfo, InventorySlot};
    use serde_json::json;

    #[test]
    fn stronghold_avoids_portal_lava_pit_and_dragon_perch_avoids_bow() {
        let (mut bb, frame) = (Blackboard::new(true, 8.0), BlockPos::new(10, 30, 10));
        bb.world
            .set_block(frame, "minecraft:end_portal_frame[eye=false]");
        bb.world
            .set_block(frame.offset(0, -1, 1), "minecraft:lava[level=0]");
        bb.world
            .set_block(frame.offset(-1, -1, 0), "minecraft:lava[level=0]");
        bb.world
            .set_block(frame.offset(0, -1, -1), "minecraft:stone_bricks");
        let safe = safe_frame_stand_spot(&bb, frame).expect("safe rim");
        assert!(!bb.world.is_hazard_at(safe.offset(0, -1, 0)));
        let (m, mut ebb) = (MockClient::default(), Blackboard::new(true, 8.0));
        ebb.snap.state.dimension = "minecraft:the_end".into();
        ebb.snap.state.pos = (12.0, 64.0, 0.0);
        ebb.snap.state.block_pos = BlockPos::new(12, 64, 0);
        let s = |slot, item: &str, count| InventorySlot {
            slot,
            item: item.into(),
            count,
            damage: 0,
        };
        ebb.snap.slots.extend([s(4, "bow", 1), s(9, "arrow", 32)]);
        let pos = (0.0, 65.0, 0.0);
        ebb.snap.entities.push(EntityInfo {
            id: "ed1".into(),
            kind: "mob".into(),
            mob_type: "ender_dragon".into(),
            pos,
            distance: 12.0,
            health: 200.0,
        });
        m.set_response("state", json!({"dimension": "minecraft:the_end", "player": {"pos": [12.0, 64.0, 0.0], "health": 20.0, "food": 20}}));
        let (act, won) = step_ender_dragon(&m, &mut ebb).expect("dragon step");
        assert!(!won && !matches!(act, Some(ActiveAction::DrawBow { .. })));
    }

    #[test]
    fn stronghold_enters_lit_end_portal_above_vanilla_lava_pool() {
        let m = MockClient::default();
        let st = json!({"player": {"pos": [10.5, 30.0, 10.5], "health": 20.0, "food": 20}});
        let f1 = json!({"blocks": [{"pos": [9, 30, 10]}]});
        let f2 = json!({"blocks": [{"pos": [10, 30, 10]}]});
        m.set_response("state", st);
        m.set_response("find-block end_portal_frame 48", f1);
        m.set_response("find-block end_portal 14", f2);
        let mut bb = Blackboard::new(true, 8.0);
        bb.refresh(&m).expect("refresh");
        bb.world.set_block(
            BlockPos::new(9, 30, 10),
            "minecraft:end_portal_frame[eye=true]",
        );
        bb.world
            .set_block(BlockPos::new(10, 30, 10), "minecraft:end_portal");
        bb.world
            .set_block(BlockPos::new(10, 29, 10), "minecraft:lava[level=0]");
        step_stronghold(&m, &mut bb).expect("stronghold");
        let cmds = m.recorded_commands();
        assert!(cmds.iter().any(|c| c.starts_with("goto 10.50 30 10.50")));
    }
}
