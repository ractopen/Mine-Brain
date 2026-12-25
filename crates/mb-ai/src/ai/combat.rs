//! Tactical Minecraft combat engine: Fight vs Block-Off vs Avoid, headroom-aware jump-crit attacks.

use crate::baritone::AUTO_FIGHT_HOSTILES;
use crate::types::strip_mc_prefix;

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

    // Unshielded & unarmored guard: never melee-charge zombies/skeletons without a shield or armor.
    // Wall off close threats if we have blocks, otherwise keep distance until Iron Age shield/armor.
    if !has_shield && armor_pieces == 0 {
        return if has_blocks && closest_dist <= 5.5 {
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

pub use super::combat_exec::*;
