//! Single- and dual-furnace parallel smelting + productive `SmeltWait` side-task selector.
//!
//! When smelting >= 6 items with abundant cobblestone (`>= 8`) or 2 furnaces and `>= 2` fuel,
//! places 2 furnaces side-by-side and splits input + fuel via right-click half-stack pickup
//! to cut smelting time in half (~2x faster food & iron throughput).

use crate::action::navigate_step_blocking;
use crate::blackboard::Blackboard;
use crate::craft::{
    craft_recipe_direct, ensure_station, find_slot_any, pickup_station, place_station_spot,
};
use crate::trace;
use mb_protocol::client::HorizonClient;
use mb_protocol::types::{BlockPos, CtlError, CtlResult};
use mb_world::rules::{ALL_LOGS, ALL_PLANKS, FUELS, STONE_MATS, can_harvest};
use std::time::{Duration, Instant};

fn load_furnace(
    ctl: &dyn HorizonClient,
    fpos: BlockPos,
    in_slot: i32,
    fuel_slot: i32,
    split_half: bool,
) -> CtlResult<()> {
    ctl.interact(fpos, None)?;
    ctl.click_slot(in_slot, split_half, false)?;
    ctl.click_slot(300, false, false)?;
    ctl.click_slot(fuel_slot, split_half, false)?;
    ctl.click_slot(301, false, false)?;
    let _ = ctl.close_screen();
    Ok(())
}

/// Start smelting `input_item` in 1 or 2 dry furnaces; returns `(furnace_positions, finish_instant)`.
pub fn start_smelt(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
    input_item: &str,
) -> CtlResult<(Vec<BlockPos>, Instant)> {
    bb.refresh(ctl)?;
    if crate::action::handle_nav_reflex(ctl, bb)? {
        return Err(CtlError("interrupted_by_reflex".into()));
    }
    if find_slot_any(bb, &[input_item], 1).is_none() {
        return Err(CtlError(format!("No {input_item} to smelt")));
    }
    // Convert 1 log -> 4 planks (4x fuel efficiency) if we have logs but no coal/planks yet.
    if find_slot_any(bb, &["coal", "charcoal"], 1).is_none()
        && find_slot_any(bb, ALL_PLANKS, 1).is_none()
        && bb.count_any(ALL_LOGS) > 0
        && bb.free_slots() >= 1
    {
        let _ = craft_recipe_direct(ctl, bb, "planks");
        let _ = bb.refresh(ctl);
    }
    if find_slot_any(bb, FUELS, 1).is_none() {
        return Err(CtlError("No fuel in inventory for furnace".into()));
    }
    let total_in = bb.count(input_item);
    let total_fuel = bb.count_any(FUELS);
    let want_dual = total_in >= 6
        && total_fuel >= 2
        && (bb.count("furnace") >= 2 || bb.count_any(STONE_MATS) >= 8);
    if want_dual && bb.count("furnace") < 2 && bb.count_any(STONE_MATS) >= 8 {
        let _ = craft_recipe_direct(ctl, bb, "furnace");
        let _ = bb.refresh(ctl);
    }

    let (fpos1, _) = ensure_station(ctl, bb, "furnace")?;
    let mut furnaces = vec![fpos1];
    // Drain any leftover items already sitting inside an existing furnace before loading.
    if ctl.interact(fpos1, None).is_ok() {
        let _ = ctl.click_slot(302, false, true);
        let _ = ctl.click_slot(301, false, true);
        let _ = ctl.click_slot(300, false, true);
        let _ = ctl.close_screen();
    }
    bb.refresh(ctl)?;
    let Some(in_slot1) = find_slot_any(bb, &[input_item], 1) else {
        return Err(CtlError(format!("No {input_item} to smelt")));
    };
    let in_count = bb
        .snap
        .slots
        .iter()
        .find(|s| s.slot == in_slot1)
        .map(|s| s.count.max(1) as u64)
        .unwrap_or(1);
    let Some(fuel_slot1) = find_slot_any(bb, FUELS, 1) else {
        return Err(CtlError("No fuel in inventory for furnace".into()));
    };
    let fuel_count = bb
        .snap
        .slots
        .iter()
        .find(|s| s.slot == fuel_slot1)
        .map(|s| s.count)
        .unwrap_or(1);
    let can_dual = in_count >= 6 && fuel_count >= 2 && bb.count("furnace") >= 1;
    load_furnace(ctl, fpos1, in_slot1, fuel_slot1, can_dual)?;

    if can_dual {
        bb.refresh(ctl)?;
        if let Ok(fpos2) = place_station_spot(ctl, bb, "furnace") {
            bb.refresh(ctl)?;
            let loaded = match (
                find_slot_any(bb, &[input_item], 1),
                find_slot_any(bb, FUELS, 1),
            ) {
                (Some(in2), Some(fl2)) => load_furnace(ctl, fpos2, in2, fl2, false).is_ok(),
                _ => false,
            };
            if loaded {
                furnaces.push(fpos2);
            } else {
                pickup_station(ctl, bb, fpos2, "furnace");
            }
        }
    }

    let per_furnace = if furnaces.len() >= 2 {
        in_count.div_ceil(2)
    } else {
        in_count
    };
    let secs = (per_furnace * 10 + 4).min(180);
    let finish = Instant::now() + Duration::from_secs(secs);
    bb.furnace_active_at = Some((furnaces.clone(), finish));
    trace::action(
        bb,
        "smelt_start",
        &format!(
            "{}x {input_item} in {} furnace(s)",
            in_count,
            furnaces.len()
        ),
    );
    println!(
        "[Craft] Started smelting {in_count}x {input_item} in {} furnace(s) (~{secs}s)",
        furnaces.len()
    );
    Ok((furnaces, finish))
}

/// Collect finished output + leftover fuel/input from all active furnaces and reclaim them safely.
pub fn finish_smelt(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
    furnaces: &[BlockPos],
) -> CtlResult<()> {
    for &fpos in furnaces {
        let _ = navigate_step_blocking(ctl, bb, fpos, 2, 30);
        let opened = ctl.interact(fpos, None).is_ok()
            || (ctl.goto(fpos, 1.8, false, 5).is_ok() && ctl.interact(fpos, None).is_ok());
        if opened {
            let _ = ctl.click_slot(302, false, true);
            let _ = ctl.click_slot(301, false, true);
            let _ = ctl.click_slot(300, false, true);
            let _ = ctl.close_screen();
        }
        let _ = bb.refresh(ctl);
        if bb.count("furnace") < 2
            && bb
                .nearest_entity(&["zombie", "skeleton", "creeper", "spider"], 10.0)
                .is_none()
        {
            pickup_station(ctl, bb, fpos, "furnace");
        }
    }
    bb.furnace_active_at = None;
    Ok(())
}

/// Pick one high-value harvestable block within 14m of an active furnace (ores, wood, coal, flint, stone)
/// so `SmeltWait` never stands idle while nearby resources sit unmined.
pub fn pick_smelt_side_task(bb: &Blackboard, fpos: BlockPos) -> Option<BlockPos> {
    let cur = bb.snap.state.block_pos;
    let mut pools: Vec<&[&str]> = vec![&[
        "diamond_ore",
        "deepslate_diamond_ore",
        "iron_ore",
        "deepslate_iron_ore",
        "gold_ore",
        "deepslate_gold_ore",
    ]];
    if bb.count_any(&["coal", "charcoal"]) < 24 {
        pools.push(&["coal_ore", "deepslate_coal_ore"]);
    }
    if bb.count_any(ALL_LOGS) < 16 {
        pools.push(ALL_LOGS);
    }
    if bb.count("flint") == 0 && bb.count("flint_and_steel") == 0 {
        pools.push(&["gravel"]);
    }
    if bb.count_any(STONE_MATS) < 64 {
        pools.push(&["stone", "deepslate"]);
    }
    for names in pools {
        if let Some(pos) = bb
            .world
            .find_named(names, cur, 14.0)
            .into_iter()
            .find(|&p| {
                p.dist(fpos) <= 14.0
                    && p.y >= fpos.y - 1
                    && p != cur.offset(0, -1, 0)
                    && (p.y - fpos.y).abs() <= 4
                    && !bb.bad_targets.contains(&p)
                    && bb.world.has_exposed_face(p)
                    && bb.world.is_safe_break(p)
                    && can_harvest(bb.world.name_at(p), &bb.snap.slots)
            })
        {
            return Some(pos);
        }
    }
    None
}
