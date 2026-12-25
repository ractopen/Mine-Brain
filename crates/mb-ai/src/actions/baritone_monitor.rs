//! Baritone run monitor: waits for a goal while handling hunger, HP, threats, and stalls.

use super::baritone::*;
use crate::combat::try_block_off;
use crate::ctl::{CtlClient, CtlError, CtlResult};
use crate::runlog::record_event;
use crate::tools::FOODS;
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// Control flow result of one monitor-loop section.
pub(super) enum Flow {
    /// Skip the rest of this poll and start the next one.
    Next,
    /// Continue with the remaining checks.
    Proceed,
}

/// Mutable progress tracking shared across monitor-loop sections.
pub(super) struct WaitState {
    pub anchor_xz: Option<(i32, i32)>,
    pub last_inv_total: i32,
    pub stall_polls: u32,
    pub unstuck_tried: bool,
    pub sprint_conserved: bool,
    pub skip_mobs: HashMap<String, Instant>,
}

impl WaitState {
    pub fn new(ctl: &dyn CtlClient) -> Self {
        Self {
            anchor_xz: None,
            last_inv_total: ctl
                .inventory()
                .map(|(s, _, _)| s.iter().map(|x| x.count).sum())
                .unwrap_or(0),
            stall_polls: 0,
            unstuck_tried: false,
            sprint_conserved: false,
            skip_mobs: HashMap::new(),
        }
    }
}

impl BaritoneClient {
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
        let mut ws = WaitState::new(ctl);
        let mut last_hp: Option<f64> = None;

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

            if let Flow::Next = self.handle_hostile(ctl, &st, &mut ws)? {
                continue;
            }

            if let Ok((slots, _, _)) = ctl.inventory() {
                let raw_emergency = ["beef", "porkchop", "mutton", "chicken"];
                let food_item = slots
                    .iter()
                    .find(|s| FOODS.contains(&s.item.as_str()))
                    .or_else(|| {
                        (st.food <= 6)
                            .then(|| {
                                slots
                                    .iter()
                                    .find(|s| raw_emergency.contains(&s.item.as_str()))
                            })
                            .flatten()
                    });
                if (st.food <= 12 || (st.health <= 14.0 && st.food < 20))
                    && let Some(food) = food_item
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
                    crate::tick::wait(Duration::from_millis(1850));
                    let _ = ctl.run_raw(&["mouse", "right", "up"]);
                    let _ = self.resume(ctl);
                } else if food_item.is_none() && st.food <= 10 && !ws.sprint_conserved {
                    ws.sprint_conserved = true;
                    let _ = self.exec(ctl, "set allowSprint false");
                } else if ws.sprint_conserved && (food_item.is_some() || st.food > 12) {
                    ws.sprint_conserved = false;
                    let _ = self.exec(ctl, "set allowSprint true");
                }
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

            self.check_progress(ctl, &st, &mut ws)?;

            crate::tick::wait(step);
        }
    }
}
