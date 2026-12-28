//! Crafting, pre-placed station scan & reclaim (22m), and non-blocking furnace start/collect.

use crate::action::navigate_step_blocking;
use crate::blackboard::Blackboard;
use crate::inventory::select_or_swap;
use crate::trace;
use mb_protocol::client::HorizonClient;
use mb_protocol::types::{BlockPos, CtlError, CtlResult};
use mb_world::blocks::{is_air_like, is_liquid, is_passable};
use mb_world::rules::{ALL_LOGS, ALL_PLANKS, best_tool_for_block, recipe_grid};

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
            // Dropped station bounced slightly away — collect item entities within 6m!
            let _ = ctl.collect(6);
            let _ = bb.refresh(ctl);
        }
    }
}

/// Pick up any dropped `station` item entity lying on the ground within 10 blocks!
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
    // Horizon item entities may have `type == "item"` and item name not in mob_type; sweep nearby items once.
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

/// Place a `station` block from inventory onto a nearby dry solid-floor visible spot.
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
                if !is_air_like(b) && is_passable(b) {
                    let _ = ctl.break_block(p, 2);
                    let _ = select_or_swap(ctl, bb, station);
                }
                if ctl.place(p, Some(station), false).is_ok() {
                    bb.world.set_block(p, format!("minecraft:{station}"));
                    return Ok(p);
                }
            }
        }
    }
    // Tight 1x1 mineshaft fallback: carve 1 safe cardinal wall alcove beside feet and place there!
    for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
        let p = cur.offset(dx, 0, dz);
        let below = bb.world.name_at(p.offset(0, -1, 0));
        let above = bb.world.name_at(p.offset(0, 1, 0));
        if !is_air_like(below)
            && !is_liquid(below)
            && !is_liquid(above)
            && bb.world.is_safe_break(p)
            && crate::action::break_block_cached(ctl, bb, p, 5)
            && select_or_swap(ctl, bb, station).unwrap_or(false)
            && ctl.place(p, Some(station), false).is_ok()
        {
            bb.world.set_block(p, format!("minecraft:{station}"));
            return Ok(p);
        }
    }
    // Last-resort 1x1 vertical shaft (e.g. broken pickaxe): jump-pillar station under own feet!
    if is_air_like(bb.world.name_at(cur.offset(0, 2, 0)))
        && select_or_swap(ctl, bb, station).unwrap_or(false)
    {
        let _ = ctl.look(bb.snap.state.yaw, 90.0);
        let _ = ctl.run_raw(&["key", "space", "down"]);
        let _ = ctl.run_raw(&["wait", "4"]);
        let placed = ctl
            .place(cur, Some(station), false)
            .is_ok_and(|v| v.get("ok").and_then(|x| x.as_bool()) != Some(false));
        let _ = ctl.run_raw(&["key", "space", "up"]);
        if placed {
            bb.world.set_block(cur, format!("minecraft:{station}"));
            return Ok(cur);
        }
    }
    trace::action(bb, "place_fail", station);
    Err(CtlError(format!("No dry spot to place {station}")))
}

fn clear_crafting_grid(ctl: &dyn HorizonClient, is_3x3: bool) {
    let end = if is_3x3 { 108 } else { 103 };
    for slot in 100..=end {
        let _ = ctl.click_slot(slot, false, true);
    }
}

fn fill_grid(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
    grid: &[(i32, &[&str])],
    expected_out: &[&str],
    is_3x3: bool,
) -> CtlResult<()> {
    // Lag-aware screen verification: wait briefly for the crafting screen to open.
    for _ in 0..4 {
        let _ = bb.refresh(ctl);
        let scr = bb.snap.state.screen.as_str();
        let ok = if is_3x3 {
            scr.contains("crafting") || scr.contains("workbench")
        } else {
            !scr.is_empty() && scr != "dead"
        };
        if ok {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(80));
    }

    // Verified Horizon crafting result slot is `200` for BOTH 2x2 inventory and 3x3 table.
    for &(dst_slot, accepted) in grid {
        let Some(src) = find_slot_any(bb, accepted, 1) else {
            clear_crafting_grid(ctl, is_3x3);
            return Err(CtlError(format!(
                "Missing ingredient {:?}",
                accepted.first()
            )));
        };
        ctl.click_slot(src, false, false)?;
        ctl.click_slot(dst_slot, true, false)?;
        ctl.click_slot(src, false, false)?;
        let _ = bb.refresh(ctl);
    }

    // Lag-aware output slot (200) verification via `ui` (with `bb.snap.slots` fallback for MockClient).
    let mut matched = false;
    for _ in 0..5 {
        let _ = bb.refresh(ctl);
        let ui = ctl.ui_slots().unwrap_or_default();
        let out = ui
            .iter()
            .find(|s| s.slot == 200 && s.count > 0)
            .or_else(|| bb.snap.slots.iter().find(|s| s.slot == 200 && s.count > 0));
        if let Some(out) = out {
            if expected_out.contains(&out.item.as_str()) {
                matched = true;
                break;
            }
            // Wrong recipe in slot 200 (e.g. stone_hoe instead of stone_pickaxe on lag): abort & clear!
            let got = out.item.clone();
            clear_crafting_grid(ctl, is_3x3);
            return Err(CtlError(format!(
                "Crafting mismatch in slot 200: expected {:?}, got '{got}'",
                expected_out.first()
            )));
        }
        std::thread::sleep(std::time::Duration::from_millis(75));
    }
    if !matched {
        clear_crafting_grid(ctl, is_3x3);
        return Err(CtlError(format!(
            "Crafting output slot 200 stayed empty for {:?}",
            expected_out.first()
        )));
    }

    let before = bb.count_any(expected_out);
    ctl.click_slot(200, false, true)?;
    for _ in 0..4 {
        let _ = bb.refresh(ctl);
        if bb.count_any(expected_out) > before {
            return Ok(());
        }
        std::thread::sleep(std::time::Duration::from_millis(60));
    }
    Ok(())
}

/// Craft any 2x2 or 3x3 recipe (auto-converting logs -> planks -> sticks and reclaiming stations).
pub fn craft_recipe(ctl: &dyn HorizonClient, bb: &mut Blackboard, name: &str) -> CtlResult<()> {
    if matches!(name, "furnace" | "crafting_table")
        && reclaim_preplaced_station(ctl, bb, name, 22.0)?
    {
        return Ok(());
    }
    craft_recipe_direct(ctl, bb, name)
}

/// Craft `name` directly without skipping via pre-placed station reclaim (used to craft a 2nd furnace).
pub(crate) fn craft_recipe_direct(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
    name: &str,
) -> CtlResult<()> {
    bb.refresh(ctl)?;
    if crate::action::handle_nav_reflex(ctl, bb)? {
        return Err(CtlError("interrupted_by_reflex".into()));
    }
    if bb.free_slots() < 3 {
        let _ = crate::inventory::prune_clutter(ctl, bb, 10);
        let _ = bb.refresh(ctl);
    }
    let Some((is_3x3, grid)) = recipe_grid(name) else {
        return Err(CtlError(format!("Unknown recipe '{name}'")));
    };
    if is_3x3
        && bb.count("crafting_table") == 0
        && !reclaim_preplaced_station(ctl, bb, "crafting_table", 22.0)?
    {
        if bb.wood_plank_equivalents() < 4 && bb.snap.state.is_overworld() {
            if bb.snap.state.block_pos.y < 60 {
                let _ = crate::action::surface_to_sky(ctl, bb, 63, 60);
            }
            let _ = crate::action::mine_targets_until(ctl, bb, ALL_LOGS, ALL_LOGS, 2, 60);
            let _ = bb.refresh(ctl);
        }
        if bb.wood_plank_equivalents() < 4 {
            return Err(CtlError(format!(
                "Need >= 4 planks for crafting_table before {name}"
            )));
        }
        craft_recipe_direct(ctl, bb, "crafting_table")?;
    }
    // Auto-convert logs -> planks -> sticks (gathering 2 logs in Overworld if wood ran dry!).
    let need_planks = grid.iter().filter(|(_, a)| *a == ALL_PLANKS).count() as i32;
    let need_sticks = grid.iter().filter(|(_, a)| *a == ["stick"]).count() as i32;
    let total_planks_needed = need_planks + ((need_sticks - bb.count("stick")).max(0) + 3) / 4 * 2;
    if bb.wood_plank_equivalents() < total_planks_needed && bb.snap.state.is_overworld() {
        if bb.snap.state.block_pos.y < 60 {
            let _ = crate::action::surface_to_sky(ctl, bb, 63, 60);
        }
        let _ = crate::action::mine_targets_until(ctl, bb, ALL_LOGS, ALL_LOGS, 2, 60);
        let _ = bb.refresh(ctl);
    }
    for _ in 0..8 {
        if bb.count("stick") >= need_sticks || bb.wood_plank_equivalents() < 2 {
            break;
        }
        let before_sticks = bb.count("stick");
        if bb.count_any(ALL_PLANKS) < 2 && bb.count_any(ALL_LOGS) > 0 {
            let before_planks = bb.count_any(ALL_PLANKS);
            craft_2x2_raw(ctl, bb, "planks")?;
            if bb.count_any(ALL_PLANKS) <= before_planks {
                return Err(CtlError("No inventory room for crafted planks".into()));
            }
        }
        craft_2x2_raw(ctl, bb, "sticks")?;
        if bb.count("stick") <= before_sticks {
            return Err(CtlError("No inventory room for crafted sticks".into()));
        }
    }
    for _ in 0..8 {
        if bb.count_any(ALL_PLANKS) >= need_planks || bb.count_any(ALL_LOGS) == 0 {
            break;
        }
        let before_planks = bb.count_any(ALL_PLANKS);
        craft_2x2_raw(ctl, bb, "planks")?;
        if bb.count_any(ALL_PLANKS) <= before_planks {
            return Err(CtlError("No inventory room for crafted planks".into()));
        }
    }
    // Pre-check exact ingredient totals BEFORE opening any GUI so we never flash-spam partial grids!
    let mut needed: Vec<(&[&str], i32)> = Vec::new();
    for &(_, acc) in &grid {
        if let Some(entry) = needed.iter_mut().find(|(a, _)| *a == acc) {
            entry.1 += 1;
        } else {
            needed.push((acc, 1));
        }
    }
    for (acc, cnt) in needed {
        if bb.count_any(acc) < cnt {
            return Err(CtlError(format!(
                "Need {cnt}x {:?} for {name} (have {})",
                acc.first(),
                bb.count_any(acc)
            )));
        }
    }
    if !is_3x3 {
        return craft_2x2_raw(ctl, bb, name);
    }
    let (table, placed_new) = ensure_station(ctl, bb, "crafting_table")?;
    ctl.interact(table, None)?;
    let expected: [&str; 1] = [name];
    let res = fill_grid(ctl, bb, &grid, &expected, true);
    let _ = ctl.close_screen();
    let _ = bb.refresh(ctl);
    if (placed_new || bb.count("crafting_table") == 0)
        && bb
            .nearest_entity(&["zombie", "skeleton", "creeper", "spider"], 10.0)
            .is_none()
    {
        pickup_station(ctl, bb, table, "crafting_table");
    }
    if res.is_err() {
        trace::action(bb, "craft_fail", name);
    }
    res
}

fn craft_2x2_raw(ctl: &dyn HorizonClient, bb: &mut Blackboard, name: &str) -> CtlResult<()> {
    let Some((_, grid)) = recipe_grid(name) else {
        return Err(CtlError(format!("Unknown 2x2 recipe '{name}'")));
    };
    let expected: &[&str] = match name {
        "planks" => ALL_PLANKS,
        "sticks" => &["stick"],
        _ => std::slice::from_ref(&name),
    };
    ctl.open_inventory()?;
    let res = fill_grid(ctl, bb, &grid, expected, false);
    let _ = ctl.close_screen();
    let _ = bb.refresh(ctl);
    if res.is_err() {
        trace::action(bb, "craft_fail", name);
    }
    res
}

#[cfg(test)]
mod tests {
    use super::*;
    use mb_protocol::MockClient;
    use serde_json::json;

    #[test]
    fn fill_grid_aborts_when_output_slot_is_wrong_recipe() {
        let mock = MockClient::default();
        mock.set_response(
            "state",
            json!({"x": 0.0, "y": 64.0, "z": 0.0, "health": 20.0, "food": 20, "screen": "crafting_table"}),
        );
        // Simulate lag leaving 2 cobble in the grid -> slot 200 offers `stone_hoe` instead of `stone_pickaxe`.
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
}
