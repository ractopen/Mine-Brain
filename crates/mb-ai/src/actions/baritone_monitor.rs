//! Baritone run monitor: waits for a goal while handling hunger, HP, threats, and stalls.

use super::baritone::*;
use crate::combat::try_block_off;
use crate::ctl::{CtlClient, CtlError, CtlResult};
use crate::runlog::record_event;
use crate::tools::{FOODS, pick_best_tool_in_hotbar, tool_type_for_block};
use crate::types::{BlockPos, PlayerState};
use std::collections::HashMap;
use std::time::{Duration, Instant};

fn is_non_solid_head(blk: &str) -> bool {
    blk.is_empty()
        || blk.contains("water")
        || blk.contains("air")
        || blk.contains("lava")
        || blk.contains("fire")
        || blk.contains("grass")
        || blk.contains("fern")
        || blk.contains("kelp")
        || blk.contains("seagrass")
        || blk.contains("vine")
        || blk.contains("torch")
        || matches!(blk, "leaf_litter" | "snow" | "cobweb" | "sugar_cane")
}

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
    pub stall_since: Option<Instant>,
    pub ground_cover_swept: bool,
    pub hard_reject_checked: bool,
    pub soft_reject_checked: bool,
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
            stall_since: None,
            ground_cover_swept: false,
            hard_reject_checked: false,
            soft_reject_checked: false,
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
            let took_damage = last_hp.is_some_and(|prev_hp| st.health < prev_hp - 0.1);
            if let Some(prev_hp) = last_hp
                && took_damage
            {
                record_event(
                    ctl,
                    "player_hurt",
                    format!(
                        "HP dropped {:.1} -> {:.1} (damage {:.1}, air={})",
                        prev_hp,
                        st.health,
                        prev_hp - st.health,
                        st.air
                    ),
                );
            }
            last_hp = Some(st.health);

            if st.health <= 0.0 || st.screen.contains("dead") || st.screen.contains("death") {
                let _ = self.stop(ctl);
                record_event(ctl, "player_death", "Player died while Baritone was active");
                return Err(CtlError("Player died while Baritone was active".into()));
            }

            if let Flow::Next = self.handle_environment_hazards(ctl, &st, took_damage)? {
                continue;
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
                let conserve_sprint =
                    (food_item.is_none() && st.food <= 10) || (st.health <= min_hp && st.food < 18);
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
                } else if conserve_sprint && !ws.sprint_conserved {
                    ws.sprint_conserved = true;
                    let _ = self.exec(ctl, "set allowSprint false");
                    if st.health <= min_hp {
                        let _ = self.exec(ctl, "set maxFallHeightNoWater 2");
                    }
                } else if !conserve_sprint && ws.sprint_conserved && st.food > 12 {
                    ws.sprint_conserved = false;
                    let _ = self.exec(ctl, "set allowSprint true");
                }
            }

            if st.health <= min_hp {
                let nearby_threat =
                    find_nearby_hostile(ctl, st.pos.1, 12.0, &std::collections::HashMap::new());
                if took_damage || nearby_threat.is_some() {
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
                if st.food >= 18 {
                    // Safe & natural regen is active: pause briefly to heal above min_hp instead of failing.
                    let _ = self.pause(ctl);
                    for _ in 0..10 {
                        crate::tick::wait(Duration::from_secs(2));
                        if ctl.state().map(|s| s.health > min_hp).unwrap_or(false) {
                            break;
                        }
                    }
                    let _ = self.resume(ctl);
                }
            }

            self.check_progress(ctl, &st, &mut ws)?;

            crate::tick::wait(step);
        }
    }

    /// Environmental survival reflexes: drowning (`air <= 90`), gravel/sand suffocation, and lava/fire escape.
    fn handle_environment_hazards(
        &self,
        ctl: &dyn CtlClient,
        st: &PlayerState,
        took_damage: bool,
    ) -> CtlResult<Flow> {
        // 1. Drowning reflex: <= 4.5s of air left (air=300 is full, 0 starts drowning damage).
        if st.air <= 90 {
            record_event(
                ctl,
                "drowning_escape",
                format!(
                    "Low oxygen air={} near ({},{},{}); swimming up",
                    st.air, st.block_pos.x, st.block_pos.y, st.block_pos.z
                ),
            );
            let _ = self.pause(ctl);
            // Break an overhead solid block if trapped under an underwater ceiling/ice/stone shelf.
            let above_head = BlockPos {
                y: st.block_pos.y + 2,
                ..st.block_pos
            };
            let above_blk = ctl.block(above_head).unwrap_or_default();
            if !is_non_solid_head(&above_blk) {
                if let Ok((slots, _, _)) = ctl.inventory()
                    && let Some(tool) =
                        pick_best_tool_in_hotbar(&slots, tool_type_for_block(&above_blk, "pickaxe"))
                {
                    let _ = ctl.select(tool);
                }
                let _ = ctl.break_block(above_head);
            }
            let _ = ctl.run_raw(&["key", "space", "down"]);
            for _ in 0..8 {
                crate::tick::wait(Duration::from_millis(500));
                if let Ok(cur) = ctl.state() {
                    if cur.air >= 240 {
                        break;
                    }
                    // Keep breaking solid ceiling blocks if trapped under a flooded cave roof.
                    let roof = BlockPos {
                        y: cur.block_pos.y + 2,
                        ..cur.block_pos
                    };
                    let roof_blk = ctl.block(roof).unwrap_or_default();
                    if !is_non_solid_head(&roof_blk) {
                        let _ = ctl.break_block(roof);
                    }
                }
            }
            let _ = ctl.run_raw(&["key", "space", "up"]);
            let after_air = ctl.state().map(|s| s.air).unwrap_or(st.air);
            if after_air <= 30 {
                let _ = self.stop(ctl);
                return Err(CtlError(format!(
                    "Aborted Baritone to prevent drowning (air={after_air})"
                )));
            }
            let _ = self.resume(ctl);
            return Ok(Flow::Next);
        }

        // 2. Suffocation & lava/fire reflex when actively taking damage.
        if took_damage {
            let feet_blk = ctl.block(st.block_pos).unwrap_or_default();
            let head_pos = BlockPos {
                y: st.block_pos.y + 1,
                ..st.block_pos
            };
            let head_blk = ctl.block(head_pos).unwrap_or_default();

            if feet_blk.contains("lava")
                || head_blk.contains("lava")
                || feet_blk.contains("fire")
                || head_blk.contains("fire")
            {
                record_event(
                    ctl,
                    "lava_escape",
                    format!("In {feet_blk}/{head_blk} at {:?}", st.block_pos),
                );
                let _ = self.pause(ctl);
                if let Ok((slots, _, _)) = ctl.inventory()
                    && slots.iter().any(|s| s.item == "water_bucket")
                {
                    let _ = ctl.select("water_bucket");
                    let _ = ctl.place(st.block_pos, Some("water_bucket"), false);
                }
                let _ = ctl.run_raw(&["key", "space", "down"]);
                let _ = ctl.run_raw(&["move", "back", "1.0"]);
                let _ = ctl.run_raw(&["key", "space", "up"]);
                let _ = self.resume(ctl);
                return Ok(Flow::Next);
            }

            if !is_non_solid_head(&head_blk) {
                record_event(
                    ctl,
                    "suffocation_escape",
                    format!("Head inside '{head_blk}' at {:?}", head_pos),
                );
                let _ = self.pause(ctl);
                if let Ok((slots, _, _)) = ctl.inventory()
                    && let Some(tool) =
                        pick_best_tool_in_hotbar(&slots, tool_type_for_block(&head_blk, "shovel"))
                {
                    let _ = ctl.select(tool);
                }
                let _ = ctl.break_block(head_pos);
                let _ = self.resume(ctl);
                return Ok(Flow::Next);
            }
        }
        Ok(Flow::Proceed)
    }
}
