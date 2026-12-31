//! Recipe execution (`craft_recipe`, `fill_grid`) with cursor cleanup and output-count
//! verification on every craft.

use crate::action::{NavCheck, handle_nav_reflex};
use crate::blackboard::Blackboard;
use crate::craft::{ensure_station, find_slot_any, pickup_station, reclaim_preplaced_station};
use crate::trace;
use crate::verify::clear_cursor_if_needed;
use mb_protocol::client::HorizonClient;
use mb_protocol::parse::parse_menu_slots;
use mb_protocol::types::{CtlError, CtlResult};
use mb_world::rules::{ALL_LOGS, ALL_PLANKS, recipe_grid};

fn clear_crafting_grid(ctl: &dyn HorizonClient, is_3x3: bool) {
    let end = if is_3x3 { 108 } else { 103 };
    for slot in 100..=end {
        let _ = ctl.click_slot(slot, false, true);
    }
}

pub(crate) fn fill_grid(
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

    clear_cursor_if_needed(ctl, bb)?;

    // Verified Horizon crafting result slot is `200` for BOTH 2x2 inventory and 3x3 table.
    for &(dst_slot, accepted) in grid {
        let Some(src) = find_slot_any(bb, accepted, 1) else {
            clear_crafting_grid(ctl, is_3x3);
            let _ = clear_cursor_if_needed(ctl, bb);
            return Err(CtlError(format!(
                "Missing ingredient {:?}",
                accepted.first()
            )));
        };
        if let Err(e) = ctl
            .click_slot(src, false, false)
            .and_then(|_| ctl.click_slot(dst_slot, true, false))
            .and_then(|_| ctl.click_slot(src, false, false))
        {
            let _ = clear_cursor_if_needed(ctl, bb);
            clear_crafting_grid(ctl, is_3x3);
            return Err(e);
        }
        let _ = bb.refresh(ctl);
    }

    // Lag-aware output slot (200) verification via `ui` (or `menu` / `bb.snap.slots` fallback).
    let mut matched = false;
    for _ in 0..5 {
        let _ = bb.refresh(ctl);
        let mut ui = ctl.ui_slots().unwrap_or_default();
        if ui.is_empty() {
            if let Ok(v) = ctl.run_raw(&["menu"]) {
                ui = parse_menu_slots(&v);
            }
        }
        let out = ui
            .iter()
            .find(|s| s.slot == 200 && s.count > 0)
            .or_else(|| bb.snap.slots.iter().find(|s| s.slot == 200 && s.count > 0));
        if let Some(out) = out {
            if expected_out.contains(&out.item.as_str()) {
                matched = true;
                break;
            }
            let got = out.item.clone();
            clear_crafting_grid(ctl, is_3x3);
            let _ = clear_cursor_if_needed(ctl, bb);
            return Err(CtlError(format!(
                "Crafting mismatch in slot 200: expected {:?}, got '{got}'",
                expected_out.first()
            )));
        }
        std::thread::sleep(std::time::Duration::from_millis(75));
    }
    if !matched {
        clear_crafting_grid(ctl, is_3x3);
        let _ = clear_cursor_if_needed(ctl, bb);
        return Err(CtlError(format!(
            "Crafting output slot 200 stayed empty for {:?}",
            expected_out.first()
        )));
    }

    let before = bb.count_any(expected_out);
    let ev_start = bb.events.item_deltas.len();
    ctl.click_slot(200, false, true)?;
    for _ in 0..4 {
        let _ = bb.refresh(ctl);
        if bb.count_any(expected_out) > before
            || bb.events.item_delta_since(expected_out, ev_start) > 0
        {
            return Ok(());
        }
        std::thread::sleep(std::time::Duration::from_millis(60));
    }

    clear_crafting_grid(ctl, is_3x3);
    let _ = clear_cursor_if_needed(ctl, bb);
    Err(CtlError(format!(
        "Crafting output did not increase inventory for {:?}",
        expected_out.first()
    )))
}

/// Craft any 2x2 or 3x3 recipe (auto-converting logs -> planks -> sticks and reclaiming stations).
pub fn craft_recipe(ctl: &dyn HorizonClient, bb: &mut Blackboard, name: &str) -> CtlResult<()> {
    if matches!(name, "furnace" | "crafting_table")
        && reclaim_preplaced_station(ctl, bb, name, 22.0)?
    {
        return Ok(());
    }
    craft_recipe_direct(ctl, bb, name).map(|_| ())
}

/// Craft `name` directly; returns `Ok(false)` on clean user-takeover yield.
pub(crate) fn craft_recipe_direct(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
    name: &str,
) -> CtlResult<bool> {
    bb.refresh(ctl)?;
    match handle_nav_reflex(ctl, bb)? {
        NavCheck::Clear => {}
        NavCheck::YieldUser => return Ok(false),
        NavCheck::Handled | NavCheck::AbortFatal => {
            return Err(CtlError("interrupted_by_reflex".into()));
        }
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
        if !craft_recipe_direct(ctl, bb, "crafting_table")? {
            return Ok(false);
        }
    }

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
        return craft_2x2_raw(ctl, bb, name).map(|()| true);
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
    res.map(|()| true)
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
