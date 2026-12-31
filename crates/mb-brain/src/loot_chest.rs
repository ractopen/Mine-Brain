//! Container slot parsing (`parse_menu_slots` with Horizon `stack.item` + flat fallback),
//! risk-gated chest looting, and protected base stash deposit/withdraw.

use crate::action::{break_block_cached, navigate_step_blocking};
use crate::blackboard::Blackboard;
use crate::combat::is_bastion_interact_safe;
use crate::inventory::organize_and_pin;
use crate::loot::is_useful_loot;
use mb_protocol::client::HorizonClient;
use mb_protocol::parse::parse_menu_slots;
use mb_protocol::types::{BlockPos, CtlResult};
use mb_world::blocks::{is_air_like, is_liquid};
use mb_world::rules::COOKED_FOODS;
use serde_json::Value;

fn is_chest_low_risk(bb: &Blackboard, chest: BlockPos) -> bool {
    if bb.snap.state.is_nether() && !is_bastion_interact_safe(bb, chest) {
        return false;
    }
    for dx in -5..=5 {
        for dy in -3..=3 {
            for dz in -5..=5 {
                let p = chest.offset(dx, dy, dz);
                let b = bb.world.name_at(p);
                if matches!(b, "tnt" | "spawner" | "trial_spawner" | "tripwire_hook")
                    || b.ends_with("_pressure_plate")
                {
                    return false;
                }
                if b.contains("lava") && p.dist(chest) <= 3.5 {
                    return false;
                }
            }
        }
    }
    if is_liquid(bb.world.name_at(chest.offset(0, 1, 0))) {
        return false;
    }
    let bad_mobs = bb
        .snap
        .entities
        .iter()
        .filter(|e| {
            let dx = e.pos.0 - chest.x as f64;
            let dz = e.pos.2 - chest.z as f64;
            dx.hypot(dz) <= 12.0
                && matches!(
                    e.mob_type.as_str(),
                    "creeper"
                        | "pillager"
                        | "vindicator"
                        | "evoker"
                        | "witch"
                        | "drowned"
                        | "zombie"
                        | "skeleton"
                )
        })
        .count();
    bad_mobs == 0
}

/// Read open container slots via `mb_protocol::parse::parse_menu_slots`, supporting both
/// Horizon 26.4.1 `{"slot": N, "stack": {"item": ..., "count": N}}` and flat slot shapes while
/// excluding player inventory slots (`is_player: true`).
pub fn read_container_slots(ctl: &dyn HorizonClient) -> Vec<(i32, String)> {
    let Ok(v) = ctl.run_raw(&["menu"]) else {
        return Vec::new();
    };
    let raw_arr = v.get("slots").and_then(Value::as_array);
    let has_is_player_flag =
        raw_arr.is_some_and(|a| a.iter().any(|s| s.get("is_player").is_some()));
    let container_size = v
        .get("container_size")
        .or_else(|| v.get("size"))
        .and_then(Value::as_i64)
        .map(|n| n as i32);

    parse_menu_slots(&v)
        .into_iter()
        .filter(|s| {
            if s.count <= 0 {
                return false;
            }
            if has_is_player_flag {
                let is_player = raw_arr
                    .and_then(|a| {
                        a.iter().find(|raw| {
                            raw.get("slot").and_then(Value::as_i64) == Some(s.slot as i64)
                        })
                    })
                    .and_then(|raw| raw.get("is_player").and_then(Value::as_bool));
                return is_player == Some(false) || (s.slot >= 300 && is_player != Some(true));
            }
            container_size.is_none_or(|sz| s.slot < sz || s.slot >= 300)
        })
        .map(|s| (s.slot, s.item))
        .collect()
}

pub(crate) fn loot_chest(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
    chest: BlockPos,
) -> CtlResult<usize> {
    let wid = bb.world_id().to_string();
    if bb.run_state.is_chest_looted(&wid, chest) {
        return Ok(0);
    }
    if !navigate_step_blocking(ctl, bb, chest, 2, 28)? {
        return Ok(0);
    }
    let _ = bb.world.sync_box(ctl, chest, 6, 4);
    if !is_chest_low_risk(bb, chest) {
        return Ok(0);
    }
    let above = chest.offset(0, 1, 0);
    if !is_air_like(bb.world.name_at(above)) && !is_liquid(bb.world.name_at(above)) {
        let _ = break_block_cached(ctl, bb, above, 4);
    }
    if ctl.interact(chest, None).is_err() {
        return Ok(0);
    }
    let mut taken = 0usize;
    for (sid, item) in read_container_slots(ctl) {
        if is_useful_loot(&item) && ctl.click_slot(sid, false, true).is_ok() {
            taken += 1;
        }
    }
    let _ = ctl.close_screen();
    bb.run_state.mark_chest_looted(&wid, chest);
    bb.save_run_state();
    if taken > 0 {
        let _ = bb.refresh(ctl);
        let _ = organize_and_pin(ctl, bb);
        println!(
            "[Loot] Looted {taken} stack(s) at ({},{},{})",
            chest.x, chest.y, chest.z
        );
    }
    Ok(taken)
}

/// Deposit surplus backup tools/materials into a protected base stash chest.
pub fn deposit_surplus_to_stash(ctl: &dyn HorizonClient, bb: &mut Blackboard) -> CtlResult<usize> {
    if bb.snap.state.is_nether() || bb.snap.state.is_end() {
        return Ok(0);
    }
    let has_dia_pick = bb.count("diamond_pickaxe") > 0;
    let has_dia_sword = bb.count("diamond_sword") > 0;
    let mut surplus: Vec<(i32, String, i32)> = Vec::new();
    let mut kept_cooked = 0i32;
    for s in &bb.snap.slots {
        if !(0..=35).contains(&s.slot) || s.count <= 0 {
            continue;
        }
        let it = s.item.as_str();
        let is_surplus = (has_dia_pick && matches!(it, "iron_pickaxe" | "stone_pickaxe"))
            || (has_dia_sword && matches!(it, "iron_sword" | "stone_sword"))
            || (it == "diamond" && has_dia_pick && has_dia_sword && s.count >= 1)
            || (it == "iron_ingot" && bb.count("iron_ingot") >= 6)
            || (it == "gold_ingot" && bb.has_item_or_equipped("golden_boots") && s.count >= 4)
            || (it == "obsidian"
                && bb.count("obsidian") >= 16
                && s.count <= bb.count("obsidian") - 10)
            || (COOKED_FOODS.contains(&it) && {
                kept_cooked += s.count;
                kept_cooked > 16 && s.count <= kept_cooked - 16
            });
        if is_surplus {
            surplus.push((s.slot, s.item.clone(), s.count));
        }
    }
    if surplus.is_empty() {
        return Ok(0);
    }
    let wid = bb.world_id().to_string();
    let cur = bb.snap.state.block_pos;
    let dim = bb.snap.state.dimension.clone();
    let existing = bb
        .run_state
        .world(&wid)
        .chests
        .iter()
        .filter(|c| c.label == "stash" && c.dimension == dim)
        .map(|c| BlockPos::from_array(c.pos))
        .find(|p| p.dist(cur) <= 24.0);
    let cpos = if let Some(p) = existing {
        if !navigate_step_blocking(ctl, bb, p, 2, 16)? {
            return Ok(0);
        }
        p
    } else {
        if bb.count("chest") == 0 {
            if bb.wood_plank_equivalents() < 8
                || crate::craft::craft_recipe(ctl, bb, "chest").is_err()
            {
                return Ok(0);
            }
            let _ = bb.refresh(ctl);
        }
        let Ok(p) = crate::craft::place_station_spot(ctl, bb, "chest") else {
            return Ok(0);
        };
        p
    };
    let _ = bb.refresh(ctl);
    if ctl.interact(cpos, None).is_err() {
        return Ok(0);
    }
    let mut stored = std::collections::BTreeMap::new();
    let mut moved = 0usize;
    for (slot, item, cnt) in surplus {
        if ctl.click_slot(slot, false, true).is_ok() {
            *stored.entry(item).or_insert(0) += cnt;
            moved += 1;
        }
    }
    let _ = ctl.close_screen();
    if moved > 0 {
        let w = bb.run_state.world_mut(&wid);
        if let Some(rec) = w
            .chests
            .iter_mut()
            .find(|c| c.label == "stash" && c.pos == cpos.as_array() && c.dimension == dim)
        {
            for (k, v) in stored {
                *rec.items.entry(k).or_insert(0) += v;
            }
        } else {
            w.chests.push(mb_protocol::run_state::ChestRecord {
                pos: cpos.as_array(),
                dimension: dim,
                label: "stash".into(),
                items: stored,
            });
        }
        bb.run_state.mark_chest_looted(&wid, cpos);
        bb.save_run_state();
        let _ = bb.refresh(ctl);
        println!(
            "[Stash] Stored {moved} backup stack(s) in chest at ({},{},{})",
            cpos.x, cpos.y, cpos.z
        );
    }
    Ok(moved)
}

/// Withdraw protected backup items from the nearest non-empty stash chest.
pub fn withdraw_from_stash(ctl: &dyn HorizonClient, bb: &mut Blackboard) -> CtlResult<usize> {
    let wid = bb.world_id().to_string();
    let cur = bb.snap.state.block_pos;
    let dim = bb.snap.state.dimension.clone();
    let target = bb
        .run_state
        .world(&wid)
        .chests
        .iter()
        .filter(|c| c.label == "stash" && !c.items.is_empty() && c.dimension == dim)
        .map(|c| BlockPos::from_array(c.pos))
        .filter(|p| p.dist(cur) <= 300.0)
        .min_by(|a, b| a.dist2(cur).total_cmp(&b.dist2(cur)));
    let Some(cpos) = target else {
        return Ok(0);
    };
    let nav_s = ((cur.dist(cpos) * 0.75) as u64).clamp(30, 120);
    println!(
        "[Stash] Retrieving protected backup gear from chest at ({},{},{})",
        cpos.x, cpos.y, cpos.z
    );
    if !navigate_step_blocking(ctl, bb, cpos, 2, nav_s)? {
        return Ok(0);
    }
    let above = cpos.offset(0, 1, 0);
    if !is_air_like(bb.world.name_at(above)) && !is_liquid(bb.world.name_at(above)) {
        let _ = break_block_cached(ctl, bb, above, 4);
    }
    if ctl.interact(cpos, None).is_err() {
        return Ok(0);
    }
    let mut taken = 0usize;
    for (sid, _) in read_container_slots(ctl) {
        if ctl.click_slot(sid, false, true).is_ok() {
            taken += 1;
        }
    }
    let _ = ctl.close_screen();
    if let Some(rec) = bb
        .run_state
        .world_mut(&wid)
        .chests
        .iter_mut()
        .find(|c| c.label == "stash" && c.pos == cpos.as_array() && c.dimension == dim)
    {
        rec.items.clear();
    }
    bb.save_run_state();
    let _ = bb.refresh(ctl);
    let _ = organize_and_pin(ctl, bb);
    println!("[Stash] Withdrew {taken} backup stack(s)");
    Ok(taken)
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use mb_protocol::MockClient;
    use serde_json::json;

    #[test]
    fn reads_horizon_menu_stack_slots() {
        let mock = MockClient::default();
        mock.set_response(
            "menu",
            json!({
                "slots": [
                    {"slot": 0, "is_player": false, "stack": {"item": "minecraft:iron_ingot", "count": 5}},
                    {"slot": 1, "is_player": false, "stack": {"item": "minecraft:obsidian", "count": 3}},
                    {"slot": 27, "is_player": true, "stack": {"item": "minecraft:dirt", "count": 64}}
                ]
            }),
        );
        let got = read_container_slots(&mock);
        assert_eq!(got, vec![(0, "iron_ingot".into()), (1, "obsidian".into())]);
    }
}
