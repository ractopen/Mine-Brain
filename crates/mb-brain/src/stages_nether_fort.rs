//! Nether Fortress travel, surface-first routing (avoiding wasteful 600+ netherrack
//! tunneling), verified `climb_to_y` checks, Enderman 2-high canopy, and Piglin bartering.

use crate::action::NavCheck;
use crate::blackboard::Blackboard;
use crate::craft::craft_recipe;
use crate::inventory::{organize_and_pin, select_or_swap};
use crate::nav::{climb_to_y, navigate_step_blocking};
use crate::nav_walk::check_loop_reflex;
use crate::portal::safe_dig_down_to;
use crate::verify::verify_place;
use mb_protocol::client::HorizonClient;
use mb_protocol::types::{BlockPos, CtlResult};
use mb_world::blocks::is_air_like;
use mb_world::rules::STONE_MATS;
use std::time::{Duration, Instant};

pub fn has_gold_armor(bb: &Blackboard) -> bool {
    const G: [&str; 4] = [
        "golden_boots",
        "golden_helmet",
        "golden_chestplate",
        "golden_leggings",
    ];
    G.into_iter().any(|g| bb.has_equipped(g))
}

pub fn is_bastion_interact_safe(bb: &Blackboard, target: BlockPos) -> bool {
    if bb.nearest_entity(&["piglin_brute"], 18.0).is_some() {
        return false;
    }
    let (p, tc) = (
        bb.snap.state.pos,
        (
            target.x as f64 + 0.5,
            target.y as f64 + 0.6,
            target.z as f64 + 0.5,
        ),
    );
    let eye = (p.0, p.1 + 1.5, p.2);
    let watching = bb.snap.entities.iter().any(|e| {
        let ep = (e.pos.0, e.pos.1 + 1.4, e.pos.2);
        e.mob_type == "piglin"
            && e.distance <= 16.0
            && (bb.world.has_line_of_sight(eye, ep) || bb.world.has_line_of_sight(tc, ep))
    });
    !watching
        && (bb.world.find_named(&["spawner"], target, 7.0).is_empty()
            || bb.nearest_entity(&["magma_cube"], 10.0).is_none())
}

pub(crate) fn is_junk_drop(item: &str) -> bool {
    const JUNK: &str = "dirt,cobblestone,cobbled_deepslate,tuff,diorite,granite,andesite,calcite,gravel,sand,netherrack,leaf_litter,wheat_seeds,rotten_flesh,oak_sapling,birch_sapling,spruce_sapling,dark_oak_sapling,wildflowers,bush";
    JUNK.split(',').any(|j| j == item)
}

pub(crate) fn build_enderman_canopy(ctl: &dyn HorizonClient, bb: &mut Blackboard) -> BlockPos {
    let cur = bb.snap.state.block_pos;
    if let Some(blk) = bb.throwaway_block() {
        for p in (0..=2)
            .map(|dy| cur.offset(2, dy, 0))
            .chain((-1..=1).flat_map(|dx| (-1..=1).map(move |dz| cur.offset(dx, 2, dz))))
        {
            if is_air_like(bb.world.name_at(p)) {
                let _ = verify_place(ctl, bb, p, &blk, None, false, false);
            }
        }
    }
    cur
}

/// Route through the Nether preferring surface/open-air contour travel when `hdist <= 85m`,
/// falling back to the `Y=114` highway ONLY when needed and strictly checking `climb_to_y`!
pub(crate) fn nether_highway_travel(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
    tx: i32,
    target_y: i32,
    tz: i32,
    radius: i32,
    max_secs: u64,
) -> CtlResult<bool> {
    let cur = bb.snap.state.block_pos;
    let hdist = ((tx - cur.x) as f64).hypot((tz - cur.z) as f64);

    // 1. Prefer open-air/surface routing first on medium hops (saves 600+ netherrack pickaxe durability).
    if hdist <= 85.0 {
        let mid_goal = BlockPos::new(tx, cur.y.clamp(45, 95), tz);
        if navigate_step_blocking(ctl, bb, mid_goal, radius.max(14), (max_secs / 2).max(20))? {
            bb.refresh(ctl)?;
            if bb.snap.state.block_pos.y > target_y + 6 {
                let _ = safe_dig_down_to(ctl, bb, target_y, 90, false)?;
                bb.refresh(ctl)?;
            }
            return Ok(true);
        }
        bb.refresh(ctl)?;
        if bb.snap.state.user_takeover_active {
            return Ok(false);
        }
    }

    // 2. Long haul or blocked surface: climb to Y=114 ceiling highway, checking `climb_to_y` return!
    let cur = bb.snap.state.block_pos;
    let hdist = ((tx - cur.x) as f64).hypot((tz - cur.z) as f64);
    if hdist > 45.0 && cur.y < 108 {
        let _ = bb.world.sync_box(ctl, cur, 8, 6);
        if let Some(clear_spot) = [(0, -3), (-3, 0), (0, 3), (3, 0), (-2, -2), (2, -2)]
            .into_iter()
            .map(|(dx, dz)| cur.offset(dx, 0, dz))
            .find(|&p| {
                let (dry, _) = bb.world.safe_step_info(p);
                dry && (0..=4).all(|dy| bb.world.name_at(p.offset(0, dy, 0)) != "obsidian")
            })
        {
            let _ = navigate_step_blocking(ctl, bb, clear_spot, 1, 15);
        }
        if !climb_to_y(ctl, bb, 114, 90, false)? {
            return Ok(false);
        }
        bb.refresh(ctl)?;
    }

    let cur2 = bb.snap.state.block_pos;
    let hdist2 = ((tx - cur2.x) as f64).hypot((tz - cur2.z) as f64);
    if hdist2 > radius.max(18) as f64 {
        let cruise_y = cur2.y.clamp(110, 118);
        // Carve straight Manhattan legs (X then Z) so 6-column continuous W+LMB tunneling never zig-zags.
        if (tx - cur2.x).abs() > 14 && (tz - cur2.z).abs() > 14 {
            let x_leg = BlockPos::new(tx, cruise_y, cur2.z);
            let _ = navigate_step_blocking(ctl, bb, x_leg, 8, (max_secs / 2).max(25))?;
            bb.refresh(ctl)?;
            if bb.snap.state.user_takeover_active {
                return Ok(false);
            }
        }
        let cruise_y = bb.snap.state.block_pos.y.clamp(110, 118);
        if !navigate_step_blocking(
            ctl,
            bb,
            BlockPos::new(tx, cruise_y, tz),
            radius.max(14),
            max_secs,
        )? {
            return Ok(false);
        }
        bb.refresh(ctl)?;
    }
    if bb.snap.state.block_pos.y > target_y + 6 {
        let _ = safe_dig_down_to(ctl, bb, target_y, 90, false)?;
        bb.refresh(ctl)?;
    }
    Ok(true)
}

/// Step-wise cavern descent when `safe_dig_down_to` hits an open ceiling above a Nether Fortress.
pub(crate) fn descend_toward_fortress(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
    nb: BlockPos,
) -> CtlResult<bool> {
    let cur = bb.snap.state.block_pos;
    let mut ledges: Vec<BlockPos> = ctl
        .find_block("nether_bricks", 64)
        .unwrap_or_default()
        .into_iter()
        .chain(ctl.find_block("netherrack", 48).unwrap_or_default())
        .filter(|p| p.y >= nb.y && p.y <= cur.y - 5)
        .collect();
    ledges.sort_by(|a, b| {
        let a_score = (cur.y - a.y) + (a.hdist(nb) as i32);
        let b_score = (cur.y - b.y) + (b.hdist(nb) as i32);
        a_score.cmp(&b_score)
    });
    for ledge in ledges.into_iter().take(4) {
        if navigate_step_blocking(ctl, bb, ledge.offset(0, 1, 0), 3, 35)? {
            let now = bb.snap.state.block_pos;
            if now.y <= nb.y + 8 {
                return Ok(true);
            }
            if now.y < cur.y - 4 {
                let _ = safe_dig_down_to(ctl, bb, nb.y + 2, 90, false)?;
                return Ok(bb.snap.state.block_pos.y <= nb.y + 8);
            }
        }
    }
    Ok(false)
}

/// Toss 1 `gold_ingot` toward `piglin`, step `> 2.5m` away so we don't pick up our own ingot,
/// wait `wait_ms` (default 5500ms) while reacting to reflexes/mobs, then collect the barter output!
pub(crate) fn piglin_barter_once(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
    ppos: (f64, f64, f64),
    wait_ms: u64,
) -> CtlResult<bool> {
    if !select_or_swap(ctl, bb, "gold_ingot")? {
        return Ok(false);
    }
    let _ = ctl.look_at(ppos.0, ppos.1 + 1.0, ppos.2);
    let _ = ctl.run_raw(&["drop"]);

    // Step > 2.5m away from the drop point so we don't immediately re-collect our own gold_ingot.
    let st = bb.snap.state.pos;
    let dx = st.0 - ppos.0;
    let dz = st.2 - ppos.2;
    let len = dx.hypot(dz).max(0.1);
    let away = (ppos.0 + dx / len * 4.0, st.1, ppos.2 + dz / len * 4.0);
    let _ = ctl.look_at(away.0, st.1 + 1.0, away.2);
    let _ = ctl.run_raw(&["move", "forward", "0.85"]);

    let deadline = Instant::now() + Duration::from_millis(wait_ms);
    while Instant::now() < deadline {
        bb.refresh(ctl)?;
        match check_loop_reflex(ctl, bb)? {
            NavCheck::YieldUser => return Ok(false),
            NavCheck::Handled => break,
            _ => {}
        }
        std::thread::sleep(Duration::from_millis(250.min(wait_ms.max(10))));
    }
    let _ = ctl.collect(8);
    let _ = bb.refresh(ctl);
    Ok(true)
}

pub(crate) fn safe_step_toward(
    bb: &Blackboard,
    pos: (f64, f64, f64),
    target: (f64, f64, f64),
) -> bool {
    let (dx, dz) = (target.0 - pos.0, target.2 - pos.2);
    let len = dx.hypot(dz);
    if len < 0.1 {
        return true;
    }
    let (ux, uz) = (dx / len, dz / len);
    [1.0, 1.8].into_iter().all(|step| {
        let p = BlockPos::from_f64(pos.0 + ux * step, pos.1, pos.2 + uz * step);
        (-2..=0).any(|dy| {
            let n = bb.world.name_at(p.offset(0, dy, 0));
            !is_air_like(n)
                && !mb_world::blocks::is_passable(n)
                && !matches!(n, "lava" | "fire" | "soul_fire")
        })
    })
}

pub(crate) fn find_safe_peek_block(
    bb: &Blackboard,
    eye: (f64, f64, f64),
    bpos: (f64, f64, f64),
    close_blazes: usize,
) -> (Option<BlockPos>, bool) {
    let me = bb.snap.state.block_pos;
    let (dx, dy, dz) = (bpos.0 - eye.0, bpos.1 + 1.1 - eye.1, bpos.2 - eye.2);
    let len = (dx * dx + dy * dy + dz * dz).sqrt().max(0.1);
    let solid_ok = |p: BlockPos| {
        let n = bb.world.name_at(p);
        !is_air_like(n)
            && !mb_world::blocks::is_passable(n)
            && !matches!(n, "fire" | "soul_fire")
            && !bb.bad_targets.contains(&p)
    };
    let wall = (1..=((len * 5.0) as i32)).find_map(|i| {
        let t = i as f64 * 0.2 / len;
        let p = BlockPos::from_f64(eye.0 + dx * t, eye.1 + dy * t, eye.2 + dz * t);
        solid_ok(p).then_some(p)
    });
    let peek = wall.and_then(|w| {
        let c = if w.dist(me) <= 4.2 && (close_blazes <= 2 || w.y == me.y + 1) {
            w
        } else {
            BlockPos::new(w.x, me.y + 1, w.z)
        };
        (c.y > me.y
            && c != me.offset(0, 1, 0)
            && c.dist(me) <= 4.2
            && solid_ok(c)
            && bb.world.is_safe_break(c))
        .then_some(c)
    });
    (peek, wall.is_some())
}

pub(crate) fn maintain_nether_kit(ctl: &dyn HorizonClient, bb: &mut Blackboard) {
    const H: [&str; 6] = [
        "blaze",
        "wither_skeleton",
        "skeleton",
        "ghast",
        "zombie",
        "piglin_brute",
    ];
    if bb.nearest_entity(&H, 8.0).is_some() {
        return;
    }
    let dia_crit = bb
        .snap
        .slots
        .iter()
        .all(|s| s.item != "diamond_pickaxe" || s.damage >= 1350);
    if dia_crit && bb.count("diamond") >= 3 && bb.wood_plank_equivalents() >= 2 {
        let _ = craft_recipe(ctl, bb, "diamond_pickaxe");
    }
    if bb.count("stone_pickaxe") == 0
        && bb.count_any(STONE_MATS) >= 3
        && bb.wood_plank_equivalents() >= 2
    {
        let _ = craft_recipe(ctl, bb, "stone_pickaxe");
    }
    if bb.count("diamond") >= 5 {
        for (p, c) in [
            ("diamond_chestplate", 8),
            ("diamond_leggings", 7),
            ("diamond_helmet", 5),
        ] {
            if !bb.has_item_or_equipped(p)
                && bb.count("diamond") >= c
                && craft_recipe(ctl, bb, p).is_ok()
            {
                let _ = organize_and_pin(ctl, bb);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blackboard::Stage;
    use crate::stages_nether::step_nether_stage;
    use mb_protocol::{MockClient, types::InventorySlot};
    use serde_json::json;

    fn st(dim: &str, tk: bool) -> serde_json::Value {
        let inp = if tk {
            json!({"last_origin": "user", "last_user_age_s": 0.4})
        } else {
            json!({})
        };
        json!({"dimension": dim, "player": {"pos": [0.5, 64.0, 0.5], "health": 20.0, "food": 20}, "input": inp})
    }

    #[test]
    fn pearls_and_eyes_yields_on_takeover_without_craft_loop_or_goto() {
        let m = MockClient::default();
        m.set_response("state", st("minecraft:overworld", true));
        let mut bb = Blackboard::new(true, 8.0);
        bb.snap.state =
            mb_protocol::parse::parse_state(&st("minecraft:overworld", false)).expect("s");
        for (slot, item, count) in [
            (1, "blaze_rod", 8),
            (2, "ender_pearl", 14),
            (3, "flint", 4),
            (4, "feather", 4),
        ] {
            bb.snap.slots.push(InventorySlot {
                slot,
                item: item.into(),
                count,
                damage: 0,
            });
        }
        assert!(
            step_nether_stage(&m, &mut bb, Stage::PearlsAndEyes)
                .expect("ow")
                .is_none()
        );
        assert!(
            !m.recorded_commands()
                .iter()
                .any(|c| c.starts_with("goto") || c.starts_with("move-item"))
        );

        let m2 = MockClient::default();
        m2.set_response("state", st("minecraft:the_nether", true));
        m2.set_response("blocks -8 58 -8 8 70 8", json!({"blocks": []}));
        let mut bb2 = Blackboard::new(true, 8.0);
        bb2.run_state = Default::default();
        bb2.run_state_path = std::env::temp_dir().join("mb_brain_nether_fort_test_rs.json");
        bb2.snap.state.dimension = "minecraft:the_nether".into();
        bb2.snap.slots.push(InventorySlot {
            slot: 1,
            item: "ender_pearl".into(),
            count: 14,
            damage: 0,
        });
        let wid = bb2.world_id().to_string();
        bb2.run_state.world_mut(&wid).nether_portal = Some([40, 64, 40]);
        assert!(
            step_nether_stage(&m2, &mut bb2, Stage::PearlsAndEyes)
                .expect("nether")
                .is_none()
        );
        assert!(
            !m2.recorded_commands()
                .iter()
                .any(|c| c.starts_with("goto 40"))
        );
    }
}
