//! World-keyed risk-gated natural structure chest pre-scan & selective looter (`max_distance: 80m`).

use crate::action::{break_block_cached, navigate_step_blocking};
use crate::blackboard::Blackboard;
use crate::inventory::organize_and_pin;
use mb_protocol::client::HorizonClient;
use mb_protocol::types::{BlockPos, CtlResult, strip_mc_prefix};
use mb_world::blocks::{is_air_like, is_liquid};
use mb_world::rules::{COOKED_FOODS, RAW_MEATS};
use serde_json::Value;

const STRUCTURE_PROBES: &[&str] = &[
    "minecraft:ruined_portal",
    "#minecraft:village",
    "minecraft:shipwreck",
];

const USEFUL_EXACT: &str = "diamond emerald iron_ingot iron_nugget gold_ingot gold_nugget \
    gold_block obsidian flint_and_steel flint fire_charge bucket water_bucket coal charcoal \
    torch stick ender_pearl blaze_rod golden_apple enchanted_golden_apple hay_block shield bow \
    arrow lapis_lazuli crafting_table furnace string feather";

const USEFUL_SUFFIXES: &str =
    "_pickaxe _sword _axe _shovel _helmet _chestplate _leggings _boots _log _planks _bed _wool";

pub fn is_useful_loot(raw: &str) -> bool {
    let it = strip_mc_prefix(raw);
    COOKED_FOODS.contains(&it)
        || RAW_MEATS.contains(&it)
        || USEFUL_EXACT.split_whitespace().any(|w| w == it)
        || USEFUL_SUFFIXES.split_whitespace().any(|s| it.ends_with(s))
}

pub fn parse_locate_coords(raw: &str) -> Option<(i32, i32)> {
    let mut rest = raw;
    while let Some(open) = rest.find('[') {
        rest = &rest[open + 1..];
        if let Some(close) = rest.find(']') {
            let parts: Vec<&str> = rest[..close].split(',').map(str::trim).collect();
            if parts.len() == 3 {
                if let (Ok(x), Ok(z)) = (parts[0].parse::<i32>(), parts[2].parse::<i32>()) {
                    return Some((x, z));
                }
            }
        }
    }
    None
}

fn is_chest_low_risk(bb: &Blackboard, chest: BlockPos) -> bool {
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

pub(crate) fn read_container_slots(ctl: &dyn HorizonClient) -> Vec<(i32, String)> {
    let mut out = Vec::new();
    let v = ctl.run_raw(&["menu"]).ok();
    if let Some(arr) = v.and_then(|x| x.get("slots").and_then(Value::as_array).cloned()) {
        for s in arr {
            let Some(sid) = s.get("slot").and_then(Value::as_i64) else {
                continue;
            };
            if sid < 300 && s.get("is_player").and_then(Value::as_bool) != Some(false) {
                continue;
            }
            if let Some(it) = s.get("item").and_then(Value::as_str) {
                if !it.is_empty() && it != "air" && it != "minecraft:air" {
                    out.push((sid as i32, strip_mc_prefix(it).to_string()));
                }
            }
        }
    }
    out
}

fn loot_chest(ctl: &dyn HorizonClient, bb: &mut Blackboard, chest: BlockPos) -> CtlResult<usize> {
    let wid = bb.world_id().to_string();
    if bb.run_state.is_chest_looted(&wid, chest) {
        return Ok(0);
    }
    if !navigate_step_blocking(ctl, bb, chest, 2, 28)? {
        return Ok(0);
    }
    // Sync ground-truth 13x9x13 voxels around `chest` before checking TNT/pressure plates/spawners!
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

/// Deposit surplus backup tools/materials into a protected base stash chest (never stashes active kit).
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
            if bb.wood_plank_equivalents() < 8 {
                return Ok(0);
            }
            if crate::craft::craft_recipe(ctl, bb, "chest").is_err() {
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

/// Withdraw protected backup items from the nearest non-empty stash chest after an expired/lava death.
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

/// Pre-scan local chunks & low-risk Overworld structures within `max_dist` (80m), world-keyed.
pub fn prescan_and_loot(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
    max_dist: i32,
) -> CtlResult<usize> {
    if !bb.snap.state.is_overworld() {
        return Ok(0);
    }
    let wid = bb.world_id().to_string();
    let cur = bb.snap.state.block_pos;
    if bb
        .run_state
        .world(&wid)
        .scanned_origins
        .iter()
        .any(|&(ox, oz)| (ox - cur.x).abs() <= 48 && (oz - cur.z).abs() <= 48)
    {
        return Ok(0);
    }
    let mut total = 0usize;
    for kind in ["chest", "barrel"] {
        for c in ctl
            .find_block(kind, 40)
            .unwrap_or_default()
            .into_iter()
            .take(4)
        {
            total += loot_chest(ctl, bb, c)?;
        }
    }
    if bb.cheat_locate {
        let mut best: Option<(i32, &str, i32, i32)> = None;
        for &sid in STRUCTURE_PROBES {
            if let Ok(v) = ctl.command(&format!("locate structure {sid}")) {
                if let Some((sx, sz)) = parse_locate_coords(&v.to_string()) {
                    let d = ((sx - cur.x) as f64).hypot((sz - cur.z) as f64) as i32;
                    if d <= max_dist && best.is_none_or(|(bd, _, _, _)| d < bd) {
                        best = Some((d, sid, sx, sz));
                    }
                }
            }
        }
        if let Some((d, sid, sx, sz)) = best {
            println!("[Loot] Low-risk {sid} {d}m away at ({sx},{sz}); routing...");
            if navigate_step_blocking(ctl, bb, BlockPos::new(sx, cur.y.max(63), sz), 10, 50)? {
                for kind in ["chest", "barrel"] {
                    for c in ctl
                        .find_block(kind, 24)
                        .unwrap_or_default()
                        .into_iter()
                        .take(4)
                    {
                        total += loot_chest(ctl, bb, c)?;
                    }
                }
            }
        }
    }
    bb.run_state
        .world_mut(&wid)
        .scanned_origins
        .push((cur.x, cur.z));
    bb.save_run_state();
    Ok(total)
}

fn is_valuable_drop(name: &str) -> bool {
    name.ends_with("_pickaxe")
        || name.ends_with("_axe")
        || name.ends_with("_sword")
        || name.ends_with("_boots")
        || name.ends_with("_chestplate")
        || matches!(
            name,
            "iron_ingot"
                | "raw_iron"
                | "diamond"
                | "obsidian"
                | "bucket"
                | "water_bucket"
                | "flint"
                | "flint_and_steel"
                | "shield"
                | "coal"
                | "blaze_rod"
                | "ender_pearl"
                | "ender_eye"
                | "crafting_table"
                | "furnace"
                | "cooked_mutton"
                | "cooked_beef"
                | "cooked_porkchop"
                | "bread"
        )
}

/// Opportunistically pick up valuable dropped items (including drops that slid on ice).
pub fn pickup_nearby_valuables(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
    max_dist: f64,
) -> CtlResult<bool> {
    if bb.free_slots() < 2
        || bb
            .nearest_entity(
                &["zombie", "skeleton", "creeper", "spider", "polar_bear"],
                8.0,
            )
            .is_some()
    {
        return Ok(false);
    }
    let Some(drop) = bb
        .snap
        .entities
        .iter()
        .filter(|e| e.kind == "item" && e.distance <= max_dist && is_valuable_drop(&e.mob_type))
        .min_by(|a, b| a.distance.total_cmp(&b.distance))
        .cloned()
    else {
        return Ok(false);
    };
    let pos = BlockPos::from_f64(drop.pos.0, drop.pos.1, drop.pos.2);
    if !bb.world.is_hazard_at(pos) {
        let _ = navigate_step_blocking(ctl, bb, pos, 1, 8);
        let _ = bb.refresh(ctl);
        return Ok(true);
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_locate_coords_inside_json_chat_array() {
        let json = r#"{"chat":["The nearest minecraft:fortress is at [320, ~, 144] (347 blocks away)"],"ok":true}"#;
        assert_eq!(parse_locate_coords(json), Some((320, 144)));
        assert_eq!(
            parse_locate_coords(
                "The nearest minecraft:river is at [-14, 70, 109] (101 blocks away)"
            ),
            Some((-14, 109))
        );
    }
}
