//! Fixed-pin clustered hotbar manager (`0` sword, `1` pickaxe, `2` axe, `3` shovel,
//! `4` bow/flint_and_steel/pearl, `5` blocks, `6` torch/flex, `7` water_bucket, `8` food),
//! auto-armor/offhand equip, and sealed 2-deep trash burial pit + lava incinerator.

use crate::blackboard::{
    Blackboard, PIN_AXE, PIN_BLOCKS, PIN_FOOD, PIN_PICKAXE, PIN_SHOVEL, PIN_TORCH, PIN_UTILITY,
    PIN_WATER, PIN_WEAPON,
};
use mb_protocol::client::HorizonClient;
use mb_protocol::types::{BlockPos, CtlResult};
use mb_world::blocks::is_air_like;
use mb_world::rules::{best_tool_for_block, pickaxe_tier};
use std::collections::HashSet;

const PURE_JUNK: &str = "tuff diorite granite andesite calcite deepslate leaf_litter wheat_seeds \
    rotten_flesh poisonous_potato spider_eye oak_sapling birch_sapling spruce_sapling \
    dark_oak_sapling acacia_sapling jungle_sapling cherry_sapling wildflowers bush \
    raw_copper copper_ingot cinnabar";

fn swap_slots(ctl: &dyn HorizonClient, a: i32, b: i32) -> CtlResult<()> {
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
/// or an empty non-core slot so core clustered tools (`sword`, `pickaxe`, `blocks`, `water`, `food`)
/// are NEVER clobbered!
pub fn select_or_swap(ctl: &dyn HorizonClient, bb: &Blackboard, item: &str) -> CtlResult<bool> {
    if bb
        .snap
        .slots
        .iter()
        .any(|s| (0..=8).contains(&s.slot) && s.item == item && s.count > 0)
    {
        return Ok(ctl.select(item).is_ok());
    }
    let Some(hit) = bb
        .snap
        .slots
        .iter()
        .find(|s| (9..=35).contains(&s.slot) && s.item == item && s.count > 0)
    else {
        return Ok(false);
    };
    let target_hb = [PIN_TORCH, PIN_UTILITY, PIN_SHOVEL, PIN_AXE]
        .into_iter()
        .find(|&hb| !bb.snap.slots.iter().any(|s| s.slot == hb && s.count > 0))
        .unwrap_or(PIN_TORCH);
    swap_slots(ctl, hit.slot, target_hb)?;
    Ok(ctl.select(item).is_ok())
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
    // Path 1: Shift-click inside inventory screen (works cleanly when armor slot is empty).
    if ctl.open_inventory().is_ok() {
        let _ = ctl.click_slot(src_slot, false, true);
        let _ = ctl.close_screen();
        let _ = bb.refresh(ctl);
        if bb.has_equipped(item) {
            return true;
        }
    }
    // Path 2: Right-click armor while held on hotbar (swaps/equips in MC 1.19.4+ even if worn).
    if select_or_swap(ctl, bb, item).unwrap_or(false) {
        let _ = ctl.use_item();
        let _ = ctl.run_raw(&["wait", "2"]);
        let _ = bb.refresh(ctl);
        if bb.has_equipped(item) {
            return true;
        }
    }
    // Path 3: Direct slot swap fallback for Horizon 26.4.1 (560..=563).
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
    // Equip shield into offhand (slot 564) if missing.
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
    // Equip best armor pieces (golden_boots prioritized for Piglin peace!).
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

pub fn choose_trash_slots(bb: &Blackboard) -> Vec<(i32, String)> {
    let worn: HashSet<&str> = bb
        .snap
        .armor
        .iter()
        .filter_map(|(_, it)| it.as_deref())
        .collect();
    let has_bed = bb.has_any_bed();
    let has_flint_kit = bb.count("flint_and_steel") > 0 || bb.count("flint") >= 2;
    let has_dia_pick = bb.snap.slots.iter().any(|s| {
        s.count > 0
            && (s.item == "netherite_pickaxe" || (s.item == "diamond_pickaxe" && s.damage < 1150))
    });
    let has_iron_pick = has_dia_pick || bb.count("iron_pickaxe") > 0;
    let has_dia_sword = bb.count("diamond_sword") > 0 || bb.count("netherite_sword") > 0;
    let has_iron_sword = has_dia_sword || bb.count("iron_sword") > 0;
    let (mut stone_s, mut dirt_s, mut tables, mut furns) = (0usize, 0usize, 0usize, 0usize);
    let mut out = Vec::new();
    for s in &bb.snap.slots {
        if !(0..=35).contains(&s.slot) || s.count <= 0 {
            continue;
        }
        let it = s.item.as_str();
        let drop_it = match it {
            _ if PURE_JUNK.split_whitespace().any(|j| j == it) => true,
            _ if has_bed && it.ends_with("_wool") => true,
            "gravel" => has_flint_kit,
            "cobblestone" | "cobbled_deepslate" | "netherrack" => {
                stone_s += 1;
                stone_s > 2
            }
            "dirt" => {
                dirt_s += 1;
                dirt_s > 1
            }
            "crafting_table" => {
                tables += 1;
                tables > 1
            }
            "furnace" => {
                furns += 1;
                furns > 2
            }
            "wooden_pickaxe" => has_iron_pick,
            "stone_pickaxe" => has_dia_pick,
            "wooden_sword" | "stone_sword" => has_iron_sword,
            "iron_sword" => has_dia_sword,
            "iron_helmet" | "iron_chestplate" | "iron_leggings" | "iron_boots" => worn.contains(it),
            _ => false,
        };
        if drop_it {
            out.push((s.slot, s.item.clone()));
        }
    }
    out
}

/// Dig a safe 3-block-deep open-top pit next to player so tossed junk drops BELOW pickup reach.
/// Tries already-open adjacent faces first, then carves a 1x2 alcove in a safe mineable wall
/// (e.g. tight Netherrack/stone tunnels) so full-inventory pruning never deadlocks underground.
fn dig_sealed_pit(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
) -> Option<(BlockPos, BlockPos, String)> {
    let cap = bb.throwaway_block()?;
    let cur = bb.snap.state.block_pos;
    let safe_carve = |bb: &Blackboard, p: BlockPos| {
        let n = bb.world.name_at(p);
        is_air_like(n)
            || (bb.world.is_safe_break(p)
                && !matches!(n, "obsidian" | "chest" | "furnace" | "crafting_table"))
    };
    for allow_carve in [false, true] {
        for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            let (m0, m1) = (cur.offset(dx, 0, dz), cur.offset(dx, 1, dz));
            if !allow_carve {
                if !is_air_like(bb.world.name_at(m0)) || !is_air_like(bb.world.name_at(m1)) {
                    continue;
                }
            } else if !safe_carve(bb, m0) || !safe_carve(bb, m1) {
                continue;
            }
            let (p1, p2, p3, flr) = (
                cur.offset(dx, -1, dz),
                cur.offset(dx, -2, dz),
                cur.offset(dx, -3, dz),
                cur.offset(dx, -4, dz),
            );
            let ok = [p1, p2, p3].iter().all(|&p| {
                let n = bb.world.name_at(p);
                !is_air_like(n)
                    && bb.world.is_safe_break(p)
                    && !matches!(n, "obsidian" | "chest" | "furnace" | "crafting_table")
            }) && !is_air_like(bb.world.name_at(flr));
            if !ok {
                continue;
            }
            let tb = bb.world.name_at(p1).to_string();
            if let Some(tool) = best_tool_for_block(&tb, &bb.snap.slots) {
                let _ = select_or_swap(ctl, bb, &tool);
            }
            let mut cleared = true;
            for p in [m1, m0, p1, p2, p3] {
                if !is_air_like(bb.world.name_at(p)) {
                    if ctl.break_block(p, 4).is_ok() {
                        bb.world.clear_block(p);
                    } else {
                        cleared = false;
                        break;
                    }
                }
            }
            if cleared {
                return Some((p1, p3, cap));
            }
        }
    }
    None
}

/// Prune clutter into: (1) nearby lava, (2) 3-deep open-top sealed pit, or (3) open-corridor throw.
pub fn prune_clutter(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
    min_free: usize,
) -> CtlResult<usize> {
    if bb.free_slots() >= min_free {
        return Ok(0);
    }
    let trash = choose_trash_slots(bb);
    if trash.is_empty() {
        return Ok(0);
    }
    if bb.snap.state.screen != "playing" && !bb.snap.state.is_dead() {
        let _ = ctl.close_screen();
    }
    let cur = bb.snap.state.block_pos;
    let _ = bb.world.sync_box(ctl, cur, 4, 4);
    let eye = (
        bb.snap.state.pos.0,
        bb.snap.state.pos.1 + 1.62,
        bb.snap.state.pos.2,
    );
    // Only incinerate into EXPOSED lava with clear line-of-sight (never buried lava under obsidian!).
    let lava_opt = bb
        .world
        .find_named(&["lava"], cur, 6.0)
        .into_iter()
        .find(|&lp| {
            lp.dist(cur) >= 1.5
                && is_air_like(bb.world.name_at(lp.offset(0, 1, 0)))
                && bb.world.has_line_of_sight(
                    eye,
                    (lp.x as f64 + 0.5, lp.y as f64 + 1.05, lp.z as f64 + 0.5),
                )
        });
    let pit_opt = if lava_opt.is_none() {
        dig_sealed_pit(ctl, bb)
    } else {
        None
    };
    let aim_target = if let Some(lp) = lava_opt {
        Some((lp.x as f64 + 0.5, lp.y as f64 + 0.7, lp.z as f64 + 0.5))
    } else if let Some((top, _, _)) = &pit_opt {
        // Aim at the far inner lip of the pit (~38 deg pitch) so dropped items arc cleanly into
        // the hole center instead of falling at +77 deg onto our own feet and getting re-picked up!
        let dx = (top.x - cur.x).signum() as f64;
        let dz = (top.z - cur.z).signum() as f64;
        Some((
            top.x as f64 + 0.5 + 0.38 * dx,
            top.y as f64 + 0.85,
            top.z as f64 + 0.5 + 0.38 * dz,
        ))
    } else {
        [(1, 0), (-1, 0), (0, 1), (0, -1)]
            .into_iter()
            .find(|&(dx, dz)| {
                (1..=4).all(|k| {
                    is_air_like(bb.world.name_at(cur.offset(dx * k, 1, dz * k)))
                        && !bb
                            .world
                            .name_at(cur.offset(dx * k, 0, dz * k))
                            .contains("water")
                })
            })
            .map(|(dx, dz)| {
                (
                    cur.x as f64 + (dx * 4) as f64 + 0.5,
                    cur.y as f64 + 1.8,
                    cur.z as f64 + (dz * 4) as f64 + 0.5,
                )
            })
    };
    if lava_opt.is_none() && pit_opt.is_none() && aim_target.is_none() {
        return Ok(0);
    }
    let before_free = bb.free_slots();
    let mut dropped = 0usize;
    for (slot, name) in trash.into_iter().take(10) {
        if (0..=8).contains(&slot) {
            let _ = ctl.select(&(slot + 1).to_string());
        } else if swap_slots(ctl, slot, 6).is_ok() {
            let _ = ctl.select("7");
        } else {
            break;
        }
        if let Some((ax, ay, az)) = aim_target {
            let _ = ctl.look_at(ax, ay, az);
        } else {
            let _ = ctl.look((bb.snap.state.yaw + 180.0) % 360.0, -15.0);
        }
        if ctl.run_raw(&["drop", "all"]).is_ok() {
            dropped += 1;
            println!("[Inventory] Pruned {name} (slot {slot})");
            if dropped == 1 {
                let _ = ctl.run_raw(&["wait", if pit_opt.is_some() { "10" } else { "4" }]);
                let _ = bb.refresh(ctl);
                if bb.free_slots() <= before_free {
                    break;
                }
            }
        }
    }
    if let Some((top, _, cap)) = pit_opt {
        bb.record_trash_drop(top);
        let _ = ctl.run_raw(&["wait", "8"]);
        if select_or_swap(ctl, bb, &cap).unwrap_or(false) {
            let _ = ctl.place(top, Some(&cap), false);
            bb.world.set_block(top, format!("minecraft:{cap}"));
        }
    } else if lava_opt.is_none() && dropped > 0 {
        bb.record_trash_drop(cur);
        let _ = ctl.run_raw(&["move", "back", "0.55"]);
    }
    let _ = bb.refresh(ctl);
    Ok(dropped)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::blackboard::Blackboard;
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
}
