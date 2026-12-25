//! Single non-blocking 10-20 Hz Tick Loop (`BrainEngine`):
//! `Refresh Blackboard -> Priority Reflex Layer -> Interruptible Action -> Reactive Stage 00-09 FSM`.

use crate::action::{ActionStatus, ActiveAction};
use crate::blackboard::{Blackboard, Stage};
use crate::craft::pickup_station;
use crate::inventory::select_or_swap;
use crate::params::ParamWatcher;
use crate::reflex::{ReflexOutcome, evaluate_reflexes};
use crate::stages_early::{select_stage, step_early_stage};
use crate::stages_end::{step_ender_dragon, step_stronghold};
use crate::stages_nether::{step_nether_stage, step_recover_loot};
use mb_protocol::client::HorizonClient;
use mb_protocol::types::CtlResult;
use mb_world::blocks::{is_air_like, is_passable};
use serde_json::json;
use std::fs::OpenOptions;
use std::io::Write;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone)]
pub struct BrainConfig {
    pub tick_ms: u64,
    pub cheat_locate: bool,
    pub min_hp: f64,
    pub max_ticks: Option<u64>,
}

impl Default for BrainConfig {
    fn default() -> Self {
        Self {
            tick_ms: 50, // 20 Hz non-blocking loop
            cheat_locate: true,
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

pub struct BrainEngine {
    pub cfg: BrainConfig,
    pub bb: Blackboard,
    pub active: Option<ActiveAction>,
    pub params: ParamWatcher,
    last_stage: Option<Stage>,
    last_sleep_try: Option<Instant>,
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
        }
    }

    /// Sleep through Overworld night whenever carrying a bed on safe surface ground, then reclaim bed.
    fn maybe_sleep_through_night(&mut self, ctl: &dyn HorizonClient) -> CtlResult<bool> {
        const BEDS: [&str; 5] = [
            "white_bed",
            "light_gray_bed",
            "gray_bed",
            "black_bed",
            "brown_bed",
        ];
        const HOSTILES: [&str; 6] = [
            "zombie", "skeleton", "creeper", "spider", "witch", "enderman",
        ];
        let st = &self.bb.snap.state;
        if !st.is_overworld() || st.is_daytime() || st.block_pos.y < 52 {
            return Ok(false);
        }
        if self
            .last_sleep_try
            .is_some_and(|t| t.elapsed() < Duration::from_secs(30))
        {
            return Ok(false);
        }
        let Some(&bed) = BEDS.iter().find(|&&b| self.bb.count(b) > 0) else {
            return Ok(false);
        };
        if self.bb.nearest_entity(&HOSTILES, 10.0).is_some() {
            return Ok(false);
        }
        self.last_sleep_try = Some(Instant::now());
        let base = self.bb.snap.state.block_pos;
        let _ = self.bb.world.sync_box(ctl, base, 3, 2);
        let mut placed = None;
        'scan: for dx in -2_i32..=2 {
            for dz in -2_i32..=2 {
                let p1 = base.offset(dx, 0, dz);
                if p1 == base {
                    continue;
                }
                let b1_air = is_air_like(self.bb.world.name_at(p1));
                if !(b1_air || is_passable(self.bb.world.name_at(p1)))
                    || self.bb.world.height_at(p1.offset(0, -1, 0)) < 1.0
                    || self.bb.world.is_hazard_at(p1.offset(0, -1, 0))
                {
                    continue;
                }
                for (ox, oz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                    let p2 = p1.offset(ox, 0, oz);
                    if p2 == base {
                        continue;
                    }
                    let b2_air = is_air_like(self.bb.world.name_at(p2));
                    if (b2_air || is_passable(self.bb.world.name_at(p2)))
                        && self.bb.world.height_at(p2.offset(0, -1, 0)) >= 1.0
                        && !self.bb.world.is_hazard_at(p2.offset(0, -1, 0))
                    {
                        if !b1_air {
                            let _ = ctl.break_block(p1, 2);
                        }
                        if !b2_air {
                            let _ = ctl.break_block(p2, 2);
                        }
                        let _ =
                            ctl.look_at(p2.x as f64 + 0.5, p2.y as f64 + 0.5, p2.z as f64 + 0.5);
                        if select_or_swap(ctl, &self.bb, bed).unwrap_or(false)
                            && ctl.place(p1, Some(bed), false).is_ok()
                        {
                            placed = Some(p1);
                            break 'scan;
                        }
                    }
                }
            }
        }
        let Some(bpos) = placed else {
            return Ok(false);
        };
        println!(
            "[Brain] Nighttime ({}): sleeping in {bed} at ({},{},{})",
            self.bb.snap.state.time_of_day, bpos.x, bpos.y, bpos.z
        );
        let hp0 = self.bb.snap.state.health;
        let _ = ctl.interact(bpos, None);
        let t0 = Instant::now();
        while t0.elapsed() < Duration::from_secs(7) {
            std::thread::sleep(Duration::from_millis(250));
            self.bb.refresh(ctl)?;
            if self.bb.snap.state.is_daytime()
                || self.bb.snap.state.health + 0.1 < hp0
                || self.bb.nearest_entity(&HOSTILES, 6.0).is_some()
            {
                break;
            }
        }
        pickup_station(ctl, &mut self.bb, bpos, bed);
        Ok(true)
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

        // Priority Layer 1: Survival Reflexes preempt any active goal/action immediately!
        match evaluate_reflexes(ctl, &mut self.bb)? {
            ReflexOutcome::Handled(tag) => {
                if let Some(act) = self.active.take() {
                    act.cancel(ctl);
                }
                if tag == "respawn" {
                    emit_telemetry(&self.bb, "player_death", "Died and auto-respawned");
                }
                return Ok(false);
            }
            ReflexOutcome::RequestEat(food) => {
                if !matches!(self.active, Some(ActiveAction::Eat { .. })) {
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

        // Priority Layer 2: Advance active interruptible action (`Eat`, `DrawBow`, `SmeltWait`).
        if let Some(mut act) = self.active.take() {
            match act.tick(ctl, &mut self.bb)? {
                ActionStatus::Running => {
                    self.active = Some(act);
                    return Ok(false);
                }
                ActionStatus::Done | ActionStatus::Failed => {}
            }
        }

        // Priority Layer 3: Sleep through Overworld night if carrying a bed, then Stage 00-09 FSM.
        if self.bb.snap.state.screen != "playing" && !self.bb.snap.state.is_dead() {
            let _ = ctl.close_screen();
        }
        if self.maybe_sleep_through_night(ctl)? {
            return Ok(false);
        }
        let stage = select_stage(&self.bb);
        if self.last_stage != Some(stage) {
            println!("[Brain] Stage -> {}", stage.label());
            emit_telemetry(&self.bb, "stage_change", stage.label());
            self.last_stage = Some(stage);
        }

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
        loop {
            let t0 = Instant::now();
            match self.step_once(ctl) {
                Ok(true) => return Ok(true),
                Ok(false) => {}
                Err(e) => {
                    eprintln!("[Brain] tick error: {e}");
                    emit_telemetry(&self.bb, "tick_error", &e.0);
                    if let Some(act) = self.active.take() {
                        act.cancel(ctl);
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
        assert!(matches!(engine.active, Some(ActiveAction::Eat { .. })));
    }
}
