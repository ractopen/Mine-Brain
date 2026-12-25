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
    if let Some(tool) = best_tool_for_block(station, &bb.snap.slots) {
        let _ = select_or_swap(ctl, bb, &tool);
    }
    if ctl.break_block(pos, 6).is_ok() {
        bb.world.clear_block(pos);
        let (dry, _) = bb.world.safe_step_info(pos);
        if dry {
            let _ = ctl.goto(pos, 0.45, false, 4);
        }
    }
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
    if bb.count(station) < 1 {
        if station == "crafting_table" {
            let _ = craft_recipe(ctl, bb, "crafting_table");
        } else if station == "furnace" {
            let _ = craft_recipe(ctl, bb, "furnace");
        }
        let _ = bb.refresh(ctl);
    }
    if !select_or_swap(ctl, bb, station)? {
        return Err(CtlError(format!("No {station} in inventory to place")));
    }
    for dy in [0_i32, 1, -1] {
        for dx in -2_i32..=2 {
            for dz in -2_i32..=2 {
                if (dx == 0 && dz == 0 && (dy == 0 || dy == 1)) || dx.abs() + dz.abs() > 3 {
                    continue;
                }
                let p = cur.offset(dx, dy, dz);
                let b = bb.world.name_at(p);
                let above = bb.world.name_at(p.offset(0, 1, 0));
                if (is_air_like(b) || is_passable(b))
                    && !is_liquid(above)
                    && ctl.place(p, Some(station), false).is_ok()
                {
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
    is_3x3: bool,
) -> CtlResult<()> {
    let result_slot = if is_3x3 { 150 } else { 250 };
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
    ctl.click_slot(result_slot, false, true)?;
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
    if !is_3x3 {
        return craft_2x2_raw(ctl, bb, name);
    }
    let (table, placed_new) = ensure_station(ctl, bb, "crafting_table")?;
    ctl.interact(table, None)?;
    let res = fill_grid(ctl, bb, &grid, true);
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
    let res = fill_grid(ctl, bb, &grid, false);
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
    let (fpos, _) = ensure_station(ctl, bb, "furnace")?;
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
