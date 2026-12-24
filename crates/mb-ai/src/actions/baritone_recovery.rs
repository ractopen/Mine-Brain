//! Stuck-vs-reset and death-recovery decisions plus recovery actions.

use super::baritone::*;
use crate::ctl::{CtlClient, CtlResult};
use crate::runlog::record_event;
use crate::types::BlockPos;
use std::time::{Duration, Instant};

/// Outcome of evaluating whether to dig/pillar out when stuck vs intentionally resetting/respawning.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StuckDecision {
    Unstick {
        est_unstuck_s: u64,
    },
    ResetFaster {
        est_unstuck_s: u64,
        est_regear_s: u64,
    },
}

/// Compare estimated time to dig/pillar out of a stuck trap vs re-gearing from spawn.
/// Never recommends resetting when holding valuable mid/late-game items (iron+, diamond, obsidian, rods, pearls, eyes).
pub fn evaluate_stuck_vs_reset(
    has_pickaxe: bool,
    building_blocks: i32,
    blocks_to_escape: i32,
    has_valuable_gear: bool,
) -> StuckDecision {
    if has_valuable_gear {
        let sec_per_blk = if has_pickaxe { 1.2 } else { 7.5 };
        return StuckDecision::Unstick {
            est_unstuck_s: (blocks_to_escape.max(1) as f64 * sec_per_blk).ceil() as u64,
        };
    }
    let est_regear_s = 55; // 00_get_wood + 01_stone_bootstrap takes ~55s cleanly
    let est_unstuck_s = if building_blocks >= blocks_to_escape {
        (blocks_to_escape.max(1) as f64 * 1.1).ceil() as u64
    } else if has_pickaxe {
        (blocks_to_escape.max(1) as f64 * 1.5).ceil() as u64
    } else {
        (blocks_to_escape.max(1) as f64 * 7.5).ceil() as u64
    };
    if est_unstuck_s > est_regear_s + 20 {
        StuckDecision::ResetFaster {
            est_unstuck_s,
            est_regear_s,
        }
    } else {
        StuckDecision::Unstick { est_unstuck_s }
    }
}

/// Outcome of the smart death-loot recovery evaluator.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecoveryDecision {
    Recover { est_travel_s: u64 },
    Skip { reason: &'static str },
}

/// Evaluate whether death loot is actually worth recovering vs clearing the death waypoint and re-gearing.
/// Accounts for: lava/fire/void/cactus destruction, TNT/secondary blast risk, 300s despawn timer,
/// deep-cave vertical depth (`y < 0`), and lost gear value.
pub fn evaluate_death_recovery(
    spawn_pos: BlockPos,
    death_pos: BlockPos,
    death_msg: &str,
    elapsed_s: u64,
    lost_valuable_gear: bool,
) -> RecoveryDecision {
    let msg = death_msg.to_lowercase();
    if msg.contains("lava")
        || msg.contains("burned")
        || msg.contains("flames")
        || msg.contains("fire")
        || msg.contains("out of the world")
        || msg.contains("void")
        || msg.contains("cactus")
    {
        return RecoveryDecision::Skip {
            reason: "items destroyed by lava/fire/void/cactus",
        };
    }
    if msg.contains("tnt") || msg.contains("intentional game design") {
        return RecoveryDecision::Skip {
            reason: "items destroyed by TNT/bed explosion",
        };
    }
    if !lost_valuable_gear {
        return RecoveryDecision::Skip {
            reason: "only basic tools lost; faster to re-gear cleanly",
        };
    }
    let horiz = (spawn_pos.x - death_pos.x).abs() + (spawn_pos.z - death_pos.z).abs();
    let vert_drop = (spawn_pos.y - death_pos.y).max(0);
    // Deep caves (y < 0) require tunneling + tool durability when naked (~1.8s per vertical block).
    let est_travel_s = ((horiz as f64 / 4.2) + (vert_drop as f64 * 1.8)).ceil() as u64;
    if elapsed_s + est_travel_s >= 270 {
        return RecoveryDecision::Skip {
            reason: "would despawn before arrival (300s limit)",
        };
    }
    if death_pos.y < 0 && horiz + vert_drop > 110 {
        return RecoveryDecision::Skip {
            reason: "deep underground cave too risky/slow to recover naked",
        };
    }
    RecoveryDecision::Recover { est_travel_s }
}

impl BaritoneClient {
    /// Clear BOTH Baritone's auto-created `death` waypoints (`/b wp clear death`) AND Mors's red-beam
    /// `deathN` waypoints (`.waypoint remove <name>`).
    pub fn clear_death_waypoints(&self, ctl: &dyn CtlClient) {
        let _ = self.exec(ctl, "wp clear death");
        if let Ok(home) = std::env::var("HOME") {
            let mors_wp_dir = std::path::PathBuf::from(home)
                .join(".local/share/horizon/horizon-mods/.horizon-mod-data/mors/waypoints");
            if let Ok(entries) = std::fs::read_dir(&mors_wp_dir) {
                for entry in entries.filter_map(|e| e.ok()) {
                    if let Ok(raw) = std::fs::read_to_string(entry.path()) {
                        for line in raw.lines() {
                            let name = line.split('\t').next().unwrap_or("").trim();
                            if name.starts_with("death") {
                                let _ = ctl.chat(&format!(".waypoint remove {name}"));
                            }
                        }
                    }
                }
            }
        }
        record_event(ctl, "wp_clear", "Cleared Baritone + Mors death waypoints");
    }

    /// Auto-respawn and decide whether to sprint back to `death_pos` using `evaluate_death_recovery()`
    /// (checks lava/void/TNT destruction, 300s despawn timer, deep-cave risk, and gear value).
    /// Always clears Baritone `death` waypoints when skipped or finished.
    pub fn recover_from_death(
        &self,
        ctl: &dyn CtlClient,
        death_pos: BlockPos,
        death_msg: &str,
        elapsed_s: u64,
        lost_valuable_gear: bool,
    ) -> CtlResult<bool> {
        let _ = self.stop(ctl);
        ctl.respawn()?;
        std::thread::sleep(Duration::from_millis(600));
        let spawn = ctl.state()?.block_pos;
        match evaluate_death_recovery(spawn, death_pos, death_msg, elapsed_s, lost_valuable_gear) {
            RecoveryDecision::Skip { reason } => {
                println!(
                    "[DeathRecovery] Skipping recovery for ({},{},{}) — {reason}. Clearing death waypoints.",
                    death_pos.x, death_pos.y, death_pos.z
                );
                record_event(ctl, "recovery_skip", reason);
                self.clear_death_waypoints(ctl);
                return Ok(false);
            }
            RecoveryDecision::Recover { est_travel_s } => {
                println!(
                    "[DeathRecovery] Respawned at ({},{},{}); recovering ({},{},{}) (est ~{est_travel_s}s)...",
                    spawn.x, spawn.y, spawn.z, death_pos.x, death_pos.y, death_pos.z
                );
            }
        }
        let _ = self.exec(ctl, "set avoidance true");
        let _ = self.exec(ctl, "set mobAvoidanceCoefficient 5.0");
        let _ = self.exec(ctl, "set allowBreak false");
        let _ = self.exec(ctl, "set allowPlace true");
        self.goto_xyz(ctl, death_pos)?;
        let start = Instant::now();
        let mut recovered = false;
        while start.elapsed() < Duration::from_secs(90) {
            let st = ctl.state()?;
            if st.health <= 0.0 || st.screen.contains("dead") || st.screen.contains("death") {
                break;
            }
            if st.block_pos.manhattan(death_pos) <= 4 {
                recovered = true;
                break;
            }
            std::thread::sleep(Duration::from_secs(1));
        }
        let _ = self.stop(ctl);
        let _ = ctl.collect(12);
        let _ = crate::inventory::organize_inventory(ctl);
        let _ = self.exec(ctl, "set mobAvoidanceCoefficient 1.5");
        let _ = self.exec(ctl, "set allowBreak true");
        let _ = self.exec(ctl, "set allowPlace true");
        self.clear_death_waypoints(ctl);
        Ok(recovered)
    }
}
