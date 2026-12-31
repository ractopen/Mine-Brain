//! Single non-blocking 10-20 Hz Tick Loop (`BrainEngine`):
//! `Reload Params -> Refresh Blackboard -> User-Takeover Gate -> Reflex > ActiveAction > Stage FSM`.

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
use std::collections::HashSet;
use std::time::{Duration, Instant};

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
            tick_ms: 50,
            cheat_locate: true,
            enable_llm: false,
            min_hp: 8.0,
            max_ticks: None,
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
    was_user_takeover: bool,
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
            was_user_takeover: false,
        }
    }

    fn handle_advisor(&mut self, ctl: &dyn HorizonClient, cur_bp: BlockPos) {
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
    }

    /// Execute one non-blocking tick (`UserTakeover > Reflex > ActiveAction > Stage FSM`).
    /// Returns `Ok(true)` when Victory is reached.
    pub fn step_once(&mut self, ctl: &dyn HorizonClient) -> CtlResult<bool> {
        if self.bb.tick % 20 == 0 && self.params.reload_if_changed() {
            self.bb.params = self.params.current.clone();
            self.bb.min_hp = self.bb.params.min_hp;
            self.bb.cheat_locate = self.cfg.cheat_locate && self.bb.params.cheat_locate;
            self.cfg.tick_ms = self.bb.params.tick_ms;
        }
        self.bb.refresh(ctl)?;

        // Check manual takeover BEFORE any mutating RPC (`close_screen`, reflexes, actions, advisor).
        if self.bb.snap.state.user_takeover_active {
            if !self.was_user_takeover {
                if let Some(act) = self.active.take() {
                    act.cancel(ctl);
                }
                if self.bb.shield_held {
                    let _ = ctl.run_raw(&["mouse", "right", "up"]);
                    self.bb.shield_held = false;
                }
                if self.bb.drowning_swimming {
                    let _ = ctl.run_raw(&["key", "space", "up"]);
                    self.bb.drowning_swimming = false;
                }
                self.bb.world.clear();
                self.bb.last_sync_pos = None;
                self.was_user_takeover = true;
                self.bb.last_decision = "user_takeover".into();
            }
            return Ok(false);
        } else if self.was_user_takeover {
            self.was_user_takeover = false;
            self.bb.bad_targets.clear();
            self.bb.target_queue.clear();
            self.bb.visited_cells.clear();
            self.bb.damage_taken = None;
            self.last_progress = (Instant::now(), self.bb.snap.state.block_pos);
            if let Ok(st) = ctl.state() {
                self.bb.snap.state = st;
            }
            if self.bb.snap.state.user_takeover_active {
                self.bb.world.clear();
                self.bb.last_sync_pos = None;
                self.was_user_takeover = true;
                self.bb.last_decision = "user_takeover".into();
                return Ok(false);
            }
        }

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
        let (cur_bp, act_lbl) = (
            self.bb.snap.state.block_pos,
            match &self.active {
                Some(ActiveAction::Eat { .. }) => "eat",
                Some(ActiveAction::DrawBow { .. }) => "draw_bow",
                Some(ActiveAction::SmeltWait { .. }) => "smelt_wait",
                None => "none",
            },
        );
        self.handle_advisor(ctl, cur_bp);
        if self.last_crumb.0.elapsed() >= Duration::from_secs(2)
            || cur_bp.dist(self.last_crumb.1) >= 2.0
        {
            trace::breadcrumb(&self.bb, act_lbl);
            self.last_crumb = (Instant::now(), cur_bp);
        }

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
                    self.bb.emit_telemetry("player_death", tag);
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

        const HOSTILES: &[&str] = &[
            "zombie",
            "skeleton",
            "creeper",
            "spider",
            "blaze",
            "wither_skeleton",
            "ghast",
        ];
        if self.bb.free_slots() <= 2 && self.bb.nearest_entity(HOSTILES, 10.0).is_none() {
            let _ = crate::inventory::prune_clutter(ctl, &mut self.bb, 10);
        }
        if try_sleep_through_night(ctl, &mut self.bb, &mut self.last_sleep_try)? {
            return Ok(false);
        }
        let stage = select_stage(&self.bb);
        if self.last_stage != Some(stage) {
            println!("[Brain] Stage -> {}", stage.label());
            self.bb.emit_telemetry("stage_change", stage.label());
            self.last_stage = Some(stage);
        }
        self.bb
            .maybe_save_risk_checkpoint(ctl, stage, &mut self.saved_checkpoints);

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
                    self.bb
                        .emit_telemetry("victory", "Entered Exit Portal after Dragon defeat");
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
                Ok(false) => consecutive_errs = 0,
                Err(e) => {
                    consecutive_errs += 1;
                    eprintln!("[Brain] tick error: {e}");
                    self.bb.emit_telemetry("tick_error", &e.0);
                    if let Some(act) = self.active.take() {
                        act.cancel(ctl);
                    }
                    if consecutive_errs >= 15
                        && (e.0.contains("os error 2")
                            || e.0.contains("Connection refused")
                            || e.0.contains("Broken pipe"))
                    {
                        return Err(e);
                    }
                    std::thread::sleep(Duration::from_millis(400));
                }
            }
            if self
                .cfg
                .max_ticks
                .is_some_and(|limit| self.bb.tick >= limit)
            {
                return Ok(false);
            }
            if let Some(rem) = interval.checked_sub(t0.elapsed()) {
                std::thread::sleep(rem);
            }
        }
    }
}
