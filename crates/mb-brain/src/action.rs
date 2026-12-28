//! Interruptible `Action` state machine (`Running | Done | Failed`) + cached block break & safe pickup.

use crate::blackboard::Blackboard;
use crate::craft::pickup_station;
use crate::inventory::{organize_and_pin, prune_clutter, select_or_swap};
use crate::reflex::{ReflexOutcome, evaluate_reflexes};
use crate::smelt::{finish_smelt, pick_smelt_side_task};
use crate::trace;
use mb_protocol::client::HorizonClient;
use mb_protocol::types::{BlockPos, CtlError, CtlResult};
use mb_world::ballistics::{Projectile, aim_at};
use mb_world::blocks::{is_air_like, is_passable};
use mb_world::rules::{best_tool_for_block, can_harvest};
use std::time::{Duration, Instant};

pub use crate::nav::{mine_targets_until, navigate_step_blocking, surface_to_sky};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionStatus {
    Running,
    Done,
    Failed,
}

/// Non-blocking interruptible actions advanced tick-by-tick by `BrainEngine` (10-20 Hz).
#[derive(Debug, Clone)]
pub enum ActiveAction {
    Eat {
        food: String,
        started: Instant,
        hp0: f64,
        holding: bool,
    },
    DrawBow {
        target: [f64; 3],
        started: Instant,
        holding: bool,
    },
    SmeltWait {
        furnaces: Vec<BlockPos>,
        ends_at: Instant,
        organized: bool,
    },
}

impl ActiveAction {
    /// Advance this interruptible action by ONE tick; reflex layer runs before this every tick.
    pub fn tick(
        &mut self,
        ctl: &dyn HorizonClient,
        bb: &mut Blackboard,
    ) -> CtlResult<ActionStatus> {
        match self {
            Self::Eat {
                food,
                started,
                hp0,
                holding,
            } => {
                if bb.snap.state.health + 0.5 < *hp0 || bb.snap.state.food >= 20 {
                    let _ = ctl.run_raw(&["mouse", "right", "up"]);
                    return Ok(ActionStatus::Done);
                }
                if !*holding {
                    if !select_or_swap(ctl, bb, food)? {
                        return Ok(ActionStatus::Failed);
                    }
                    *holding = true;
                    *started = Instant::now();
                    if ctl.run_raw(&["use-item", "--hold", "1.75"]).is_ok() {
                        return Ok(ActionStatus::Done);
                    }
                    let _ = ctl.run_raw(&["mouse", "right", "down"]);
                    return Ok(ActionStatus::Running);
                }
                if started.elapsed() >= Duration::from_millis(1680) {
                    let _ = ctl.run_raw(&["mouse", "right", "up"]);
                    return Ok(ActionStatus::Done);
                }
                Ok(ActionStatus::Running)
            }
            Self::DrawBow {
                target,
                started,
                holding,
            } => {
                let p = bb.snap.state.pos;
                let eye = [p.0, p.1 + 1.62, p.2];
                let Some((yaw, pitch)) = aim_at(&Projectile::ARROW, eye, *target) else {
                    if *holding {
                        let _ = ctl.run_raw(&["mouse", "right", "up"]);
                    }
                    return Ok(ActionStatus::Failed);
                };
                let _ = ctl.look(yaw, pitch);
                if !*holding {
                    if !select_or_swap(ctl, bb, "bow")? {
                        return Ok(ActionStatus::Failed);
                    }
                    let _ = ctl.run_raw(&["mouse", "right", "down"]);
                    *holding = true;
                    *started = Instant::now();
                    return Ok(ActionStatus::Running);
                }
                if started.elapsed() >= Duration::from_millis(1050) {
                    let _ = ctl.run_raw(&["mouse", "right", "up"]);
                    return Ok(ActionStatus::Done);
                }
                Ok(ActionStatus::Running)
            }
            Self::SmeltWait {
                furnaces,
                ends_at,
                organized,
            } => {
                let anchor = furnaces.first().copied().unwrap_or_default();
                let any_alive = furnaces.iter().any(|&p| bb.world.name_at(p) == "furnace");
                if !any_alive || Instant::now() >= *ends_at {
                    finish_smelt(ctl, bb, furnaces)?;
                    return Ok(ActionStatus::Done);
                }
                let rem = ends_at.saturating_duration_since(Instant::now()).as_secs();
                if rem >= 5 && !*organized {
                    *organized = true;
                    let _ = prune_clutter(ctl, bb, 10);
                    let _ = organize_and_pin(ctl, bb);
                    return Ok(ActionStatus::Running);
                }
                if rem >= 6 {
                    if let Some(target) = pick_smelt_side_task(bb, anchor) {
                        trace::action(bb, "smelt_side_start", bb.world.name_at(target));
                        if bb.snap.state.block_pos.dist(target) > 4.2
                            && !navigate_step_blocking(ctl, bb, target, 2, 6)?
                        {
                            bb.bad_targets.insert(target);
                        }
                        bb.refresh(ctl)?;
                        if handle_nav_reflex(ctl, bb)? {
                            return Ok(ActionStatus::Running);
                        }
                        if bb.snap.state.block_pos.dist(target) <= 4.5 {
                            if break_block_cached(ctl, bb, target, 5) {
                                safe_collect_drop(ctl, bb, target, 5);
                                trace::action(bb, "smelt_side_ok", "mined");
                            } else {
                                bb.bad_targets.insert(target);
                            }
                        }
                    }
                } else if bb.snap.state.block_pos.dist(anchor) > 4.5 {
                    let _ = navigate_step_blocking(ctl, bb, anchor, 2, 6);
                }
                Ok(ActionStatus::Running)
            }
        }
    }

    pub fn cancel(&self, ctl: &dyn HorizonClient) {
        if matches!(
            self,
            Self::Eat { holding: true, .. } | Self::DrawBow { holding: true, .. }
        ) {
            let _ = ctl.run_raw(&["mouse", "right", "up"]);
        }
    }
}

/// Evaluate reflexes inside long nav/mine loops, executing interruptible `ActiveAction::Eat`.
pub(crate) fn handle_nav_reflex(ctl: &dyn HorizonClient, bb: &mut Blackboard) -> CtlResult<bool> {
    if bb.snap.state.user_takeover_active {
        return Err(CtlError("user_takeover".into()));
    }
    if let Some((from, to)) = bb.damage_taken.filter(|(f, t)| f - t >= 0.5) {
        trace::hp_drop(bb, from, to);
    }
    match evaluate_reflexes(ctl, bb)? {
        ReflexOutcome::Clear => Ok(false),
        ReflexOutcome::Handled(tag) => {
            trace::reflex(bb, tag);
            if tag == "respawn" || tag == "manual_rollback" {
                return Err(CtlError(tag.into()));
            }
            Ok(true)
        }
        ReflexOutcome::RequestEat(food) => {
            trace::reflex(bb, "RequestEat");
            let mut eat = ActiveAction::Eat {
                food,
                started: Instant::now(),
                hp0: bb.snap.state.health,
                holding: false,
            };
            let t0 = Instant::now();
            while t0.elapsed() < Duration::from_secs(3) {
                bb.refresh(ctl)?;
                if matches!(evaluate_reflexes(ctl, bb)?, ReflexOutcome::Handled(_)) {
                    eat.cancel(ctl);
                    break;
                }
                if eat.tick(ctl, bb)? != ActionStatus::Running {
                    break;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            Ok(true)
        }
    }
}

/// Break one block with optimal tool selection and update `WorldCache` immediately.
pub fn break_block_cached(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
    pos: BlockPos,
    timeout_s: u64,
) -> bool {
    let blk = bb.world.name_at(pos).to_string();
    if is_air_like(&blk) || is_passable(&blk) {
        return true;
    }
    if !can_harvest(&blk, &bb.snap.slots) {
        return false;
    }
    if let Some(tool) = best_tool_for_block(&blk, &bb.snap.slots) {
        if select_or_swap(ctl, bb, &tool).unwrap_or(false) {
            bb.snap.state.held = Some(tool);
        } else {
            let _ = bb.refresh(ctl);
            if !can_harvest(&blk, &bb.snap.slots) {
                return false;
            }
            if let Some(t2) = best_tool_for_block(&blk, &bb.snap.slots) {
                if select_or_swap(ctl, bb, &t2).unwrap_or(false) {
                    bb.snap.state.held = Some(t2);
                }
            }
        }
    } else if let Some(held) = bb.snap.state.held.clone() {
        // Unknown block class: never swing a weapon at it; fall back to the best pickaxe/axe.
        if held.ends_with("_sword") {
            for t in [
                "stone_pickaxe",
                "iron_pickaxe",
                "diamond_pickaxe",
                "wooden_pickaxe",
            ] {
                if bb.count(t) > 0 && select_or_swap(ctl, bb, t).unwrap_or(false) {
                    bb.snap.state.held = Some(t.to_string());
                    break;
                }
            }
        }
    }
    if let Ok(v) = ctl.break_block(pos, timeout_s) {
        let failed = v.get("ok").and_then(|x| x.as_bool()) == Some(false)
            || v.get("broken").and_then(|x| x.as_bool()) == Some(false);
        if failed {
            if let Ok(live) = ctl.block(pos) {
                if is_air_like(&live) || is_passable(&live) {
                    bb.world.clear_block(pos);
                    return true;
                }
            }
            trace::break_event(bb, false, pos, &blk);
            return false;
        }
        bb.world.clear_block(pos);
        trace::break_event(bb, true, pos, &blk);
        if matches!(blk.as_str(), "gravel" | "sand" | "red_sand") {
            for _ in 0..6 {
                let Ok(cur) = ctl.block(pos) else { break };
                if is_air_like(&cur) || is_passable(&cur) {
                    break;
                }
                let _ = ctl.break_block(pos, 3);
            }
        }
        true
    } else {
        if let Ok(live) = ctl.block(pos) {
            if is_air_like(&live) || is_passable(&live) {
                bb.world.clear_block(pos);
                return true;
            }
        }
        trace::break_event(bb, false, pos, &blk);
        false
    }
}

/// Break multiple blocks in a single continuous `mouse left down` sweep (human-style zero-pause
/// breaking: never releases left-click between blocks, and optionally holds `w` while tunneling).
/// Returns how many targets were broken in order.
pub fn break_batch_continuous(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
    targets: &[BlockPos],
    hold_w: bool,
    per_block_ms: u64,
) -> usize {
    let mut todo: Vec<(BlockPos, String)> = Vec::with_capacity(targets.len());
    for &p in targets {
        let blk = bb.world.name_at(p).to_string();
        if is_air_like(&blk) || is_passable(&blk) {
            continue;
        }
        if !can_harvest(&blk, &bb.snap.slots) {
            break;
        }
        todo.push((p, blk));
    }
    if todo.is_empty() {
        return targets.len();
    }
    if let Some(tool) = best_tool_for_block(&todo[0].1, &bb.snap.slots) {
        if select_or_swap(ctl, bb, &tool).unwrap_or(false) {
            bb.snap.state.held = Some(tool);
        }
    }
    let first = todo[0].0;
    let _ = ctl.look_at(
        first.x as f64 + 0.5,
        first.y as f64 + 0.5,
        first.z as f64 + 0.5,
    );
    let _ = ctl.run_raw(&["mouse", "left", "down"]);
    if hold_w {
        let _ = ctl.run_raw(&["key", "w", "down"]);
    }
    let mut broken = 0usize;
    let per_limit = Duration::from_millis(per_block_ms.max(800));
    for (idx, (pos, blk)) in todo.iter().enumerate() {
        if idx > 0 {
            if let Some(tool) = best_tool_for_block(blk, &bb.snap.slots) {
                if bb.snap.state.held.as_deref() != Some(tool.as_str())
                    && select_or_swap(ctl, bb, &tool).unwrap_or(false)
                {
                    bb.snap.state.held = Some(tool);
                }
            }
            let _ = ctl.look_at(pos.x as f64 + 0.5, pos.y as f64 + 0.5, pos.z as f64 + 0.5);
        }
        let t0 = Instant::now();
        let mut last_aim = t0;
        let mut popped = false;
        while t0.elapsed() < per_limit {
            if let Ok(live) = ctl.block(*pos) {
                if is_air_like(&live) || is_passable(&live) {
                    popped = true;
                    break;
                }
            }
            if hold_w && last_aim.elapsed() >= Duration::from_millis(250) {
                let _ = ctl.look_at(pos.x as f64 + 0.5, pos.y as f64 + 0.5, pos.z as f64 + 0.5);
                last_aim = Instant::now();
            }
            std::thread::sleep(Duration::from_millis(45));
        }
        if popped {
            bb.world.clear_block(*pos);
            trace::break_event(bb, true, *pos, blk);
            broken += 1;
        } else {
            trace::break_event(bb, false, *pos, blk);
            break;
        }
    }
    if hold_w {
        let _ = ctl.run_raw(&["key", "w", "up"]);
    }
    let _ = ctl.run_raw(&["mouse", "left", "up"]);
    // Count already-air entries skipped before the first failure.
    if broken == todo.len() {
        targets.len()
    } else {
        broken
    }
}

pub fn safe_collect_drop(ctl: &dyn HorizonClient, bb: &Blackboard, pos: BlockPos, radius: i32) {
    let mut land = pos;
    let mut found = (false, false);
    for dy in 0..=3 {
        let cand = pos.offset(0, -dy, 0);
        let (dry, water) = bb.world.safe_step_info(cand);
        if dry || water {
            land = cand;
            found = (dry, water);
            break;
        }
    }
    if bb.near_recent_trash(land, (radius as f64) + 3.0) || found.1 {
        if found.0 || found.1 {
            let _ = ctl.goto(land, if found.1 { 1.4 } else { 0.45 }, false, 4);
        }
    } else {
        let _ = ctl.collect(radius);
    }
}

pub fn try_sleep_through_night(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
    last_try: &mut Option<Instant>,
) -> CtlResult<bool> {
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
    let st = &bb.snap.state;
    if !st.is_overworld()
        || st.is_daytime()
        || st.block_pos.y < 52
        || last_try.is_some_and(|t| t.elapsed() < Duration::from_secs(30))
        || bb.nearest_entity(&HOSTILES, 10.0).is_some()
    {
        return Ok(false);
    }
    let Some(&bed) = BEDS.iter().find(|&&b| bb.count(b) > 0) else {
        return Ok(false);
    };
    *last_try = Some(Instant::now());
    let base = bb.snap.state.block_pos;
    let _ = bb.world.sync_box(ctl, base, 4, 2);
    let mut placed = None;
    'scan: for dy in [0_i32, 1, -1] {
        for dx in -3_i32..=3 {
            for dz in -3_i32..=3 {
                let p1 = base.offset(dx, dy, dz);
                let b1_air = is_air_like(bb.world.name_at(p1));
                if p1 == base
                    || !(b1_air || is_passable(bb.world.name_at(p1)))
                    || bb.world.height_at(p1.offset(0, -1, 0)) < 1.0
                    || bb.world.is_hazard_at(p1.offset(0, -1, 0))
                {
                    continue;
                }
                for (ox, oz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                    let p2 = p1.offset(ox, 0, oz);
                    let b2_air = is_air_like(bb.world.name_at(p2));
                    if p2 != base
                        && (b2_air || is_passable(bb.world.name_at(p2)))
                        && bb.world.height_at(p2.offset(0, -1, 0)) >= 1.0
                        && !bb.world.is_hazard_at(p2.offset(0, -1, 0))
                    {
                        if p1.dist(base) > 3.2 {
                            let _ = ctl.goto(p1, 2.2, false, 3);
                        }
                        if !b1_air {
                            let _ = ctl.break_block(p1, 2);
                        }
                        if !b2_air {
                            let _ = ctl.break_block(p2, 2);
                        }
                        let _ =
                            ctl.look_at(p2.x as f64 + 0.5, p2.y as f64 + 0.5, p2.z as f64 + 0.5);
                        if select_or_swap(ctl, bb, bed).unwrap_or(false)
                            && ctl.place(p1, Some(bed), false).is_ok()
                            && ctl.block(p1).is_ok_and(|b| b.ends_with("_bed"))
                        {
                            placed = Some(p1);
                            break 'scan;
                        }
                    }
                }
            }
        }
    }
    let Some(bpos) = placed else {
        trace::action(bb, "sleep_place_fail", bed);
        return Ok(false);
    };
    trace::action(bb, "sleep_night", bed);
    println!(
        "[Brain] Nighttime ({}): sleeping in {bed} at ({},{},{})",
        bb.snap.state.time_of_day, bpos.x, bpos.y, bpos.z
    );
    let hp0 = bb.snap.state.health;
    let _ = ctl.goto(bpos, 1.8, false, 3);
    let _ = ctl.interact(bpos, None);
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_secs(9) {
        std::thread::sleep(Duration::from_millis(250));
        bb.refresh(ctl)?;
        if bb.snap.state.is_daytime()
            || bb.snap.state.health + 0.1 < hp0
            || bb.nearest_entity(&HOSTILES, 6.0).is_some()
        {
            break;
        }
    }
    pickup_station(ctl, bb, bpos, bed);
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mb_protocol::client::MockClient;
    use mb_protocol::types::InventorySlot;

    #[test]
    fn continuous_batch_holds_mouse_left_once_across_blocks() {
        let mock = MockClient::default();
        let mut bb = Blackboard::new(true, 8.0);
        bb.snap.slots.push(InventorySlot {
            slot: 1,
            item: "stone_pickaxe".into(),
            count: 1,
            damage: 0,
        });
        let targets = [BlockPos::new(1, 64, 0), BlockPos::new(1, 65, 0)];
        for &p in &targets {
            bb.world.set_block(p, "minecraft:stone");
        }
        let broken = break_batch_continuous(&mock, &mut bb, &targets, true, 1000);
        assert_eq!(broken, 2);
        let cmds = mock.recorded_commands();
        assert_eq!(cmds.iter().filter(|c| *c == "mouse left down").count(), 1);
        assert_eq!(cmds.iter().filter(|c| *c == "mouse left up").count(), 1);
        assert_eq!(cmds.iter().filter(|c| *c == "key w down").count(), 1);
        assert_eq!(cmds.iter().filter(|c| *c == "key w up").count(), 1);
    }
}
