//! Sealed 3-deep trash burial pit, lava incinerator, and safe open-corridor clutter pruning.

use crate::blackboard::Blackboard;
use crate::inventory::{select_or_swap, swap_slots};
use mb_protocol::client::HorizonClient;
use mb_protocol::types::{BlockPos, CtlResult};
use mb_world::blocks::is_air_like;
use mb_world::rules::best_tool_for_block;
use std::collections::HashSet;

const PURE_JUNK: &str = "tuff diorite granite andesite calcite deepslate leaf_litter wheat_seeds \
    rotten_flesh poisonous_potato spider_eye oak_sapling birch_sapling spruce_sapling \
    dark_oak_sapling acacia_sapling jungle_sapling cherry_sapling wildflowers bush \
    raw_copper copper_ingot cinnabar";

pub fn choose_trash_slots(bb: &Blackboard) -> Vec<(i32, String)> {
    let worn: HashSet<&str> = bb
        .snap
        .armor
        .iter()
        .filter_map(|(_, it)| it.as_deref())
        .collect();
    let in_danger_dim = bb.snap.state.is_nether() || bb.snap.state.is_end();
    let has_bed = bb.has_any_bed();
    let has_flint_kit = bb.count("flint_and_steel") > 0 || bb.count("flint") >= 2;
    let has_dia_pick = bb.snap.slots.iter().any(|s| {
        s.count > 0
            && (s.item == "netherite_pickaxe" || (s.item == "diamond_pickaxe" && s.damage < 1150))
    });
    let has_iron_pick = has_dia_pick || bb.count("iron_pickaxe") > 0;
    let has_dia_sword = bb.count("diamond_sword") > 0 || bb.count("netherite_sword") > 0;
    let has_iron_sword = has_dia_sword || bb.count("iron_sword") > 0;
    let cobble_stacks = bb
        .snap
        .slots
        .iter()
        .filter(|s| {
            (0..=35).contains(&s.slot)
                && s.count > 0
                && matches!(s.item.as_str(), "cobblestone" | "cobbled_deepslate")
        })
        .count();
    let cobble_keep = if in_danger_dim { 3 } else { 2 };
    let netherrack_keep = if cobble_stacks >= 1 {
        if in_danger_dim { 1 } else { 0 }
    } else if in_danger_dim {
        3
    } else {
        2
    };

    let (mut cobble_s, mut nether_s, mut dirt_s, mut tables, mut furns, mut stone_picks) =
        (0usize, 0usize, 0usize, 0usize, 0usize, 0usize);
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
            "cobblestone" | "cobbled_deepslate" => {
                cobble_s += 1;
                cobble_s > cobble_keep
            }
            "netherrack" => {
                nether_s += 1;
                nether_s > netherrack_keep
            }
            "dirt" => {
                dirt_s += 1;
                dirt_s > if in_danger_dim { 0 } else { 1 }
            }
            "crafting_table" => {
                tables += 1;
                tables > 1
            }
            "furnace" => {
                furns += 1;
                furns > 2
            }
            // Conserve at least 1 healthy stone_pickaxe as a netherrack/soft-stone backup!
            "wooden_pickaxe" => has_iron_pick,
            "stone_pickaxe" => {
                stone_picks += 1;
                has_dia_pick && (stone_picks > 1 || s.damage >= 120)
            }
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
    if bb.snap.state.user_takeover_active || bb.free_slots() >= min_free {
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
            let _ = crate::verify::verify_place(ctl, bb, top, &cap, None, false, false);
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
    use mb_protocol::types::InventorySlot;

    #[test]
    fn nether_pruning_keeps_building_blocks_and_conserves_stone_pickaxe() {
        let mut bb = Blackboard::new(true, 10.0);
        bb.snap.state.dimension = "minecraft:the_nether".into();
        let slot = |s, item: &str, count, damage| InventorySlot {
            slot: s,
            item: item.into(),
            count,
            damage,
        };
        bb.snap.slots = vec![
            slot(1, "diamond_pickaxe", 1, 10),
            slot(2, "stone_pickaxe", 1, 20),
            slot(5, "cobblestone", 64, 0),
            slot(9, "cobblestone", 64, 0),
            slot(10, "cobblestone", 64, 0),
            slot(11, "netherrack", 64, 0),
            slot(12, "netherrack", 64, 0),
        ];
        let slots: Vec<i32> = choose_trash_slots(&bb)
            .into_iter()
            .map(|(s, _)| s)
            .collect();
        assert!(!slots.contains(&2), "must keep healthy stone_pickaxe");
        assert!(!slots.contains(&5) && !slots.contains(&9) && !slots.contains(&10));
        assert!(slots.contains(&12));
    }
}
