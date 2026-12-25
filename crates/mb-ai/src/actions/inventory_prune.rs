//! Inventory Mind & Clutter Pruning: keeps >= 6 free slots and throws excess junk cleanly
//! (into nearby lava if available, or arc-thrown away without triggering re-pickup).

use super::horizon_planner::record_trash_drop;
use crate::ctl::{CtlClient, CtlResult};
use crate::types::InventorySlot;
use std::collections::HashSet;
use std::time::Duration;

const PURE_JUNK: &[&str] = &[
    "tuff",
    "diorite",
    "granite",
    "andesite",
    "calcite",
    "deepslate",
    "leaf_litter",
    "wheat_seeds",
    "rotten_flesh",
    "poisonous_potato",
    "spider_eye",
    "oak_sapling",
    "birch_sapling",
    "spruce_sapling",
    "dark_oak_sapling",
    "wildflowers",
    "bush",
];

fn choose_trash_slots(
    slots: &[InventorySlot],
    armor: &[(i32, Option<String>)],
) -> Vec<(i32, String)> {
    let has = |name: &str| slots.iter().any(|s| s.item == name && s.count > 0);
    let worn: HashSet<&str> = armor.iter().filter_map(|(_, it)| it.as_deref()).collect();
    let has_flint_kit = has("flint_and_steel")
        || slots
            .iter()
            .filter(|s| s.item == "flint")
            .map(|s| s.count)
            .sum::<i32>()
            >= 2;
    let has_dia_pick = has("diamond_pickaxe") || has("netherite_pickaxe");
    let has_iron_pick = has_dia_pick || has("iron_pickaxe");
    let has_dia_sword = has("diamond_sword") || has("netherite_sword");
    let has_iron_sword = has_dia_sword || has("iron_sword");

    let mut stone_stacks = 0usize;
    let mut dirt_stacks = 0usize;
    let mut tables = 0usize;
    let mut furnaces = 0usize;
    let mut trash = Vec::new();

    for s in slots {
        if !(0..=35).contains(&s.slot) || s.count <= 0 {
            continue;
        }
        let it = s.item.as_str();
        let drop_it = match it {
            _ if PURE_JUNK.contains(&it) => true,
            "gravel" => has_flint_kit,
            "cobblestone" | "cobbled_deepslate" => {
                stone_stacks += 1;
                stone_stacks > 2
            }
            "dirt" => {
                dirt_stacks += 1;
                dirt_stacks > 1
            }
            "crafting_table" => {
                tables += 1;
                tables > 1
            }
            "furnace" => {
                furnaces += 1;
                furnaces > 1
            }
            "wooden_pickaxe" => has_iron_pick,
            "stone_pickaxe" => has_dia_pick,
            "wooden_sword" | "stone_sword" => has_iron_sword,
            "iron_sword" => has_dia_sword,
            "iron_helmet" | "iron_chestplate" | "iron_leggings" | "iron_boots" => worn.contains(it),
            _ => false,
        };
        if drop_it {
            trash.push((s.slot, s.item.clone()));
        }
    }
    trash
}

/// Aim toward nearby lava (permanent incinerator) or slightly upward horizontally (`pitch = -18`)
/// so thrown stacks arc 3.5+ blocks away outside the player's pickup hitbox.
fn aim_for_clean_throw(ctl: &dyn CtlClient) -> bool {
    if let Ok(cur) = ctl.state().map(|s| s.block_pos)
        && let Ok(lavas) = ctl.find_block("lava", 6)
        && let Some(lpos) = lavas
            .into_iter()
            .min_by_key(|p| (cur.dist2(*p) * 10.0) as i64)
        && cur.dist2(lpos) <= 30.0
    {
        let _ = ctl.look_at(
            lpos.x as f64 + 0.5,
            lpos.y as f64 + 0.5,
            lpos.z as f64 + 0.5,
        );
        return true;
    }
    if let Ok(st) = ctl.state() {
        let yaw = ((st.yaw + 180.0) % 360.0).to_string();
        let _ = ctl.run_raw(&["look", &yaw, "-18"]);
    }
    false
}

/// Fast check returning `(free_slots, has_droppable_trash)` for wait-window planning.
pub fn inventory_clutter_status(ctl: &dyn CtlClient) -> (usize, bool) {
    let Ok((slots, armor, _)) = ctl.inventory() else {
        return (12, false);
    };
    let occupied = slots
        .iter()
        .filter(|s| (0..=35).contains(&s.slot) && s.count > 0)
        .count();
    let free = 36usize.saturating_sub(occupied);
    let has_trash = !choose_trash_slots(&slots, &armor).is_empty();
    (free, has_trash)
}

fn count_item_total(ctl: &dyn CtlClient, item: &str) -> i32 {
    ctl.inventory()
        .map(|(slots, _, _)| {
            slots
                .iter()
                .filter(|s| (0..=35).contains(&s.slot) && s.item == item)
                .map(|s| s.count)
                .sum()
        })
        .unwrap_or(0)
}

/// Prune excess cobble/deepslate/mining clutter/obsolete tools whenever fewer than `min_free`
/// inventory slots remain empty. Throws stacks into lava or arcs away, steps back, records a
/// 90s trash-avoid zone, and verifies the item was NOT re-picked up.
pub fn prune_inventory_clutter(ctl: &dyn CtlClient, min_free: usize) -> CtlResult<usize> {
    let (slots, armor, _) = ctl.inventory()?;
    let occupied = slots
        .iter()
        .filter(|s| (0..=35).contains(&s.slot) && s.count > 0)
        .count();
    let free = 36usize.saturating_sub(occupied);
    if free >= min_free {
        return Ok(0);
    }
    let mut trash = choose_trash_slots(&slots, &armor);
    if trash.is_empty() {
        return Ok(0);
    }
    trash.sort_by_key(|(s, _)| *s);
    if let Ok(sc) = ctl.screen()
        && sc != "playing"
        && !sc.contains("dead")
        && !sc.contains("death")
    {
        let _ = ctl.close_screen();
    }
    let into_lava = aim_for_clean_throw(ctl);
    let mut dropped = 0usize;
    let mut dropped_names: Vec<(String, i32)> = Vec::new();
    for (slot, name) in trash.into_iter().take(12) {
        let before = count_item_total(ctl, &name);
        if (0..=8).contains(&slot) {
            let sel = (slot + 1).to_string();
            let _ = ctl.select(&sel);
        } else {
            if ctl.open_inventory().is_err() {
                break;
            }
            std::thread::sleep(Duration::from_millis(80));
            let _ = ctl.click_slot(slot, false, false);
            let _ = ctl.click_slot(8, false, false);
            let _ = ctl.click_slot(slot, false, false);
            let _ = ctl.close_screen();
            std::thread::sleep(Duration::from_millis(80));
            let _ = ctl.select("9");
        }
        if ctl.run_raw(&["drop", "all"]).is_ok() {
            dropped += 1;
            dropped_names.push((name.clone(), before));
            println!("[Inventory] Pruned {name} (slot {slot}, lava={into_lava})");
        }
    }
    if dropped > 0 && !into_lava {
        // Step back out of pickup radius + record 90s trash zone so `safe_collect` never vacuums it back!
        if let Ok(st) = ctl.state() {
            record_trash_drop(st.block_pos);
            let _ = ctl.run_raw(&["move", "back", "0.45"]);
            std::thread::sleep(Duration::from_millis(260));
            // Anti-repickup verification: if a dropped item bounced off a wall back into inventory, turn 90 deg and re-throw.
            for (name, before) in dropped_names {
                if count_item_total(ctl, &name) >= before {
                    let alt_yaw = ((st.yaw + 90.0) % 360.0).to_string();
                    let _ = ctl.run_raw(&["look", &alt_yaw, "-22"]);
                    if ctl.select(&name).is_ok() {
                        let _ = ctl.run_raw(&["drop", "all"]);
                        let _ = ctl.run_raw(&["move", "back", "0.4"]);
                        println!("[Inventory] Anti-repickup re-throw for bounced {name}");
                    }
                }
            }
        }
    }
    Ok(dropped)
}
