//! Verified Horizon crafting (2x2 inventory `100..103` + 3x3 table `100..108` -> `200`) and furnace smelting (`300`/`301`/`302`).

use crate::ctl::{CtlClient, CtlError, CtlResult};
use crate::types::BlockPos;
use std::time::Duration;

pub(super) const PLANKS: &[&str] = &[
    "oak_planks",
    "birch_planks",
    "spruce_planks",
    "jungle_planks",
    "acacia_planks",
    "dark_oak_planks",
    "cherry_planks",
    "mangrove_planks",
    "pale_oak_planks",
    "poplar_planks",
];

pub(super) const LOGS: &[&str] = &[
    "oak_log",
    "birch_log",
    "spruce_log",
    "jungle_log",
    "acacia_log",
    "dark_oak_log",
    "cherry_log",
    "mangrove_log",
    "pale_oak_log",
    "poplar_log",
];

pub(super) const STONE_MATS: &[&str] = &["cobblestone", "cobbled_deepslate", "blackstone"];

pub(super) const WOOLS: &[&str] = &[
    "white_wool",
    "light_gray_wool",
    "gray_wool",
    "black_wool",
    "brown_wool",
    "pink_wool",
];

pub(super) const FUELS: &[&str] = &[
    "coal",
    "charcoal",
    "oak_planks",
    "birch_planks",
    "spruce_planks",
    "stick",
];

pub(super) fn wait_for_screen_open(ctl: &dyn CtlClient) -> CtlResult<()> {
    for _ in 0..20 {
        let sc = ctl.screen().unwrap_or_else(|_| "playing".into());
        if sc != "playing" {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(75));
    }
    Err(CtlError(
        "Timed out waiting for container/crafting screen to open".into(),
    ))
}

pub(super) fn find_slot_matching(
    ctl: &dyn CtlClient,
    candidates: &[&str],
    min_count: i32,
) -> CtlResult<Option<i32>> {
    let (slots, _, _) = ctl.inventory()?;
    for cand in candidates {
        if let Some(hit) = slots
            .iter()
            .find(|s| (0..=35).contains(&s.slot) && s.item == *cand && s.count >= min_count)
        {
            return Ok(Some(hit.slot));
        }
    }
    Ok(None)
}

/// Count total items across inventory (`0..35`) matching any candidate name.
pub(super) fn total_matching(ctl: &dyn CtlClient, candidates: &[&str]) -> CtlResult<i32> {
    let (slots, _, _) = ctl.inventory()?;
    Ok(slots
        .iter()
        .filter(|s| (0..=35).contains(&s.slot) && candidates.iter().any(|c| *c == s.item))
        .map(|s| s.count)
        .sum())
}

/// Place one item from inventory into each specified grid slot using `click_slot` right-click placement.
/// Supports mixed stacks (e.g. `4 birch_planks + 2 oak_planks` for a 6-plank `shield`).
pub(super) fn fill_grid(
    ctl: &dyn CtlClient,
    recipe: &[(i32, &[&str])],
    shift_take: bool,
) -> CtlResult<()> {
    // Group grid slots by ingredient slice pointer/first item so we only pick up each stack once when possible.
    let mut groups: Vec<(&[&str], Vec<i32>)> = Vec::new();
    for &(gslot, cands) in recipe {
        if let Some(existing) = groups.iter_mut().find(|(c, _)| *c == cands) {
            existing.1.push(gslot);
        } else {
            groups.push((cands, vec![gslot]));
        }
    }

    // Pre-check total count across all matching slots before touching the grid.
    for (cands, gslots) in &groups {
        if total_matching(ctl, cands)? < gslots.len() as i32 {
            let _ = ctl.close_screen();
            return Err(CtlError(format!(
                "Need >= {} of {:?} to craft",
                gslots.len(),
                cands
            )));
        }
    }

    for (cands, gslots) in groups {
        if let Some(src) = find_slot_matching(ctl, cands, gslots.len() as i32)? {
            ctl.click_slot(src, false, false)?;
            for g in gslots {
                ctl.click_slot(g, true, false)?;
            }
            ctl.click_slot(src, false, false)?;
        } else {
            // Pull across multiple matching stacks (e.g. mixed plank types).
            for g in gslots {
                let Some(src) = find_slot_matching(ctl, cands, 1)? else {
                    let _ = ctl.close_screen();
                    return Err(CtlError(format!("Missing ingredient from {:?}", cands)));
                };
                ctl.click_slot(src, false, false)?;
                ctl.click_slot(g, true, false)?;
                ctl.click_slot(src, false, false)?;
            }
        }
    }

    std::thread::sleep(Duration::from_millis(120));
    ctl.click_slot(200, false, shift_take)?;
    std::thread::sleep(Duration::from_millis(120));
    Ok(())
}

pub(super) fn ensure_playing(ctl: &dyn CtlClient) {
    if let Ok(sc) = ctl.screen()
        && sc != "playing"
        && !sc.contains("dead")
        && !sc.contains("death")
    {
        let _ = ctl.close_screen();
        std::thread::sleep(Duration::from_millis(120));
    }
    // Never open a crafting GUI with a zombie/creeper chewing on our face — flee to safety first!
    let _ = crate::actions::horizon_native::check_native_safety(ctl, 4.0);
}

/// Craft a 2x2 inventory recipe (`planks`, `sticks`, `crafting_table`, `torch`, `flint_and_steel`, `blaze_powder`, `ender_eye`).
pub fn craft_2x2(ctl: &dyn CtlClient, recipe_name: &str) -> CtlResult<String> {
    let recipe: Vec<(i32, &[&str])> = match recipe_name {
        "planks" => vec![(100, LOGS)],
        "sticks" | "stick" => vec![(100, PLANKS), (102, PLANKS)],
        "crafting_table" => vec![(100, PLANKS), (101, PLANKS), (102, PLANKS), (103, PLANKS)],
        "torch" => vec![(100, &["coal", "charcoal"]), (102, &["stick"])],
        "flint_and_steel" => vec![(100, &["iron_ingot"]), (103, &["flint"])],
        "blaze_powder" => vec![(100, &["blaze_rod"])],
        "ender_eye" | "eye_of_ender" => vec![(100, &["ender_pearl"]), (101, &["blaze_powder"])],
        _ => return Err(CtlError(format!("Unknown 2x2 recipe '{recipe_name}'"))),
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
    ctl.open_inventory()?;
    std::thread::sleep(Duration::from_millis(120));
    let res = fill_grid(ctl, &recipe, true);
    let _ = ctl.close_screen();
    res?;
    Ok(format!("Crafted {recipe_name} (2x2)"))
}

/// Move `item` from main inventory (`9..35`) into hotbar slot `8` if it is not already on the hotbar (`0..8`).
pub(super) fn ensure_in_hotbar(ctl: &dyn CtlClient, item: &str) -> CtlResult<()> {
    let (slots, _, _) = ctl.inventory()?;
    if slots
        .iter()
        .any(|s| (0..=8).contains(&s.slot) && s.item == item)
    {
        return Ok(());
    }
    let Some(hit) = slots
        .iter()
        .find(|s| (9..=35).contains(&s.slot) && s.item == item)
    else {
        return Err(CtlError(format!("No {item} in inventory")));
    };
    let src = hit.slot;
    let dst = (0..=8)
        .find(|&h| !slots.iter().any(|s| s.slot == h))
        .unwrap_or(8);
    let dst_occupied = slots.iter().any(|s| s.slot == dst);
    ensure_playing(ctl);
    ctl.open_inventory()?;
    std::thread::sleep(Duration::from_millis(120));
    ctl.click_slot(src, false, false)?;
    ctl.click_slot(dst, false, false)?;
    if dst_occupied {
        ctl.click_slot(src, false, false)?;
    }
    std::thread::sleep(Duration::from_millis(120));
    let _ = ctl.close_screen();
    Ok(())
}

/// Count total plank-equivalents in inventory (`logs * 4 + planks`).
pub fn wood_plank_equivalents(ctl: &dyn CtlClient) -> i32 {
    let Ok((slots, _, _)) = ctl.inventory() else {
        return 0;
    };
    let mut total = 0;
    for s in &slots {
        if LOGS.contains(&s.item.as_str()) {
            total += s.count * 4;
        } else if PLANKS.contains(&s.item.as_str()) {
            total += s.count;
        }
    }
    total
}

/// Break and collect a temporary `crafting_table` or `furnace` after use when supplies are low.
pub fn pickup_station(ctl: &dyn CtlClient, pos: BlockPos, station: &str) {
    let tool_type = if station == "furnace" {
        "pickaxe"
    } else {
        "axe"
    };
    if let Ok((slots, _, _)) = ctl.inventory()
        && let Some(tool) = crate::tools::pick_best_tool_in_hotbar(&slots, tool_type)
    {
        let _ = ctl.select(tool);
    }
    if ctl.break_block(pos).is_ok() {
        let _ = ctl.collect(6);
    }
}

pub use super::craft_craft_3x3::*;
pub use super::craft_is_station_dry::*;
