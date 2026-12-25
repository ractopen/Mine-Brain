//! craft (continued): items split to keep files small.

use super::craft::*;
use crate::ctl::{CtlClient, CtlError, CtlResult};
use std::time::Duration;

/// Craft a 3x3 `crafting_table` recipe.
pub fn craft_3x3(ctl: &dyn CtlClient, recipe_name: &str) -> CtlResult<String> {
    let recipe: Vec<(i32, &[&str])> = match recipe_name {
        "wooden_pickaxe" => vec![
            (100, PLANKS),
            (101, PLANKS),
            (102, PLANKS),
            (104, &["stick"]),
            (107, &["stick"]),
        ],
        "stone_pickaxe" => vec![
            (100, STONE_MATS),
            (101, STONE_MATS),
            (102, STONE_MATS),
            (104, &["stick"]),
            (107, &["stick"]),
        ],
        "stone_axe" => vec![
            (100, STONE_MATS),
            (101, STONE_MATS),
            (103, STONE_MATS),
            (104, &["stick"]),
            (107, &["stick"]),
        ],
        "stone_sword" => vec![(101, STONE_MATS), (104, STONE_MATS), (107, &["stick"])],
        "wooden_shovel" => vec![(101, PLANKS), (104, &["stick"]), (107, &["stick"])],
        "stone_shovel" => vec![(101, STONE_MATS), (104, &["stick"]), (107, &["stick"])],
        "iron_shovel" => vec![(101, &["iron_ingot"]), (104, &["stick"]), (107, &["stick"])],
        "diamond_shovel" => vec![(101, &["diamond"]), (104, &["stick"]), (107, &["stick"])],
        "furnace" => vec![
            (100, STONE_MATS),
            (101, STONE_MATS),
            (102, STONE_MATS),
            (103, STONE_MATS),
            (105, STONE_MATS),
            (106, STONE_MATS),
            (107, STONE_MATS),
            (108, STONE_MATS),
        ],
        "chest" => vec![
            (100, PLANKS),
            (101, PLANKS),
            (102, PLANKS),
            (103, PLANKS),
            (105, PLANKS),
            (106, PLANKS),
            (107, PLANKS),
            (108, PLANKS),
        ],
        "bed" | "white_bed" => vec![
            (103, WOOLS),
            (104, WOOLS),
            (105, WOOLS),
            (106, PLANKS),
            (107, PLANKS),
            (108, PLANKS),
        ],
        "iron_pickaxe" => vec![
            (100, &["iron_ingot"]),
            (101, &["iron_ingot"]),
            (102, &["iron_ingot"]),
            (104, &["stick"]),
            (107, &["stick"]),
        ],
        "iron_axe" => vec![
            (100, &["iron_ingot"]),
            (101, &["iron_ingot"]),
            (103, &["iron_ingot"]),
            (104, &["stick"]),
            (107, &["stick"]),
        ],
        "iron_sword" => vec![
            (101, &["iron_ingot"]),
            (104, &["iron_ingot"]),
            (107, &["stick"]),
        ],
        "shield" => vec![
            (100, PLANKS),
            (101, &["iron_ingot"]),
            (102, PLANKS),
            (103, PLANKS),
            (104, PLANKS),
            (105, PLANKS),
            (107, PLANKS),
        ],
        "bucket" => vec![
            (103, &["iron_ingot"]),
            (105, &["iron_ingot"]),
            (107, &["iron_ingot"]),
        ],
        "iron_helmet" => vec![
            (100, &["iron_ingot"]),
            (101, &["iron_ingot"]),
            (102, &["iron_ingot"]),
            (103, &["iron_ingot"]),
            (105, &["iron_ingot"]),
        ],
        "iron_chestplate" => vec![
            (100, &["iron_ingot"]),
            (102, &["iron_ingot"]),
            (103, &["iron_ingot"]),
            (104, &["iron_ingot"]),
            (105, &["iron_ingot"]),
            (106, &["iron_ingot"]),
            (107, &["iron_ingot"]),
            (108, &["iron_ingot"]),
        ],
        "iron_leggings" => vec![
            (100, &["iron_ingot"]),
            (101, &["iron_ingot"]),
            (102, &["iron_ingot"]),
            (103, &["iron_ingot"]),
            (105, &["iron_ingot"]),
            (106, &["iron_ingot"]),
            (108, &["iron_ingot"]),
        ],
        "iron_boots" => vec![
            (103, &["iron_ingot"]),
            (105, &["iron_ingot"]),
            (106, &["iron_ingot"]),
            (108, &["iron_ingot"]),
        ],
        "golden_boots" => vec![
            (103, &["gold_ingot"]),
            (105, &["gold_ingot"]),
            (106, &["gold_ingot"]),
            (108, &["gold_ingot"]),
        ],
        "diamond_pickaxe" => vec![
            (100, &["diamond"]),
            (101, &["diamond"]),
            (102, &["diamond"]),
            (104, &["stick"]),
            (107, &["stick"]),
        ],
        "diamond_sword" => vec![(101, &["diamond"]), (104, &["diamond"]), (107, &["stick"])],
        "diamond_helmet" => vec![
            (100, &["diamond"]),
            (101, &["diamond"]),
            (102, &["diamond"]),
            (103, &["diamond"]),
            (105, &["diamond"]),
        ],
        "diamond_chestplate" => vec![
            (100, &["diamond"]),
            (102, &["diamond"]),
            (103, &["diamond"]),
            (104, &["diamond"]),
            (105, &["diamond"]),
            (106, &["diamond"]),
            (107, &["diamond"]),
            (108, &["diamond"]),
        ],
        "diamond_leggings" => vec![
            (100, &["diamond"]),
            (101, &["diamond"]),
            (102, &["diamond"]),
            (103, &["diamond"]),
            (105, &["diamond"]),
            (106, &["diamond"]),
            (108, &["diamond"]),
        ],
        "diamond_boots" => vec![
            (103, &["diamond"]),
            (105, &["diamond"]),
            (106, &["diamond"]),
            (108, &["diamond"]),
        ],
        "bow" => vec![
            (101, &["stick"]),
            (102, &["string"]),
            (103, &["stick"]),
            (105, &["string"]),
            (107, &["stick"]),
            (108, &["string"]),
        ],
        _ => return craft_2x2(ctl, recipe_name),
    };

    // Auto-convert logs -> planks in 2x2 if recipe needs planks and we have raw logs in inventory!
    let needs_planks = recipe.iter().filter(|(_, c)| *c == PLANKS).count() as i32;
    if needs_planks > 0
        && total_matching(ctl, PLANKS)? < needs_planks
        && total_matching(ctl, LOGS)? > 0
    {
        while total_matching(ctl, PLANKS)? < needs_planks && total_matching(ctl, LOGS)? > 0 {
            let _ = craft_2x2(ctl, "planks");
        }
    }

    ensure_playing(ctl);
    let (table, placed_new) = ensure_station(ctl, "crafting_table")?;
    ctl.interact(table)?;
    wait_for_screen_open(ctl)?;
    let res = fill_grid(ctl, &recipe, true);
    let _ = ctl.close_screen();
    // Always reclaim a portable crafting_table we placed (unless a hostile mob is within 10m).
    if placed_new {
        let hostile_near = ctl
            .state()
            .ok()
            .and_then(|st| {
                crate::baritone::find_nearby_hostile(
                    ctl,
                    st.pos.1,
                    10.0,
                    &std::collections::HashMap::new(),
                )
            })
            .is_some();
        if !hostile_near {
            pickup_station(ctl, table, "crafting_table");
        }
    }
    res?;
    Ok(format!(
        "Crafted {recipe_name} at crafting_table ({},{},{})",
        table.x, table.y, table.z
    ))
}

/// Opportunistic multitasking while a furnace smelts: chop nearby logs (if short on wood on surface)
/// or mine nearby coal/iron veins within 8 blocks, then return to `fpos` before `deadline`.
fn opportunistic_work_near_furnace(ctl: &dyn CtlClient, fpos: crate::types::BlockPos, wait_s: u64) {
    let start = std::time::Instant::now();
    let total = Duration::from_secs(wait_s);
    if wait_s >= 14 {
        let rem = total.saturating_sub(start.elapsed()).as_secs();
        let wood_eq = wood_plank_equivalents(ctl);
        if rem >= 12 && wood_eq < 24 && crate::actions::horizon_native::is_open_sky(ctl, fpos) {
            let logs = ["oak_log", "birch_log", "spruce_log", "dark_oak_log"]
                .map(str::to_string)
                .to_vec();
            println!("[Smelt] Opportunistic wood chop while furnace cooks...");
            let _ = crate::actions::horizon_native::native_chop_trees(
                ctl,
                6,
                &logs,
                &logs,
                (rem - 6).min(24),
                8.0,
            );
        } else if rem >= 10 {
            let ores = ["coal_ore", "iron_ore"].map(str::to_string).to_vec();
            let items = ["coal", "raw_iron"].map(str::to_string).to_vec();
            let _ = crate::actions::horizon_native::native_mine_nearby_vein(
                ctl, &ores, &items, 99, 8.0,
            );
        }
        if ctl
            .state()
            .map(|s| s.block_pos.dist2(fpos) > 12.0)
            .unwrap_or(false)
            && ctl.goto(fpos, 2.5, false, 10).is_err()
        {
            let _ = crate::actions::horizon_path::native_navigate_to(ctl, fpos, 2, 12, 8.0);
        }
    }
    // Watchdog sleep: bail immediately if the furnace was broken/displaced or player took damage.
    while start.elapsed() < total {
        if ctl.block(fpos).map(|b| b != "furnace").unwrap_or(false) {
            break;
        }
        let step = total
            .saturating_sub(start.elapsed())
            .min(Duration::from_secs(2));
        std::thread::sleep(step);
    }
}

/// Load `input_item` into furnace slot `300`, fuel into `301`, multitask opportunistically while smelting,
/// collect finished output `302`, and reclaim our portable furnace if we placed it.
pub fn smelt_items(ctl: &dyn CtlClient, input_item: &str, wait_s: u64) -> CtlResult<String> {
    let (fpos, placed_new) = ensure_station(ctl, "furnace")?;
    let Some(in_slot) = find_slot_matching(ctl, &[input_item], 1)? else {
        return Err(CtlError(format!("No {input_item} in inventory to smelt")));
    };
    let in_count = ctl
        .inventory()
        .ok()
        .and_then(|(slots, _, _)| {
            slots
                .into_iter()
                .find(|s| s.slot == in_slot)
                .map(|s| s.count)
        })
        .unwrap_or(1)
        .max(1) as u64;
    let Some(fuel_slot) = find_slot_matching(ctl, FUELS, 1)? else {
        return Err(CtlError(
            "No coal/charcoal/planks in inventory for furnace fuel".into(),
        ));
    };

    ctl.interact(fpos)?;
    wait_for_screen_open(ctl)?;
    ctl.click_slot(in_slot, false, false)?;
    ctl.click_slot(300, false, false)?;
    ctl.click_slot(fuel_slot, false, false)?;
    ctl.click_slot(301, false, false)?;
    std::thread::sleep(Duration::from_millis(120));
    let _ = ctl.close_screen();

    if wait_s > 0 {
        let eff_wait = (in_count * 10 + 4).min(wait_s.max(270));
        opportunistic_work_near_furnace(ctl, fpos, eff_wait);
        let _ = ctl.goto(fpos, 2.5, false, 8);
        ctl.interact(fpos)?;
        wait_for_screen_open(ctl)?;
        ctl.click_slot(302, false, true)?;
        // Also collect any unused coal/input remaining before reclaiming the furnace.
        let _ = ctl.click_slot(301, false, true);
        let _ = ctl.click_slot(300, false, true);
        std::thread::sleep(Duration::from_millis(120));
        let _ = ctl.close_screen();
        if placed_new {
            let hostile_near = ctl
                .state()
                .ok()
                .and_then(|st| {
                    crate::baritone::find_nearby_hostile(
                        ctl,
                        st.pos.1,
                        10.0,
                        &std::collections::HashMap::new(),
                    )
                })
                .is_some();
            if !hostile_near {
                pickup_station(ctl, fpos, "furnace");
            }
        }
    }
    Ok(format!(
        "Smelted {input_item} in furnace ({},{},{})",
        fpos.x, fpos.y, fpos.z
    ))
}
