//! Horizon-Native natural structure pre-scan and risk-gated chest looter.
//!
//! Runs right after stone tools are crafted (`01_stone_bootstrap`): quickly scans loaded chunks
//! for natural chests/barrels and (when cheat-locate is enabled) probes nearby high-value
//! Overworld structures (`ruined_portal`, `village`, `shipwreck`, `desert_pyramid`, etc.),
//! scores each candidate's live risk (traps, spawners, lava, underwater drowning, hostiles),
//! and selectively loots only chests at or below the caller's allowed `RiskLevel`.

use super::horizon_native::is_air_like;
use super::horizon_path::native_navigate_to;
use super::horizon_portal_build::box_around;
use super::storage::{RiskLevel, read_open_container_slots};
use crate::baritone::locate_structure;
use crate::ctl::{CtlClient, CtlResult};
use crate::inventory::organize_inventory;
use crate::runlog::record_event;
use crate::tools::FOODS;
use crate::types::{BlockPos, strip_mc_prefix};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

const STRUCTURE_PROBES: &[(&str, RiskLevel)] = &[
    ("minecraft:ruined_portal", RiskLevel::Low),
    ("#minecraft:village", RiskLevel::Low),
    ("minecraft:shipwreck", RiskLevel::Low),
    ("minecraft:desert_pyramid", RiskLevel::Medium),
    ("minecraft:pillager_outpost", RiskLevel::High),
];

const HIGH_RISK_MOBS: &[&str] = &[
    "creeper",
    "pillager",
    "vindicator",
    "evoker",
    "witch",
    "warden",
    "ravager",
    "drowned",
];

const STD_HOSTILES: &[&str] = &["zombie", "skeleton", "spider", "husk", "stray", "bogged"];

#[derive(Debug, Default, Serialize, Deserialize)]
struct LootCache {
    looted_chests: HashSet<(i32, i32, i32)>,
    scanned_origins: Vec<(i32, i32)>,
}

fn cache_path() -> PathBuf {
    std::env::var("MINEBRAIN_LOOT_CACHE")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("/tmp/minebrain_loot_cache.json"))
}

fn load_cache() -> LootCache {
    fs::read_to_string(cache_path())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_cache(c: &LootCache) {
    if let Ok(raw) = serde_json::to_string_pretty(c) {
        let _ = fs::write(cache_path(), raw);
    }
}

/// Pure, unit-testable loot item filter: only takes genuinely valuable/useful survival items
/// so natural chests never clog inventory with rotten flesh, seeds, or junk.
pub fn is_useful_loot(raw_item: &str) -> bool {
    let it = strip_mc_prefix(raw_item);
    if FOODS.contains(&it) {
        return true;
    }
    matches!(
        it,
        "diamond"
            | "emerald"
            | "iron_ingot"
            | "iron_nugget"
            | "gold_ingot"
            | "gold_nugget"
            | "gold_block"
            | "obsidian"
            | "flint_and_steel"
            | "flint"
            | "fire_charge"
            | "bucket"
            | "water_bucket"
            | "coal"
            | "charcoal"
            | "torch"
            | "stick"
            | "ender_pearl"
            | "blaze_rod"
            | "golden_apple"
            | "enchanted_golden_apple"
            | "golden_carrot"
            | "bread"
            | "apple"
            | "hay_block"
            | "shield"
            | "bow"
            | "arrow"
            | "lapis_lazuli"
            | "crafting_table"
            | "furnace"
    ) || it.ends_with("_pickaxe")
        || it.ends_with("_sword")
        || it.ends_with("_axe")
        || it.ends_with("_shovel")
        || it.ends_with("_helmet")
        || it.ends_with("_chestplate")
        || it.ends_with("_leggings")
        || it.ends_with("_boots")
        || it.ends_with("_log")
        || it.ends_with("_planks")
        || it.ends_with("_bed")
        || it.ends_with("_wool")
}

/// Live environmental risk score around a chest (traps, spawners, lava, water, nearby hostiles).
pub fn assess_chest_risk(ctl: &dyn CtlClient, chest: BlockPos) -> RiskLevel {
    let mut risk = RiskLevel::Low;
    if let Ok(world) = box_around(ctl, chest, 6, 4) {
        for (&p, blk) in &world {
            if matches!(
                blk.as_str(),
                "tnt" | "stone_pressure_plate" | "tripwire_hook" | "spawner" | "trial_spawner"
            ) {
                return RiskLevel::High;
            }
            if blk.contains("lava") && chest.dist2(p) <= 9.0 {
                risk = risk.max(RiskLevel::Medium);
            }
        }
        let above = BlockPos {
            y: chest.y + 1,
            ..chest
        };
        if world.get(&above).is_some_and(|b| b.contains("water")) {
            risk = risk.max(RiskLevel::Medium);
        }
    }
    if let Ok(ents) = ctl.entities(24) {
        let mut std_count = 0usize;
        for e in ents {
            let name = strip_mc_prefix(&e.kind);
            let dx = e.pos.0 - (chest.x as f64 + 0.5);
            let dy = e.pos.1 - (chest.y as f64 + 0.5);
            let dz = e.pos.2 - (chest.z as f64 + 0.5);
            if dx * dx + dy * dy + dz * dz > 196.0 {
                continue;
            }
            if HIGH_RISK_MOBS.contains(&name) {
                return RiskLevel::High;
            }
            if STD_HOSTILES.contains(&name) {
                std_count += 1;
            }
        }
        if std_count >= 2 {
            return RiskLevel::High;
        }
        if std_count == 1 {
            risk = risk.max(RiskLevel::Medium);
        }
    }
    risk
}

fn loot_single_chest(
    ctl: &dyn CtlClient,
    chest: BlockPos,
    max_risk: RiskLevel,
    min_hp: f64,
    cache: &mut LootCache,
) -> CtlResult<usize> {
    let key = (chest.x, chest.y, chest.z);
    if cache.looted_chests.contains(&key) {
        return Ok(0);
    }
    let risk = assess_chest_risk(ctl, chest);
    if risk > max_risk {
        println!(
            "[LootScan] Skipping chest ({},{},{}) — live risk {:?} > allowed {:?}",
            chest.x, chest.y, chest.z, risk, max_risk
        );
        return Ok(0);
    }
    if !native_navigate_to(ctl, chest, 2, 35, min_hp)? {
        return Ok(0);
    }
    if assess_chest_risk(ctl, chest) > max_risk {
        return Ok(0);
    }
    // Clear 1 occluding block directly above chest if solid (chests cannot open with a solid block above).
    let above = BlockPos {
        y: chest.y + 1,
        ..chest
    };
    if let Ok(blk) = ctl.block(above)
        && !is_air_like(&blk)
        && !blk.contains("water")
        && !blk.contains("lava")
    {
        let _ = ctl.break_block(above);
    }
    let _ = ctl.interact(chest);
    let mut opened = false;
    for _ in 0..15 {
        if ctl.screen().map(|s| s != "playing").unwrap_or(false) {
            opened = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(80));
    }
    if !opened {
        return Ok(0);
    }
    let slots = read_open_container_slots(ctl);
    let mut taken = 0usize;
    for (sid, item, count) in slots {
        if is_useful_loot(&item) && ctl.click_slot(sid, true, false).is_ok() {
            taken += count.max(1) as usize;
            std::thread::sleep(Duration::from_millis(45));
        }
    }
    let _ = ctl.close_screen();
    cache.looted_chests.insert(key);
    save_cache(cache);
    if taken > 0 {
        let _ = organize_inventory(ctl);
        println!(
            "[LootScan] Looted {taken} useful item(s) from natural chest ({},{},{})",
            chest.x, chest.y, chest.z
        );
        record_event(
            ctl,
            "structure_loot",
            format!(
                "Looted {taken} item(s) at ({},{},{})",
                chest.x, chest.y, chest.z
            ),
        );
    }
    Ok(taken)
}

/// Pre-scan loaded chunks + optional `/locate structure` probes and loot risk-approved chests.
pub fn prescan_and_loot_structures(
    ctl: &dyn CtlClient,
    max_risk: RiskLevel,
    max_distance: i32,
    cheat_locate: bool,
    timeout_s: u64,
    min_hp: f64,
) -> CtlResult<usize> {
    let st = ctl.state()?;
    if !st.dimension.contains("overworld") {
        return Ok(0);
    }
    let start = Instant::now();
    let deadline = Duration::from_secs(timeout_s.max(20));
    let mut cache = load_cache();
    let cur = st.block_pos;
    if cache
        .scanned_origins
        .iter()
        .any(|&(ox, oz)| (ox - cur.x).abs() <= 48 && (oz - cur.z).abs() <= 48)
    {
        return Ok(0);
    }
    let mut total_taken = 0usize;
    // 1. Instant local chest/barrel scan within loaded chunks (zero-cheat).
    let mut local_chests = Vec::new();
    for kind in ["chest", "barrel"] {
        if let Ok(hits) = ctl.find_block(kind, 48) {
            local_chests.extend(hits);
        }
    }
    local_chests.sort_by_key(|p| (cur.dist2(*p) * 10.0) as i64);
    for c in local_chests.into_iter().take(4) {
        if start.elapsed() >= deadline {
            break;
        }
        total_taken += loot_single_chest(ctl, c, max_risk, min_hp, &mut cache)?;
    }
    // 2. Fast `/locate structure` pre-scan for close, risk-approved natural structures.
    if cheat_locate && start.elapsed() < deadline {
        let mut best: Option<(i32, &str, i32, i32)> = None;
        for &(struct_id, base_risk) in STRUCTURE_PROBES {
            if base_risk > max_risk {
                continue;
            }
            if let Ok(Some((sx, _, sz))) = locate_structure(ctl, struct_id) {
                let dx = (sx - cur.x) as f64;
                let dz = (sz - cur.z) as f64;
                let hdist = (dx * dx + dz * dz).sqrt() as i32;
                if hdist <= max_distance && best.is_none_or(|(bd, _, _, _)| hdist < bd) {
                    best = Some((hdist, struct_id, sx, sz));
                }
            }
        }
        if let Some((hdist, struct_id, sx, sz)) = best {
            println!(
                "[LootScan] Found low-risk {struct_id} {hdist}m away at ({sx}, {sz}); routing to loot..."
            );
            let rem = deadline.saturating_sub(start.elapsed()).as_secs().min(60);
            if native_navigate_to(
                ctl,
                BlockPos {
                    x: sx,
                    y: cur.y.max(63),
                    z: sz,
                },
                10,
                rem,
                min_hp,
            )? {
                for kind in ["chest", "barrel"] {
                    for c in ctl
                        .find_block(kind, 24)
                        .unwrap_or_default()
                        .into_iter()
                        .take(4)
                    {
                        if start.elapsed() >= deadline {
                            break;
                        }
                        total_taken += loot_single_chest(ctl, c, max_risk, min_hp, &mut cache)?;
                    }
                }
            }
        } else {
            println!(
                "[LootScan] Pre-scan clear: no {:?}-risk structures within {max_distance}m.",
                max_risk
            );
        }
    }
    cache.scanned_origins.push((cur.x, cur.z));
    save_cache(&cache);
    Ok(total_taken)
}

#[cfg(test)]
mod tests {
    use super::is_useful_loot;

    #[test]
    fn loot_filter_keeps_valuables_and_drops_junk() {
        assert!(is_useful_loot("minecraft:obsidian"));
        assert!(is_useful_loot("golden_boots"));
        assert!(is_useful_loot("flint_and_steel"));
        assert!(is_useful_loot("bread"));
        assert!(!is_useful_loot("rotten_flesh"));
        assert!(!is_useful_loot("wheat_seeds"));
        assert!(!is_useful_loot("poisonous_potato"));
    }
}
