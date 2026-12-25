//! 2-tier navigation, upward cavern-bridging surfacing, and pre-cached TSP verified mining.

use crate::action::{ActionStatus, ActiveAction, break_block_cached, safe_collect_drop};
use crate::blackboard::Blackboard;
use crate::inventory::select_or_swap;
use crate::reflex::{ReflexOutcome, evaluate_reflexes};
use mb_protocol::client::HorizonClient;
use mb_protocol::types::{BlockPos, CtlResult};
use mb_world::astar::{MoveConfig, MoveKind, coarse_next_waypoint, find_path};
use mb_world::blocks::{is_air_like, is_hazard, is_utility_station};
use std::time::{Duration, Instant};

/// Evaluate reflexes inside long nav/mine loops, actually executing interruptible `ActiveAction::Eat`
/// whenever `ReflexOutcome::RequestEat` fires (never drops eat requests!).
pub(crate) fn handle_nav_reflex(ctl: &dyn HorizonClient, bb: &mut Blackboard) -> CtlResult<bool> {
    match evaluate_reflexes(ctl, bb)? {
        ReflexOutcome::Clear => Ok(false),
        ReflexOutcome::Handled(_) => Ok(true),
        ReflexOutcome::RequestEat(food) => {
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

/// 2-tier navigation: checked straight-lane sprint hops (Overworld) + coarse chunk waypoints +
/// fast local slab/stair A* (`<= 5,000` nodes) with Nether-safe bridging and live reflex checks.
pub fn navigate_step_blocking(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
    goal: BlockPos,
    radius: i32,
    timeout_s: u64,
) -> CtlResult<bool> {
    let start = Instant::now();
    let deadline = Duration::from_secs(timeout_s.max(6));
    let mut stalls = 0u8;
    let mut best_dist2 = f64::INFINITY;
    while start.elapsed() < deadline {
        bb.refresh(ctl)?;
        if handle_nav_reflex(ctl, bb)? {
            continue;
        }
        let cur = bb.snap.state.block_pos;
        if (cur.x - goal.x).abs() <= radius
            && (cur.z - goal.z).abs() <= radius
            && (cur.y - goal.y).abs() <= 2
        {
            return Ok(true);
        }
        let sprint = bb.snap.state.food > 6;
        let hdist = cur.hdist(goal);
        if !bb.snap.state.is_nether() && (cur.y - goal.y).abs() <= 8 {
            let hop = if hdist <= 22.0 {
                goal
            } else {
                let s = 16.0 / hdist;
                BlockPos::new(
                    cur.x + ((goal.x - cur.x) as f64 * s).round() as i32,
                    cur.y,
                    cur.z + ((goal.z - cur.z) as f64 * s).round() as i32,
                )
            };
            let line_ok = (1..=3).all(|k| {
                let t = (k as f64) / 4.0;
                let p = BlockPos::new(
                    cur.x + ((hop.x - cur.x) as f64 * t).round() as i32,
                    cur.y,
                    cur.z + ((hop.z - cur.z) as f64 * t).round() as i32,
                );
                !bb.world.is_hazard_at(p)
                    && bb.world.height_at(p) <= 0.0
                    && bb.world.height_at(p.offset(0, 1, 0)) <= 0.0
                    && (1..=3).any(|d| {
                        let b = bb.world.name_at(p.offset(0, -d, 0));
                        !is_air_like(b) && !is_hazard(b)
                    })
            });
            let near = if hdist <= 22.0 {
                radius.max(2) as f64
            } else {
                2.0
            };
            if line_ok && ctl.goto(hop, near, sprint, 6).is_ok() {
                bb.refresh(ctl)?;
                if bb.snap.state.block_pos.dist2(goal) + 2.0 < cur.dist2(goal) {
                    stalls = 0;
                    continue;
                }
            }
        }
        let sub = coarse_next_waypoint(cur, goal, &bb.visited_cells);
        let has_blk = bb.throwaway_block().is_some();
        let cfg = MoveConfig {
            max_fall: bb.params.max_fall,
            allow_mine: true,
            allow_pillar: has_blk && (goal.y - cur.y) > 2,
            allow_bridge: has_blk && (bb.snap.state.is_nether() || bb.snap.state.is_end()),
            max_nodes: 5_000,
            goal_radius: radius.max(1),
        };
        let Ok(path) = find_path(&bb.world, cur, sub, &cfg) else {
            stalls += 1;
            let _ = bb.world.sync_box(ctl, cur, 14, 10);
            if stalls >= 3 {
                return Ok(false);
            }
            continue;
        };
        let mut prev = cur;
        let max_steps = path.steps.len().min(18);
        let mut i = 0;
        while i < max_steps && start.elapsed() < deadline {
            let step = path.steps[i];
            match step.kind {
                MoveKind::Walk | MoveKind::Diagonal | MoveKind::StepUp | MoveKind::Fall => {
                    // Batch all contiguous walk/step/fall steps into ONE smooth `goto` call (zero 1-block stutter!).
                    let mut j = i;
                    while j + 1 < max_steps
                        && (j - i) < 14
                        && matches!(
                            path.steps[j + 1].kind,
                            MoveKind::Walk | MoveKind::Diagonal | MoveKind::StepUp | MoveKind::Fall
                        )
                    {
                        j += 1;
                    }
                    let dst = path.steps[j].pos;
                    let near = if j + 1 < max_steps { 0.9 } else { 0.35 };
                    let _ = ctl.goto(dst, near, sprint, 6);
                    prev = dst;
                    i = j + 1;
                }
                MoveKind::Mine => {
                    let mut ok = true;
                    if step.pos.y > prev.y {
                        ok &= break_block_cached(ctl, bb, prev.offset(0, 2, 0), 5);
                    } else if step.pos.y < prev.y {
                        ok &= break_block_cached(ctl, bb, step.pos.offset(0, 2, 0), 5);
                    }
                    ok &= break_block_cached(ctl, bb, step.pos.offset(0, 1, 0), 5);
                    ok &= break_block_cached(ctl, bb, step.pos, 5);
                    if !ok {
                        let _ = bb.world.sync_box(ctl, cur, 6, 4);
                        break;
                    }
                    let _ = ctl.goto(step.pos, 0.35, false, 4);
                    prev = step.pos;
                    i += 1;
                }
                MoveKind::Pillar => {
                    if let Some(blk) = bb.throwaway_block() {
                        let _ = break_block_cached(ctl, bb, prev.offset(0, 2, 0), 5);
                        let _ = select_or_swap(ctl, bb, &blk);
                        let _ = ctl.run_raw(&["jump"]);
                        if ctl.place(prev, Some(&blk), false).is_ok() {
                            bb.world.set_block(prev, format!("minecraft:{blk}"));
                        }
                    }
                    prev = step.pos;
                    i += 1;
                }
                MoveKind::Bridge => {
                    if let Some(blk) = bb.throwaway_block() {
                        let flr = step.pos.offset(0, -1, 0);
                        let _ = select_or_swap(ctl, bb, &blk);
                        if ctl.place(flr, Some(&blk), true).is_ok() {
                            bb.world.set_block(flr, format!("minecraft:{blk}"));
                            let _ = ctl.goto(step.pos, 0.35, false, 4);
                        }
                    }
                    prev = step.pos;
                    i += 1;
                }
            }
        }
        bb.refresh(ctl)?;
        let new_dist2 = bb.snap.state.block_pos.dist2(goal);
        if new_dist2 + 1.0 < best_dist2 {
            best_dist2 = new_dist2;
            stalls = 0;
        } else {
            stalls += 1;
            if stalls >= 3 {
                return Ok(false);
            }
        }
    }
    Ok(false)
}

/// Fast 2x1 upward staircase to open sky (`y >= min_y` & `sky_light >= 8`), bridging cavern air.
pub fn surface_to_sky(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
    min_y: i32,
    timeout_s: u64,
) -> CtlResult<bool> {
    let start = Instant::now();
    let deadline = Duration::from_secs(timeout_s.max(30));
    const DIRS: [(i32, i32); 4] = [(1, 0), (0, 1), (-1, 0), (0, -1)];
    let mut dir_i = 0usize;
    let mut stuck = 0u8;
    while start.elapsed() < deadline {
        bb.refresh(ctl)?;
        if handle_nav_reflex(ctl, bb)? {
            continue;
        }
        let cur = bb.snap.state.block_pos;
        if cur.y >= min_y && ctl.sky_light(cur.offset(0, 1, 0)).unwrap_or(0) >= 8 {
            return Ok(true);
        }
        let (dx, dz) = DIRS[dir_i % 4];
        let ok = break_block_cached(ctl, bb, cur.offset(0, 2, 0), 5)
            && break_block_cached(ctl, bb, cur.offset(dx, 1, dz), 5)
            && break_block_cached(ctl, bb, cur.offset(dx, 2, dz), 5);
        if !ok {
            dir_i += 1;
            stuck += 1;
            if stuck >= 10 {
                return Ok(false);
            }
            continue;
        }
        let step_flr = cur.offset(dx, 0, dz);
        if is_air_like(bb.world.name_at(step_flr)) {
            if let Some(blk) = bb.throwaway_block() {
                let _ = select_or_swap(ctl, bb, &blk);
                if ctl.place(step_flr, Some(&blk), false).is_err() {
                    let _ = ctl.place(cur.offset(dx, -1, dz), Some(&blk), false);
                    let _ = ctl.place(step_flr, Some(&blk), false);
                }
                bb.world.set_block(step_flr, format!("minecraft:{blk}"));
            }
        }
        let _ = ctl.goto(cur.offset(dx, 1, dz), 0.3, false, 4);
        bb.refresh(ctl)?;
        if bb.snap.state.block_pos.y <= cur.y {
            dir_i += 1;
            stuck += 1;
            if stuck >= 10 {
                return Ok(false);
            }
        } else {
            stuck = 0;
        }
    }
    Ok(false)
}

/// Mine nearby blocks matching `blocks` with pre-cached TSP route & lava/water-safe drop pickup.
pub fn mine_targets_until(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
    blocks: &[&str],
    count_items: &[&str],
    target_count: i32,
    timeout_s: u64,
) -> CtlResult<bool> {
    bb.target_queue.clear();
    let start = Instant::now();
    let deadline = Duration::from_secs(timeout_s.max(30));
    while start.elapsed() < deadline {
        bb.refresh(ctl)?;
        if handle_nav_reflex(ctl, bb)? {
            continue;
        }
        if bb.count_any(count_items) >= target_count {
            return Ok(true);
        }
        let mut cur = bb.snap.state.block_pos;
        let local: Vec<BlockPos> = bb
            .world
            .find_named(blocks, cur, 4.5)
            .into_iter()
            .filter(|&p| {
                !bb.bad_targets.contains(&p)
                    && bb.world.is_safe_break(p)
                    && !is_utility_station(bb.world.name_at(p))
            })
            .collect();
        if !local.is_empty() {
            let before = bb.count_any(count_items);
            let mut last = None;
            let mut mined = 0i32;
            for p in local {
                if before + mined >= target_count {
                    break;
                }
                if cur.dist(p) > 4.2 {
                    let _ = ctl.goto(p, 2.2, false, 4);
                    if let Ok(st) = ctl.state() {
                        cur = st.block_pos;
                    }
                }
                if break_block_cached(ctl, bb, p, 8) {
                    last = Some(p);
                    mined += 1;
                } else {
                    bb.bad_targets.insert(p);
                }
            }
            if let Some(lp) = last {
                bb.refresh(ctl)?;
                // Only move to pick up drops if inventory didn't already receive them.
                if bb.count_any(count_items) <= before {
                    safe_collect_drop(ctl, bb, lp, 6);
                }
            }
            continue;
        }
        if bb.target_queue.is_stale() {
            let mut cands = Vec::new();
            for &b in blocks {
                if let Ok(hits) = ctl.find_block(b, 48) {
                    cands.extend(
                        hits.into_iter()
                            .filter(|p| !bb.bad_targets.contains(p) && p.y >= -58),
                    );
                }
            }
            bb.target_queue.refill(cur, cands, 16);
        }
        let Some(target) = bb.target_queue.pop_valid(&bb.bad_targets) else {
            return Ok(bb.count_any(count_items) >= target_count);
        };
        if !navigate_step_blocking(ctl, bb, target, 2, 26)? {
            bb.bad_targets.insert(target);
        }
    }
    Ok(bb.count_any(count_items) >= target_count)
}
