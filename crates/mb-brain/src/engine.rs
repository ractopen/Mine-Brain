//! Single non-blocking 10-20 Hz Tick Loop (`BrainEngine`):
//! `Refresh Blackboard -> Priority Reflex Layer -> Interruptible Action -> Reactive Stage 00-09 FSM`.

use crate::action::{ActionStatus, ActiveAction, try_sleep_through_night};
use crate::blackboard::{Blackboard, Stage};
use crate::params::ParamWatcher;
use crate::reflex::{ReflexOutcome, evaluate_reflexes};
use crate::stages_early::{select_stage, step_early_stage};
use crate::stages_end::{step_ender_dragon, step_stronghold};
use crate::stages_nether::{step_nether_stage, step_recover_loot};
use crate::trace;
use mb_protocol::client::HorizonClient;
use mb_protocol::types::{BlockPos, CtlResult};
use serde_json::json;
use std::collections::HashSet;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone)]
pub struct BrainConfig {
    pub tick_ms: u64,
    pub cheat_locate: bool,
    pub enable_llm: bool,
    pub min_hp: f64,
    pub max_ticks: Option<u64>,
}

impl Default for BrainConfig {
    fn default() -> Self {
        Self {
            tick_ms: 50, // 20 Hz non-blocking loop
            cheat_locate: true,
            enable_llm: false, // 100% autonomous by default; LLM is strictly an opt-in backup
            min_hp: 8.0,
            max_ticks: None,
        }
    }
}

/// Emit compact NDJSON incident/milestone log if `MINEBRAIN_LOG_PATH` is configured.
fn emit_telemetry(bb: &Blackboard, event: &str, detail: &str) {
    let Ok(path) = std::env::var("MINEBRAIN_LOG_PATH") else {
        return;
    };
    if path.trim().is_empty() {
        return;
    }
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let st = &bb.snap.state;
    let line = json!({
        "ts_unix": ts,
        "event": event,
        "detail": detail,
        "dim": st.dimension,
        "pos": st.block_pos.as_array(),
        "hp": st.health,
        "food": st.food,
        "held": st.held,
        "screen": st.screen,
    })
    .to_string();
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "{line}");
    }
}

/// Select a pre-risk checkpoint tag before entering dangerous tasks so unrecoverable deaths
/// never force a full restart from scratch.
fn risk_checkpoint_tag(bb: &Blackboard, stage: Stage) -> Option<&'static str> {
    let st = &bb.snap.state;
    if st.health < 15.0 {
        return None;
    }
    if bb
        .nearest_entity(
            &[
                "zombie",
                "skeleton",
                "creeper",
                "spider",
                "blaze",
                "wither_skeleton",
                "ghast",
                "enderman",
            ],
            6.0,
        )
        .is_some()
    {
        return None;
    }
    match stage {
        Stage::DiamondsAndObsidian if bb.count("diamond_pickaxe") >= 1 => {
            Some("auto_04_obsidian_lava")
        }
        Stage::NetherPortal if bb.count("obsidian") >= 10 => Some("auto_05_nether_portal"),
        Stage::NetherFortress if st.is_nether() && bb.count("blaze_rod") >= 3 => {
            Some("auto_06_blazes_3")
        }
        Stage::NetherFortress if st.is_nether() && st.block_pos.y <= 86 => {
            Some("auto_06_fortress_bridge")
        }
        Stage::NetherFortress if st.is_nether() => Some("auto_06_nether_entered"),
        Stage::PearlsAndEyes if bb.count("blaze_rod") >= 7 => Some("auto_07_blazes_done"),
        Stage::Stronghold if st.is_overworld() && bb.count("ender_eye") >= 12 => {
            Some("auto_08_stronghold_ready")
        }
        Stage::EnderDragon if st.is_end() => Some("auto_09_end_entered"),
        _ => None,
    }
}

fn maybe_save_risk_checkpoint(
    ctl: &dyn HorizonClient,
    bb: &Blackboard,
    stage: Stage,
    saved: &mut HashSet<&'static str>,
) {
    if !bb.params.auto_checkpoint || bb.params.checkpoint_world.trim().is_empty() {
        return;
    }
    let Some(tag) = risk_checkpoint_tag(bb, stage) else {
        return;
    };
    if saved.contains(tag) {
        return;
    }
    let Ok(home) = std::env::var("HOME") else {
        return;
    };
    let src = PathBuf::from(&home)
        .join(".local/share/horizon/saves")
        .join(bb.params.checkpoint_world.trim());
    if !src.is_dir() {
        return;
    }
    let ckpt_dir = PathBuf::from(&home).join(".local/state/horizon-mine/checkpoints");
    let _ = std::fs::create_dir_all(&ckpt_dir);
    let dst = ckpt_dir.join(tag);
    // Never degrade an existing pre-risk checkpoint on restart/restore.
    if dst.is_dir() {
        saved.insert(tag);
        return;
    }
    let tmp = ckpt_dir.join(format!(".tmp_{tag}"));
    let _ = ctl.run_raw(&["save-all"]);
    let _ = std::fs::remove_dir_all(&tmp);
    let ok = Command::new("cp")
        .arg("-a")
        .arg(&src)
        .arg(&tmp)
        .status()
        .is_ok_and(|s| s.success());
    if ok {
        // Keep an immutable timestamped history copy so every snapshot can be re-rolled later.
        let hist = ckpt_dir.join("history");
        let _ = std::fs::create_dir_all(&hist);
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let _ = Command::new("cp")
            .arg("-a")
            .arg(&tmp)
            .arg(hist.join(format!("{tag}_{ts}")))
            .status();
        let _ = std::fs::remove_dir_all(&dst);
        if std::fs::rename(&tmp, &dst).is_ok() {
            let _ = std::fs::write(ckpt_dir.join(".latest_auto"), format!("{tag}\n"));
            saved.insert(tag);
            println!("[Checkpoint] Auto-saved pre-risk checkpoint: {tag}");
            trace::action(bb, "checkpoint_save", tag);
        }
    }
}

pub struct BrainEngine {
    pub cfg: BrainConfig,
    pub bb: Blackboard,
    pub active: Option<ActiveAction>,
    pub params: ParamWatcher,
    last_stage: Option<Stage>,
    last_sleep_try: Option<Instant>,
    last_crumb: (Instant, BlockPos),
    last_progress: (Instant, BlockPos),
    advisor: crate::advisor::AdvisorHandle,
    saved_checkpoints: HashSet<&'static str>,
}

impl BrainEngine {
    pub fn new(cfg: BrainConfig) -> Self {
        let params = ParamWatcher::load_default();
        let mut bb = Blackboard::new(cfg.cheat_locate, cfg.min_hp);
        bb.params = params.current.clone();
        bb.cheat_locate = cfg.cheat_locate && bb.params.cheat_locate;
        bb.min_hp = bb.params.min_hp;
        Self {
            cfg,
            bb,
            active: None,
            params,
            last_stage: None,
            last_sleep_try: None,
            last_crumb: (Instant::now(), BlockPos::default()),
            last_progress: (Instant::now(), BlockPos::default()),
            advisor: crate::advisor::AdvisorHandle::new(),
            saved_checkpoints: HashSet::new(),
        }
    }

    /// Execute one non-blocking tick (`Reflex > ActiveAction > Stage FSM`).
    /// Returns `Ok(true)` when Victory is reached.
    pub fn step_once(&mut self, ctl: &dyn HorizonClient) -> CtlResult<bool> {
        if self.bb.tick % 20 == 0 && self.params.reload_if_changed() {
            self.bb.params = self.params.current.clone();
            self.bb.min_hp = self.bb.params.min_hp;
            self.bb.cheat_locate = self.cfg.cheat_locate && self.bb.params.cheat_locate;
            self.cfg.tick_ms = self.bb.params.tick_ms;
        }
        self.bb.refresh(ctl)?;
        if !self.bb.snap.state.screen.is_empty()
            && self.bb.snap.state.screen != "playing"
            && !self.bb.snap.state.is_dead()
        {
            let _ = ctl.close_screen();
            self.bb.refresh(ctl)?;
        }
        let stage_now = select_stage(&self.bb);
        self.bb.current_stage = stage_now.label();
        if let Some((from, to)) = self.bb.damage_taken {
            if from - to >= 0.5 {
                trace::hp_drop(&self.bb, from, to);
            }
        }
        let cur_bp = self.bb.snap.state.block_pos;
        let stalled = if cur_bp.dist(self.last_progress.1) >= 2.0 {
            self.last_progress = (Instant::now(), cur_bp);
            false
        } else {
            self.last_progress.0.elapsed() >= Duration::from_secs(12)
        };
        if self.cfg.enable_llm {
            self.advisor.maybe_spawn(&self.bb, stalled);
        }
        if let Some(adv) = self.advisor.poll(&self.bb) {
            match adv {
                crate::advisor::Advice::Reposition => {
                    self.bb.bad_targets.clear();
                    self.bb.set_shield(ctl, true);
                    let side = if ((self.bb.tick / 20) & 1) == 0 {
                        "left"
                    } else {
                        "right"
                    };
                    let _ = ctl.run_raw(&["move", side, "0.9"]);
                    self.last_progress = (Instant::now(), cur_bp);
                }
                crate::advisor::Advice::BreakPeek => {
                    self.bb.bad_targets.clear();
                    self.last_progress = (Instant::now(), cur_bp);
                }
                crate::advisor::Advice::RetreatHeal => {
                    self.bb.set_shield(ctl, true);
                    let _ = ctl.run_raw(&["move", "back", "0.8"]);
                    self.last_progress = (Instant::now(), cur_bp);
                }
                crate::advisor::Advice::Continue => {}
            }
        }
        if self.last_crumb.0.elapsed() >= Duration::from_secs(2)
            || cur_bp.dist(self.last_crumb.1) >= 2.0
        {
            let act_lbl = match &self.active {
                Some(ActiveAction::Eat { .. }) => "eat",
                Some(ActiveAction::DrawBow { .. }) => "draw_bow",
                Some(ActiveAction::SmeltWait { .. }) => "smelt_wait",
                None => "none",
            };
            trace::breadcrumb(&self.bb, act_lbl);
            self.last_crumb = (Instant::now(), cur_bp);
        }

        // Yield cleanly whenever the user takes manual control, then re-sync surroundings.
        if self.bb.snap.state.user_takeover_active {
            if let Some(act) = self.active.take() {
                act.cancel(ctl);
            }
            self.bb.bad_targets.clear();
            let _ = self.bb.world.sync_box(ctl, cur_bp, 6, 4);
            return Ok(false);
        }

        // Priority Layer 1: Survival Reflexes preempt any active goal/action immediately!
        match evaluate_reflexes(ctl, &mut self.bb)? {
            ReflexOutcome::Handled(tag) => {
                trace::reflex(&self.bb, tag);
                if tag == "respawn" || tag == "manual_rollback" {
                    self.bb.furnace_active_at = None;
                    if tag == "manual_rollback" {
                        self.bb.world.clear();
                        self.bb.bad_targets.clear();
                        self.bb.had_gear = false;
                        self.bb.damage_taken = None;
                    }
                    if let Some(act) = self.active.take() {
                        act.cancel(ctl);
                    }
                    emit_telemetry(&self.bb, "player_death", tag);
                } else if !matches!(self.active, Some(ActiveAction::SmeltWait { .. })) {
                    if let Some(act) = self.active.take() {
                        act.cancel(ctl);
                    }
                }
                return Ok(false);
            }
            ReflexOutcome::RequestEat(food) => {
                if !matches!(self.active, Some(ActiveAction::Eat { .. })) {
                    trace::reflex(&self.bb, "RequestEat");
                    if let Some(act) = self.active.take() {
                        act.cancel(ctl);
                    }
                    self.active = Some(ActiveAction::Eat {
                        food,
                        started: Instant::now(),
                        hp0: self.bb.snap.state.health,
                        holding: false,
                    });
                }
            }
            ReflexOutcome::Clear => {}
        }

        // Priority Layer 2: Advance active interruptible action (resuming any active furnace smelt).
        if self.active.is_none() {
            if let Some((furnaces, ends_at)) = self.bb.furnace_active_at.clone() {
                self.active = Some(ActiveAction::SmeltWait {
                    furnaces,
                    ends_at,
                    organized: true,
                });
            }
        }
        if let Some(mut act) = self.active.take() {
            match act.tick(ctl, &mut self.bb)? {
                ActionStatus::Running => {
                    self.active = Some(act);
                    return Ok(false);
                }
                ActionStatus::Done => return Ok(false),
                ActionStatus::Failed => {}
            }
        }

        // Priority Layer 3: Auto-prune full inventory when safe, sleep through Overworld night, then Stage 00-09 FSM.
        if self.bb.snap.state.screen != "playing" && !self.bb.snap.state.is_dead() {
            let _ = ctl.close_screen();
        }
        if self.bb.free_slots() <= 2
            && self
                .bb
                .nearest_entity(
                    &[
                        "zombie",
                        "skeleton",
                        "creeper",
                        "spider",
                        "blaze",
                        "wither_skeleton",
                        "ghast",
                    ],
                    10.0,
                )
                .is_none()
        {
            let _ = crate::inventory::prune_clutter(ctl, &mut self.bb, 10);
        }
        if try_sleep_through_night(ctl, &mut self.bb, &mut self.last_sleep_try)? {
            return Ok(false);
        }
        let stage = select_stage(&self.bb);
        if self.last_stage != Some(stage) {
            println!("[Brain] Stage -> {}", stage.label());
            emit_telemetry(&self.bb, "stage_change", stage.label());
            self.last_stage = Some(stage);
        }
        maybe_save_risk_checkpoint(ctl, &self.bb, stage, &mut self.saved_checkpoints);

        let next_act = match stage {
            Stage::RecoverLoot => {
                step_recover_loot(ctl, &mut self.bb)?;
                None
            }
            Stage::WoodBootstrap
            | Stage::StoneAndLoot
            | Stage::FoodAndCoal
            | Stage::FastIronKit
            | Stage::DiamondsAndObsidian
            | Stage::NetherPortal => step_early_stage(ctl, &mut self.bb, stage)?,
            Stage::NetherFortress | Stage::PearlsAndEyes => {
                step_nether_stage(ctl, &mut self.bb, stage)?
            }
            Stage::Stronghold => step_stronghold(ctl, &mut self.bb)?,
            Stage::EnderDragon => {
                let (act, won) = step_ender_dragon(ctl, &mut self.bb)?;
                if won {
                    emit_telemetry(
                        &self.bb,
                        "victory",
                        "Entered Exit Portal after Dragon defeat",
                    );
                    return Ok(true);
                }
                act
            }
            Stage::Victory => return Ok(true),
        };
        if let Some(a) = next_act {
            self.active = Some(a);
        }
        Ok(false)
    }

    /// Run the continuous non-blocking 10-20 Hz loop until Victory or `max_ticks`.
    pub fn run(&mut self, ctl: &dyn HorizonClient) -> CtlResult<bool> {
        let interval = Duration::from_millis(self.cfg.tick_ms.max(25));
        let mut consecutive_errs: u32 = 0;
        loop {
            let t0 = Instant::now();
            match self.step_once(ctl) {
                Ok(true) => return Ok(true),
                Ok(false) => {
                    consecutive_errs = 0;
                }
                Err(e) => {
                    consecutive_errs += 1;
                    eprintln!("[Brain] tick error: {e}");
                    emit_telemetry(&self.bb, "tick_error", &e.0);
                    if let Some(act) = self.active.take() {
                        act.cancel(ctl);
                    }
                    if consecutive_errs >= 15
                        && (e.0.contains("os error 2")
                            || e.0.contains("Connection refused")
                            || e.0.contains("Broken pipe"))
                    {
                        eprintln!(
                            "[Brain] Horizon socket gone ({consecutive_errs} errors); exiting for supervisor relaunch."
                        );
                        return Err(e);
                    }
                    std::thread::sleep(Duration::from_millis(400));
                }
            }
            if let Some(limit) = self.cfg.max_ticks {
                if self.bb.tick >= limit {
                    return Ok(false);
                }
            }
            let elapsed = t0.elapsed();
            if elapsed < interval {
                std::thread::sleep(interval - elapsed);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mb_protocol::client::MockClient;
    use serde_json::json;

    #[test]
    fn engine_ticks_cleanly_with_mock_client() {
        let mock = MockClient::default();
        mock.set_response(
            "state",
            json!({
                "dimension": "minecraft:overworld",
                "screen": "playing",
                "player": { "health": 16.0, "food": 10, "air": 300, "pos": [0.0, 64.0, 0.0], "on_ground": true }
            }),
        );
        mock.set_response(
            "inventory",
            json!({
                "hotbar": [{ "slot": 8, "item": "minecraft:cooked_beef", "count": 4 }]
            }),
        );
        let mut engine = BrainEngine::new(BrainConfig {
            max_ticks: Some(1),
            ..Default::default()
        });
        assert_eq!(engine.step_once(&mock).ok(), Some(false));
        assert_eq!(engine.bb.tick, 1);
        assert!(
            mock.recorded_commands()
                .iter()
                .any(|c| c == "use-item --hold 1.75")
        );
    }
}
