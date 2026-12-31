//! Fixed-pin clustered hotbar manager (`0` sword, `1` pickaxe, `2` axe, `3` shovel,
//! `4` bow/flint_and_steel/pearl, `5` blocks, `6` torch/flex, `7` water_bucket, `8` food),
//! auto-armor/offhand equip, and clutter-slot selection.

use crate::blackboard::{
    Blackboard, PIN_AXE, PIN_BLOCKS, PIN_FOOD, PIN_PICKAXE, PIN_SHOVEL, PIN_TORCH, PIN_UTILITY,
    PIN_WATER, PIN_WEAPON,
};
use mb_protocol::client::HorizonClient;
use mb_protocol::types::CtlResult;
use mb_world::rules::pickaxe_tier;

pub use crate::inventory_prune::{choose_trash_slots, prune_clutter};

pub(crate) fn swap_slots(ctl: &dyn HorizonClient, a: i32, b: i32) -> CtlResult<()> {
    if a == b {
        return Ok(());
    }
    ctl.open_inventory()?;
    let _ = ctl.click_slot(a, false, false);
    let _ = ctl.click_slot(b, false, false);
    let _ = ctl.click_slot(a, false, false);
    let _ = ctl.close_screen();
    Ok(())
}

/// Select `item` on the hotbar; if in main inventory (`9..=35`), swap into the flex slot (`6`)
/// or an empty non-core slot and keep `bb.snap.slots` + `bb.snap.state.held` synchronized so
/// consecutive placements never swap the item back out of the hotbar.
pub fn select_or_swap(ctl: &dyn HorizonClient, bb: &mut Blackboard, item: &str) -> CtlResult<bool> {
    if bb
        .snap
        .slots
        .iter()
        .any(|s| (0..=8).contains(&s.slot) && s.item == item && s.count > 0)
    {
        if ctl.select(item).is_ok() {
            bb.snap.state.held = Some(item.to_string());
            return Ok(true);
        }
        return Ok(false);
    }
    let Some(src_slot) = bb
        .snap
        .slots
        .iter()
        .find(|s| (9..=35).contains(&s.slot) && s.item == item && s.count > 0)
        .map(|s| s.slot)
    else {
        return Ok(false);
    };
    let target_hb = [PIN_TORCH, PIN_UTILITY, PIN_SHOVEL, PIN_AXE]
        .into_iter()
        .find(|&hb| !bb.snap.slots.iter().any(|s| s.slot == hb && s.count > 0))
        .unwrap_or(PIN_TORCH);
    swap_slots(ctl, src_slot, target_hb)?;
    for s in &mut bb.snap.slots {
        if s.slot == src_slot {
            s.slot = target_hb;
        } else if s.slot == target_hb {
            s.slot = src_slot;
        }
    }
    if ctl.select(item).is_ok() {
        bb.snap.state.held = Some(item.to_string());
        return Ok(true);
    }
    Ok(false)
}

/// Alias for `select_or_swap` kept for explicit mutable call sites.
pub fn select_or_swap_mut(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
    item: &str,
) -> CtlResult<bool> {
    select_or_swap(ctl, bb, item)
}

fn best_from_order(bb: &Blackboard, order: &[&str]) -> Option<String> {
    for &cand in order {
        if bb
            .snap
            .slots
            .iter()
            .any(|s| (0..=35).contains(&s.slot) && s.item == cand && s.count > 0)
        {
            return Some(cand.to_string());
        }
    }
    None
}

fn equip_armor_piece(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
    src_slot: i32,
    armor_slot: i32,
    item: &str,
) -> bool {
    if ctl.open_inventory().is_ok() {
        let _ = ctl.click_slot(src_slot, false, true);
        let _ = ctl.close_screen();
        let _ = bb.refresh(ctl);
        if bb.has_equipped(item) {
            return true;
        }
    }
    if select_or_swap(ctl, bb, item).unwrap_or(false) {
        let _ = ctl.use_item();
        let _ = ctl.run_raw(&["wait", "2"]);
        let _ = bb.refresh(ctl);
        if bb.has_equipped(item) {
            return true;
        }
    }
    if let Some(cur_src) = bb
        .snap
        .slots
        .iter()
        .find(|s| (0..=35).contains(&s.slot) && s.item == item && s.count > 0)
    {
        if swap_slots(ctl, cur_src.slot, armor_slot).is_ok() {
            let _ = bb.refresh(ctl);
            return bb.has_equipped(item);
        }
    }
    false
}

/// Pin all core tools together on the hotbar (`0..=8`) and auto-equip best armor + offhand shield.
pub fn organize_and_pin(ctl: &dyn HorizonClient, bb: &mut Blackboard) -> CtlResult<usize> {
    let mut moves = 0usize;
    let best_weapon = bb.best_weapon();
    let best_pick = bb
        .snap
        .slots
        .iter()
        .filter(|s| (0..=35).contains(&s.slot) && pickaxe_tier(&s.item) > 0)
        .max_by_key(|s| pickaxe_tier(&s.item))
        .map(|s| s.item.clone());
    let best_axe = best_from_order(
        bb,
        &[
            "netherite_axe",
            "diamond_axe",
            "iron_axe",
            "stone_axe",
            "wooden_axe",
        ],
    )
    .filter(|a| best_weapon.as_deref() != Some(a.as_str()));
    let best_shovel = best_from_order(
        bb,
        &[
            "netherite_shovel",
            "diamond_shovel",
            "iron_shovel",
            "stone_shovel",
            "wooden_shovel",
        ],
    );
    let best_util = best_from_order(bb, &["bow", "flint_and_steel", "ender_pearl"]);
    let best_water = best_from_order(bb, &["water_bucket", "bucket"]);
    let best_torch = (bb.count("torch") > 0).then(|| "torch".to_string());
    let pins: [(i32, Option<String>); 9] = [
        (PIN_WEAPON, best_weapon),
        (PIN_PICKAXE, best_pick),
        (PIN_AXE, best_axe),
        (PIN_SHOVEL, best_shovel),
        (PIN_UTILITY, best_util),
        (PIN_BLOCKS, bb.throwaway_block()),
        (PIN_TORCH, best_torch),
        (PIN_WATER, best_water),
        (PIN_FOOD, bb.best_food()),
    ];
    for (pin_slot, want_opt) in pins {
        let Some(want) = want_opt else { continue };
        let already = bb
            .snap
            .slots
            .iter()
            .any(|s| s.slot == pin_slot && s.item == want && s.count > 0);
        if already {
            continue;
        }
        if let Some(src) = bb
            .snap
            .slots
            .iter()
            .find(|s| (0..=35).contains(&s.slot) && s.item == want && s.count > 0)
        {
            if swap_slots(ctl, src.slot, pin_slot).is_ok() {
                moves += 1;
                let _ = bb.refresh(ctl);
            }
        }
    }
    if !bb.has_shield_equipped() {
        if let Some(sh) = bb
            .snap
            .slots
            .iter()
            .find(|s| (0..=35).contains(&s.slot) && s.item == "shield" && s.count > 0)
        {
            if swap_slots(ctl, sh.slot, 564).is_ok() {
                moves += 1;
                let _ = bb.refresh(ctl);
            }
        }
    }
    let armor_targets: [(i32, &[&str]); 4] = [
        (
            560,
            &[
                "netherite_helmet",
                "diamond_helmet",
                "iron_helmet",
                "golden_helmet",
            ],
        ),
        (
            561,
            &[
                "netherite_chestplate",
                "diamond_chestplate",
                "iron_chestplate",
                "golden_chestplate",
            ],
        ),
        (
            562,
            &[
                "netherite_leggings",
                "diamond_leggings",
                "iron_leggings",
                "golden_leggings",
            ],
        ),
        (
            563,
            &[
                "golden_boots",
                "netherite_boots",
                "diamond_boots",
                "iron_boots",
            ],
        ),
    ];
    for (armor_slot, order) in armor_targets {
        let worn = bb
            .snap
            .armor
            .iter()
            .find(|(sid, _)| *sid == armor_slot)
            .and_then(|(_, it)| it.as_deref());
        let worn_rank = worn
            .and_then(|w| order.iter().position(|&x| x == w))
            .unwrap_or(99);
        for (rank, &cand) in order.iter().enumerate() {
            if rank >= worn_rank {
                break;
            }
            if let Some(src) = bb
                .snap
                .slots
                .iter()
                .find(|s| (0..=35).contains(&s.slot) && s.item == cand && s.count > 0)
            {
                if equip_armor_piece(ctl, bb, src.slot, armor_slot, cand) {
                    moves += 1;
                }
                break;
            }
        }
    }
    Ok(moves)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mb_protocol::types::InventorySlot;

    #[test]
    fn prunes_excess_wool_after_bed_and_raw_copper() {
        let mut bb = Blackboard::new(true, 10.0);
        bb.snap.slots = vec![
            InventorySlot {
                slot: 10,
                item: "white_bed".into(),
                count: 1,
                damage: 0,
            },
            InventorySlot {
                slot: 11,
                item: "white_wool".into(),
                count: 19,
                damage: 0,
            },
            InventorySlot {
                slot: 12,
                item: "raw_copper".into(),
                count: 6,
                damage: 0,
            },
            InventorySlot {
                slot: 13,
                item: "golden_boots".into(),
                count: 1,
                damage: 0,
            },
        ];
        let trash = choose_trash_slots(&bb);
        let names: Vec<&str> = trash.iter().map(|(_, n)| n.as_str()).collect();
        assert!(names.contains(&"white_wool"));
        assert!(names.contains(&"raw_copper"));
        assert!(!names.contains(&"white_bed"));
        assert!(!names.contains(&"golden_boots"));
    }

    #[test]
    fn select_or_swap_updates_slots_so_second_call_does_not_undo_swap() {
        let m = mb_protocol::MockClient::default();
        let mut bb = Blackboard::new(true, 8.0);
        bb.snap.slots = vec![
            InventorySlot {
                slot: 6,
                item: "stick".into(),
                count: 2,
                damage: 0,
            },
            InventorySlot {
                slot: 9,
                item: "crafting_table".into(),
                count: 1,
                damage: 0,
            },
        ];
        assert!(select_or_swap(&m, &mut bb, "crafting_table").expect("first"));
        assert_eq!(bb.snap.state.held.as_deref(), Some("crafting_table"));
        assert!(select_or_swap_mut(&m, &mut bb, "crafting_table").expect("second"));
        let opens = m
            .recorded_commands()
            .iter()
            .filter(|c| *c == "open-inventory")
            .count();
        assert_eq!(
            opens, 1,
            "second call must not re-open inventory and undo swap"
        );
    }
}
