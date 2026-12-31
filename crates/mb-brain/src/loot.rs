//! World-keyed risk-gated natural structure chest pre-scan & selective looter (`max_distance: 80m`).

use crate::blackboard::Blackboard;
use crate::loot_chest::loot_chest;
use crate::nav::navigate_step_blocking;
use mb_protocol::client::HorizonClient;
use mb_protocol::types::{BlockPos, CtlResult, strip_mc_prefix};
use mb_world::rules::{COOKED_FOODS, RAW_MEATS};

pub use crate::loot_chest::{deposit_surplus_to_stash, withdraw_from_stash};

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
