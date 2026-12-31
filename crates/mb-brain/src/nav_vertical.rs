//! Vertical navigation: 0.62m `y+2` & `y+3` overhang-safe pillaring, Nether `y>=120` ceiling
//! guard, replaceable foot-block clearing (`torch`/`snow`/`vine`), sand/gravel collapse & fluid
//! push recovery, and `climb_to_y` / `surface_to_sky`.

use crate::action::{NavCheck, break_batch_continuous, break_block_cached};
use crate::blackboard::Blackboard;
use crate::inventory::select_or_swap;
use crate::nav_walk::{KeyGuard, check_loop_reflex};
use crate::portal_mine::dam_nearby_water;
use crate::verify::verify_place;
use mb_protocol::client::HorizonClient;
use mb_protocol::types::{BlockPos, CtlResult};
use mb_world::blocks::{is_air_like, is_hazard, is_liquid, is_passable};
use std::time::{Duration, Instant};

fn is_replaceable_foot(b: &str) -> bool {
    !is_air_like(b)
        && !is_liquid(b)
        && (matches!(
            b,
            "torch" | "wall_torch" | "soul_torch" | "soul_wall_torch" | "snow" | "vine"
        ) || (is_passable(b) && !matches!(b, "nether_portal" | "end_portal" | "fire")))
}

/// Center on `base`, clear replaceable `torch`/`snow`/`vine` at `base`, and verify the `0.62m`
/// footprint at BOTH `base.y + 2` and `base.y + 3` (`y + 3.05` jump apex) is clear.
pub(crate) fn ensure_pillar_headroom(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
    base: BlockPos,
) -> CtlResult<bool> {
    if bb.snap.state.is_nether() && base.y >= 120 {
        return Ok(false);
    }
    if let Ok(st) = ctl.state() {
        if (st.pos.0 - (base.x as f64 + 0.5)).abs() > 0.12
            || (st.pos.2 - (base.z as f64 + 0.5)).abs() > 0.12
        {
            let _ = ctl.goto(base, 0.08, false, 3);
        }
    }
    if ctl.block(base).is_ok_and(|fb| is_replaceable_foot(&fb)) {
        let _ = ctl.break_block(base, 2);
        bb.world.clear_block(base);
    }
    let pos = ctl.state().map(|s| s.pos).unwrap_or((
        base.x as f64 + 0.5,
        base.y as f64,
        base.z as f64 + 0.5,
    ));
    let (min_x, max_x) = ((pos.0 - 0.30).floor() as i32, (pos.0 + 0.30).floor() as i32);
    let (min_z, max_z) = ((pos.2 - 0.30).floor() as i32, (pos.2 + 0.30).floor() as i32);
    for dy in [2_i32, 3] {
        for bx in min_x..=max_x {
            for bz in min_z..=max_z {
                let p = BlockPos::new(bx, base.y + dy, bz);
                for _ in 0..4 {
                    let Ok(b) = ctl.block(p) else { break };
                    if is_air_like(&b) || is_passable(&b) {
                        break;
                    }
                    if is_liquid(&b) || is_hazard(&b) {
                        return Ok(false);
                    }
                    let _ = break_block_cached(ctl, bb, p, 5);
                }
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

/// Fast jump-and-place underfoot assuming caller already centered on `base`, pre-cleared
/// overhead headroom (`base.y+2..=base.y+3`), and selected `blk`.
fn jump_place_underfoot(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
    base: BlockPos,
    blk: &str,
) -> CtlResult<bool> {
    let _ = ctl.look(bb.snap.state.yaw, 90.0);
    let _ = ctl.run_raw(&["key", "space", "down"]);
    let space_guard = KeyGuard(ctl, "space");
    let cleared = (0..7).any(|_| {
        let _ = ctl.run_raw(&["wait", "1"]);
        ctl.state().is_ok_and(|s| s.pos.1 >= base.y as f64 + 1.02)
    });
    let placed = cleared && verify_place(ctl, bb, base, blk, None, false, true)?;
    drop(space_guard);
    if !placed {
        let _ = bb.world.sync_box(ctl, base, 4, 4);
        return Ok(false);
    }
    let solid = ctl
        .block(base)
        .is_ok_and(|b| !is_air_like(&b) && !is_liquid(&b) && !is_passable(&b));
    let above = ctl.state().is_ok_and(|s| s.pos.1 > base.y as f64);
    Ok(solid && above)
}

/// Execute one verified 1-block jump-pillar at `base` using `verify_place(..., allow_underfoot_jump = true)`.
pub(crate) fn execute_pillar_step(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
    base: BlockPos,
    blk: &str,
) -> CtlResult<bool> {
    if !ensure_pillar_headroom(ctl, bb, base)? || !select_or_swap(ctl, bb, blk)? {
        let _ = bb.world.sync_box(ctl, base, 4, 4);
        return Ok(false);
    }
    jump_place_underfoot(ctl, bb, base, blk)
}

fn handle_fluid_push(ctl: &dyn HorizonClient, bb: &mut Blackboard, cur: BlockPos) -> bool {
    let foot = ctl.block(cur).unwrap_or_default();
    let head = ctl.block(cur.offset(0, 1, 0)).unwrap_or_default();
    if foot.contains("water") || head.contains("water") {
        let _ = bb.world.sync_box(ctl, cur, 6, 4);
        return dam_nearby_water(ctl, bb);
    }
    if foot.contains("lava") || head.contains("lava") || bb.events.recent_hurt(2).is_some() {
        let _ = bb.world.sync_box(ctl, cur, 6, 4);
        return false;
    }
    true
}

/// Fast 1x1 pillar-up (`break ceil -> jump -> verify_place underfoot`) with 2x1 diagonal
/// staircase fallback past liquid/gravel/sand/obsidian or Nether `y >= 120`.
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
        match check_loop_reflex(ctl, bb)? {
            NavCheck::YieldUser => return Ok(false),
            NavCheck::Handled => continue,
            _ => {}
        }
        let cur = bb.snap.state.block_pos;
        if step_n % 3 == 0 {
            let _ = bb.world.sync_box(ctl, cur, 4, 5);
        }
        if !handle_fluid_push(ctl, bb, cur) {
            stuck += 1;
            if stuck >= 12 {
                return Ok(false);
            }
            continue;
        }
        let open_exits = DIRS
            .iter()
            .filter(|&&(dx, dz)| {
                (-1..=1).any(|dy| {
                    let f = bb.world.name_at(cur.offset(dx, dy, dz));
                    let h = bb.world.name_at(cur.offset(dx, dy + 1, dz));
                    (is_air_like(f) || is_passable(f)) && (is_air_like(h) || is_passable(h))
                })
            })
            .count();
        if cur.y >= min_y
            && (!require_sky
                || (open_exits >= 2 && ctl.sky_light(cur.offset(0, 1, 0)).unwrap_or(0) >= 8))
        {
            return Ok(true);
        }
        if bb.snap.state.is_nether() && cur.y >= 120 {
            return Ok(false);
        }
        let (mut break_batch, mut safe_span) = (Vec::with_capacity(4), 0usize);
        for k in 2..=5 {
            let p = cur.offset(0, k, 0);
            let b = bb.world.name_at(p);
            let up = bb.world.name_at(cur.offset(0, k + 1, 0));
            if !(bb.world.is_safe_break(p)
                && b != "obsidian"
                && !is_liquid(up)
                && !is_hazard(up)
                && !matches!(up, "gravel" | "sand" | "red_sand"))
            {
                break;
            }
            safe_span += 1;
            if !is_air_like(b) && !is_passable(b) {
                break_batch.push(p);
            }
        }
        if safe_span >= 2 {
            if let Some(blk) = bb.throwaway_block() {
                let (px, _, pz) = bb.snap.state.pos;
                if (px - (cur.x as f64 + 0.5)).abs() > 0.12
                    || (pz - (cur.z as f64 + 0.5)).abs() > 0.12
                {
                    let _ = ctl.goto(cur, 0.08, false, 3);
                }
                let broken = if break_batch.is_empty() {
                    0
                } else {
                    break_batch_continuous(ctl, bb, &break_batch, false, 4500)
                };
                // `k in 2..=5` gives `safe_span - 1` jump-place steps where both `y+2` and `y+3` are pre-cleared.
                let clear_steps = if break_batch.is_empty() || broken == break_batch.len() {
                    safe_span.saturating_sub(1)
                } else {
                    broken.saturating_sub(1)
                };
                if clear_steps > 0 && select_or_swap(ctl, bb, &blk).unwrap_or(false) {
                    let mut climbed = 0usize;
                    for j in 0..clear_steps {
                        let place_at = cur.offset(0, j as i32, 0);
                        if bb.snap.state.is_nether() && place_at.y >= 120 {
                            break;
                        }
                        if j > 0 {
                            for _ in 0..5 {
                                if ctl
                                    .state()
                                    .is_ok_and(|s| s.on_ground && s.block_pos.y == place_at.y)
                                {
                                    break;
                                }
                                let _ = ctl.run_raw(&["wait", "1"]);
                            }
                        }
                        let ok = jump_place_underfoot(ctl, bb, place_at, &blk)?
                            || execute_pillar_step(ctl, bb, place_at, &blk)?;
                        if !ok {
                            break;
                        }
                        climbed += 1;
                    }
                    if climbed > 0 {
                        step_n += climbed as u32;
                        stuck = 0;
                        continue;
                    }
                }
            }
        }
        let (dx, dz) = DIRS[dir_i % 4];
        let step_flr = cur.offset(dx, 0, dz);
        let below_flr = cur.offset(dx, -1, dz);
        let cols = [
            cur.offset(0, 2, 0),
            cur.offset(dx, 1, dz),
            cur.offset(dx, 2, dz),
            cur.offset(dx, 3, dz),
        ];
        if cols
            .iter()
            .chain([&step_flr, &below_flr])
            .any(|&p| is_liquid(bb.world.name_at(p)) || is_hazard(bb.world.name_at(p)))
            || !(break_block_cached(ctl, bb, cols[0], 5)
                && break_block_cached(ctl, bb, cols[1], 5)
                && break_block_cached(ctl, bb, cols[2], 5))
        {
            let _ = bb.world.sync_box(ctl, cur, 3, 4);
            dir_i += 1;
            stuck += 1;
            if stuck >= 12 {
                return Ok(false);
            }
            continue;
        }
        if is_air_like(bb.world.name_at(step_flr)) || is_passable(bb.world.name_at(step_flr)) {
            let placed = bb.throwaway_block().is_some_and(|blk| {
                verify_place(ctl, bb, step_flr, &blk, None, false, false).unwrap_or(false)
            });
            if !placed {
                dir_i += 1;
                stuck += 1;
                if stuck >= 12 {
                    return Ok(false);
                }
                continue;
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

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use mb_protocol::MockClient;
    use mb_protocol::types::InventorySlot;
    use serde_json::json;

    #[test]
    fn pillar_clears_torch_at_base_and_y3_overhang() {
        let mock = MockClient::default();
        let base = BlockPos::new(1, 99, -4);
        mock.set_response(
            "state",
            json!({"player": {"pos": [1.5, 100.1, -3.5], "health": 20.0, "food": 20, "on_ground": false}}),
        );
        mock.queue_response("getblock 1 99 -4", json!({"block": "minecraft:torch"}));
        mock.queue_response("getblock 1 99 -4", json!({"block": "minecraft:torch"}));
        for _ in 0..2 {
            mock.queue_response(
                "getblock 1 99 -4",
                json!({"block": "minecraft:cobblestone"}),
            );
        }
        mock.queue_response("getblock 1 102 -4", json!({"block": "minecraft:stone"}));
        mock.queue_response("getblock 1 102 -4", json!({"block": "minecraft:air"}));

        let mut bb = Blackboard::new(true, 8.0);
        for (slot, item, count) in [(1, "stone_pickaxe", 1), (5, "cobblestone", 16)] {
            bb.snap.slots.push(InventorySlot {
                slot,
                item: item.into(),
                count,
                damage: 0,
            });
        }
        bb.world.set_block(base.offset(0, -1, 0), "minecraft:stone");
        bb.world.set_block(base.offset(0, 3, 0), "minecraft:stone");

        assert!(execute_pillar_step(&mock, &mut bb, base, "cobblestone").expect("pillar ok"));
        let cmds = mock.recorded_commands();
        assert!(cmds.iter().any(|c| c == "break 1 99 -4 --timeout 2"));
        assert!(cmds.iter().any(|c| c == "break 1 102 -4 --timeout 5"));
        assert!(cmds.iter().any(|c| c == "place 1 99 -4 --item cobblestone"));
    }
}
