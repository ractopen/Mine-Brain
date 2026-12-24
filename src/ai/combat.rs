//! Tactical Minecraft combat engine: Fight vs Block-Off vs Avoid, headroom-aware jump-crit attacks.

use crate::baritone::AUTO_FIGHT_HOSTILES;
use crate::ctl::CtlClient;
use crate::runlog::record_event;
use crate::tasks::NON_SOLID;
use crate::tools::pick_best_tool_in_hotbar;
use crate::types::{BlockPos, InventorySlot, strip_mc_prefix};
use std::time::Duration;

/// Mobs that should NEVER be blindly melee-rushed (prefer avoid/flee or shield-block).
pub const AVOID_ONLY_MOBS: &[&str] = &["creeper", "warden", "creaking", "ghast"];

/// Ranged/explosive threats that warrant an instant directional shield raise when offhand has a shield.
pub const RANGED_OR_BLAST_THREATS: &[&str] = &[
    "skeleton", "stray", "bogged", "pillager", "blaze", "creeper",
];

/// Building blocks usable for emergency mob block-off walls.
pub const BLOCK_OFF_ITEMS: &[&str] = &[
    "cobblestone",
    "cobbled_deepslate",
    "dirt",
    "netherrack",
    "oak_planks",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CombatAction {
    /// Attack (jump-crit if headroom at y+2 is clear, otherwise full-charge melee).
    CritFight,
    /// Place a solid block barrier between player and mob (outnumbered or narrow choke).
    BlockOff,
    /// Avoid/reposition without engaging (unarmed, low HP, or creeper/warden).
    Avoid,
}

/// Compute weighted threat of all mobs within 16m aggro/pathfinding sight vs player combat power
/// (HP, weapon tier, armor pieces, offhand shield). Accounts for mobs that have spotted us and are closing in.
pub fn evaluate_tactical_threat(
    nearby_mobs: &[(&str, f64)],
    hp: f64,
    weapon: Option<&str>,
    armor_pieces: usize,
    has_shield: bool,
    has_blocks: bool,
) -> CombatAction {
    if nearby_mobs.is_empty() {
        return CombatAction::Avoid;
    }

    let mut total_threat: f64 = 0.0;
    let mut unshielded_creeper_close = false;
    let mut closest_dist = 999.0_f64;

    for &(raw_mob, dist) in nearby_mobs {
        let mob = strip_mc_prefix(raw_mob);
        if dist > 16.0 {
            continue;
        }
        closest_dist = closest_dist.min(dist);
        let prox = if dist <= 6.0 {
            1.25
        } else if dist <= 11.0 {
            1.0
        } else {
            0.7
        };
        let base = match mob {
            "warden" => 200.0,
            "creeper" => {
                if !has_shield && dist <= 13.0 {
                    unshielded_creeper_close = true;
                }
                if has_shield { 16.0 } else { 60.0 }
            }
            "skeleton" | "stray" | "bogged" | "blaze" | "wither_skeleton" => {
                if has_shield {
                    14.0
                } else {
                    36.0
                }
            }
            "witch" | "vindicator" | "hoglin" | "piglin_brute" => 48.0,
            "zombie" | "husk" | "drowned" | "zombie_villager" | "spider" | "cave_spider"
            | "silverfish" => 18.0,
            _ => 0.0,
        };
        total_threat += base * prox;
    }

    if total_threat <= 0.1 || unshielded_creeper_close {
        // Creeper blast-block + backpedal is handled by the caller.
        return CombatAction::Avoid;
    }

    let weapon_power = match weapon.map(strip_mc_prefix) {
        Some(w) if w.starts_with("netherite_") => 34.0,
        Some(w) if w.starts_with("diamond_") => 30.0,
        Some(w) if w.starts_with("iron_") => 24.0,
        Some(w) if w.starts_with("stone_") || w.starts_with("copper_") => 16.0,
        Some(w) if w.starts_with("wooden_") || w.starts_with("golden_") => 8.0,
        _ => 0.0,
    };
    if weapon_power <= 0.0 {
        return if has_blocks && hp <= 14.0 && closest_dist <= 4.5 {
            CombatAction::BlockOff
        } else {
            CombatAction::Avoid
        };
    }

    let hp_scale = (hp / 20.0).clamp(0.1, 1.0);
    let armor_power = (armor_pieces.min(4) as f64) * 8.0;
    let shield_power = if has_shield { 25.0 } else { 0.0 };
    let player_power = (10.0 + weapon_power + armor_power + shield_power) * hp_scale;

    if hp > 10.0 && player_power >= total_threat * 1.15 {
        CombatAction::CritFight
    } else if has_blocks && closest_dist <= 5.5 {
        CombatAction::BlockOff
    } else {
        CombatAction::Avoid
    }
}

/// Decide whether to `CritFight`, `BlockOff`, or `Avoid` based on gear, armor pieces worn, HP, mob type, and crowd count.
/// When naked (`armor_pieces == 0`), refuses to melee unless completely cornered with blocks (uses `BlockOff`/`Avoid` instead).
pub fn decide_combat_action(
    mob: &str,
    hp: f64,
    has_weapon: bool,
    armor_pieces: usize,
    hostiles_near: usize,
    has_blocks: bool,
) -> CombatAction {
    let clean = strip_mc_prefix(mob);
    if AVOID_ONLY_MOBS.contains(&clean) {
        return CombatAction::Avoid;
    }
    if !has_weapon {
        return if has_blocks && hp <= 14.0 {
            CombatAction::BlockOff
        } else {
            CombatAction::Avoid
        };
    }
    // Naked / unarmored rule: avoid fighting multiple mobs or ranged skeletons; only fight lone melee at high HP.
    if armor_pieces == 0
        && (hostiles_near >= 2
            || matches!(
                clean,
                "skeleton" | "stray" | "bogged" | "blaze" | "witch" | "wither_skeleton"
            )
            || hp <= 14.0)
    {
        return if has_blocks {
            CombatAction::BlockOff
        } else {
            CombatAction::Avoid
        };
    }
    if hp <= 10.0 {
        return if has_blocks {
            CombatAction::BlockOff
        } else {
            CombatAction::Avoid
        };
    }
    if hostiles_near >= 3 && has_blocks {
        return CombatAction::BlockOff;
    }
    if AUTO_FIGHT_HOSTILES.contains(&clean) {
        CombatAction::CritFight
    } else {
        CombatAction::Avoid
    }
}

/// Check whether `player_pos + (0, 2, 0)` is clear air so a jump-crit achieves falling velocity.
/// Jumping in a 2-block-tall ceiling bumps your head and wastes hunger without triggering a critical hit.
pub fn has_crit_headroom(ctl: &dyn CtlClient, player_pos: BlockPos) -> bool {
    let above_head = BlockPos {
        x: player_pos.x,
        y: player_pos.y + 2,
        z: player_pos.z,
    };
    let foot = ctl.block(player_pos).unwrap_or_default();
    if foot == "water" || foot == "flowing_water" || foot == "ladder" || foot == "vine" {
        return false;
    }
    let blk = ctl.block(above_head).unwrap_or_default();
    NON_SOLID.contains(&blk.as_str()) && blk != "water" && blk != "flowing_water"
}

/// Place a 1x2 emergency block barrier 1 step toward `(mob_x, mob_z)` to block off an attacker or horde.
pub fn try_block_off(
    ctl: &dyn CtlClient,
    player: BlockPos,
    mob_pos: (f64, f64, f64),
    slots: &[InventorySlot],
) -> bool {
    let Some(block_item) = BLOCK_OFF_ITEMS.iter().find(|&&b| {
        slots
            .iter()
            .any(|s| (0..=8).contains(&s.slot) && s.item == b && s.count >= 2)
    }) else {
        return false;
    };
    let dx = (mob_pos.0 - player.x as f64).signum() as i32;
    let dz = (mob_pos.2 - player.z as f64).signum() as i32;
    let (bx, bz) = if (mob_pos.0 - player.x as f64).abs() >= (mob_pos.2 - player.z as f64).abs() {
        (player.x + dx, player.z)
    } else {
        (player.x, player.z + dz)
    };
    let p1 = BlockPos {
        x: bx,
        y: player.y,
        z: bz,
    };
    let p2 = BlockPos {
        x: bx,
        y: player.y + 1,
        z: bz,
    };
    let r1 = ctl.place(p1, Some(block_item), false).is_ok();
    let r2 = ctl.place(p2, Some(block_item), false).is_ok();
    r1 || r2
}

/// Face `target_pos` and raise offhand shield (`mouse right down`) for `hold_ms` milliseconds to absorb
/// incoming arrows, fireballs, melee swings, or creeper blasts, then release cleanly.
pub fn raise_shield_against(
    ctl: &dyn CtlClient,
    mob_name: &str,
    target_pos: (f64, f64, f64),
    hold_ms: u64,
) {
    let _ = ctl.look_at(target_pos.0, target_pos.1 + 1.0, target_pos.2);
    if ctl.run_raw(&["mouse", "right", "down"]).is_ok() {
        record_event(
            ctl,
            "shield_block",
            format!("Raised shield against '{mob_name}' for {hold_ms}ms"),
        );
        std::thread::sleep(Duration::from_millis(hold_ms));
        let _ = ctl.run_raw(&["mouse", "right", "up"]);
    }
}

/// Check if player currently has a `shield` equipped in offhand (`504`).
pub fn has_shield_equipped(ctl: &dyn CtlClient) -> bool {
    ctl.inventory()
        .ok()
        .and_then(|(_, _, offhand)| offhand)
        .as_deref()
        == Some("shield")
}

/// Perform up to 2 headroom-aware jump-crit strikes if mob is within melee reach (`<= 3.4m`),
/// raising the offhand shield during weapon cooldown (zero DPS loss!), then finish with `ctl.hunt(mob_id, 20)`.
pub fn engage_crit_or_hunt(
    ctl: &dyn CtlClient,
    mob_id: &str,
    mob_name: &str,
    mob_pos: (f64, f64, f64),
    dist: f64,
    player_pos: BlockPos,
    weapon: &str,
) -> Result<(), String> {
    let shielded = has_shield_equipped(ctl);
    if shielded && RANGED_OR_BLAST_THREATS.contains(&strip_mc_prefix(mob_name)) && dist > 3.4 {
        // Block the opening arrow/fireball volley before closing distance!
        raise_shield_against(ctl, mob_name, mob_pos, 650);
    }

    let _ = ctl.select(weapon);
    let can_crit = dist <= 3.4 && has_crit_headroom(ctl, player_pos);
    if can_crit {
        record_event(
            ctl,
            "crit_attack",
            format!(
                "Jump-crit opening on '{mob_name}' id={mob_id} ({dist:.1}m, headroom=clear, shield={shielded})"
            ),
        );
        for _ in 0..2 {
            let _ = ctl.look_at(mob_pos.0, mob_pos.1 + 1.0, mob_pos.2);
            let _ = ctl.run_raw(&["key", "space", "down"]);
            std::thread::sleep(Duration::from_millis(240));
            let _ = ctl.run_raw(&["key", "space", "up"]);
            // Strike on the downward fall arc for 1.5x critical damage.
            let _ = ctl.attack(Some(mob_id));
            if shielded {
                // Raise shield during the 550ms attack recharge so we block counter-hits with zero DPS loss!
                let _ = ctl.run_raw(&["mouse", "right", "down"]);
                std::thread::sleep(Duration::from_millis(520));
                let _ = ctl.run_raw(&["mouse", "right", "up"]);
                std::thread::sleep(Duration::from_millis(60));
            } else {
                std::thread::sleep(Duration::from_millis(580));
            }
        }
    }
    // Finish off any remaining HP & collect drops.
    match ctl.hunt(mob_id, 20) {
        Ok(_) => {
            let _ = ctl.collect(6);
            Ok(())
        }
        Err(e) => {
            // If jump-crits already killed the mob, hunt returns "not found" -> treat as success!
            let msg = e.to_string();
            if msg.contains("not found") || msg.contains("gone") {
                let _ = ctl.collect(6);
                Ok(())
            } else {
                Err(msg)
            }
        }
    }
}

/// Count how many hostile mobs are within `radius` blocks at roughly the same Y level.
pub fn count_hostiles_nearby(ctl: &dyn CtlClient, player_y: f64, radius: f64) -> usize {
    let Ok(ents) = ctl.entities(radius.ceil() as i32 + 2) else {
        return 0;
    };
    let Some(arr) = ents.get("entities").and_then(|x| x.as_array()) else {
        return 0;
    };
    arr.iter()
        .filter(|e| {
            if e.get("kind").and_then(|x| x.as_str()) != Some("mob") {
                return false;
            }
            let t = e
                .get("type")
                .and_then(|x| x.as_str())
                .map(strip_mc_prefix)
                .unwrap_or("");
            if !AUTO_FIGHT_HOSTILES.contains(&t) && !AVOID_ONLY_MOBS.contains(&t) {
                return false;
            }
            let d = e.get("distance").and_then(|x| x.as_f64()).unwrap_or(999.0);
            let y_ok = e
                .get("pos")
                .and_then(|p| p.as_array())
                .and_then(|a| a.get(1))
                .and_then(|v| v.as_f64())
                .map(|my| (my - player_y).abs() <= 3.5)
                .unwrap_or(true);
            d <= radius && y_ok
        })
        .count()
}

/// Helper to check whether inventory has a usable weapon in hotbar (`0..8`).
pub fn best_hotbar_weapon(slots: &[InventorySlot]) -> Option<String> {
    pick_best_tool_in_hotbar(slots, "sword")
        .or_else(|| pick_best_tool_in_hotbar(slots, "axe"))
        .map(str::to_string)
}
