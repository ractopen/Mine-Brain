//! Single- and dual-furnace parallel smelting with exact fuel-capacity scaling,
//! `300`/`301` slot load verification, free-slot reclaim checks, and `SmeltWait` side-tasks.

use crate::action::{NavCheck, handle_nav_reflex, navigate_step_blocking};
use crate::blackboard::Blackboard;
use crate::craft::{
    craft_recipe_direct, ensure_station, find_slot_any, pickup_station, place_station_spot,
};
use crate::inventory::prune_clutter;
use crate::trace;
use crate::verify::clear_cursor_if_needed;
use mb_protocol::client::HorizonClient;
use mb_protocol::parse::parse_menu_slots;
use mb_protocol::types::{BlockPos, CtlError, CtlResult, InventorySlot, strip_mc_prefix};
use mb_world::rules::{ALL_LOGS, ALL_PLANKS, FUELS, STONE_MATS, can_harvest};
use std::time::{Duration, Instant};

/// Number of items one unit of `item` smelts in a vanilla furnace.
pub fn fuel_capacity(item: &str) -> f64 {
    let clean = strip_mc_prefix(item);
    match clean {
        "lava_bucket" => 100.0,
        "coal_block" => 80.0,
        "blaze_rod" => 12.0,
        "coal" | "charcoal" => 8.0,
        "stick" => 0.5,
        _ if clean.ends_with("_planks") || clean.ends_with("_log") || clean.ends_with("_wood") => {
            1.5
        }
        _ => 1.0,
    }
}

fn read_furnace_slots(ctl: &dyn HorizonClient) -> Vec<InventorySlot> {
    let mut slots = ctl.ui_slots().unwrap_or_default();
    if slots.is_empty() {
        if let Ok(v) = ctl.run_raw(&["menu"]) {
            slots = parse_menu_slots(&v);
        }
    }
    slots
}

fn load_furnace(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
    fpos: BlockPos,
    in_slot: i32,
    fuel_slot: i32,
    split_half: bool,
) -> CtlResult<()> {
    ctl.interact(fpos, None)?;
    clear_cursor_if_needed(ctl, bb)?;
    ctl.click_slot(in_slot, split_half, false)?;
    ctl.click_slot(300, false, false)?;
    let _ = clear_cursor_if_needed(ctl, bb);
    ctl.click_slot(fuel_slot, split_half, false)?;
    ctl.click_slot(301, false, false)?;
    let _ = clear_cursor_if_needed(ctl, bb);

    let mut loaded_ok = false;
    for _ in 0..3 {
        let slots = read_furnace_slots(ctl);
        let has_in = slots.iter().any(|s| s.slot == 300 && s.count > 0);
        let has_fuel = slots.iter().any(|s| s.slot == 301 && s.count > 0);
        if has_in && has_fuel {
            loaded_ok = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(60));
    }
    if !loaded_ok {
        for s in [302, 301, 300] {
            let _ = ctl.click_slot(s, false, true);
        }
        let _ = ctl.close_screen();
        return Err(CtlError(
            "Furnace slots 300/301 failed non-empty verification".into(),
        ));
    }
    let _ = ctl.close_screen();
    Ok(())
}

fn find_deliverable_fuel(bb: &Blackboard) -> Option<(i32, String, i32)> {
    for &fuel in FUELS {
        if let Some(s) = bb.snap.slots.iter().find(|s| {
            (0..=35).contains(&s.slot)
                && s.item == fuel
                && (s.count as f64) * fuel_capacity(&s.item) + 1e-6 >= 1.0
        }) {
            return Some((s.slot, s.item.clone(), s.count.max(1)));
        }
    }
    None
}

/// Start smelting `input_item` in 1 or 2 dry furnaces; returns `(furnace_positions, finish_instant)`.
pub fn start_smelt(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
    input_item: &str,
) -> CtlResult<(Vec<BlockPos>, Instant)> {
    bb.refresh(ctl)?;
    match handle_nav_reflex(ctl, bb)? {
        NavCheck::Clear => {}
        NavCheck::YieldUser => return Ok((Vec::new(), Instant::now())),
        NavCheck::Handled | NavCheck::AbortFatal => {
            return Err(CtlError("interrupted_by_reflex".into()));
        }
    }
    if find_slot_any(bb, &[input_item], 1).is_none() {
        return Err(CtlError(format!("No {input_item} to smelt")));
    }
    if find_slot_any(bb, &["coal", "charcoal"], 1).is_none()
        && find_slot_any(bb, ALL_PLANKS, 1).is_none()
        && bb.count_any(ALL_LOGS) > 0
        && bb.free_slots() >= 1
    {
        if !craft_recipe_direct(ctl, bb, "planks")? {
            return Ok((Vec::new(), Instant::now()));
        }
        let _ = bb.refresh(ctl);
    }
    let Some(pre_fuel) = find_deliverable_fuel(bb) else {
        return Err(CtlError(
            "Insufficient fuel in inventory for 1 smelt item".into(),
        ));
    };
    let total_in = bb.count(input_item);
    let want_dual = total_in >= 6
        && (pre_fuel.2 / 2) as f64 * fuel_capacity(&pre_fuel.1) + 1e-6 >= 1.0
        && (bb.count("furnace") >= 2 || bb.count_any(STONE_MATS) >= 8);
    if want_dual && bb.count("furnace") < 2 && bb.count_any(STONE_MATS) >= 8 {
        if !craft_recipe_direct(ctl, bb, "furnace")? {
            return Ok((Vec::new(), Instant::now()));
        }
        let _ = bb.refresh(ctl);
    }

    let (fpos1, _) = ensure_station(ctl, bb, "furnace")?;
    let mut furnaces = vec![fpos1];
    if ctl.interact(fpos1, None).is_ok() {
        let _ = clear_cursor_if_needed(ctl, bb);
        for s in [302, 301, 300] {
            let _ = ctl.click_slot(s, false, true);
        }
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
        .map_or(1, |s| s.count.max(1) as u64);
    let Some((fuel_slot1, fuel_item, fuel_count)) = find_deliverable_fuel(bb) else {
        return Err(CtlError(
            "Insufficient fuel in inventory for 1 smelt item".into(),
        ));
    };
    let can_dual = in_count >= 6
        && ((fuel_count / 2) as f64) * fuel_capacity(&fuel_item) + 1e-6 >= 1.0
        && bb.count("furnace") >= 1;
    load_furnace(ctl, bb, fpos1, in_slot1, fuel_slot1, can_dual)?;

    if can_dual {
        bb.refresh(ctl)?;
        if let Ok(fpos2) = place_station_spot(ctl, bb, "furnace") {
            bb.refresh(ctl)?;
            let loaded = find_slot_any(bb, &[input_item], 1)
                .zip(find_slot_any(bb, FUELS, 1))
                .is_some_and(|(in2, fl2)| load_furnace(ctl, bb, fpos2, in2, fl2, false).is_ok());
            if loaded {
                furnaces.push(fpos2);
            } else {
                pickup_station(ctl, bb, fpos2, "furnace");
            }
        }
    }

    let per_in = if furnaces.len() >= 2 {
        in_count.div_ceil(2)
    } else {
        in_count
    };
    let per_fuel = if furnaces.len() >= 2 {
        (fuel_count / 2).max(1)
    } else {
        fuel_count
    };
    let max_smeltable = ((per_fuel as f64) * fuel_capacity(&fuel_item) + 1e-6).floor() as u64;
    let smeltable = per_in.min(max_smeltable.max(1));
    let secs = (smeltable * 10 + 4).min(180);
    let finish = Instant::now() + Duration::from_secs(secs);
    bb.furnace_active_at = Some((furnaces.clone(), finish));
    let msg = format!("{in_count}x {input_item} in {} furnace(s)", furnaces.len());
    trace::action(bb, "smelt_start", &format!("{msg} ({secs}s)"));
    println!("[Craft] Started smelting {msg} (~{secs}s)");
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
        let _ = bb.refresh(ctl);
        if bb.free_slots() < 1 {
            let _ = prune_clutter(ctl, bb, 2);
            let _ = bb.refresh(ctl);
        }
        let opened = ctl.interact(fpos, None).is_ok()
            || (ctl.goto(fpos, 1.8, false, 5).is_ok() && ctl.interact(fpos, None).is_ok());
        let mut output_clear = true;
        if opened {
            let _ = clear_cursor_if_needed(ctl, bb);
            if bb.free_slots() >= 1 {
                for s in [302, 301, 300] {
                    let _ = ctl.click_slot(s, false, true);
                }
            }
            let slots = read_furnace_slots(ctl);
            output_clear = !slots.iter().any(|s| s.slot == 302 && s.count > 0);
            let _ = ctl.close_screen();
        }
        let _ = bb.refresh(ctl);
        if output_clear
            && bb.count("furnace") < 2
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

/// Pick one high-value harvestable block within 14m of an active furnace.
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
    if bb.count_any(STONE_MATS) < 16 {
        pools.push(&["stone", "deepslate"]);
    }
    pools.into_iter().find_map(|names| {
        bb.world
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
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use mb_protocol::MockClient;
    use serde_json::json;

    #[test]
    fn fuel_capacity_and_300_301_verification_work_accurately() {
        assert_eq!(fuel_capacity("coal"), 8.0);
        assert_eq!(fuel_capacity("oak_planks"), 1.5);
        assert_eq!(fuel_capacity("oak_log"), 1.5);
        assert_eq!(fuel_capacity("stick"), 0.5);
        assert_eq!(fuel_capacity("coal_block"), 80.0);
        assert_eq!(fuel_capacity("lava_bucket"), 100.0);

        let mock = MockClient::default();
        mock.set_response(
            "ui",
            json!({"widgets": [
                {"id": "slot-300", "stack": {"item": "minecraft:raw_iron", "count": 4}},
                {"id": "slot-301", "stack": {"item": "minecraft:coal", "count": 2}}
            ]}),
        );
        let mut bb = Blackboard::new(true, 8.0);
        let fpos = BlockPos::new(1, 64, 0);
        assert!(load_furnace(&mock, &mut bb, fpos, 9, 10, false).is_ok());
        mock.set_response(
            "ui",
            json!({"widgets": [{"id": "slot-300", "stack": {"item": "minecraft:raw_iron", "count": 4}}]}),
        );
        assert!(load_furnace(&mock, &mut bb, fpos, 9, 10, false).is_err());
    }

    #[test]
    fn start_smelt_rejects_insufficient_single_stick_fuel() {
        let mock = MockClient::default();
        mock.set_response(
            "state",
            json!({"player": {"pos": [0.5, 64.0, 0.5], "health": 20.0, "food": 20}}),
        );
        mock.set_response(
            "inventory",
            json!({"slots": [
                {"slot": 9, "item": "minecraft:raw_iron", "count": 4},
                {"slot": 10, "item": "minecraft:stick", "count": 1}
            ]}),
        );
        let mut bb = Blackboard::new(true, 8.0);
        let err = start_smelt(&mock, &mut bb, "raw_iron").expect_err("1 stick = 0.5 < 1.0");
        assert!(err.0.contains("Insufficient fuel"));
        assert!(bb.furnace_active_at.is_none());
    }

    #[test]
    fn find_deliverable_fuel_prefers_coal_over_earlier_plank_slot() {
        let mut bb = Blackboard::new(true, 8.0);
        bb.snap.slots = vec![
            InventorySlot {
                slot: 2,
                item: "oak_planks".into(),
                count: 1,
                damage: 0,
            },
            InventorySlot {
                slot: 14,
                item: "coal".into(),
                count: 12,
                damage: 0,
            },
        ];
        let (slot, item, count) = find_deliverable_fuel(&bb).expect("coal");
        assert_eq!((slot, item.as_str(), count), (14, "coal", 12));
    }
}
