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
    let open = raw.find('[')?;
    let close = raw[open + 1..].find(']')? + open + 1;
    let parts: Vec<&str> = raw[open + 1..close].split(',').map(str::trim).collect();
    if parts.len() != 3 {
        return None;
    }
    Some((parts[0].parse().ok()?, parts[2].parse().ok()?))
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

fn read_container_slots(ctl: &dyn HorizonClient) -> Vec<(i32, String)> {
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
