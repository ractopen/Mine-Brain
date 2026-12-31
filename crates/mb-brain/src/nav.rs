//! 2-tier navigation, pre-cached TSP verified mining, and cooperative yield/opportunity hooks.

use crate::action::{NavCheck, break_batch_continuous, break_block_cached, safe_collect_drop};
use crate::blackboard::Blackboard;
use crate::nav_vertical::execute_pillar_step;
use crate::nav_walk::{
    check_loop_reflex, execute_bridge_steps, execute_mine_step, handle_stall_recovery, path_clear,
    steer_chord_20hz, try_overworld_fast_hop,
};
use crate::stages_early::maybe_run_opportunity;
use crate::trace;
use mb_protocol::client::HorizonClient;
use mb_protocol::types::{BlockPos, CtlResult};
use mb_world::astar::{MoveConfig, MoveKind, Path, coarse_next_waypoint, find_path};
use mb_world::blocks::is_utility_station;
use mb_world::rules::{can_harvest, pickaxe_tier};
use std::time::{Duration, Instant};

pub use crate::nav_vertical::{climb_to_y, surface_to_sky};

fn is_walk(k: MoveKind) -> bool {
    !matches!(k, MoveKind::Mine | MoveKind::Pillar | MoveKind::Bridge)
}

fn follow_path(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
    path: &Path,
    cur: BlockPos,
    deadline: Instant,
    sprint: bool,
) -> CtlResult<bool> {
    let (mut prev, max_steps, mut i) = (cur, path.steps.len().min(18), 0usize);
    while i < max_steps && Instant::now() < deadline {
        let step = path.steps[i];
        if bb.current_stage == "06_nether_fortress_and_blazes"
            && (bb.nearest_entity(&["small_fireball"], 9.0).is_some()
                || bb.nearest_entity(&["blaze"], 5.5).is_some())
        {
            break;
        }
        if !is_walk(step.kind) {
            bb.refresh(ctl)?;
            let nc = check_loop_reflex(ctl, bb)?;
            if nc == NavCheck::YieldUser {
                return Ok(true);
            }
            if nc == NavCheck::Handled {
                break;
            }
            let lc = bb.snap.state.block_pos;
            let far = if step.kind == MoveKind::Mine {
                lc.dist(step.pos) > 3.6 || (lc.y - prev.y).abs() > 1
            } else {
                lc != prev
            };
            if far
                && ctl
                    .goto(prev, 0.45, false, 3)
                    .is_ok_and(|_| bb.refresh(ctl).is_ok())
                && bb.snap.state.block_pos.dist(step.pos) > 3.8
            {
                let _ = bb.world.sync_box(ctl, bb.snap.state.block_pos, 8, 5);
                break;
            }
        }
        match step.kind {
            MoveKind::Mine => {
                match execute_mine_step(ctl, bb, &path.steps[..max_steps], i, prev, cur)? {
                    None => return Ok(true),
                    Some((_, 0)) => break,
                    Some((dst, adv)) => (prev, i) = (dst, i + adv),
                }
            }
            MoveKind::Pillar => {
                let base = ctl.state().map(|s| s.block_pos).unwrap_or(prev);
                if bb
                    .throwaway_block()
                    .is_some_and(|b| !execute_pillar_step(ctl, bb, base, &b).unwrap_or(false))
                {
                    break;
                }
                (prev, i) = (step.pos, i + 1);
            }
            MoveKind::Bridge => {
                let end = (i + 4).min(path.steps.len());
                let (bridged, lp, yielded) =
                    execute_bridge_steps(ctl, bb, &path.steps[i..end], prev)?;
                if yielded {
                    return Ok(true);
                }
                if bridged == 0 {
                    break;
                }
                (prev, i) = (lp, i + bridged);
            }
            _ => {
                let mut j = i;
                while j + 1 < max_steps
                    && (j - i) < 14
                    && is_walk(path.steps[j + 1].kind)
                    && (path.steps[j + 1].pos.y - prev.y).abs() <= 3
                    && path_clear(bb, prev, path.steps[j + 1].pos, 4, 0.5, 1)
                {
                    j += 1;
                }
                let (dst, nw) = (
                    path.steps[j].pos,
                    j + 1 < max_steps && is_walk(path.steps[j + 1].kind),
                );
                if !nw && prev.hdist(dst) <= 2.2 {
                    let _ = ctl.goto(dst, 0.35, false, 4);
                } else if steer_chord_20hz(ctl, bb, dst, if nw { 1.15 } else { 0.45 }, sprint)? {
                    return Ok(true);
                }
                (prev, i) = (dst, j + 1);
            }
        }
    }
    Ok(bb.snap.state.user_takeover_active)
}

pub fn navigate_step_blocking(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
    goal: BlockPos,
    radius: i32,
    timeout_s: u64,
) -> CtlResult<bool> {
    let deadline = Instant::now() + Duration::from_secs(timeout_s.max(6));
    let (mut stalls, mut best_d2, mut last_sync, mut iter) = (0u8, f64::INFINITY, None, 0u32);
    while Instant::now() < deadline {
        iter += 1;
        bb.refresh(ctl)?;
        let nc = check_loop_reflex(ctl, bb)?;
        if nc == NavCheck::YieldUser {
            return Ok(false);
        }
        if nc == NavCheck::Handled || maybe_run_opportunity(ctl, bb, goal, iter)? {
            continue;
        }
        let cur = bb.snap.state.block_pos;
        if last_sync.is_none_or(|p: BlockPos| cur.dist(p) >= 6.0) || !bb.world.is_synced(cur) {
            let _ = bb.world.sync_box(ctl, cur, 18, 10);
            last_sync = Some(cur);
        }
        let y_tol = if radius >= 10 { radius.max(16) } else { 2 };
        if (cur.x - goal.x).abs() <= radius
            && (cur.z - goal.z).abs() <= radius
            && (cur.y - goal.y).abs() <= y_tol
        {
            return Ok(true);
        }
        let sprint = bb.snap.state.food > 6;
        if try_overworld_fast_hop(ctl, bb, cur, goal, radius, sprint)? {
            stalls = 0;
            continue;
        }
        let _ = bb.world.sync_box_if_stale(ctl, cur, 18, 10, 2500);
        let sub = coarse_next_waypoint(cur, goal, &bb.visited_cells);
        let has_blk = bb.throwaway_block().is_some();
        let max_pick = bb.snap.slots.iter().fold(0, |m, s| {
            if s.count > 0 {
                m.max(pickaxe_tier(&s.item))
            } else {
                m
            }
        });
        let coarse_surface = sub != goal && bb.snap.state.is_overworld() && cur.y >= 55;
        let cfg = MoveConfig {
            max_fall: bb.params.max_fall,
            allow_mine: true,
            allow_pillar: has_blk && (bb.snap.state.is_nether() || (goal.y - cur.y) > 2),
            allow_bridge: has_blk && (bb.snap.state.is_nether() || bb.snap.state.is_end()),
            max_nodes: 5_000,
            goal_radius: if sub == goal { radius.max(1) } else { 2 },
            y_tol: if coarse_surface { 10 } else { 1 },
            max_pick_tier: max_pick,
        };
        let (mut stalled, mut step_opt) = (false, None);
        let path_res = find_path(&bb.world, cur, sub, &cfg).or_else(|e| {
            if !coarse_surface {
                return Err(e);
            }
            let (dx, dz) = (sub.x - cur.x, sub.z - cur.z);
            for alt in [
                BlockPos::new(cur.x - dz, cur.y, cur.z + dx),
                BlockPos::new(cur.x + dz, cur.y, cur.z - dx),
            ] {
                if let Ok(p) = find_path(&bb.world, cur, alt, &cfg) {
                    return Ok(p);
                }
            }
            Err(e)
        });
        if let Ok(path) = path_res {
            if follow_path(ctl, bb, &path, cur, deadline, sprint)? {
                return Ok(false);
            }
            bb.refresh(ctl)?;
            let new_d2 = bb.snap.state.block_pos.dist2(goal);
            if new_d2 + 1.0 < best_d2 {
                (best_d2, stalls) = (new_d2, 0);
            } else {
                stalled = true;
            }
            step_opt = path.steps.first().map(|s| (s.pos, s.kind));
        } else {
            stalled = true;
            trace::nav_event(bb, "nav_stall", "astar_no_path", goal, best_d2);
            if [cur, cur.offset(0, -1, 0)]
                .iter()
                .any(|&p| bb.world.name_at(p).contains("water"))
            {
                let _ = ctl.goto(sub, 2.0, true, 6);
            }
            let _ = bb.world.sync_box(ctl, cur, 18, 10);
        }
        if stalled {
            stalls += 1;
            if let Some((sp, sk)) = step_opt {
                trace::nav_event(bb, "nav_oscillate", "no_progress", goal, best_d2);
                handle_stall_recovery(ctl, bb, goal, sp, Some(sk));
            }
            if stalls >= 3 {
                return Ok(false);
            }
        }
    }
    Ok(false)
}

/// Mine nearby blocks matching `blocks` with pre-cached TSP route & periodic utility checks.
pub fn mine_targets_until(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
    blocks: &[&str],
    count_items: &[&str],
    target_count: i32,
    timeout_s: u64,
) -> CtlResult<bool> {
    bb.target_queue.clear();
    let deadline = Instant::now() + Duration::from_secs(timeout_s.max(30));
    let mut iter = 0u32;
    while Instant::now() < deadline {
        iter += 1;
        bb.refresh(ctl)?;
        match check_loop_reflex(ctl, bb)? {
            NavCheck::YieldUser => return Ok(false),
            NavCheck::Handled => continue,
            _ => {}
        }
        if maybe_run_opportunity(ctl, bb, bb.snap.state.block_pos, iter)? {
            continue;
        }
        let before = bb.count_any(count_items);
        if before >= target_count {
            return Ok(true);
        }
        if !blocks.iter().any(|b| can_harvest(b, &bb.snap.slots)) {
            return Ok(false);
        }
        if bb.free_slots() <= 2 {
            let _ = crate::inventory::prune_clutter(ctl, bb, 8);
        }
        let (cur, ppos) = (bb.snap.state.block_pos, bb.snap.state.pos);
        let d2 = |p: BlockPos| {
            (p.x as f64 + 0.5 - ppos.0).powi(2)
                + (p.y as f64 + 0.5 - ppos.1 - 1.62).powi(2)
                + (p.z as f64 + 0.5 - ppos.2).powi(2)
        };
        let mut local: Vec<BlockPos> = bb
            .world
            .find_named(blocks, cur, 4.5)
            .into_iter()
            .filter(|&p| {
                d2(p) <= 16.81
                    && !bb.bad_targets.contains(&p)
                    && bb.world.has_exposed_face(p)
                    && bb.world.is_safe_break(p)
                    && !is_utility_station(bb.world.name_at(p))
            })
            .collect();
        local.sort_by(|a, b| a.dist2(cur).total_cmp(&b.dist2(cur)));
        if !local.is_empty() {
            let (mut last, mut mined) = (None, 0i32);
            let n = local
                .len()
                .min((target_count - before).clamp(1, 4) as usize);
            if n >= 2 && local[..n].iter().all(|p| cur.dist(*p) <= 3.5) {
                let got = break_batch_continuous(ctl, bb, &local[..n], false, 4500);
                if got > 0 {
                    (last, mined) = (Some(local[got - 1]), got as i32);
                }
                if got < n {
                    bb.bad_targets.insert(local[got]);
                }
            } else {
                for &p in &local {
                    if before + mined >= target_count {
                        break;
                    }
                    bb.refresh(ctl)?;
                    match check_loop_reflex(ctl, bb)? {
                        NavCheck::YieldUser => return Ok(false),
                        NavCheck::Handled => break,
                        _ => {}
                    }
                    if bb.snap.state.block_pos.dist(p) > 4.2 {
                        let _ = ctl.goto(p, 2.2, false, 4);
                    }
                    if break_block_cached(ctl, bb, p, 8) {
                        (last, mined) = (Some(p), mined + 1);
                    } else {
                        bb.bad_targets.insert(p);
                    }
                }
            }
            if let Some(lp) = last {
                bb.refresh(ctl)?;
                let rem = bb.snap.entities.iter().any(|e| {
                    e.kind == "item"
                        && e.distance <= 6.5
                        && count_items.contains(&e.mob_type.as_str())
                });
                if bb.count_any(count_items) - before < mined || rem {
                    safe_collect_drop(ctl, bb, lp, 6);
                }
            }
            continue;
        }
        if bb.target_queue.is_stale() {
            let no_p = bb.throwaway_block().is_none();
            let scan = |rad: i32| -> Vec<BlockPos> {
                blocks
                    .iter()
                    .filter(|b| blocks.len() <= 8 || !b.starts_with("stripped_"))
                    .filter_map(|&b| ctl.find_block(b, rad).ok())
                    .flatten()
                    .filter(|p| {
                        !bb.bad_targets.contains(p)
                            && p.y >= -58
                            && (!no_p || p.hdist(cur) > 4.0 || p.y <= cur.y + 3)
                    })
                    .collect()
            };
            let mut cands = scan(48);
            if cands.is_empty() {
                cands = scan(128);
            }
            bb.target_queue.refill(cur, cands, 16);
        }
        let Some(target) = bb.target_queue.pop_valid(&bb.bad_targets) else {
            const DIRS: [(i32, i32); 8] = [
                (36, 0),
                (0, 36),
                (-36, 0),
                (0, -36),
                (26, 26),
                (-26, 26),
                (-26, -26),
                (26, -26),
            ];
            let (dx, dz) = DIRS
                .iter()
                .copied()
                .find(|&(x, z)| {
                    !bb.visited_cells
                        .contains(&((cur.x + x) >> 4, (cur.z + z) >> 4))
                })
                .unwrap_or(DIRS[(iter as usize) % DIRS.len()]);
            let exp = BlockPos::new(cur.x + dx, cur.y, cur.z + dz);
            trace::nav_event(bb, "mine_explore", "no_target_128m", exp, 0.0);
            if !navigate_step_blocking(ctl, bb, exp, 6, 12)? {
                let _ = ctl.goto(exp, 5.0, bb.snap.state.food > 6, 6);
            }
            if bb.snap.state.user_takeover_active || iter >= 4 {
                return Ok(bb.count_any(count_items) >= target_count);
            }
            continue;
        };
        let nav_goal =
            if bb.throwaway_block().is_none() && (cur.y + 2..=cur.y + 4).contains(&target.y) {
                BlockPos::new(target.x, cur.y, target.z)
            } else {
                target
            };
        let r = if bb.world.has_exposed_face(target) {
            2
        } else {
            1
        };
        let start_d = cur.dist(target);
        if !navigate_step_blocking(ctl, bb, nav_goal, r, 26)? {
            if bb.snap.state.user_takeover_active {
                return Ok(false);
            }
            if bb.snap.state.block_pos.dist(target) + 4.0 >= start_d {
                bb.bad_targets.insert(target);
            }
        }
    }
    Ok(bb.count_any(count_items) >= target_count)
}
