//! Crafting station placement (`verify_place`), pre-placed station scan & reclaim (22m),
//! and recipe / furnace re-exports.

use crate::action::navigate_step_blocking;
use crate::blackboard::Blackboard;
use crate::inventory::select_or_swap;
use crate::trace;
use crate::verify::verify_place;
use mb_protocol::client::HorizonClient;
use mb_protocol::types::{BlockPos, CtlError, CtlResult};
use mb_world::blocks::{is_air_like, is_liquid, is_passable};
use mb_world::rules::{ALL_LOGS, best_tool_for_block};

pub use crate::craft_recipe::craft_recipe;
pub(crate) use crate::craft_recipe::craft_recipe_direct;
pub use crate::smelt::{finish_smelt, start_smelt};

pub(crate) fn find_slot_any(bb: &Blackboard, accepted: &[&str], min_count: i32) -> Option<i32> {
    for &want in accepted {
        if let Some(s) = bb
            .snap
            .slots
            .iter()
            .find(|s| (0..=35).contains(&s.slot) && s.item == want && s.count >= min_count)
        {
            return Some(s.slot);
        }
    }
    None
}

fn is_station_dry(bb: &Blackboard, pos: BlockPos) -> bool {
    !is_liquid(bb.world.name_at(pos.offset(0, 1, 0)))
        && [(1, 0), (-1, 0), (0, 1), (0, -1)]
            .iter()
            .any(|&(dx, dz)| !is_liquid(bb.world.name_at(pos.offset(dx, 0, dz))))
}

/// Reclaim a pre-placed dry `crafting_table` or `furnace` within `max_dist` instead of crafting a duplicate.
pub fn reclaim_preplaced_station(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
    station: &str,
    max_dist: f64,
) -> CtlResult<bool> {
    if bb.count(station) >= 1 {
        return Ok(true);
    }
    let cur = bb.snap.state.block_pos;
    let mut hits = ctl
        .find_block(station, max_dist.ceil() as i32)
        .unwrap_or_default();
    hits.retain(|p| p.dist(cur) <= max_dist && is_station_dry(bb, *p));
    hits.sort_by_key(|p| (p.dist2(cur) * 10.0) as i64);
    let Some(&pos) = hits.first() else {
        return Ok(false);
    };
    println!(
        "[Craft] Reclaiming pre-placed {station} at ({},{},{})",
        pos.x, pos.y, pos.z
    );
    if navigate_step_blocking(ctl, bb, pos, 2, 16)? && bb.snap.state.block_pos.dist(pos) <= 4.5 {
        if station == "furnace" && ctl.interact(pos, None).is_ok() {
            let _ = ctl.click_slot(302, false, true);
            let _ = ctl.click_slot(301, false, true);
            let _ = ctl.click_slot(300, false, true);
            let _ = ctl.close_screen();
        }
        pickup_station(ctl, bb, pos, station);
        let _ = bb.refresh(ctl);
        return Ok(bb.count(station) >= 1);
    }
    Ok(false)
}

pub fn pickup_station(ctl: &dyn HorizonClient, bb: &mut Blackboard, pos: BlockPos, station: &str) {
    let before = bb.count(station);
    if let Some(tool) = best_tool_for_block(station, &bb.snap.slots) {
        let _ = select_or_swap(ctl, bb, &tool);
    }
    if ctl.break_block(pos, 6).is_ok() {
        bb.world.clear_block(pos);
        let (dry, _) = bb.world.safe_step_info(pos);
        if dry {
            let _ = ctl.goto(pos, 0.45, false, 4);
        }
        let _ = bb.refresh(ctl);
        if bb.count(station) <= before {
            let _ = ctl.collect(6);
            let _ = bb.refresh(ctl);
        }
    }
}

fn collect_dropped_station(ctl: &dyn HorizonClient, bb: &mut Blackboard, station: &str) -> bool {
    let target = bb
        .snap
        .entities
        .iter()
        .find(|e| e.kind == "item" && e.distance <= 10.0 && e.mob_type.contains(station))
        .map(|e| BlockPos::from_f64(e.pos.0, e.pos.1, e.pos.2));
    if let Some(p) = target {
        let _ = ctl.goto(p, 0.5, false, 5);
        let _ = bb.refresh(ctl);
        return bb.count(station) >= 1;
    }
    if bb
        .snap
        .entities
        .iter()
        .any(|e| e.kind == "item" && e.distance <= 8.0)
    {
        let _ = ctl.collect(8);
        let _ = bb.refresh(ctl);
        return bb.count(station) >= 1;
    }
    false
}

fn station_face_visible(bb: &Blackboard, pos: BlockPos) -> bool {
    let st = &bb.snap.state;
    let eye = (st.pos.0, st.pos.1 + 1.62, st.pos.2);
    const FACES: [(i32, i32, i32, f64, f64, f64); 6] = [
        (0, 1, 0, 0.5, 1.05, 0.5),
        (1, 0, 0, 1.05, 0.5, 0.5),
        (-1, 0, 0, -0.05, 0.5, 0.5),
        (0, 0, 1, 0.5, 0.5, 1.05),
        (0, 0, -1, 0.5, 0.5, -0.05),
        (0, -1, 0, 0.5, -0.05, 0.5),
    ];
    FACES.iter().any(|&(dx, dy, dz, fx, fy, fz)| {
        let adj = bb.world.name_at(pos.offset(dx, dy, dz));
        (is_air_like(adj) || is_passable(adj))
            && bb.world.has_line_of_sight(
                eye,
                (pos.x as f64 + fx, pos.y as f64 + fy, pos.z as f64 + fz),
            )
    })
}

/// Ensure a dry, visible `crafting_table` or `furnace` is within reach; returns `(pos, placed_new)`.
pub fn ensure_station(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
    station: &str,
) -> CtlResult<(BlockPos, bool)> {
    let cur = bb.snap.state.block_pos;
    let has_in_inv = bb.count(station) > 0;
    let max_dist: f64 = if has_in_inv { 6.0 } else { 22.0 };
    let mut found = ctl
        .find_block(station, max_dist.ceil() as i32)
        .unwrap_or_default();
    found.retain(|p| {
        p.dist(cur) <= max_dist
            && (!has_in_inv || (p.y - cur.y).abs() <= 2)
            && is_station_dry(bb, *p)
    });
    found.sort_by_key(|p| (p.dist2(cur) * 10.0) as i64);
    for pos in found.into_iter().take(3) {
        if navigate_step_blocking(ctl, bb, pos, 1, 14)? {
            let now_cur = bb.snap.state.block_pos;
            let _ = bb.world.sync_box(ctl, now_cur, 5, 3);
            if now_cur.dist(pos) <= 4.2 && station_face_visible(bb, pos) {
                return Ok((pos, false));
            }
        }
    }
    if bb.count(station) < 1 && !collect_dropped_station(ctl, bb, station) {
        if station == "crafting_table" {
            if bb.wood_plank_equivalents() < 4 {
                let _ = crate::action::mine_targets_until(ctl, bb, ALL_LOGS, ALL_LOGS, 2, 60);
            }
            let _ = craft_recipe(ctl, bb, "crafting_table");
        } else if station == "furnace" {
            let _ = craft_recipe(ctl, bb, "furnace");
        }
        let _ = bb.refresh(ctl);
    }
    place_station_spot(ctl, bb, station).map(|p| (p, true))
}

/// Place a `station` block from inventory onto a nearby dry solid-floor visible spot using `verify_place`.
pub(crate) fn place_station_spot(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
    station: &str,
) -> CtlResult<BlockPos> {
    if !select_or_swap(ctl, bb, station)? {
        return Err(CtlError(format!("No {station} in inventory to place")));
    }
    let cur = bb.snap.state.block_pos;
    let _ = bb.world.sync_box(ctl, cur, 3, 2);
    for dy in [0_i32, 1, -1] {
        for dx in -2_i32..=2 {
            for dz in -2_i32..=2 {
                if (dx == 0 && dz == 0 && (dy == 0 || dy == 1)) || dx.abs() + dz.abs() > 2 {
                    continue;
                }
                let p = cur.offset(dx, dy, dz);
                let b = bb.world.name_at(p);
                let below = bb.world.name_at(p.offset(0, -1, 0));
                let above = bb.world.name_at(p.offset(0, 1, 0));
                if !(is_air_like(b) || is_passable(b))
                    || is_air_like(below)
                    || is_passable(below)
                    || is_liquid(below)
                    || is_liquid(above)
                    || !station_face_visible(bb, p)
                {
                    continue;
                }
                if verify_place(ctl, bb, p, station, None, false, false).unwrap_or(false) {
                    return Ok(p);
                }
            }
        }
    }
    // Tight 1x1 mineshaft fallback: carve 1 safe cardinal wall alcove beside feet and verify place.
    for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
        let p = cur.offset(dx, 0, dz);
        let below = bb.world.name_at(p.offset(0, -1, 0));
        let above = bb.world.name_at(p.offset(0, 1, 0));
        if !is_air_like(below)
            && !is_liquid(below)
            && !is_liquid(above)
            && bb.world.is_safe_break(p)
            && crate::action::break_block_cached(ctl, bb, p, 5)
            && verify_place(ctl, bb, p, station, None, false, false).unwrap_or(false)
        {
            return Ok(p);
        }
    }
    // Last-resort 1x1 vertical shaft: jump-pillar station under own feet with live AABB verification.
    if is_air_like(bb.world.name_at(cur.offset(0, 2, 0)))
        && select_or_swap(ctl, bb, station).unwrap_or(false)
    {
        let _ = ctl.look(bb.snap.state.yaw, 90.0);
        let _ = ctl.run_raw(&["key", "space", "down"]);
        let _ = ctl.run_raw(&["wait", "4"]);
        let placed = verify_place(ctl, bb, cur, station, None, false, true).unwrap_or(false);
        let _ = ctl.run_raw(&["key", "space", "up"]);
        if placed {
            return Ok(cur);
        }
    }
    trace::action(bb, "place_fail", station);
    Err(CtlError(format!("No dry spot to place {station}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::craft_recipe::fill_grid;
    use mb_protocol::MockClient;
    use mb_world::rules::recipe_grid;
    use serde_json::json;

    #[test]
    fn fill_grid_aborts_when_output_slot_is_wrong_recipe() {
        let mock = MockClient::default();
        mock.set_response(
            "state",
            json!({"x": 0.0, "y": 64.0, "z": 0.0, "health": 20.0, "food": 20, "screen": "crafting_table"}),
        );
        mock.set_response(
            "inventory",
            json!({
                "slots": [
                    {"slot": 0, "item": "minecraft:cobblestone", "count": 3},
                    {"slot": 1, "item": "minecraft:stick", "count": 2},
                    {"slot": 200, "item": "minecraft:stone_hoe", "count": 1}
                ]
            }),
        );
        let mut bb = Blackboard::new(true, 8.0);
        bb.refresh(&mock).expect("refresh");
        let (_, grid) = recipe_grid("stone_pickaxe").expect("recipe");
        let res = fill_grid(&mock, &mut bb, &grid, &["stone_pickaxe"], true);
        assert!(res.is_err());
        let cmds = mock.recorded_commands();
        assert!(
            !cmds.iter().any(|c| c.contains("click-slot 200")),
            "must never click slot 200 on recipe mismatch: {cmds:?}"
        );
    }

    #[test]
    fn fill_grid_fails_when_output_count_does_not_increase() {
        let mock = MockClient::default();
        mock.set_response(
            "state",
            json!({"x": 0.0, "y": 64.0, "z": 0.0, "health": 20.0, "food": 20, "screen": "crafting_table"}),
        );
        mock.set_response(
            "inventory",
            json!({
                "slots": [
                    {"slot": 0, "item": "minecraft:cobblestone", "count": 3},
                    {"slot": 1, "item": "minecraft:stick", "count": 2},
                    {"slot": 200, "item": "minecraft:stone_pickaxe", "count": 1}
                ]
            }),
        );
        let mut bb = Blackboard::new(true, 8.0);
        bb.refresh(&mock).expect("refresh");
        let (_, grid) = recipe_grid("stone_pickaxe").expect("recipe");
        // Clicking slot 200 succeeds at protocol level, but inventory never increases -> must return Err!
        let res = fill_grid(&mock, &mut bb, &grid, &["stone_pickaxe"], true);
        assert!(res.is_err(), "must return Err when output count stays 0");
        let cmds = mock.recorded_commands();
        assert!(cmds.iter().any(|c| c == "click-slot 200 shift"));
        assert!(cmds.iter().any(|c| c == "click-slot 100 shift"));
    }
}
