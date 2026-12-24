//! Nearby-hostile discovery for the Baritone monitor loop.

use crate::ctl::CtlClient;
use crate::types::strip_mc_prefix;
use std::time::Instant;

/// Hostile mobs that trigger automatic pause -> sword equip -> `horizon-ctl hunt` -> resume when nearby.
pub const AUTO_FIGHT_HOSTILES: &[&str] = &[
    "zombie",
    "husk",
    "drowned",
    "zombie_villager",
    "skeleton",
    "stray",
    "bogged",
    "wither_skeleton",
    "spider",
    "cave_spider",
    "silverfish",
    "endermite",
    "witch",
    "slime",
    "magma_cube",
    "blaze",
    "phantom",
    "pillager",
    "vindicator",
    "hoglin",
    "zoglin",
];

/// Scan nearby entities and return `(entity_id, mob_type, distance, pos)` for the closest reachable hostile mob.
/// Filters out mobs separated vertically by `> 3.5` blocks (e.g. inside a sealed cave below/above).
#[allow(clippy::type_complexity)]
pub fn find_nearby_hostile(
    ctl: &dyn CtlClient,
    player_y: f64,
    max_dist: f64,
    skip_ids: &std::collections::HashMap<String, Instant>,
) -> Option<(String, String, f64, (f64, f64, f64))> {
    let ents = ctl.entities(max_dist.ceil() as i32 + 2).ok()?;
    let arr = ents.get("entities").and_then(|x| x.as_array())?;
    #[allow(clippy::type_complexity)]
    let mut best: Option<(String, String, f64, (f64, f64, f64))> = None;
    for e in arr {
        if e.get("kind").and_then(|x| x.as_str()) != Some("mob") {
            continue;
        }
        let raw_type = e.get("type").and_then(|x| x.as_str()).unwrap_or("");
        let clean = strip_mc_prefix(raw_type);
        if !AUTO_FIGHT_HOSTILES.contains(&clean) && !crate::combat::AVOID_ONLY_MOBS.contains(&clean)
        {
            continue;
        }
        let id = e.get("id").and_then(|x| {
            x.as_i64()
                .map(|n| n.to_string())
                .or_else(|| x.as_str().map(str::to_string))
        })?;
        if let Some(&until) = skip_ids.get(&id)
            && Instant::now() < until
        {
            continue;
        }
        let mut mpos = (0.0, player_y, 0.0);
        if let Some(pos) = e.get("pos").and_then(|x| x.as_array())
            && pos.len() >= 3
        {
            mpos = (
                pos[0].as_f64().unwrap_or(0.0),
                pos[1].as_f64().unwrap_or(player_y),
                pos[2].as_f64().unwrap_or(0.0),
            );
            if (mpos.1 - player_y).abs() > 3.5 {
                continue;
            }
        }
        let dist = e.get("distance").and_then(|x| x.as_f64()).unwrap_or(999.0);
        if dist <= max_dist && best.as_ref().is_none_or(|(_, _, bd, _)| dist < *bd) {
            best = Some((id, clean.to_string(), dist, mpos));
        }
    }
    best
}
