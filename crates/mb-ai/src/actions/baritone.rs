//! Baritone native-mod bridge over `horizon-ctl` (`Mors` `/b ...` and `luhnox`/`presto` `#...`).

use crate::combat::{
    BLOCK_OFF_ITEMS, CombatAction, RANGED_OR_BLAST_THREATS, best_hotbar_weapon,
    engage_crit_or_hunt, evaluate_tactical_threat, has_shield_equipped, raise_shield_against,
    try_block_off,
};
use crate::ctl::{CtlClient, CtlError, CtlResult};
use crate::runlog::record_event;
use crate::tools::{FOODS, PICKAXES};
use crate::types::{BlockPos, strip_mc_prefix};
use std::time::{Duration, Instant};

/// Return true if any pickaxe exists in inventory (`0..35`).
pub fn has_any_pickaxe(ctl: &dyn CtlClient) -> bool {
    ctl.inventory()
        .map(|(slots, _, _)| slots.iter().any(|s| PICKAXES.contains(&s.item.as_str())))
        .unwrap_or(false)
}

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

/// Supported Baritone command invocation styles across Horizon native ports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BaritonePrefix {
    /// Mors (`fosoaq/baritone-mors`) and `awake-devel/baritone-rs`: `/b <args>` via `horizon-ctl command`.
    SlashB,
    /// `luhnox/horizon-baritone` and `presto`: `#<args>` via `horizon-ctl chat`.
    Hash,
}

impl BaritonePrefix {
    pub fn parse(s: &str) -> Self {
        match s.trim().to_lowercase().as_str() {
            "#" | "hash" | "luhnox" | "presto" => Self::Hash,
            _ => Self::SlashB,
        }
    }

    pub fn format_command(self, body: &str) -> String {
        let trimmed = body.trim();
        match self {
            Self::SlashB => format!("/b {trimmed}"),
            Self::Hash => format!("#{trimmed}"),
        }
    }
}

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

/// High-level client that drives an in-game Horizon Baritone native mod via `horizon-ctl`.
#[derive(Debug, Clone, Copy)]
pub struct BaritoneClient {
    pub prefix: BaritonePrefix,
}

impl Default for BaritoneClient {
    fn default() -> Self {
        Self {
            prefix: BaritonePrefix::SlashB,
        }
    }
}

impl BaritoneClient {
    pub fn new(prefix: BaritonePrefix) -> Self {
        Self { prefix }
    }

    /// Dispatch a raw Baritone subcommand (e.g. `"mine 16 diamond_ore"` or `"goto 100 64 -200"`).
    pub fn exec(&self, ctl: &dyn CtlClient, body: &str) -> CtlResult<String> {
        let trimmed = body.trim();
        let formatted = self.prefix.format_command(trimmed);
        match self.prefix {
            BaritonePrefix::SlashB => {
                // `horizon-ctl command "b ..."` invokes Horizon's native command hook (`Game::native_command`).
                let cmd = format!("b {trimmed}");
                if ctl.command(&cmd).is_err() {
                    ctl.chat(&formatted)?;
                }
            }
            BaritonePrefix::Hash => {
                ctl.chat(&formatted)?;
            }
        }
        Ok(formatted)
    }

    /// Apply safe, fast survival defaults inside Baritone.
    /// Tunes mining loiter & break penalties for human-speed mining and sleeps 150ms so Baritone commits them.
    pub fn configure_survival(&self, ctl: &dyn CtlClient, legit_mine: bool) -> CtlResult<()> {
        let can_break = has_any_pickaxe(ctl);
        let has_water_bucket = ctl
            .inventory()
            .map(|(slots, _, _)| slots.iter().any(|s| s.item == "water_bucket"))
            .unwrap_or(false);
        let settings = [
            ("allowSprint", "true"),
            ("allowBreak", if can_break { "true" } else { "false" }),
            ("allowPlace", "true"),
            ("allowParkour", "true"),
            ("allowDiagonalAscend", "false"),
            (
                "allowWaterBucketFall",
                if has_water_bucket { "true" } else { "false" },
            ),
            ("maxFallHeightNoWater", "3"),
            ("avoidance", "true"),
            ("autoTool", "true"),
            ("enterPortal", "false"),
            ("antiCheatCompatibility", "false"),
            ("blockBreakAdditionalPenalty", "0.5"),
            ("mineDropLoiterDurationMSThanksLouca", "50"),
            ("legitMine", if legit_mine { "true" } else { "false" }),
        ];
        for (k, v) in settings {
            let _ = self.exec(ctl, &format!("set {k} {v}"));
        }
        std::thread::sleep(Duration::from_millis(150));
        Ok(())
    }

    /// Apply stricter hazard avoidance for the Nether.
    pub fn configure_nether(&self, ctl: &dyn CtlClient) -> CtlResult<()> {
        let settings = [
            ("avoidance", "true"),
            ("mobAvoidanceCoefficient", "2.5"),
            ("allowWaterBucketFall", "false"),
            ("maxFallHeightNoWater", "3"),
            ("allowParkour", "false"),
        ];
        for (k, v) in settings {
            let _ = self.exec(ctl, &format!("set {k} {v}"));
        }
        Ok(())
    }

    pub fn goto_xyz(&self, ctl: &dyn CtlClient, pos: BlockPos) -> CtlResult<String> {
        self.exec(ctl, &format!("goto {} {} {}", pos.x, pos.y, pos.z))
    }

    pub fn goto_xz(&self, ctl: &dyn CtlClient, x: i32, z: i32) -> CtlResult<String> {
        self.exec(ctl, &format!("goto {x} {z}"))
    }

    pub fn goto_block(&self, ctl: &dyn CtlClient, block: &str) -> CtlResult<String> {
        self.exec(ctl, &format!("goto {block}"))
    }

    pub fn mine(
        &self,
        ctl: &dyn CtlClient,
        count: Option<i32>,
        blocks: &[&str],
    ) -> CtlResult<String> {
        let list = blocks.join(" ");
        match count {
            Some(n) if n > 0 => self.exec(ctl, &format!("mine {n} {list}")),
            _ => self.exec(ctl, &format!("mine {list}")),
        }
    }

    pub fn explore(&self, ctl: &dyn CtlClient) -> CtlResult<String> {
        self.exec(ctl, "explore")
    }

    pub fn surface(&self, ctl: &dyn CtlClient) -> CtlResult<String> {
        self.exec(ctl, "surface")
    }

    pub fn farm(&self, ctl: &dyn CtlClient) -> CtlResult<String> {
        self.exec(ctl, "farm")
    }

    pub fn follow_entity(&self, ctl: &dyn CtlClient, entity: &str) -> CtlResult<String> {
        self.exec(ctl, &format!("follow entity {entity}"))
    }

    pub fn pause(&self, ctl: &dyn CtlClient) -> CtlResult<String> {
        self.exec(ctl, "pause")
    }

    pub fn resume(&self, ctl: &dyn CtlClient) -> CtlResult<String> {
        self.exec(ctl, "resume")
    }

    pub fn stop(&self, ctl: &dyn CtlClient) -> CtlResult<String> {
        self.exec(ctl, "stop")
    }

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

    /// Monitor an active Baritone run until `done()` returns true or timeout expires.
    /// Automatically pauses Baritone to eat when hunger or HP drops, then resumes.
    pub fn wait_while<F>(
        &self,
        ctl: &dyn CtlClient,
        timeout_s: u64,
        poll_ms: u64,
        min_hp: f64,
        mut done: F,
    ) -> CtlResult<()>
    where
        F: FnMut(&dyn CtlClient) -> CtlResult<bool>,
    {
        let start = Instant::now();
        let timeout = Duration::from_secs(timeout_s.max(5));
        let step = Duration::from_millis(poll_ms.max(250));
        let mut anchor_xz: Option<(i32, i32)> = None;
        let mut last_inv_total: i32 = ctl
            .inventory()
            .map(|(s, _, _)| s.iter().map(|x| x.count).sum())
            .unwrap_or(0);
        let mut last_hp: Option<f64> = None;
        let mut stall_polls: u32 = 0;
        let mut unstuck_tried = false;
        let mut skip_mobs: std::collections::HashMap<String, Instant> =
            std::collections::HashMap::new();

        loop {
            if done(ctl)? {
                let _ = self.stop(ctl);
                record_event(
                    ctl,
                    "goal_done",
                    format!("Completed in {}s", start.elapsed().as_secs()),
                );
                return Ok(());
            }
            if start.elapsed() >= timeout {
                let _ = self.stop(ctl);
                record_event(
                    ctl,
                    "timeout",
                    format!("Baritone goal timed out after {timeout_s}s"),
                );
                return Err(CtlError(format!(
                    "Baritone goal timed out after {timeout_s}s"
                )));
            }

            let st = ctl.state()?;
            if let Some(prev_hp) = last_hp
                && st.health < prev_hp - 0.1
            {
                record_event(
                    ctl,
                    "player_hurt",
                    format!(
                        "HP dropped {:.1} -> {:.1} (damage {:.1})",
                        prev_hp,
                        st.health,
                        prev_hp - st.health
                    ),
                );
            }
            last_hp = Some(st.health);

            if st.health <= 0.0 || st.screen.contains("dead") || st.screen.contains("death") {
                let _ = self.stop(ctl);
                record_event(ctl, "player_death", "Player died while Baritone was active");
                return Err(CtlError("Player died while Baritone was active".into()));
            }

            // Tactical Threat Engine: Evaluates ALL visible/aggroing mobs within 16m vs player HP/weapon/armor/shield!
            if let Some((mob_id, mob, dist, mpos)) =
                find_nearby_hostile(ctl, st.pos.1, 6.5, &skip_mobs)
            {
                let (slots, armor, _) = ctl.inventory().unwrap_or_default();
                let armor_pieces = armor.iter().filter(|(_, it)| it.is_some()).count();
                let weapon_opt = best_hotbar_weapon(&slots);
                let shielded = has_shield_equipped(ctl);
                let has_blocks = BLOCK_OFF_ITEMS.iter().any(|&b| {
                    slots
                        .iter()
                        .any(|s| (0..=8).contains(&s.slot) && s.item == b && s.count >= 2)
                });

                let mut threat_list: Vec<(String, f64)> = Vec::new();
                if let Ok(ents) = ctl.entities(18)
                    && let Some(arr) = ents.get("entities").and_then(|x| x.as_array())
                {
                    for e in arr {
                        if e.get("kind").and_then(|x| x.as_str()) != Some("mob") {
                            continue;
                        }
                        let y_ok = e
                            .get("pos")
                            .and_then(|p| p.as_array())
                            .and_then(|a| a.get(1))
                            .and_then(|v| v.as_f64())
                            .map(|my| (my - st.pos.1).abs() <= 4.0)
                            .unwrap_or(true);
                        if !y_ok {
                            continue;
                        }
                        let d = e.get("distance").and_then(|x| x.as_f64()).unwrap_or(99.0);
                        if d <= 16.0
                            && let Some(t) = e.get("type").and_then(|x| x.as_str())
                        {
                            threat_list.push((strip_mc_prefix(t).to_string(), d));
                        }
                    }
                }
                let refs: Vec<(&str, f64)> =
                    threat_list.iter().map(|(m, d)| (m.as_str(), *d)).collect();
                let horde = refs.len();
                let rules_opt = crate::brain::GameRules::load_default().ok();
                let reflex = rules_opt.as_ref().map(|r| {
                    crate::brain::arbitrate_combat_reflex(
                        r,
                        &refs,
                        st.health,
                        weapon_opt.as_deref(),
                        armor_pieces,
                        shielded,
                        has_blocks,
                        &std::collections::HashMap::new(),
                    )
                });
                // Layer-1 preemption: any non-ContinueGoal decision cuts short goal-level waits.
                match &reflex {
                    Some(d) if *d != crate::brain::ReflexDecision::ContinueGoal => {
                        crate::tick::request_preempt()
                    }
                    _ => crate::tick::clear_preempt(),
                }
                if let Some(crate::brain::ReflexDecision::LeaveImmediately { reason }) = &reflex {
                    println!(
                        "[Reflex] LEAVE IMMEDIATELY: {reason} -> /b invert (3s) -> restore goal"
                    );
                    record_event(ctl, "reflex_leave", reason.clone());
                    let _ = self.exec(ctl, "invert");
                    for _ in 0..6 {
                        std::thread::sleep(Duration::from_millis(500));
                        if let Ok(cur) = ctl.state()
                            && (cur.health <= 0.0
                                || cur.screen.contains("dead")
                                || cur.screen.contains("death"))
                        {
                            break;
                        }
                    }
                    // Toggle invert a second time so Baritone restores the exact original goal
                    // (GoalInverted{Goal} -> Goal) instead of walking away indefinitely.
                    let _ = self.exec(ctl, "invert");
                    skip_mobs.insert(mob_id, Instant::now() + Duration::from_secs(6));
                    stall_polls = 0;
                    continue;
                }
                let decision = evaluate_tactical_threat(
                    &refs,
                    st.health,
                    weapon_opt.as_deref(),
                    armor_pieces,
                    shielded,
                    has_blocks,
                );

                match decision {
                    CombatAction::CritFight => {
                        let weapon = weapon_opt.unwrap_or_else(|| "stone_sword".into());
                        println!(
                            "[Combat] CritFight ({weapon}) vs '{mob}' (id={mob_id}, {dist:.1}m, horde={horde})"
                        );
                        record_event(
                            ctl,
                            "auto_fight",
                            format!("CritFight ({weapon}) vs '{mob}' id={mob_id} at {dist:.1}m"),
                        );
                        let _ = self.pause(ctl);
                        match engage_crit_or_hunt(
                            ctl,
                            &mob_id,
                            &mob,
                            mpos,
                            dist,
                            st.block_pos,
                            &weapon,
                        ) {
                            Ok(()) => record_event(
                                ctl,
                                "hunt_ok",
                                format!("Defeated '{mob}' id={mob_id}"),
                            ),
                            Err(e) => {
                                record_event(
                                    ctl,
                                    "hunt_err",
                                    format!("Hunt '{mob}' id={mob_id} failed: {e}"),
                                );
                                skip_mobs.insert(mob_id, Instant::now() + Duration::from_secs(15));
                            }
                        }
                        let _ = self.resume(ctl);
                        stall_polls = 0;
                        continue;
                    }
                    CombatAction::BlockOff => {
                        println!(
                            "[Combat] BlockOff vs '{mob}' (HP={:.1}, horde={horde}); placing barrier...",
                            st.health
                        );
                        let _ = self.pause(ctl);
                        let placed = try_block_off(ctl, st.block_pos, mpos, &slots);
                        record_event(
                            ctl,
                            "block_off",
                            format!("Blocked off '{mob}' (placed={placed}, horde={horde})"),
                        );
                        skip_mobs.insert(mob_id, Instant::now() + Duration::from_secs(12));
                        let _ = self.resume(ctl);
                        continue;
                    }
                    CombatAction::Avoid => {
                        // Fast directional shield block OR active Creeper blast-shield + backpedal!
                        if has_shield_equipped(ctl)
                            && RANGED_OR_BLAST_THREATS.contains(&mob.as_str())
                            && ((mob == "creeper" && dist <= 5.0)
                                || (mob != "creeper" && dist <= 12.0))
                        {
                            let hold = if mob == "creeper" { 1500 } else { 700 };
                            println!(
                                "[Combat] Fast Shield Block vs '{mob}' ({dist:.1}m, {hold}ms)!"
                            );
                            let _ = self.pause(ctl);
                            raise_shield_against(ctl, &mob, mpos, hold);
                            let _ = self.resume(ctl);
                            skip_mobs.insert(mob_id, Instant::now() + Duration::from_secs(4));
                            continue;
                        }
                        if mob == "creeper" && dist <= 5.5 {
                            println!(
                                "[Combat] Creeper at {dist:.1}m (no shield)! Placing blast block & backing away..."
                            );
                            let _ = self.pause(ctl);
                            let placed = try_block_off(ctl, st.block_pos, mpos, &slots);
                            let _ = ctl.look_at(mpos.0, mpos.1 + 1.0, mpos.2);
                            let _ = ctl.run_raw(&["move", "back", "1.4"]);
                            record_event(
                                ctl,
                                "creeper_evade",
                                format!(
                                    "Evaded creeper id={mob_id} at {dist:.1}m (blast_block={placed})"
                                ),
                            );
                            let _ = self.resume(ctl);
                            skip_mobs.insert(mob_id, Instant::now() + Duration::from_secs(3));
                            continue;
                        }
                        if dist <= 5.0 {
                            record_event(
                                ctl,
                                "avoid_mob",
                                format!(
                                    "Avoiding '{mob}' id={mob_id} at {dist:.1}m (armed={}, hp={:.1})",
                                    weapon_opt.is_some(),
                                    st.health
                                ),
                            );
                            skip_mobs.insert(mob_id, Instant::now() + Duration::from_secs(8));
                        }
                    }
                }
            }

            if (st.food <= 12 || (st.health <= 14.0 && st.food < 20))
                && let Ok((slots, _, _)) = ctl.inventory()
                && let Some(food) = slots.iter().find(|s| FOODS.contains(&s.item.as_str()))
            {
                record_event(
                    ctl,
                    "auto_eat",
                    format!(
                        "Eating {} (HP={:.1}, Food={})",
                        food.item, st.health, st.food
                    ),
                );
                let _ = self.pause(ctl);
                let _ = ctl.select(&food.item);
                // Eating in Horizon requires holding right-click for ~32 ticks (1.8s), not a single use-item tap!
                let _ = ctl.run_raw(&["mouse", "right", "down"]);
                std::thread::sleep(Duration::from_millis(1850));
                let _ = ctl.run_raw(&["mouse", "right", "up"]);
                let _ = self.resume(ctl);
            }

            if st.health <= min_hp {
                let _ = self.stop(ctl);
                // Place an emergency barrier if a hostile mob is right next to us so we don't die frozen.
                if let Some((_, mob, _, mpos)) =
                    find_nearby_hostile(ctl, st.pos.1, 6.0, &std::collections::HashMap::new())
                    && let Ok((slots, _, _)) = ctl.inventory()
                {
                    let placed = try_block_off(ctl, st.block_pos, mpos, &slots);
                    record_event(
                        ctl,
                        "safety_barrier",
                        format!("Emergency block-off vs '{mob}' (placed={placed})"),
                    );
                }
                record_event(
                    ctl,
                    "safety_stop",
                    format!("HP {:.1} <= {:.1}", st.health, min_hp),
                );
                return Err(CtlError(format!(
                    "Stopped Baritone for safety: HP {:.1} <= {:.1}",
                    st.health, min_hp
                )));
            }

            let cur_inv_total: i32 = ctl
                .inventory()
                .map(|(s, _, _)| s.iter().map(|x| x.count).sum())
                .unwrap_or(last_inv_total);
            let inv_changed = cur_inv_total != last_inv_total;
            last_inv_total = cur_inv_total;

            let near_anchor = anchor_xz
                .map(|(ax, az)| {
                    (st.block_pos.x - ax).abs() <= 1 && (st.block_pos.z - az).abs() <= 1
                })
                .unwrap_or(false);

            if near_anchor && !inv_changed {
                stall_polls += 1;
                // Fail fast after 4s if Baritone immediately rejected the command in chat.
                if stall_polls == 4
                    && let Ok(msgs) = ctl.messages()
                    && let Some(err_line) = msgs.iter().take(4).find(|m| {
                        m.contains("Unable to mine")
                            || m.contains("No path to the goal")
                            || m.contains("Unable to do it")
                    })
                {
                    let _ = self.stop(ctl);
                    record_event(ctl, "rejected", err_line.clone());
                    return Err(CtlError(format!("Baritone rejected goal: {err_line}")));
                }
                // Auto-unstick at 8 polls (catches water-bobbing / dirt-corner jump loops where Y oscillates!).
                if stall_polls == 8 && !unstuck_tried {
                    unstuck_tried = true;
                    println!(
                        "[Unstick] Stuck near ({},{},{}) — clearing blocking dirt/leaves & stepping back...",
                        st.block_pos.x, st.block_pos.y, st.block_pos.z
                    );
                    record_event(
                        ctl,
                        "auto_unstick",
                        format!(
                            "Stuck near ({},{},{}); breaking soft corner block + backing up",
                            st.block_pos.x, st.block_pos.y, st.block_pos.z
                        ),
                    );
                    let _ = self.pause(ctl);
                    // Break any soft block right in front at eye/head level so we can climb out of riverbanks/corners.
                    let yaw_rad = st.yaw.to_radians();
                    let fx = (-yaw_rad.sin()).round() as i32;
                    let fz = yaw_rad.cos().round() as i32;
                    for dy in [1_i32, 0, 2] {
                        let target = BlockPos {
                            x: st.block_pos.x + fx,
                            y: st.block_pos.y + dy,
                            z: st.block_pos.z + fz,
                        };
                        let blk = ctl.block(target).unwrap_or_default();
                        if blk.ends_with("_leaves")
                            || matches!(
                                blk.as_str(),
                                "dirt" | "grass_block" | "sand" | "gravel" | "snow" | "clay"
                            )
                        {
                            let _ = ctl.break_block(target);
                        }
                    }
                    let _ = ctl.run_raw(&["move", "back", "0.8"]);
                    let _ = self.resume(ctl);
                }
                if stall_polls >= 18 {
                    let _ = self.stop(ctl);
                    record_event(
                        ctl,
                        "stalled",
                        format!(
                            "Stalled 18 polls near ({},{},{})",
                            st.block_pos.x, st.block_pos.y, st.block_pos.z
                        ),
                    );
                    return Err(CtlError(format!(
                        "Baritone stalled near ({}, {}, {})",
                        st.block_pos.x, st.block_pos.y, st.block_pos.z
                    )));
                }
            } else {
                stall_polls = 0;
                unstuck_tried = false;
                anchor_xz = Some((st.block_pos.x, st.block_pos.z));
            }

            std::thread::sleep(step);
        }
    }
}

/// Parse coordinates from Minecraft `/locate structure ...` output such as:
/// `The nearest minecraft:fortress is at [128, ~, -352] (412 blocks away)`
pub fn parse_locate_coords(line: &str) -> Option<(i32, Option<i32>, i32)> {
    let open = line.find('[')?;
    let close = line[open + 1..].find(']')? + open + 1;
    let inner = &line[open + 1..close];
    let parts: Vec<&str> = inner.split(',').map(|s| s.trim()).collect();
    if parts.len() != 3 {
        return None;
    }
    let x = parts[0].parse::<i32>().ok()?;
    let y = if parts[1] == "~" {
        None
    } else {
        Some(parts[1].parse::<i32>().ok()?)
    };
    let z = parts[2].parse::<i32>().ok()?;
    Some((x, y, z))
}

/// Run `/locate structure <id>` (when cheats are enabled) and extract coordinates from chat/command reply.
pub fn locate_structure(
    ctl: &dyn CtlClient,
    structure_id: &str,
) -> CtlResult<Option<(i32, Option<i32>, i32)>> {
    let reply = ctl.command(&format!("locate structure {structure_id}"))?;
    let reply_str = reply.to_string();
    if let Some(coords) = parse_locate_coords(&reply_str) {
        return Ok(Some(coords));
    }
    std::thread::sleep(Duration::from_millis(350));
    if let Ok(msgs) = ctl.messages() {
        for line in msgs.iter().rev() {
            if let Some(coords) = parse_locate_coords(line) {
                return Ok(Some(coords));
            }
        }
    }
    Ok(None)
}
