//! 2-tier navigation, upward cavern-bridging surfacing, and pre-cached TSP verified mining.

use crate::action::{
    break_batch_continuous, break_block_cached, handle_nav_reflex, safe_collect_drop,
};
use crate::blackboard::Blackboard;
use crate::inventory::select_or_swap;
use crate::trace;
use mb_protocol::client::HorizonClient;
use mb_protocol::input::{InputController, steer_toward};
use mb_protocol::types::{BlockPos, CtlResult};
use mb_world::astar::{MoveConfig, MoveKind, coarse_next_waypoint, find_path};
use mb_world::blocks::{is_air_like, is_hazard, is_liquid, is_passable, is_utility_station};
use mb_world::rules::{can_harvest, pickaxe_tier};
use std::time::{Duration, Instant};

/// 2-tier navigation: checked straight-lane sprint hops (Overworld) + coarse chunk waypoints +
/// fast local slab/stair A* (`<= 5,000` nodes) with Nether-safe bridging and live reflex checks.
/// Center the player on `base` and verify every block overlapped by the 0.62m hitbox at `base.y + 2` is clear.
fn ensure_pillar_headroom(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
    base: BlockPos,
) -> CtlResult<bool> {
    if let Ok(st) = ctl.state() {
        if (st.pos.0 - (base.x as f64 + 0.5)).abs() > 0.16
            || (st.pos.2 - (base.z as f64 + 0.5)).abs() > 0.16
        {
            let _ = ctl.goto(base, 0.14, false, 4);
        }
    }
    let pos = ctl.state().map(|s| s.pos).unwrap_or((
        base.x as f64 + 0.5,
        base.y as f64,
        base.z as f64 + 0.5,
    ));
    let min_x = (pos.0 - 0.31).floor() as i32;
    let max_x = (pos.0 + 0.31).floor() as i32;
    let min_z = (pos.2 - 0.31).floor() as i32;
    let max_z = (pos.2 + 0.31).floor() as i32;
    for bx in min_x..=max_x {
        for bz in min_z..=max_z {
            let p = BlockPos::new(bx, base.y + 2, bz);
            if ctl
                .block(p)
                .is_ok_and(|b| !is_air_like(&b) && !is_passable(&b))
            {
                let _ = break_block_cached(ctl, bb, p, 5);
                if ctl
                    .block(p)
                    .is_ok_and(|b| !is_air_like(&b) && !is_passable(&b))
                {
                    return Ok(false);
                }
            }
        }
    }
    Ok(true)
}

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
        let y_tol = if radius >= 10 { radius.max(16) } else { 2 };
        if (cur.x - goal.x).abs() <= radius
            && (cur.z - goal.z).abs() <= radius
            && (cur.y - goal.y).abs() <= y_tol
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
            // Open-ground sprint-jump chain (bunny hop): holding jump while sprinting re-jumps the
            // instant we land, reaching top speed with no ground friction. Only on a clear, flat,
            // hazard-free lane with 3-block headroom and enough food (hop costs 4x hunger).
            let hop_dist = cur.hdist(hop);
            if line_ok && hop_dist >= 8.0 && bb.snap.state.food >= 10 {
                let lane_open = (1..=6).all(|k| {
                    let t = (k as f64) / 6.0;
                    let p = BlockPos::new(
                        cur.x + ((hop.x - cur.x) as f64 * t).round() as i32,
                        cur.y,
                        cur.z + ((hop.z - cur.z) as f64 * t).round() as i32,
                    );
                    !bb.world.is_hazard_at(p)
                        && (0..=2).all(|dy| bb.world.height_at(p.offset(0, dy, 0)) <= 0.0)
                        && is_air_like(bb.world.name_at(p.offset(0, 2, 0)))
                        && (1..=2).any(|d| {
                            let b = bb.world.name_at(p.offset(0, -d, 0));
                            !is_air_like(b) && !is_hazard(b)
                        })
                });
                if lane_open {
                    let _ = ctl.look_at(hop.x as f64 + 0.5, cur.y as f64 + 1.6, hop.z as f64 + 0.5);
                    let secs = ((hop_dist - 2.0) / 7.0).clamp(0.6, 1.6);
                    let _ = ctl.run_raw(&[
                        "move",
                        "forward",
                        &format!("{secs:.1}"),
                        "--sprint",
                        "--jump",
                    ]);
                    bb.refresh(ctl)?;
                    if bb.snap.state.block_pos.dist2(goal) + 4.0 < cur.dist2(goal) {
                        stalls = 0;
                        continue;
                    }
                }
            }
            if line_ok && steer_chord_20hz(ctl, bb, hop, near, sprint).is_ok() {
                bb.refresh(ctl)?;
                if bb.snap.state.block_pos.dist2(goal) + 2.0 < cur.dist2(goal) {
                    stalls = 0;
                    continue;
                }
                trace::nav_event(bb, "nav_stall", "fast_hop_fallback", goal, best_dist2);
            }
        }
        let sub = coarse_next_waypoint(cur, goal, &bb.visited_cells);
        let sub_radius = if sub == goal { radius.max(1) } else { 2 };
        let has_blk = bb.throwaway_block().is_some();
        let max_pick_tier = bb
            .snap
            .slots
            .iter()
            .filter(|s| s.count > 0)
            .map(|s| pickaxe_tier(&s.item))
            .max()
            .unwrap_or(0);
        let cfg = MoveConfig {
            max_fall: bb.params.max_fall,
            allow_mine: true,
            allow_pillar: has_blk && (bb.snap.state.is_nether() || (goal.y - cur.y) > 2),
            allow_bridge: has_blk && (bb.snap.state.is_nether() || bb.snap.state.is_end()),
            max_nodes: 5_000,
            goal_radius: sub_radius,
            max_pick_tier,
        };
        let Ok(path) = find_path(&bb.world, cur, sub, &cfg) else {
            stalls += 1;
            trace::nav_event(bb, "nav_stall", "astar_no_path", goal, best_dist2);
            if bb.world.name_at(cur).contains("water")
                || bb.world.name_at(cur.offset(0, -1, 0)).contains("water")
            {
                let _ = ctl.goto(sub, 2.0, true, 6);
            }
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
            let is_walk = |k| {
                matches!(
                    k,
                    MoveKind::Walk | MoveKind::Diagonal | MoveKind::StepUp | MoveKind::Fall
                )
            };
            if bb.current_stage == "06_nether_fortress_and_blazes"
                && (bb.nearest_entity(&["small_fireball"], 9.0).is_some()
                    || bb.nearest_entity(&["blaze"], 5.5).is_some())
            {
                break;
            }
            if !is_walk(step.kind) {
                bb.refresh(ctl)?;
                if handle_nav_reflex(ctl, bb)? {
                    break;
                }
                let live_cur = bb.snap.state.block_pos;
                let too_far_to_act = match step.kind {
                    MoveKind::Mine => {
                        live_cur.dist(step.pos) > 3.6 || (live_cur.y - prev.y).abs() > 1
                    }
                    _ => live_cur != prev,
                };
                if too_far_to_act {
                    let _ = ctl.goto(prev, 0.45, false, 3);
                    bb.refresh(ctl)?;
                    if bb.snap.state.block_pos.dist(step.pos) > 3.8 {
                        let _ = bb.world.sync_box(ctl, bb.snap.state.block_pos, 6, 4);
                        break;
                    }
                }
            }
            match step.kind {
                MoveKind::Walk | MoveKind::Diagonal | MoveKind::StepUp | MoveKind::Fall => {
                    // String-pull consecutive walk steps along a clear straight/diagonal chord
                    // so we sprint smoothly on true diagonals instead of swerving every 1-2 blocks!
                    let mut j = i;
                    while j + 1 < max_steps && (j - i) < 14 && is_walk(path.steps[j + 1].kind) {
                        let cand = path.steps[j + 1].pos;
                        if (cand.y - prev.y).abs() > 3 {
                            break;
                        }
                        let chord_ok = (1..=3).all(|k| {
                            let t = (k as f64) / 4.0;
                            let p = BlockPos::new(
                                prev.x + ((cand.x - prev.x) as f64 * t).round() as i32,
                                prev.y + ((cand.y - prev.y) as f64 * t).round() as i32,
                                prev.z + ((cand.z - prev.z) as f64 * t).round() as i32,
                            );
                            !bb.world.is_hazard_at(p)
                                && bb.world.height_at(p) <= 0.5
                                && bb.world.height_at(p.offset(0, 1, 0)) <= 0.0
                                && (1..=3).any(|d| {
                                    let b = bb.world.name_at(p.offset(0, -d, 0));
                                    !is_air_like(b) && !is_hazard(b)
                                })
                        });
                        if !chord_ok {
                            break;
                        }
                        j += 1;
                    }
                    let dst = path.steps[j].pos;
                    let next_is_walk = j + 1 < max_steps && is_walk(path.steps[j + 1].kind);
                    let near = if next_is_walk { 1.15 } else { 0.45 };
                    if !next_is_walk && prev.hdist(dst) <= 2.2 {
                        let _ = ctl.goto(dst, 0.35, false, 4);
                    } else {
                        steer_chord_20hz(ctl, bb, dst, near, sprint)?;
                    }
                    prev = dst;
                    i = j + 1;
                }
                MoveKind::Mine => {
                    if step.pos.y < prev.y {
                        let (mut n, mut creeper) = (0usize, false);
                        for e in &bb.snap.entities {
                            if matches!(
                                e.mob_type.as_str(),
                                "zombie"
                                    | "skeleton"
                                    | "creeper"
                                    | "spider"
                                    | "cave_spider"
                                    | "witch"
                            ) && BlockPos::from_f64(e.pos.0, e.pos.1, e.pos.2).dist(step.pos)
                                <= 6.0
                            {
                                n += 1;
                                creeper |= e.mob_type == "creeper";
                            }
                        }
                        if creeper || n >= 2 {
                            trace::nav_event(bb, "nav_stall", "mob_pit_avoid", step.pos, 0.0);
                            return Ok(false);
                        }
                    }
                    // Build one continuous `mouse left down` sweep for ALL blocks in this step
                    // (flat tunnels also hold `w`; staircases up/down sweep 3-4 blocks with zero pause!).
                    let flr = step.pos.offset(0, -1, 0);
                    let hold_w = step.pos.y == prev.y
                        && bb.world.height_at(flr) >= 0.5
                        && !bb.world.is_hazard_at(flr)
                        && !bb.world.is_hazard_at(step.pos);
                    let mut batch = Vec::with_capacity(6);
                    if step.pos.y > prev.y {
                        batch.push(prev.offset(0, 2, 0));
                    } else if step.pos.y < prev.y {
                        for h in (step.pos.y + 2)..=(prev.y + 1) {
                            batch.push(BlockPos::new(step.pos.x, h, step.pos.z));
                        }
                    }
                    batch.push(step.pos.offset(0, 1, 0));
                    batch.push(step.pos);
                    let step_need = batch.len();
                    let mut final_dst = step.pos;
                    let mut adv = 1usize;
                    if hold_w && i + 1 < max_steps {
                        let next = path.steps[i + 1];
                        let nflr = next.pos.offset(0, -1, 0);
                        if next.kind == MoveKind::Mine
                            && next.pos.y == step.pos.y
                            && bb.world.height_at(nflr) >= 0.5
                            && !bb.world.is_hazard_at(nflr)
                            && cur.dist(next.pos) <= 3.5
                        {
                            batch.push(next.pos.offset(0, 1, 0));
                            batch.push(next.pos);
                            final_dst = next.pos;
                            adv = 2;
                        }
                    }
                    let got = break_batch_continuous(ctl, bb, &batch, hold_w, 4500);
                    if got < step_need {
                        let _ = bb.world.sync_box(ctl, cur, 6, 4);
                        break;
                    }
                    if got < batch.len() {
                        final_dst = step.pos;
                        adv = 1;
                    }
                    let _ = ctl.goto(final_dst, 0.55, true, 3);
                    prev = final_dst;
                    i += adv;
                }
                MoveKind::Pillar => {
                    if let Some(blk) = bb.throwaway_block() {
                        let base = ctl.state().map(|s| s.block_pos).unwrap_or(prev);
                        if !ensure_pillar_headroom(ctl, bb, base)? {
                            let _ = bb.world.sync_box(ctl, base, 4, 4);
                            break;
                        }
                        let _ = select_or_swap(ctl, bb, &blk);
                        let _ = ctl.look(bb.snap.state.yaw, 90.0);
                        let _ = ctl.run_raw(&["key", "space", "down"]);
                        let mut cleared_height = false;
                        for _ in 0..7 {
                            let _ = ctl.run_raw(&["wait", "1"]);
                            if ctl.state().is_ok_and(|s| s.pos.1 >= base.y as f64 + 1.02) {
                                cleared_height = true;
                                break;
                            }
                        }
                        let mut placed = false;
                        if cleared_height {
                            placed = ctl.place(base, Some(&blk), false).is_ok_and(|v| {
                                v.get("ok").and_then(|x| x.as_bool()) != Some(false)
                            });
                            if !placed {
                                let _ = ctl.look(bb.snap.state.yaw, 90.0);
                                let _ = ctl.use_item();
                                placed = ctl.block(base).is_ok_and(|b| !is_air_like(&b));
                            }
                        }
                        let _ = ctl.run_raw(&["key", "space", "up"]);
                        if placed {
                            bb.world.set_block(base, format!("minecraft:{blk}"));
                        } else {
                            let _ = bb.world.sync_box(ctl, base, 4, 4);
                            break;
                        }
                    }
                    prev = step.pos;
                    i += 1;
                }
                MoveKind::Bridge => {
                    let Some(blk) = bb.throwaway_block() else {
                        break;
                    };
                    let flr = step.pos.offset(0, -1, 0);
                    let dx = (step.pos.x - prev.x).signum() as f64;
                    let dz = (step.pos.z - prev.z).signum() as f64;
                    let _ = select_or_swap(ctl, bb, &blk);
                    // Fast bridge: hold shift only while placing `flr` directly in 1 tick; fall back
                    // to sneak-backward edge placement only if direct place fails.
                    let _ = ctl.run_raw(&["key", "shift", "down"]);
                    let _ = ctl.place(flr, Some(&blk), false);
                    let mut placed = ctl
                        .block(flr)
                        .is_ok_and(|b| !is_air_like(&b) && !is_liquid(&b));
                    if !placed {
                        let back_yaw = dx.atan2(-dz).to_degrees();
                        let _ = ctl.look(back_yaw, 78.0);
                        let _ = ctl.run_raw(&["key", "s", "down"]);
                        let _ = ctl.run_raw(&["wait", "6"]);
                        let _ = ctl.run_raw(&["key", "s", "up"]);
                        let _ = ctl.look_at(
                            prev.x as f64 + 0.5 + 0.5 * dx,
                            prev.y as f64 - 0.5,
                            prev.z as f64 + 0.5 + 0.5 * dz,
                        );
                        let _ = ctl.use_item();
                        let _ = ctl.run_raw(&["wait", "2"]);
                        placed = ctl
                            .block(flr)
                            .is_ok_and(|b| !is_air_like(&b) && !is_liquid(&b));
                        if !placed {
                            let _ = ctl.place(flr, Some(&blk), true);
                            placed = ctl
                                .block(flr)
                                .is_ok_and(|b| !is_air_like(&b) && !is_liquid(&b));
                        }
                    }
                    if placed {
                        bb.world.set_block(flr, format!("minecraft:{blk}"));
                        // Block is solid under `step.pos`: release shift and walk at full speed!
                        let _ = ctl.run_raw(&["key", "shift", "up"]);
                        let _ = ctl.look_at(
                            step.pos.x as f64 + 0.5,
                            step.pos.y as f64 + 0.5,
                            step.pos.z as f64 + 0.5,
                        );
                        let _ = ctl.run_raw(&["key", "w", "down"]);
                        for _ in 0..8 {
                            let _ = ctl.run_raw(&["wait", "1"]);
                            if ctl.state().is_ok_and(|s| {
                                (s.pos.0 - (step.pos.x as f64 + 0.5)).abs() < 0.32
                                    && (s.pos.2 - (step.pos.z as f64 + 0.5)).abs() < 0.32
                            }) {
                                break;
                            }
                        }
                        let _ = ctl.run_raw(&["key", "w", "up"]);
                        prev = step.pos;
                        i += 1;
                    } else {
                        // CRITICAL: walk back onto the center of `prev` BEFORE releasing shift so
                        // overhanging feet never drop straight off the cliff into lava!
                        let _ = ctl.look_at(
                            prev.x as f64 + 0.5,
                            prev.y as f64 + 0.5,
                            prev.z as f64 + 0.5,
                        );
                        let _ = ctl.run_raw(&["key", "w", "down"]);
                        let _ = ctl.run_raw(&["wait", "8"]);
                        let _ = ctl.run_raw(&["key", "w", "up"]);
                        let _ = ctl.run_raw(&["key", "shift", "up"]);
                        let _ = bb.world.sync_box(ctl, cur, 6, 4);
                        break;
                    }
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
            trace::nav_event(bb, "nav_oscillate", "no_progress", goal, best_dist2);
            let now = bb.snap.state.block_pos;
            let below_now = bb.world.name_at(now.offset(0, -1, 0));
            let below2_now = bb.world.name_at(now.offset(0, -2, 0));
            let step_to = path.steps.first().map(|s| s.pos).unwrap_or(now);
            let step_has_safe_floor = (1..=3).any(|d| {
                let b = bb.world.name_at(step_to.offset(0, -d, 0));
                !is_air_like(b) && !is_hazard(b) && !is_liquid(b)
            });
            let fence_blocker = [
                step_to,
                step_to.offset(0, 1, 0),
                step_to.offset(0, -1, 0),
                now.offset(0, -2, 0),
            ]
            .into_iter()
            .find(|&p| {
                let n = bb.world.name_at(p);
                n.ends_with("_fence") || n.ends_with("_wall")
            });
            if below_now.ends_with("_leaves")
                && goal.y < now.y
                && (1..=4).all(|d| !is_hazard(bb.world.name_at(now.offset(0, -d, 0))))
            {
                // Perched on tree canopy trying to descend: cut through the leaves underfoot!
                let _ = break_block_cached(ctl, bb, now.offset(0, -1, 0), 3);
            } else if let Some(fb) = fence_blocker {
                // Perched on or blocked by a 1.5-tall fence/wall (e.g. Nether Fortress bridge):
                // break it with pickaxe so A* doesn't loop on the 1.5m hitbox.
                let _ = break_block_cached(ctl, bb, fb, 5);
            } else if is_air_like(below_now)
                && (below2_now.ends_with("_fence") || below2_now.ends_with("_wall"))
            {
                if let Some(safe_adj) = [(0, 1), (0, -1), (1, 0), (-1, 0)]
                    .into_iter()
                    .map(|(dx, dz)| now.offset(dx, -1, dz))
                    .find(|&p| {
                        is_air_like(bb.world.name_at(p))
                            && is_air_like(bb.world.name_at(p.offset(0, 1, 0)))
                            && !is_air_like(bb.world.name_at(p.offset(0, -1, 0)))
                            && !is_hazard(bb.world.name_at(p.offset(0, -1, 0)))
                    })
                {
                    let _ = ctl.goto(safe_adj, 0.5, false, 3);
                }
            } else if step_has_safe_floor
                && (is_air_like(below_now)
                    || path
                        .steps
                        .first()
                        .is_some_and(|s| s.kind == MoveKind::Fall && s.pos.y < now.y))
            {
                let _ = ctl.look_at(
                    step_to.x as f64 + 0.5,
                    now.y as f64 + 1.0,
                    step_to.z as f64 + 0.5,
                );
                let _ = if step_to.y > now.y {
                    ctl.run_raw(&["move", "forward", "0.35", "--jump"])
                } else {
                    ctl.run_raw(&["move", "forward", "0.45"])
                };
            }
            if stalls >= 3 {
                return Ok(false);
            }
        }
    }
    Ok(false)
}

/// Ultra-fast human-style 1x1 flick pillar-up (`break ceil -> jump -> place underfoot`)
/// with automatic diagonal 2x1 staircase sidestep whenever gravel/sand/liquid/obsidian is overhead.
/// When `require_sky` is true (Overworld surfacing), also waits for open sky (`sky_light >= 8`).
pub fn climb_to_y(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
    min_y: i32,
    timeout_s: u64,
    require_sky: bool,
) -> CtlResult<bool> {
    let start = Instant::now();
    let deadline = Duration::from_secs(timeout_s.max(30));
    const DIRS: [(i32, i32); 4] = [(1, 0), (0, 1), (-1, 0), (0, -1)];
    let (mut dir_i, mut stuck, mut step_n) = (0usize, 0u8, 0u32);
    while start.elapsed() < deadline {
        bb.refresh(ctl)?;
        if handle_nav_reflex(ctl, bb)? {
            continue;
        }
        let cur = bb.snap.state.block_pos;
        if step_n % 3 == 0 {
            let _ = bb.world.sync_box(ctl, cur, 3, 5);
        }
        // Only count as "surfaced" when sky_light >= 8 AND we aren't trapped inside a walled pit
        // (at least 2 cardinal neighbors must have open 2-high walk space within dy in -1..=1).
        let open_exits = DIRS
            .iter()
            .filter(|&&(dx, dz)| {
                (-1..=1).any(|dy| {
                    let f = bb.world.name_at(cur.offset(dx, dy, dz));
                    let h = bb.world.name_at(cur.offset(dx, dy + 1, dz));
                    (is_air_like(f) || mb_world::blocks::is_passable(f))
                        && (is_air_like(h) || mb_world::blocks::is_passable(h))
                })
            })
            .count();
        if cur.y >= min_y
            && (!require_sky
                || (open_exits >= 2 && ctl.sky_light(cur.offset(0, 1, 0)).unwrap_or(0) >= 8))
        {
            return Ok(true);
        }
        // Fast path: reach-batched 1x1 pillar-up — break any solid ceiling blocks in `y+2..y+4`
        // (or pillar straight up if already air!), then jump-place up to `clear_steps` blocks.
        let mut break_batch = Vec::with_capacity(3);
        let mut safe_span = 0usize;
        for k in 2..=4 {
            let p = cur.offset(0, k, 0);
            let b = bb.world.name_at(p);
            let next_up = bb.world.name_at(cur.offset(0, k + 1, 0));
            let safe = bb.world.is_safe_break(p)
                && b != "obsidian"
                && !is_liquid(next_up)
                && !is_hazard(next_up)
                && !matches!(next_up, "gravel" | "sand" | "red_sand");
            if !safe {
                break;
            }
            safe_span += 1;
            if !is_air_like(b) && !is_passable(b) {
                break_batch.push(p);
            }
        }
        if safe_span > 0 {
            if let Some(blk) = bb.throwaway_block() {
                let (px, _, pz) = bb.snap.state.pos;
                if (px - (cur.x as f64 + 0.5)).abs() > 0.22
                    || (pz - (cur.z as f64 + 0.5)).abs() > 0.22
                {
                    let _ = ctl.goto(cur, 0.2, false, 2);
                }
                let broken = if break_batch.is_empty() {
                    0
                } else {
                    break_batch_continuous(ctl, bb, &break_batch, false, 4500)
                };
                let clear_steps = if break_batch.is_empty() || broken == break_batch.len() {
                    safe_span
                } else {
                    broken
                };
                if clear_steps > 0 && select_or_swap(ctl, bb, &blk).unwrap_or(false) {
                    let mut climbed = 0usize;
                    let _ = ctl.look(bb.snap.state.yaw, 90.0);
                    for j in 0..clear_steps {
                        let place_at = cur.offset(0, j as i32, 0);
                        // Wait for player to be grounded at `place_at.y` before jumping.
                        for _ in 0..6 {
                            if ctl
                                .state()
                                .is_ok_and(|s| s.on_ground && s.block_pos.y == place_at.y)
                            {
                                break;
                            }
                            let _ = ctl.run_raw(&["wait", "2"]);
                        }
                        if !ensure_pillar_headroom(ctl, bb, place_at)? {
                            break;
                        }
                        let _ = select_or_swap(ctl, bb, &blk);
                        let _ = ctl.look(bb.snap.state.yaw, 90.0);
                        let _ = ctl.run_raw(&["key", "space", "down"]);
                        // Wait for feet to clear `place_at.y + 1.0` (apex ~tick 5-6) before placing!
                        let mut cleared_height = false;
                        for _ in 0..7 {
                            let _ = ctl.run_raw(&["wait", "1"]);
                            if ctl
                                .state()
                                .is_ok_and(|s| s.pos.1 >= place_at.y as f64 + 1.02)
                            {
                                cleared_height = true;
                                break;
                            }
                        }
                        let mut placed = false;
                        if cleared_height {
                            placed = ctl.place(place_at, Some(&blk), false).is_ok_and(|v| {
                                v.get("ok").and_then(|x| x.as_bool()) != Some(false)
                            });
                            if !placed {
                                let _ = ctl.look(bb.snap.state.yaw, 90.0);
                                let _ = ctl.use_item();
                                placed = ctl.block(place_at).is_ok_and(|b| !is_air_like(&b));
                            }
                        }
                        let _ = ctl.run_raw(&["key", "space", "up"]);
                        if placed {
                            bb.world.set_block(place_at, format!("minecraft:{blk}"));
                            climbed += 1;
                        } else {
                            break;
                        }
                    }
                    if climbed > 0 {
                        step_n += climbed as u32;
                        stuck = 0;
                        continue;
                    }
                }
            }
        }
        // Fallback: 2x1 staircase sidestep past overhead liquid/gravel/sand or when out of blocks.
        let (dx, dz) = DIRS[dir_i % 4];
        let cols = [
            cur.offset(0, 2, 0),
            cur.offset(dx, 1, dz),
            cur.offset(dx, 2, dz),
            cur.offset(dx, 3, dz),
        ];
        if cols.iter().any(|&p| {
            let b = bb.world.name_at(p);
            is_liquid(b) || is_hazard(b)
        }) {
            dir_i += 1;
            stuck += 1;
            if stuck >= 12 {
                return Ok(false);
            }
            continue;
        }
        let ok = break_block_cached(ctl, bb, cols[0], 5)
            && break_block_cached(ctl, bb, cols[1], 5)
            && break_block_cached(ctl, bb, cols[2], 5);
        if !ok {
            let _ = bb.world.sync_box(ctl, cur, 3, 4);
            dir_i += 1;
            stuck += 1;
            if stuck >= 12 {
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
        step_n += 1;
        if bb.snap.state.block_pos.y <= cur.y {
            dir_i += 1;
            stuck += 1;
            if stuck >= 12 {
                return Ok(false);
            }
        } else {
            stuck = 0;
        }
    }
    Ok(false)
}

/// Fast voxel-verified upward cavern-bridging surfacer to open sky (`sky_light >= 8`).
pub fn surface_to_sky(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
    min_y: i32,
    timeout_s: u64,
) -> CtlResult<bool> {
    climb_to_y(ctl, bb, min_y, timeout_s, true)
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
        if !blocks.iter().any(|b| can_harvest(b, &bb.snap.slots)) {
            return Ok(false);
        }
        if bb.free_slots() <= 2 {
            let _ = crate::inventory::prune_clutter(ctl, bb, 8);
        }
        let cur = bb.snap.state.block_pos;
        let eye_y = bb.snap.state.pos.1 + 1.62;
        let mut local: Vec<BlockPos> = bb
            .world
            .find_named(blocks, cur, 4.5)
            .into_iter()
            .filter(|&p| {
                let edx = (p.x as f64 + 0.5) - bb.snap.state.pos.0;
                let edy = (p.y as f64 + 0.5) - eye_y;
                let edz = (p.z as f64 + 0.5) - bb.snap.state.pos.2;
                let eye_dist = (edx * edx + edy * edy + edz * edz).sqrt();
                !bb.bad_targets.contains(&p)
                    && eye_dist <= 4.1
                    && bb.world.has_exposed_face(p)
                    && bb.world.is_safe_break(p)
                    && !is_utility_station(bb.world.name_at(p))
            })
            .collect();
        local.sort_by(|a, b| a.dist2(cur).total_cmp(&b.dist2(cur)));
        if !local.is_empty() {
            let before = bb.count_any(count_items);
            let mut last = None;
            let mut mined = 0i32;
            // Sweep up to 4 in-reach vein/trunk blocks in one continuous `mouse left down` motion!
            let need_rem = (target_count - before).max(1) as usize;
            let batch_len = local.len().min(need_rem).min(4);
            if batch_len >= 2 && local.iter().take(batch_len).all(|p| cur.dist(*p) <= 3.5) {
                let batch = &local[..batch_len];
                let got = break_batch_continuous(ctl, bb, batch, false, 4500);
                if got > 0 {
                    last = Some(batch[got - 1]);
                    mined += got as i32;
                }
                if got < batch_len {
                    bb.bad_targets.insert(batch[got]);
                }
            } else {
                for p in local {
                    if before + mined >= target_count {
                        break;
                    }
                    bb.refresh(ctl)?;
                    if handle_nav_reflex(ctl, bb)? {
                        break;
                    }
                    let cur_now = bb.snap.state.block_pos;
                    if cur_now.dist(p) > 4.2 {
                        let _ = ctl.goto(p, 2.2, false, 4);
                    }
                    if break_block_cached(ctl, bb, p, 8) {
                        last = Some(p);
                        mined += 1;
                    } else {
                        bb.bad_targets.insert(p);
                    }
                }
            }
            if let Some(lp) = last {
                bb.refresh(ctl)?;
                // Verify both inventory gain AND live ground item entities (handles multi-drop ores/Fortune!).
                let gained = bb.count_any(count_items) - before;
                let leftover_drop = bb.snap.entities.iter().any(|e| {
                    e.kind == "item"
                        && e.distance <= 6.5
                        && count_items.contains(&e.mob_type.as_str())
                });
                if gained < mined || leftover_drop {
                    safe_collect_drop(ctl, bb, lp, 6);
                    bb.refresh(ctl)?;
                }
            }
            continue;
        }
        if bb.target_queue.is_stale() {
            let mut cands = Vec::new();
            let no_pillar = bb.throwaway_block().is_none();
            for &b in blocks {
                if let Ok(hits) = ctl.find_block(b, 48) {
                    cands.extend(hits.into_iter().filter(|p| {
                        !bb.bad_targets.contains(p)
                            && p.y >= -58
                            && (!no_pillar || p.y <= cur.y + 3)
                    }));
                }
            }
            bb.target_queue.refill(cur, cands, 16);
        }
        let Some(target) = bb.target_queue.pop_valid(&bb.bad_targets) else {
            return Ok(bb.count_any(count_items) >= target_count);
        };
        let no_pillar = bb.throwaway_block().is_none();
        let nav_goal = if no_pillar && target.y >= cur.y + 2 && target.y <= cur.y + 4 {
            BlockPos::new(target.x, cur.y, target.z)
        } else {
            target
        };
        let nav_r = if bb.world.has_exposed_face(target) {
            2
        } else {
            1
        };
        if !navigate_step_blocking(ctl, bb, nav_goal, nav_r, 26)? {
            bb.bad_targets.insert(target);
        }
    }
    Ok(bb.count_any(count_items) >= target_count)
}

/// Smooth 20 Hz `InputController` steering toward `dst` with eye-level look-ahead,
/// diagonal `w+a`/`w+d` strafing, sprint, and 1-block step-up jumping.
fn steer_chord_20hz(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
    dst: BlockPos,
    near: f64,
    sprint: bool,
) -> CtlResult<()> {
    let mut input = InputController::new();
    let deadline = Instant::now() + Duration::from_secs(6);
    let target = (dst.x as f64 + 0.5, dst.y as f64 + 1.45, dst.z as f64 + 0.5);
    let mut last_pos = bb.snap.state.pos;
    let mut stuck_ticks = 0u8;
    let mut tick_idx = 0u32;

    while Instant::now() < deadline {
        if (tick_idx & 3) == 0 {
            bb.refresh(ctl)?;
            if handle_nav_reflex(ctl, bb)? {
                input.release_all(ctl);
                return Ok(());
            }
        } else {
            bb.snap.state = ctl.state()?;
        }
        tick_idx += 1;
        let st = &bb.snap.state;
        let dx = target.0 - st.pos.0;
        let dz = target.2 - st.pos.2;
        if (dx * dx + dz * dz).sqrt() <= near && (st.block_pos.y - dst.y).abs() <= 2 {
            break;
        }
        let moved = ((st.pos.0 - last_pos.0).powi(2) + (st.pos.2 - last_pos.2).powi(2)).sqrt();
        last_pos = st.pos;
        stuck_ticks = if moved < 0.04 {
            stuck_ticks.saturating_add(1)
        } else {
            0
        };
        let need_jump = st.on_ground && (dst.y > st.block_pos.y || stuck_ticks >= 4);
        let desired = steer_toward(
            (st.pos.0, st.pos.1 + 1.62, st.pos.2),
            st.yaw,
            target,
            sprint && st.food > 6,
            need_jump,
            false,
        );
        input.apply(ctl, &desired)?;
        if stuck_ticks >= 12 {
            let _ = bb.world.sync_box(ctl, st.block_pos, 4, 3);
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    input.release_all(ctl);
    Ok(())
}
