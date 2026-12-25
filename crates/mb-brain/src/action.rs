//! Interruptible `Action` state machine (`Running | Done | Failed`) + cached block break & safe pickup.

use crate::blackboard::Blackboard;
use crate::craft::{finish_smelt, pickup_station};
use crate::inventory::{organize_and_pin, prune_clutter, select_or_swap};
use mb_protocol::client::HorizonClient;
use mb_protocol::types::{BlockPos, CtlResult};
use mb_world::ballistics::{Projectile, aim_at};
use mb_world::blocks::{is_air_like, is_passable};
use mb_world::rules::{ALL_LOGS, STONE_MATS, best_tool_for_block, can_harvest};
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
        fpos: BlockPos,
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
                    let _ = ctl.run_raw(&["mouse", "right", "down"]);
                    *holding = true;
                    *started = Instant::now();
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
                fpos,
                ends_at,
                organized,
            } => {
                if bb.world.name_at(*fpos) != "furnace" || Instant::now() >= *ends_at {
                    finish_smelt(ctl, bb, *fpos)?;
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
                    if let Some(target) = pick_smelt_side_task(bb, *fpos) {
                        if bb.snap.state.block_pos.dist(target) > 4.2
                            && !navigate_step_blocking(ctl, bb, target, 2, 6)?
                        {
                            bb.bad_targets.insert(target);
                        }
                        bb.refresh(ctl)?;
                        if crate::nav::handle_nav_reflex(ctl, bb)? {
                            return Ok(ActionStatus::Running);
                        }
                        if bb.snap.state.block_pos.dist(target) <= 4.5 {
                            if break_block_cached(ctl, bb, target, 5) {
                                safe_collect_drop(ctl, bb, target, 5);
                            } else {
                                bb.bad_targets.insert(target);
                            }
                        }
                    }
                } else if bb.snap.state.block_pos.dist(*fpos) > 4.5 {
                    let _ = navigate_step_blocking(ctl, bb, *fpos, 2, 6);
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

/// Pick one high-value harvestable block within 14m of an active furnace (ores, wood, coal, flint, stone)
/// so `SmeltWait` never stands idle while nearby resources sit unmined.
fn pick_smelt_side_task(bb: &Blackboard, fpos: BlockPos) -> Option<BlockPos> {
    let cur = bb.snap.state.block_pos;
    let mut pools: Vec<&[&str]> = vec![&[
        "diamond_ore",
        "deepslate_diamond_ore",
        "iron_ore",
        "deepslate_iron_ore",
        "gold_ore",
        "deepslate_gold_ore",
    ]];
    if bb.count_any(&["coal", "charcoal"]) < 24 {
        pools.push(&["coal_ore", "deepslate_coal_ore"]);
    }
    if bb.count_any(ALL_LOGS) < 16 {
        pools.push(ALL_LOGS);
    }
    if bb.count("flint") == 0 && bb.count("flint_and_steel") == 0 {
        pools.push(&["gravel"]);
    }
    if bb.count_any(STONE_MATS) < 64 {
        pools.push(&["stone", "deepslate"]);
    }
    for names in pools {
        if let Some(pos) = bb
            .world
            .find_named(names, cur, 14.0)
            .into_iter()
            .find(|&p| {
                p.dist(fpos) <= 14.0
                    && (p.y - fpos.y).abs() <= 5
                    && !bb.bad_targets.contains(&p)
                    && bb.world.is_safe_break(p)
                    && can_harvest(bb.world.name_at(p), &bb.snap.slots)
            })
        {
            return Some(pos);
        }
    }
    None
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
        let _ = select_or_swap(ctl, bb, &tool);
    }
    if let Ok(v) = ctl.break_block(pos, timeout_s) {
        let failed = v.get("ok").and_then(|x| x.as_bool()) == Some(false)
            || v.get("broken").and_then(|x| x.as_bool()) == Some(false);
        if failed {
            return false;
        }
        bb.world.clear_block(pos);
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
        false
    }
}

/// Lava/water-safe drop pickup that NEVER walks into lava or vacuums recent trash zones.
pub fn safe_collect_drop(ctl: &dyn HorizonClient, bb: &Blackboard, pos: BlockPos, radius: i32) {
    let (dry, water) = bb.world.safe_step_info(pos);
    if !dry && !water {
        return;
    }
    if bb.near_recent_trash(pos, (radius as f64) + 3.0) || water {
        let _ = ctl.goto(pos, if water { 1.4 } else { 0.45 }, false, 4);
    } else {
        let _ = ctl.collect(radius);
    }
}

/// Sleep through Overworld night whenever carrying a bed on safe surface ground, then reclaim bed.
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
    {
        return Ok(false);
    }
    let Some(&bed) = BEDS.iter().find(|&&b| bb.count(b) > 0) else {
        return Ok(false);
    };
    if bb.nearest_entity(&HOSTILES, 10.0).is_some() {
        return Ok(false);
    }
    *last_try = Some(Instant::now());
    let base = bb.snap.state.block_pos;
    let _ = bb.world.sync_box(ctl, base, 3, 2);
    let mut placed = None;
    'scan: for dx in -2_i32..=2 {
        for dz in -2_i32..=2 {
            let p1 = base.offset(dx, 0, dz);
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
                    if !b1_air {
                        let _ = ctl.break_block(p1, 2);
                    }
                    if !b2_air {
                        let _ = ctl.break_block(p2, 2);
                    }
                    let _ = ctl.look_at(p2.x as f64 + 0.5, p2.y as f64 + 0.5, p2.z as f64 + 0.5);
                    if select_or_swap(ctl, bb, bed).unwrap_or(false)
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
        bb.snap.state.time_of_day, bpos.x, bpos.y, bpos.z
    );
    let hp0 = bb.snap.state.health;
    let _ = ctl.interact(bpos, None);
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_secs(7) {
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
