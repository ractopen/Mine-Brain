//! Inventory organization and auto-armor/shield equipping.

use crate::ctl::{CtlClient, CtlResult};
use crate::tools::{AXES, PICKAXES, SHOVELS, SWORDS};
use std::collections::HashMap;

/// Equip best armor into slots 500..503 (automatically prioritizing `golden_boots` in the Nether for Piglin safety)
/// and `shield` into offhand 504. Safely returns swapped-out armor to `src` instead of dropping it on close.
pub fn auto_equip_gear(ctl: &dyn CtlClient) -> CtlResult<Vec<String>> {
    let in_nether = ctl
        .state()
        .map(|s| s.dimension.contains("nether"))
        .unwrap_or(false);
    let (slots, armor, offhand) = ctl.inventory()?;
    let boots_order: &[&str] = if in_nether {
        &[
            "golden_boots",
            "netherite_boots",
            "diamond_boots",
            "iron_boots",
            "chainmail_boots",
            "leather_boots",
        ]
    } else {
        &[
            "netherite_boots",
            "diamond_boots",
            "iron_boots",
            "chainmail_boots",
            "golden_boots",
            "leather_boots",
        ]
    };
    let armor_tiers: &[(i32, &[&str])] = &[
        (
            500,
            &[
                "netherite_helmet",
                "diamond_helmet",
                "iron_helmet",
                "chainmail_helmet",
                "golden_helmet",
                "leather_helmet",
            ],
        ),
        (
            501,
            &[
                "netherite_chestplate",
                "diamond_chestplate",
                "iron_chestplate",
                "chainmail_chestplate",
                "golden_chestplate",
                "leather_chestplate",
            ],
        ),
        (
            502,
            &[
                "netherite_leggings",
                "diamond_leggings",
                "iron_leggings",
                "chainmail_leggings",
                "golden_leggings",
                "leather_leggings",
            ],
        ),
        (503, boots_order),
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
            if let Some(hit) = slots
                .iter()
                .find(|s| (0..=35).contains(&s.slot) && s.item == tier)
            {
                to_equip.push((hit.slot, *target_slot, tier.to_string()));
                break;
            }
        }
    }

    if offhand.is_none()
        && let Some(shield) = slots
            .iter()
            .find(|s| (0..=35).contains(&s.slot) && s.item == "shield")
    {
        to_equip.push((shield.slot, 504, "shield".to_string()));
    }

    if to_equip.is_empty() {
        return Ok(Vec::new());
    }

    if let Ok(sc) = ctl.screen()
        && sc != "playing"
        && !sc.contains("dead")
        && !sc.contains("death")
    {
        let _ = ctl.close_screen();
    }
    ctl.open_inventory()?;
    let mut equipped = Vec::new();
    for (src, dst, name) in to_equip {
        ctl.click_slot(src, false, false)?;
        ctl.click_slot(dst, false, false)?;
        // Return any displaced armor piece back into `src` so closing inventory never drops it!
        ctl.click_slot(src, false, false)?;
        equipped.push(name);
    }
    let _ = ctl.close_screen();
    Ok(equipped)
}

/// Items considered hotbar clutter once better tools exist — evicted to main inventory `9..35`.
const HOTBAR_CLUTTER: &[&str] = &[
    "leaf_litter",
    "oak_sapling",
    "birch_sapling",
    "spruce_sapling",
    "wooden_pickaxe",
    "wooden_hoe",
    "wooden_sword",
    "wooden_axe",
    "rotten_flesh",
    "andesite",
    "diorite",
    "granite",
    "gravel",
    "sand",
    "tuff",
    "flint",
    "stick",
    "coal",
    "raw_iron",
    "raw_gold",
    "iron_ingot",
    "gold_ingot",
    "diamond",
];

/// Organize hotbar (`0=sword, 1=pick, 2=axe, 3=bow/shovel, 4=food, 5=ender_eye/pearl/torch, 6=blocks, 7=water_bucket/bucket, 8=flint_and_steel/bed`),
/// evict clutter out of hotbar into main inventory, and merge partial stacks.
pub fn organize_inventory(ctl: &dyn CtlClient) -> CtlResult<usize> {
    let _ = auto_equip_gear(ctl);
    let _ = super::inventory_prune::prune_inventory_clutter(ctl, 6);
    let (slots, _, _) = ctl.inventory()?;
    let mut slot_map: HashMap<i32, (&str, i32)> = HashMap::new();
    for s in &slots {
        if (0..=35).contains(&s.slot) {
            slot_map.insert(s.slot, (s.item.as_str(), s.count));
        }
    }

    let foods = [
        "cooked_beef",
        "cooked_porkchop",
        "cooked_mutton",
        "cooked_chicken",
        "cooked_salmon",
        "cooked_cod",
        "bread",
        "baked_potato",
        "golden_carrot",
        "apple",
    ];
    let blocks = [
        "cobblestone",
        "cobbled_deepslate",
        "netherrack",
        "dirt",
        "oak_planks",
    ];
    let mut slot3_cands: Vec<&str> = vec!["bow"];
    slot3_cands.extend_from_slice(SHOVELS);
    let layout: &[(i32, &[&str])] = &[
        (0, SWORDS),
        (1, PICKAXES),
        (2, AXES),
        (3, &slot3_cands),
        (4, &foods),
        (5, &["ender_eye", "ender_pearl", "torch"]),
        (6, &blocks),
        (7, &["water_bucket", "bucket"]),
        (8, &["flint_and_steel", "white_bed", "bow"]),
    ];

    // 1. Upgrade hotbar slots 0..8 to the strictly best-ranked candidate across 0..35.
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

    // 2. Evict hotbar clutter & lower-tier duplicate tools sitting in hotbar slots 0..8 into free main slots 9..35.
    let mut hotbar_evicts: Vec<i32> = Vec::new();
    for h in 0..=8 {
        if used.contains(&h) {
            continue;
        }
        if let Some(&(item, _)) = slot_map.get(&h) {
            let is_dup_tool = (PICKAXES.contains(&item) && h != 1)
                || (SWORDS.contains(&item) && h != 0)
                || (AXES.contains(&item) && h != 2);
            if HOTBAR_CLUTTER.contains(&item) || is_dup_tool {
                hotbar_evicts.push(h);
            }
        }
    }
    for bad_slot in hotbar_evicts {
        if let Some(free_main) = (9..=35).find(|m| !slot_map.contains_key(m)) {
            swaps.push((bad_slot, free_main));
            if let Some(v) = slot_map.remove(&bad_slot) {
                slot_map.insert(free_main, v);
            }
        }
    }

    // 3. Merge partial stacks of stackable items (< 64) in main inventory to reclaim free slots.
    let mut merge_moves: Vec<(i32, i32)> = Vec::new();
    let stackable_ids: Vec<i32> = (9..=35).collect();
    let mut merged_from: Vec<i32> = Vec::new();
    for &s1 in &stackable_ids {
        if merged_from.contains(&s1) {
            continue;
        }
        let Some(&(item1, cnt1)) = slot_map.get(&s1) else {
            continue;
        };
        if cnt1 <= 0
            || cnt1 >= 64
            || PICKAXES.contains(&item1)
            || SWORDS.contains(&item1)
            || AXES.contains(&item1)
        {
            continue;
        }
        for &s2 in &stackable_ids {
            if s2 <= s1 || merged_from.contains(&s2) {
                continue;
            }
            if let Some(&(item2, cnt2)) = slot_map.get(&s2)
                && item2 == item1
                && cnt2 > 0
                && cnt1 + cnt2 <= 64
            {
                merge_moves.push((s2, s1));
                merged_from.push(s2);
                slot_map.insert(s1, (item1, cnt1 + cnt2));
                slot_map.remove(&s2);
                break;
            }
        }
    }

    if swaps.is_empty() && merge_moves.is_empty() {
        return Ok(0);
    }

    if let Ok(sc) = ctl.screen()
        && sc != "playing"
        && !sc.contains("dead")
        && !sc.contains("death")
    {
        let _ = ctl.close_screen();
    }
    ctl.open_inventory()?;
    let mut moves = 0;
    for (src, dst) in swaps {
        ctl.click_slot(src, false, false)?;
        ctl.click_slot(dst, false, false)?;
        ctl.click_slot(src, false, false)?;
        moves += 1;
    }
    for (src, dst) in merge_moves {
        ctl.click_slot(src, false, false)?;
        ctl.click_slot(dst, false, false)?;
        moves += 1;
    }
    let _ = ctl.close_screen();
    Ok(moves)
}
