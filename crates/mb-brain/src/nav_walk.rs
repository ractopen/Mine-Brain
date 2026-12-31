//! Smooth 20 Hz chord steering, checked Overworld sprint-hops, verified mining & bridging,
//! and stuck/liquid stall recovery.

use crate::action::{NavCheck, break_batch_continuous, break_block_cached, check_nav_reflex};
use crate::blackboard::Blackboard;
use crate::inventory::select_or_swap;
use crate::portal_mine::dam_nearby_water;
use crate::reflex_env::has_incoming_projectile;
use crate::trace;
use crate::verify::verify_place;
use mb_protocol::client::HorizonClient;
use mb_protocol::input::{InputController, steer_toward};
use mb_protocol::types::{BlockPos, CtlError, CtlResult};
use mb_world::astar::{MoveKind, PathStep};
use mb_world::blocks::{is_air_like, is_hazard, is_liquid, is_passable};
use std::time::{Duration, Instant};

pub(crate) struct KeyGuard<'a>(pub &'a dyn HorizonClient, pub &'static str);

impl Drop for KeyGuard<'_> {
    fn drop(&mut self) {
        let _ = self.0.run_raw(&["key", self.1, "up"]);
    }
}

pub(crate) fn check_loop_reflex(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
) -> CtlResult<NavCheck> {
    if bb.snap.state.user_takeover_active {
        return Ok(NavCheck::YieldUser);
    }
    let nc = check_nav_reflex(ctl, bb)?;
    if nc == NavCheck::AbortFatal {
        return Err(CtlError("respawn".into()));
    }
    Ok(nc)
}

fn look_p(ctl: &dyn HorizonClient, p: BlockPos, dy: f64) {
    let _ = ctl.look_at(p.x as f64 + 0.5, p.y as f64 + dy, p.z as f64 + 0.5);
}

fn safe_floor(bb: &Blackboard, p: BlockPos) -> bool {
    let f = p.offset(0, -1, 0);
    bb.world.height_at(f) >= 0.5 && !bb.world.is_hazard_at(f)
}

pub(crate) fn path_clear(
    bb: &Blackboard,
    a: BlockPos,
    b: BlockPos,
    n: i32,
    min_h: f32,
    max_h: i32,
) -> bool {
    let lerp = |u, v, k| u + ((v - u) as f64 * (k as f64 / n as f64)).round() as i32;
    (1..n).all(|k| {
        let p = BlockPos::new(lerp(a.x, b.x, k), lerp(a.y, b.y, k), lerp(a.z, b.z, k));
        (1..=3).any(|d| {
            let bl = bb.world.name_at(p.offset(0, -d, 0));
            !is_air_like(bl) && !is_hazard(bl)
        }) && !bb.world.is_hazard_at(p)
            && bb.world.height_at(p) <= min_h
            && (1..=max_h).all(|dy| bb.world.height_at(p.offset(0, dy, 0)) <= 0.0)
    })
}

pub(crate) fn try_overworld_fast_hop(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
    cur: BlockPos,
    goal: BlockPos,
    radius: i32,
    sprint: bool,
) -> CtlResult<bool> {
    let hd = cur.hdist(goal);
    if bb.snap.state.is_nether() || (cur.y - goal.y).abs() > 8 {
        return Ok(false);
    }
    let d = |a: i32, b: i32| ((a - b) as f64 * 16.0 / hd.max(1.0)).round() as i32;
    let (hop, near) = if hd <= 22.0 {
        (goal, radius.max(2) as f64)
    } else {
        (cur.offset(d(goal.x, cur.x), 0, d(goal.z, cur.z)), 2.0)
    };
    if !path_clear(bb, cur, hop, 4, 0.0, 1) {
        return Ok(false);
    }
    if cur.hdist(hop) >= 8.0 && bb.snap.state.food >= 10 && path_clear(bb, cur, hop, 6, 0.0, 2) {
        look_p(ctl, BlockPos::new(hop.x, cur.y, hop.z), 1.6);
        let arg = format!("{:.1}", ((cur.hdist(hop) - 2.0) / 7.0).clamp(0.6, 1.6));
        let _ = ctl.run_raw(&["move", "forward", &arg, "--sprint", "--jump"]);
    } else if steer_chord_20hz(ctl, bb, hop, near, sprint)? {
        return Ok(false);
    }
    bb.refresh(ctl)?;
    if bb.snap.state.block_pos.dist2(goal) + 2.0 < cur.dist2(goal) {
        return Ok(true);
    }
    trace::nav_event(bb, "nav_stall", "fast_hop_fallback", goal, cur.dist2(goal));
    Ok(false)
}

pub(crate) fn execute_mine_step(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
    steps: &[PathStep],
    i: usize,
    prev: BlockPos,
    cur: BlockPos,
) -> CtlResult<Option<(BlockPos, usize)>> {
    let step = steps[i];
    if step.pos.y < prev.y {
        let near = bb.snap.entities.iter().filter(|e| {
            matches!(
                e.mob_type.as_str(),
                "zombie" | "skeleton" | "creeper" | "spider" | "cave_spider" | "witch"
            ) && BlockPos::from_f64(e.pos.0, e.pos.1, e.pos.2).dist(step.pos) <= 6.0
        });
        if near.clone().any(|e| e.mob_type == "creeper") || near.count() >= 2 {
            trace::nav_event(bb, "nav_stall", "mob_pit_avoid", step.pos, 0.0);
            return Ok(None);
        }
    }
    let hold_w =
        step.pos.y == prev.y && safe_floor(bb, step.pos) && !bb.world.is_hazard_at(step.pos);
    let mut batch: Vec<BlockPos> = ((step.pos.y + 2)..=(prev.y + 1))
        .map(|h| BlockPos::new(step.pos.x, h, step.pos.z))
        .chain((step.pos.y > prev.y).then(|| prev.offset(0, 2, 0)))
        .chain([step.pos.offset(0, 1, 0), step.pos])
        .collect();
    let mut col_ends: Vec<(usize, BlockPos)> = vec![(batch.len(), step.pos)];
    let need = batch.len();
    if hold_w {
        let dir = (step.pos.x - prev.x, step.pos.z - prev.z);
        let mut last = step.pos;
        for k in 1..6usize {
            let Some(nx) = steps.get(i + k) else { break };
            if nx.kind != MoveKind::Mine
                || nx.pos.y != step.pos.y
                || (nx.pos.x - last.x, nx.pos.z - last.z) != dir
                || !safe_floor(bb, nx.pos)
                || bb.world.is_hazard_at(nx.pos)
            {
                break;
            }
            batch.extend([nx.pos.offset(0, 1, 0), nx.pos]);
            col_ends.push((batch.len(), nx.pos));
            last = nx.pos;
        }
    }
    let got = break_batch_continuous(ctl, bb, &batch, hold_w, 4500);
    if got < need {
        let _ = bb.world.sync_box(ctl, cur, 6, 4);
        return Ok(Some((prev, 0)));
    }
    let (mut dst, mut adv) = (step.pos, 1usize);
    for (idx, &(end_n, col_pos)) in col_ends.iter().enumerate() {
        if got >= end_n {
            (dst, adv) = (col_pos, idx + 1);
        }
    }
    let head = dst.offset(0, 1, 0);
    if ctl
        .block(head)
        .is_ok_and(|b| matches!(b.as_str(), "gravel" | "sand" | "red_sand"))
    {
        let _ = break_block_cached(ctl, bb, head, 4);
    }
    if ctl.state().map_or(true, |s| s.block_pos.dist(dst) > 0.75) {
        let _ = ctl.goto(dst, 0.55, true, 3);
    }
    Ok(Some((dst, adv)))
}

fn is_solid_blk(b: &str) -> bool {
    !is_air_like(b) && !is_liquid(b) && !is_passable(b)
}

/// Bridge up to 4 steps with `verify_place`, `shift` at edges, and immediate abort on hurt/projectile.
pub(crate) fn execute_bridge_steps(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
    steps: &[PathStep],
    start: BlockPos,
) -> CtlResult<(usize, BlockPos, bool)> {
    let Some(blk) = bb.throwaway_block() else {
        return Ok((0, start, false));
    };
    let (mut bridged, mut last, mut yielded) = (0usize, start, false);
    let _ = ctl.run_raw(&["key", "shift", "down"]);
    let shift_guard = KeyGuard(ctl, "shift");
    for st_k in steps.iter().take_while(|s| s.kind == MoveKind::Bridge) {
        bb.refresh(ctl)?;
        let s = &bb.snap.state;
        if s.hurt_time > 0
            || bb.events.recent_hurt(2).is_some()
            || bb.damage_taken.is_some()
            || has_incoming_projectile(ctl, s.pos)
        {
            trace::nav_event(bb, "bridge_abort", "knockback_or_projectile", st_k.pos, 0.0);
            break;
        }
        let nc = check_loop_reflex(ctl, bb)?;
        yielded = nc == NavCheck::YieldUser;
        if nc != NavCheck::Clear {
            break;
        }
        let flr = st_k.pos.offset(0, -1, 0);
        look_p(ctl, flr, 0.85);
        // `shift` stays held across loop; `sneak = true` in place() would release it.
        let mut ok = verify_place(ctl, bb, flr, &blk, None, false, false)?;
        if !ok && is_air_like(bb.world.name_at(flr)) && select_or_swap(ctl, bb, &blk)? {
            let e = |a: i32, b: i32| b as f64 + 0.5 + 0.49 * (a - b).signum() as f64;
            let _ = ctl.look_at(
                e(st_k.pos.x, last.x),
                last.y as f64 - 0.5,
                e(st_k.pos.z, last.z),
            );
            ok = verify_place(ctl, bb, flr, &blk, None, false, false)?;
        }
        if !ok || !ctl.block(flr).is_ok_and(|b| is_solid_blk(&b)) {
            let _ = bb.world.sync_box(ctl, flr, 3, 2);
            break;
        }
        look_p(ctl, st_k.pos, 0.5);
        let _ = ctl.goto(st_k.pos, 0.45, false, 3);
        (last, bridged) = (st_k.pos, bridged + 1);
    }
    drop(shift_guard);
    if !yielded && bridged == 0 {
        let _ = bb.world.sync_box(ctl, start, 6, 4);
    }
    Ok((bridged, last, yielded))
}

/// Smooth 20 Hz `InputController` steering toward `dst`. Returns `Ok(true)` if yielded to user.
pub(crate) fn steer_chord_20hz(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
    dst: BlockPos,
    near: f64,
    sprint: bool,
) -> CtlResult<bool> {
    let (mut input, deadline) = (
        InputController::new(),
        Instant::now() + Duration::from_secs(6),
    );
    let target = (dst.x as f64 + 0.5, dst.y as f64 + 1.45, dst.z as f64 + 0.5);
    let (mut last_pos, mut stuck, mut tick, mut yielded) = (bb.snap.state.pos, 0u8, 0u32, false);
    while Instant::now() < deadline {
        let nc = if (tick & 3) == 0 {
            bb.refresh(ctl)?;
            check_loop_reflex(ctl, bb)?
        } else {
            bb.snap.state = ctl.state()?;
            if bb.snap.state.user_takeover_active {
                NavCheck::YieldUser
            } else {
                NavCheck::Clear
            }
        };
        yielded = nc == NavCheck::YieldUser;
        if nc != NavCheck::Clear {
            break;
        }
        tick += 1;
        let st = &bb.snap.state;
        if (target.0 - st.pos.0).hypot(target.2 - st.pos.2) <= near
            && (st.block_pos.y - dst.y).abs() <= 2
        {
            break;
        }
        stuck = u8::from((st.pos.0 - last_pos.0).hypot(st.pos.2 - last_pos.2) < 0.04)
            * stuck.saturating_add(1);
        last_pos = st.pos;
        let jump = st.on_ground && (dst.y > st.block_pos.y || stuck >= 4);
        let eye = (st.pos.0, st.pos.1 + 1.62, st.pos.2);
        input.apply(
            ctl,
            &steer_toward(eye, st.yaw, target, sprint && st.food > 6, jump, false),
        )?;
        if stuck >= 12 {
            let _ = bb.world.sync_box(ctl, st.block_pos, 4, 3);
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    input.release_all(ctl);
    Ok(yielded)
}

pub(crate) fn handle_stall_recovery(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
    goal: BlockPos,
    step_to: BlockPos,
    first_kind: Option<MoveKind>,
) {
    let now = bb.snap.state.block_pos;
    if bb.world.name_at(now).contains("water")
        || bb.world.name_at(now.offset(0, 1, 0)).contains("water")
    {
        let _ = bb.world.sync_box(ctl, now, 6, 4);
        let _ = dam_nearby_water(ctl, bb);
    }
    let w = |p| bb.world.name_at(p);
    let (b1, b2) = (w(now.offset(0, -1, 0)), w(now.offset(0, -2, 0)));
    let safe_st = (1..=3).any(|d| is_solid_blk(w(step_to.offset(0, -d, 0))));
    let fw = |n: &str| n.ends_with("_fence") || n.ends_with("_wall");
    let (s, n2) = (step_to, now.offset(0, -2, 0));
    if b1.ends_with("_leaves")
        && goal.y < now.y
        && (1..=4).all(|d| !is_hazard(w(now.offset(0, -d, 0))))
    {
        let _ = break_block_cached(ctl, bb, now.offset(0, -1, 0), 3);
    } else if let Some(fb) = [s, s.offset(0, 1, 0), s.offset(0, -1, 0), n2]
        .into_iter()
        .find(|&p| fw(w(p)))
    {
        let _ = break_block_cached(ctl, bb, fb, 5);
    } else if is_air_like(b1)
        && fw(b2)
        && let Some(p) = [(0, 1), (0, -1), (1, 0), (-1, 0)]
            .into_iter()
            .map(|(x, z)| now.offset(x, -1, z))
            .find(|&p| is_air_like(w(p)) && is_air_like(w(p.offset(0, 1, 0))) && safe_floor(bb, p))
    {
        let _ = ctl.goto(p, 0.5, false, 3);
    } else if safe_st
        && (is_air_like(b1) || (first_kind == Some(MoveKind::Fall) && step_to.y < now.y))
    {
        look_p(ctl, BlockPos::new(step_to.x, now.y, step_to.z), 1.0);
        let cmd: &[&str] = if step_to.y > now.y {
            &["move", "forward", "0.35", "--jump"]
        } else {
            &["move", "forward", "0.45"]
        };
        let _ = ctl.run_raw(cmd);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mb_protocol::{MockClient, types::InventorySlot};
    use serde_json::json;

    fn stp(x: i32) -> PathStep {
        PathStep {
            pos: BlockPos::new(x, 64, 0),
            kind: MoveKind::Bridge,
        }
    }

    #[test]
    fn bridge_steps_keep_shift_held_through_goto() {
        let m = MockClient::default();
        m.set_response("state", json!({"player": {"pos": [0.5, 64.0, 0.5]}}));
        m.set_response(
            "inventory",
            json!({"slots": [{"slot": 2, "item": "minecraft:cobblestone", "count": 16}]}),
        );
        m.set_response(
            "blocks -18 54 -18 18 74 18",
            json!({"blocks": [[0, 63, 0, "minecraft:stone"]]}),
        );
        m.queue_response("getblock 1 63 0", json!({"block": "minecraft:air"}));
        m.set_response("getblock 1 63 0", json!({"block": "minecraft:cobblestone"}));
        let mut bb = Blackboard::new(true, 8.0);
        bb.refresh(&m).expect("refresh");
        let (n, _, yld) =
            execute_bridge_steps(&m, &mut bb, &[stp(1)], BlockPos::new(0, 64, 0)).expect("b");
        assert!(n == 1 && !yld);
        let cmds = m.recorded_commands();
        let p = |s: &str| cmds.iter().position(|c| c.starts_with(s)).expect(s);
        let (sd, pl, gt) = (
            p("key shift down"),
            p("place 1 63 0"),
            p("goto 1.50 64 0.50"),
        );
        let su = cmds.iter().rposition(|c| c == "key shift up").expect("su");
        assert!(
            sd < pl
                && pl < gt
                && gt < su
                && !cmds[pl].contains("--sneak")
                && !cmds[sd..gt].iter().any(|c| c == "key shift up")
        );
    }

    #[test]
    fn bridge_steps_release_shift_on_abort_fatal_error() {
        let m = MockClient::default();
        m.set_response(
            "state",
            json!({"player": {"pos": [0.5, 64.0, 0.5], "health": 0.0}}),
        );
        let mut bb = Blackboard::new(true, 8.0);
        bb.snap.slots.push(InventorySlot {
            slot: 2,
            item: "cobblestone".into(),
            count: 8,
            damage: 0,
        });
        assert!(execute_bridge_steps(&m, &mut bb, &[stp(1)], BlockPos::new(0, 64, 0)).is_err());
        let c = m.recorded_commands();
        assert!(c.iter().any(|x| x == "key shift down") && c.iter().any(|x| x == "key shift up"));
    }
}
