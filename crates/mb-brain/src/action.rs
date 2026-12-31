//! Interruptible `Action` state machine (`Running | Done | Failed`), reflex yield adapter,
//! safe item collection, and night-skipping sleep helper.

use crate::blackboard::Blackboard;
use crate::craft::pickup_station;
use crate::inventory::{organize_and_pin, prune_clutter, select_or_swap};
use crate::reflex::{ReflexOutcome, evaluate_reflexes};
use crate::smelt::{finish_smelt, pick_smelt_side_task};
use crate::trace;
use mb_protocol::client::HorizonClient;
use mb_protocol::types::{BlockPos, CtlResult};
use mb_world::ballistics::{Projectile, aim_at};
use mb_world::blocks::{is_air_like, is_passable};
use std::time::{Duration, Instant};

pub use crate::action_break::{break_batch_continuous, break_block_cached};
pub use crate::nav::{mine_targets_until, navigate_step_blocking, surface_to_sky};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionStatus {
    Running,
    Done,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NavCheck {
    Clear,
    Handled,
    YieldUser,
    AbortFatal,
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
                let Some((yaw, pitch)) =
                    aim_at(&Projectile::ARROW, [p.0, p.1 + 1.62, p.2], *target)
                else {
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
                if furnaces.is_empty() || bb.snap.state.user_takeover_active {
                    return Ok(ActionStatus::Done);
                }
                let nav_stop = |nc| match nc {
                    NavCheck::Clear => None,
                    NavCheck::Handled => Some(ActionStatus::Running),
                    NavCheck::YieldUser => Some(ActionStatus::Done),
                    NavCheck::AbortFatal => Some(ActionStatus::Failed),
                };
                if let Some(st) = nav_stop(handle_nav_reflex(ctl, bb)?) {
                    return Ok(st);
                }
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
                if let Some(target) = pick_smelt_side_task(bb, anchor).filter(|_| rem >= 6) {
                    trace::action(bb, "smelt_side_start", bb.world.name_at(target));
                    if bb.snap.state.block_pos.dist(target) > 4.2
                        && !navigate_step_blocking(ctl, bb, target, 2, 6)?
                    {
                        bb.bad_targets.insert(target);
                    }
                    bb.refresh(ctl)?;
                    if let Some(st) = nav_stop(handle_nav_reflex(ctl, bb)?) {
                        return Ok(st);
                    }
                    if bb.snap.state.block_pos.dist(target) <= 4.5 {
                        if break_block_cached(ctl, bb, target, 5) {
                            safe_collect_drop(ctl, bb, target, 5);
                            trace::action(bb, "smelt_side_ok", "mined");
                        } else {
                            bb.bad_targets.insert(target);
                        }
                    }
                } else if rem < 6 && bb.snap.state.block_pos.dist(anchor) > 4.5 {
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

pub(crate) fn check_nav_reflex(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
) -> CtlResult<NavCheck> {
    if bb.snap.state.user_takeover_active {
        return Ok(NavCheck::YieldUser);
    }
    if let Some((from, to)) = bb.damage_taken.filter(|(f, t)| f - t >= 0.5) {
        trace::hp_drop(bb, from, to);
    }
    match evaluate_reflexes(ctl, bb)? {
        ReflexOutcome::Clear => Ok(NavCheck::Clear),
        ReflexOutcome::Handled(tag) => {
            trace::reflex(bb, tag);
            Ok(if tag == "respawn" || tag == "manual_rollback" {
                NavCheck::AbortFatal
            } else {
                NavCheck::Handled
            })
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
                if bb.snap.state.user_takeover_active {
                    eat.cancel(ctl);
                    return Ok(NavCheck::YieldUser);
                }
                if matches!(evaluate_reflexes(ctl, bb)?, ReflexOutcome::Handled(_)) {
                    eat.cancel(ctl);
                    break;
                }
                if eat.tick(ctl, bb)? != ActionStatus::Running {
                    break;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            Ok(NavCheck::Handled)
        }
    }
}

/// Evaluate reflexes inside long nav/mine loops without converting takeover into an error.
pub(crate) fn handle_nav_reflex(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
) -> CtlResult<NavCheck> {
    check_nav_reflex(ctl, bb)
}

pub fn safe_collect_drop(ctl: &dyn HorizonClient, bb: &Blackboard, pos: BlockPos, radius: i32) {
    let (land, found) = (0..=3)
        .map(|dy| pos.offset(0, -dy, 0))
        .map(|c| (c, bb.world.safe_step_info(c)))
        .find(|(_, (d, w))| *d || *w)
        .unwrap_or((pos, (false, false)));
    if !bb.near_recent_trash(land, (radius as f64) + 3.0) && !found.1 {
        let _ = ctl.collect(radius);
    } else if found.0 || found.1 {
        let _ = ctl.goto(land, if found.1 { 1.4 } else { 0.45 }, false, 4);
    }
}

pub fn try_sleep_through_night(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
    last_try: &mut Option<Instant>,
) -> CtlResult<bool> {
    let st = &bb.snap.state;
    const HOSTILES: &[&str] = &[
        "zombie", "skeleton", "creeper", "spider", "witch", "enderman",
    ];
    if !st.is_overworld()
        || st.is_daytime()
        || st.block_pos.y < 52
        || last_try.is_some_and(|t| t.elapsed() < Duration::from_secs(30))
        || bb.nearest_entity(HOSTILES, 10.0).is_some()
    {
        return Ok(false);
    }
    let Some(bed) = bb
        .snap
        .slots
        .iter()
        .find(|s| s.count > 0 && s.item.ends_with("_bed"))
        .map(|s| s.item.clone())
    else {
        return Ok(false);
    };
    *last_try = Some(Instant::now());
    let base = bb.snap.state.block_pos;
    let _ = bb.world.sync_box(ctl, base, 4, 2);
    let ok_spot = |bb: &Blackboard, p: BlockPos| {
        let name = bb.world.name_at(p);
        let below = p.offset(0, -1, 0);
        p != base
            && (is_air_like(name) || is_passable(name))
            && bb.world.height_at(below) >= 1.0
            && !bb.world.is_hazard_at(below)
    };
    let mut placed = None;
    'scan: for dy in [0_i32, 1, -1] {
        for dx in -3_i32..=3 {
            for dz in -3_i32..=3 {
                let p1 = base.offset(dx, dy, dz);
                if !ok_spot(bb, p1) {
                    continue;
                }
                for (ox, oz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                    let p2 = p1.offset(ox, 0, oz);
                    if !ok_spot(bb, p2) {
                        continue;
                    }
                    if p1.dist(base) > 3.2 {
                        let _ = ctl.goto(p1, 2.2, false, 3);
                    }
                    for p in [p1, p2] {
                        if !is_air_like(bb.world.name_at(p)) {
                            let _ = ctl.break_block(p, 2);
                        }
                    }
                    let _ = ctl.look_at(p2.x as f64 + 0.5, p2.y as f64 + 0.5, p2.z as f64 + 0.5);
                    if crate::verify::verify_place(ctl, bb, p1, &bed, None, false, false)
                        .unwrap_or(false)
                    {
                        placed = Some(p1);
                        break 'scan;
                    }
                }
            }
        }
    }
    let Some(bpos) = placed else {
        trace::action(bb, "sleep_place_fail", &bed);
        return Ok(false);
    };
    trace::action(bb, "sleep_night", &bed);
    let (x, y, z, tod) = (bpos.x, bpos.y, bpos.z, bb.snap.state.time_of_day);
    println!("[Brain] Nighttime ({tod}): sleeping in {bed} at ({x},{y},{z})");
    let (hp0, t0) = (bb.snap.state.health, Instant::now());
    let _ = ctl.goto(bpos, 1.8, false, 3);
    let _ = ctl.interact(bpos, None);
    while t0.elapsed() < Duration::from_secs(9) {
        std::thread::sleep(Duration::from_millis(250));
        bb.refresh(ctl)?;
        if bb.snap.state.user_takeover_active
            || bb.snap.state.is_daytime()
            || bb.snap.state.health + 0.1 < hp0
            || bb.nearest_entity(HOSTILES, 6.0).is_some()
        {
            break;
        }
    }
    pickup_station(ctl, bb, bpos, &bed);
    Ok(true)
}
