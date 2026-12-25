//! Crafting, pre-placed station scan & reclaim (22m), and non-blocking furnace start/collect.

use crate::action::navigate_step_blocking;
use crate::blackboard::Blackboard;
use crate::inventory::select_or_swap;
use mb_protocol::client::HorizonClient;
use mb_protocol::types::{BlockPos, CtlError, CtlResult};
use mb_world::blocks::{is_air_like, is_liquid, is_passable};
use mb_world::rules::{ALL_LOGS, ALL_PLANKS, FUELS, best_tool_for_block, recipe_grid};
use std::time::{Duration, Instant};

fn find_slot_any(bb: &Blackboard, accepted: &[&str], min_count: i32) -> Option<i32> {
    bb.snap
        .slots
        .iter()
        .find(|s| {
            (0..=35).contains(&s.slot)
                && accepted.contains(&s.item.as_str())
                && s.count >= min_count
        })
        .map(|s| s.slot)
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

/// Ensure a dry `crafting_table` or `furnace` is within reach; returns `(pos, placed_new)`.
pub fn ensure_station(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
    station: &str,
) -> CtlResult<(BlockPos, bool)> {
    let cur = bb.snap.state.block_pos;
    let max_dist: f64 = if bb.count(station) > 0 { 6.0 } else { 22.0 };
    let mut found = ctl
        .find_block(station, max_dist.ceil() as i32)
        .unwrap_or_default();
    found.retain(|p| p.dist(cur) <= max_dist && is_station_dry(bb, *p));
    found.sort_by_key(|p| (p.dist2(cur) * 10.0) as i64);
    if let Some(&pos) = found.first() {
        if navigate_step_blocking(ctl, bb, pos, 2, 14)? && bb.snap.state.block_pos.dist(pos) <= 4.5
        {
            return Ok((pos, false));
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
    if !select_or_swap(ctl, bb, station)? {
        return Err(CtlError(format!("No {station} in inventory to place")));
    }
    let _ = bb.world.sync_box(ctl, cur, 3, 2);
    for dy in [0_i32, 1, -1] {
        for dx in -2_i32..=2 {
            for dz in -2_i32..=2 {
                if (dx == 0 && dz == 0 && (dy == 0 || dy == 1)) || dx.abs() + dz.abs() > 3 {
                    continue;
                }
                let p = cur.offset(dx, dy, dz);
                let b = bb.world.name_at(p);
                let below = bb.world.name_at(p.offset(0, -1, 0));
                let above = bb.world.name_at(p.offset(0, 1, 0));
                if !(is_air_like(b) || is_passable(b))
                    || is_air_like(below)
                    || is_liquid(below)
                    || is_liquid(above)
                {
                    continue;
                }
                if !is_air_like(b) && is_passable(b) {
                    let _ = ctl.break_block(p, 2);
                }
                if ctl.place(p, Some(station), false).is_ok() {
                    bb.world.set_block(p, format!("minecraft:{station}"));
                    return Ok((p, true));
                }
            }
        }
    }
    Err(CtlError(format!(
        "Could not find dry spot to place {station}"
    )))
}

fn fill_grid(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
    grid: &[(i32, &[&str])],
) -> CtlResult<()> {
    // Verified Horizon crafting result slot is `200` for BOTH 2x2 inventory and 3x3 table.
    for &(dst_slot, accepted) in grid {
        let Some(src) = find_slot_any(bb, accepted, 1) else {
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
    ctl.click_slot(200, false, true)?;
    Ok(())
}

/// Craft any 2x2 or 3x3 recipe (auto-converting logs -> planks -> sticks and reclaiming stations).
pub fn craft_recipe(ctl: &dyn HorizonClient, bb: &mut Blackboard, name: &str) -> CtlResult<()> {
    if matches!(name, "furnace" | "crafting_table")
        && reclaim_preplaced_station(ctl, bb, name, 22.0)?
    {
        return Ok(());
    }
    let Some((is_3x3, grid)) = recipe_grid(name) else {
        return Err(CtlError(format!("Unknown recipe '{name}'")));
    };
    if is_3x3
        && bb.count("crafting_table") == 0
        && !reclaim_preplaced_station(ctl, bb, "crafting_table", 22.0)?
    {
        if bb.wood_plank_equivalents() < 4 {
            return Err(CtlError(format!(
                "Need >= 4 planks for crafting_table before {name}"
            )));
        }
        craft_recipe(ctl, bb, "crafting_table")?;
    }
    // Auto-convert logs -> planks -> sticks if required by this recipe.
    let need_planks = grid.iter().filter(|(_, a)| *a == ALL_PLANKS).count() as i32;
    while bb.count_any(ALL_PLANKS) < need_planks && bb.count_any(ALL_LOGS) > 0 {
        craft_2x2_raw(ctl, bb, "planks")?;
    }
    let need_sticks = grid.iter().filter(|(_, a)| *a == ["stick"]).count() as i32;
    while bb.count("stick") < need_sticks && bb.wood_plank_equivalents() >= 2 {
        if bb.count_any(ALL_PLANKS) < 2 && bb.count_any(ALL_LOGS) > 0 {
            craft_2x2_raw(ctl, bb, "planks")?;
        }
        craft_2x2_raw(ctl, bb, "sticks")?;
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
    let res = fill_grid(ctl, bb, &grid);
    let _ = ctl.close_screen();
    let _ = bb.refresh(ctl);
    if (placed_new || bb.count("crafting_table") == 0)
        && bb
            .nearest_entity(&["zombie", "skeleton", "creeper", "spider"], 10.0)
            .is_none()
    {
        pickup_station(ctl, bb, table, "crafting_table");
    }
    res
}

fn craft_2x2_raw(ctl: &dyn HorizonClient, bb: &mut Blackboard, name: &str) -> CtlResult<()> {
    let Some((_, grid)) = recipe_grid(name) else {
        return Err(CtlError(format!("Unknown 2x2 recipe '{name}'")));
    };
    ctl.open_inventory()?;
    let res = fill_grid(ctl, bb, &grid);
    let _ = ctl.close_screen();
    let _ = bb.refresh(ctl);
    res
}

/// Start smelting `input_item` in a dry furnace and record `(fpos, finish_instant)` on Blackboard
/// so the non-blocking 20 Hz engine runs wait-window tasks instead of blocking `sleep()`!
pub fn start_smelt(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
    input_item: &str,
) -> CtlResult<(BlockPos, Instant)> {
    if find_slot_any(bb, &[input_item], 1).is_none() {
        return Err(CtlError(format!("No {input_item} to smelt")));
    }
    if find_slot_any(bb, FUELS, 1).is_none() {
        return Err(CtlError("No fuel in inventory for furnace".into()));
    }
    let (fpos, _) = ensure_station(ctl, bb, "furnace")?;
    bb.refresh(ctl)?;
    let Some(in_slot) = find_slot_any(bb, &[input_item], 1) else {
        return Err(CtlError(format!("No {input_item} to smelt")));
    };
    let in_count = bb
        .snap
        .slots
        .iter()
        .find(|s| s.slot == in_slot)
        .map(|s| s.count.max(1) as u64)
        .unwrap_or(1);
    let Some(fuel_slot) = find_slot_any(bb, FUELS, 1) else {
        return Err(CtlError("No fuel in inventory for furnace".into()));
    };
    ctl.interact(fpos, None)?;
    ctl.click_slot(in_slot, false, false)?;
    ctl.click_slot(300, false, false)?;
    ctl.click_slot(fuel_slot, false, false)?;
    ctl.click_slot(301, false, false)?;
    let _ = ctl.close_screen();
    let finish = Instant::now() + Duration::from_secs((in_count * 10 + 3).min(180));
    bb.furnace_active_at = Some((fpos, finish));
    println!(
        "[Craft] Started smelting {in_count}x {input_item} at ({},{},{}) (~{}s)",
        fpos.x,
        fpos.y,
        fpos.z,
        in_count * 10 + 3
    );
    Ok((fpos, finish))
}

/// Collect finished output + leftover fuel/input from `fpos` and reclaim furnace if carrying 0.
pub fn finish_smelt(ctl: &dyn HorizonClient, bb: &mut Blackboard, fpos: BlockPos) -> CtlResult<()> {
    let _ = navigate_step_blocking(ctl, bb, fpos, 2, 16);
    if ctl.interact(fpos, None).is_ok() {
        let _ = ctl.click_slot(302, false, true);
        let _ = ctl.click_slot(301, false, true);
        let _ = ctl.click_slot(300, false, true);
        let _ = ctl.close_screen();
    }
    bb.furnace_active_at = None;
    let _ = bb.refresh(ctl);
    if bb.count("furnace") == 0
        && bb
            .nearest_entity(&["zombie", "skeleton", "creeper", "spider"], 10.0)
            .is_none()
    {
        pickup_station(ctl, bb, fpos, "furnace");
    }
    Ok(())
}
