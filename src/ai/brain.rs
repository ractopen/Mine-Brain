//! 3-Layer Game-AI Brain (`src/brain.rs`):
//! - Hardline Minecraft game rules loaded from `rules/minecraft_26_3.json`
//! - Single-poll `Blackboard` snapshot
//! - Layer-1 Reflex Arbiter (Preemptive Flee / Shield / Creeper Evade / Eat)
//! - Layer-2 Utility Scorer (Fight vs BlockOff vs Flee + Adaptive Combat Learning)

use crate::types::{InventorySlot, strip_mc_prefix};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HarvestRule {
    pub blocks: Vec<String>,
    pub tool_kind: String,
    pub min_tier: String,
    #[serde(default)]
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MobProfile {
    pub sight_m: f64,
    pub threat: f64,
    pub shielded_threat: f64,
    pub ranged_or_blast: bool,
    pub avoid_only: bool,
    #[serde(default)]
    pub counter: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReflexThresholds {
    pub min_hp_abort: f64,
    pub eat_food_at: i32,
    pub eat_hp_at: f64,
    pub creeper_evade_dist: f64,
    pub creeper_ambush_dist: f64,
    pub win_power_ratio: f64,
    pub flee_power_ratio: f64,
    pub nether_evaporates_water: bool,
    pub piglin_pacify_armor: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GameRules {
    pub schema_version: u32,
    pub mc_version: String,
    pub tool_tiers: HashMap<String, u8>,
    pub harvest_rules: Vec<HarvestRule>,
    pub mob_profiles: HashMap<String, MobProfile>,
    pub reflex_thresholds: ReflexThresholds,
}

impl GameRules {
    /// Load hardline rules from `rules/mc-26.3/rules.json` (checks `./rules`, exe sibling, and crate dir).
    pub fn load_default() -> Result<Self, String> {
        let rel = "rules/mc-26.3/rules.json";
        let candidates = [
            PathBuf::from(rel),
            std::env::current_exe()
                .ok()
                .and_then(|p| p.parent().map(|d| d.join(rel)))
                .unwrap_or_default(),
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(rel),
        ];
        for p in candidates {
            if p.is_file() {
                let raw =
                    fs::read_to_string(&p).map_err(|e| format!("read {}: {e}", p.display()))?;
                return serde_json::from_str(&raw)
                    .map_err(|e| format!("parse {}: {e}", p.display()));
            }
        }
        Err(format!("{rel} not found"))
    }

    pub fn tier_rank(&self, tier_name: &str) -> u8 {
        self.tool_tiers.get(tier_name).copied().unwrap_or(0)
    }

    /// Return the highest pickaxe tier currently present in inventory (`0..35`).
    pub fn best_inventory_pickaxe_tier(&self, slots: &[InventorySlot]) -> u8 {
        let mut best = 0u8;
        for s in slots {
            if let Some(prefix) = s.item.strip_suffix("_pickaxe") {
                best = best.max(self.tier_rank(prefix));
            }
        }
        best
    }

    /// HARDLINE LAW CHECK: Verify whether current inventory is legally allowed to harvest `block`.
    /// Prevents ever mining `diamond_ore` with wood/stone, `iron_ore` with wood, `obsidian` without diamond, etc.
    pub fn check_can_harvest(&self, block: &str, slots: &[InventorySlot]) -> Result<(), String> {
        let clean = strip_mc_prefix(block);
        let Some(rule) = self
            .harvest_rules
            .iter()
            .find(|r| r.blocks.iter().any(|b| b == clean))
        else {
            return Ok(());
        };
        let req_rank = self.tier_rank(&rule.min_tier);
        if req_rank == 0 || rule.tool_kind != "pickaxe" {
            return Ok(());
        }
        let have_rank = self.best_inventory_pickaxe_tier(slots);
        if have_rank < req_rank {
            return Err(format!(
                "HARDLINE RULE BLOCKED: cannot harvest '{clean}' (requires {}_pickaxe, tier {req_rank}; inventory best tier={have_rank}) — {}",
                rule.min_tier, rule.reason
            ));
        }
        Ok(())
    }
}

/// Layer-1 Reflex Arbiter decision when mobs are within 16m sight/aggro range.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReflexDecision {
    /// No imminent threat — continue Layer-3 goal.
    ContinueGoal,
    /// Immediate blast/ranged shield block or creeper foot-block + backpedal.
    ImmediateEvade { mob: String },
    /// We are clearly outmatched (`player_power < threat * flee_ratio`) -> LEAVE IMMEDIATELY (`/b invert` / sprint away)!
    LeaveImmediately { reason: String },
    /// Seal corridor with blocks before retreating/healing.
    BlockOff { mob: String },
    /// We can cleanly win (`player_power >= threat * win_ratio`) -> engage with jump-crit + shield!
    EngageWin { mob: String },
}

/// Per-mob adaptive combat multiplier (`0.75`..`1.6`) learned from past wins/losses.
pub fn learned_threat_multiplier(wins: u32, losses: u32) -> f64 {
    let raw = 1.0 + (losses as f64 * 0.2) - (wins as f64 * 0.05);
    raw.clamp(0.75, 1.60)
}

/// Layer-1 Reflex Arbiter: Evaluates whether to `EngageWin`, `BlockOff`, `LeaveImmediately`, or `ImmediateEvade`
/// using hardline mob profiles from `rules/minecraft_26_3.json` + adaptive win/loss memory.
#[allow(clippy::too_many_arguments)]
pub fn arbitrate_combat_reflex(
    rules: &GameRules,
    nearby_mobs: &[(&str, f64)],
    hp: f64,
    weapon: Option<&str>,
    armor_pieces: usize,
    has_shield: bool,
    has_blocks: bool,
    mob_history: &HashMap<String, (u32, u32)>,
) -> ReflexDecision {
    if nearby_mobs.is_empty() {
        return ReflexDecision::ContinueGoal;
    }

    let mut total_threat = 0.0_f64;
    let mut closest_mob: Option<(&str, f64)> = None;
    let mut creeper_close = false;
    let mut creeper_ambush = false;

    for &(raw_mob, dist) in nearby_mobs {
        let mob = strip_mc_prefix(raw_mob);
        let Some(prof) = rules.mob_profiles.get(mob) else {
            continue;
        };
        if dist > prof.sight_m.min(18.0) {
            continue;
        }
        if closest_mob.is_none_or(|(_, cd)| dist < cd) {
            closest_mob = Some((mob, dist));
        }
        if mob == "creeper" && !has_shield {
            if dist <= rules.reflex_thresholds.creeper_evade_dist {
                creeper_close = true;
            }
            if dist <= rules.reflex_thresholds.creeper_ambush_dist {
                creeper_ambush = true;
            }
        }
        let prox = if dist <= 6.0 {
            1.25
        } else if dist <= 11.0 {
            1.0
        } else {
            0.7
        };
        let base = if has_shield {
            prof.shielded_threat
        } else {
            prof.threat
        };
        let (wins, losses) = mob_history.get(mob).copied().unwrap_or((0, 0));
        total_threat += base * prox * learned_threat_multiplier(wins, losses);
    }

    let Some((lead_mob, lead_dist)) = closest_mob else {
        return ReflexDecision::ContinueGoal;
    };

    if creeper_close {
        return ReflexDecision::ImmediateEvade {
            mob: "creeper".into(),
        };
    }
    if creeper_ambush {
        return ReflexDecision::LeaveImmediately {
            reason: "unshielded creeper within ambush range alongside mobs".into(),
        };
    }

    let weapon_power = match weapon.map(strip_mc_prefix) {
        Some(w) if w.starts_with("netherite_") => 34.0,
        Some(w) if w.starts_with("diamond_") => 30.0,
        Some(w) if w.starts_with("iron_") => 24.0,
        Some(w) if w.starts_with("stone_") || w.starts_with("copper_") => 16.0,
        Some(w) if w.starts_with("wooden_") || w.starts_with("golden_") => 8.0,
        _ => 0.0,
    };
    let hp_scale = (hp / 20.0).clamp(0.1, 1.0);
    let armor_power = (armor_pieces.min(4) as f64) * 8.0;
    let shield_power = if has_shield { 25.0 } else { 0.0 };
    let player_power = (10.0 + weapon_power + armor_power + shield_power) * hp_scale;

    // Can we take them on cleanly?
    let lead_avoid_only = rules
        .mob_profiles
        .get(lead_mob)
        .map(|p| p.avoid_only)
        .unwrap_or(false);

    if !lead_avoid_only
        && weapon_power > 0.0
        && hp > 10.0
        && lead_dist <= 6.5
        && player_power >= total_threat * rules.reflex_thresholds.win_power_ratio
    {
        return ReflexDecision::EngageWin {
            mob: lead_mob.into(),
        };
    }

    // Outmatched! Leave immediately if threat overwhelms our power.
    if player_power < total_threat * rules.reflex_thresholds.flee_power_ratio || weapon_power <= 0.0
    {
        if has_blocks && lead_dist <= 4.5 && hp <= 12.0 {
            return ReflexDecision::BlockOff {
                mob: lead_mob.into(),
            };
        }
        return ReflexDecision::LeaveImmediately {
            reason: format!(
                "outmatched (power={player_power:.0} < threat={total_threat:.0} vs {lead_mob}@{lead_dist:.1}m)"
            ),
        };
    }

    if has_blocks && lead_dist <= 5.5 {
        ReflexDecision::BlockOff {
            mob: lead_mob.into(),
        }
    } else {
        ReflexDecision::ContinueGoal
    }
}
