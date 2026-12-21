//! Inventory organization and auto-armor/shield equipping.

use crate::ctl::{CtlClient, CtlResult};
use crate::tools::{AXES, PICKAXES, SHOVELS, SWORDS};
use std::collections::HashMap;

/// Equip best armor into slots 500..503 and shield into offhand 504.
pub fn auto_equip_gear(ctl: &dyn CtlClient) -> CtlResult<Vec<String>> {
    let (slots, armor, offhand) = ctl.inventory()?;
    let armor_tiers: &[(i32, &[&str])] = &[
        (500, &["netherite_helmet", "diamond_helmet", "iron_helmet", "chainmail_helmet", "golden_helmet", "leather_helmet"]),
        (501, &["netherite_chestplate", "diamond_chestplate", "iron_chestplate", "chainmail_chestplate", "golden_chestplate", "leather_chestplate"]),
        (502, &["netherite_leggings", "diamond_leggings", "iron_leggings", "chainmail_leggings", "golden_leggings", "leather_leggings"]),
        (503, &["netherite_boots", "diamond_boots", "iron_boots", "chainmail_boots", "golden_boots", "leather_boots"]),
    ];

    let mut to_equip: Vec<(i32, i32, String)> = Vec::new();
    for (target_slot, tiers) in armor_tiers {
        let cur = armor
            .iter()
            .find(|(s, _)| s == target_slot)
            .and_then(|(_, it)| it.as_deref())
            .unwrap_or("");
        let cur_rank = tiers.iter().position(|&t| t == cur).unwrap_or(999);
        for (rank, &tier) in tiers.iter().enumerate() {
            if rank >= cur_rank {
                break;
            }
            if let Some(hit) = slots.iter().find(|s| (0..=35).contains(&s.slot) && s.item == tier) {
                to_equip.push((hit.slot, *target_slot, tier.to_string()));
                break;
            }
        }
    }

    if offhand.is_none() {
        if let Some(shield) = slots.iter().find(|s| (0..=35).contains(&s.slot) && s.item == "shield") {
            to_equip.push((shield.slot, 504, "shield".to_string()));
        }
    }

    if to_equip.is_empty() {
        return Ok(Vec::new());
    }

    if let Ok(sc) = ctl.screen() {
        if sc != "playing" {
            let _ = ctl.close_screen();
        }
    }
    ctl.open_inventory()?;
    let mut equipped = Vec::new();
    for (src, dst, name) in to_equip {
        ctl.click_slot(src, false, false)?;
        ctl.click_slot(dst, false, false)?;
        equipped.push(name);
    }
    let _ = ctl.close_screen();
    Ok(equipped)
}

/// Organize hotbar (0=sword, 1=pick, 2=axe, 3=shovel, 4=food, 5=torch, 6=blocks, 7=water_bucket) and merge partial stacks.
pub fn organize_inventory(ctl: &dyn CtlClient) -> CtlResult<usize> {
    let _ = auto_equip_gear(ctl);
    let (slots, _, _) = ctl.inventory()?;
    let mut slot_map: HashMap<i32, (&str, i32)> = HashMap::new();
    for s in &slots {
        if (0..=35).contains(&s.slot) {
            slot_map.insert(s.slot, (s.item.as_str(), s.count));
        }
    }

    let foods = ["cooked_beef", "cooked_porkchop", "cooked_mutton", "cooked_chicken", "bread", "baked_potato", "golden_carrot", "apple"];
    let blocks = ["cobblestone", "cobbled_deepslate", "dirt", "oak_planks", "netherrack"];
    let layout: &[(i32, &[&str])] = &[
        (0, SWORDS),
        (1, PICKAXES),
        (2, AXES),
        (3, SHOVELS),
        (4, &foods),
        (5, &["torch"]),
        (6, &blocks),
        (7, &["water_bucket", "bucket"]),
        (8, &["flint_and_steel", "bow", "ender_eye"]),
    ];

    // Upgrade hotbar slots to the STRICTLY BEST-RANKED candidate across 0..35 (never leave diamond tools in main bag!).
    let mut swaps: Vec<(i32, i32)> = Vec::new();
    let mut used: Vec<i32> = Vec::new();
    for &(dst, cands) in layout {
        let cur_rank = slot_map
            .get(&dst)
            .and_then(|&(cur, _)| cands.iter().position(|&c| c == cur))
            .unwrap_or(999);
        let mut best_hit: Option<(usize, i32)> = None;
        for (rank, &cand) in cands.iter().enumerate() {
            if rank >= cur_rank {
                break;
            }
            if let Some((&sid, _)) = slot_map
                .iter()
                .find(|&(&sid, &(item, _))| !used.contains(&sid) && sid != dst && item == cand)
            {
                best_hit = Some((rank, sid));
                break;
            }
        }
        if let Some((_, sid)) = best_hit {
            swaps.push((sid, dst));
            used.push(sid);
            used.push(dst);
            // Update local shadow map so subsequent slots don't re-pick swapped slots.
            let src_val = slot_map.remove(&sid);
            let dst_val = slot_map.remove(&dst);
            if let Some(v) = src_val {
                slot_map.insert(dst, v);
            }
            if let Some(v) = dst_val {
                slot_map.insert(sid, v);
            }
        } else if cur_rank < 999 {
            used.push(dst);
        }
    }

    // Evict obsolete wooden_pickaxe from hotbar (0..8) when a better pickaxe is already in slot 1.
    let slot1_is_better_pick = slot_map
        .get(&1)
        .map(|&(it, _)| PICKAXES.contains(&it) && it != "wooden_pickaxe")
        .unwrap_or(false);
    if slot1_is_better_pick {
        if let Some((&bad_slot, _)) = slot_map
            .iter()
            .find(|&(&sid, &(item, _))| (0..=8).contains(&sid) && sid != 1 && item == "wooden_pickaxe")
        {
            if let Some(free_main) = (9..=35).find(|m| !slot_map.contains_key(m)) {
                swaps.push((bad_slot, free_main));
            }
        }
    }

    if swaps.is_empty() {
        return Ok(0);
    }

    if let Ok(sc) = ctl.screen() {
        if sc != "playing" {
            let _ = ctl.close_screen();
        }
    }
    ctl.open_inventory()?;
    let mut moves = 0;
    for (src, dst) in swaps {
        ctl.click_slot(src, false, false)?;
        ctl.click_slot(dst, false, false)?;
        // Return any displaced item from dst back into src.
        ctl.click_slot(src, false, false)?;
        moves += 1;
    }
    let _ = ctl.close_screen();
    Ok(moves)
}
