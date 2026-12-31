//! Cached single-block & continuous multi-block breaking with `looking_at` occlusion checks,
//! falling gravel/sand clearing, survival reflex/takeover preemption, and Nether lava guards.

use crate::blackboard::Blackboard;
use crate::inventory::select_or_swap;
use crate::reflex::{ReflexOutcome, evaluate_reflexes};
use crate::trace;
use crate::verify::check_exposed_lava;
use mb_protocol::client::HorizonClient;
use mb_protocol::types::BlockPos;
use mb_world::blocks::{is_air_like, is_passable};
use mb_world::rules::{best_tool_for_block, can_harvest};
use std::time::{Duration, Instant};

fn select_tool_for_break(ctl: &dyn HorizonClient, bb: &mut Blackboard, blk: &str) -> bool {
    if let Some(tool) = best_tool_for_block(blk, &bb.snap.slots) {
        if bb.snap.state.held.as_deref() == Some(tool.as_str()) {
            return true;
        }
        if select_or_swap(ctl, bb, &tool).unwrap_or(false) {
            bb.snap.state.held = Some(tool);
            return true;
        }
        let _ = bb.refresh(ctl);
        if !can_harvest(blk, &bb.snap.slots) {
            return false;
        }
        if let Some(t2) = best_tool_for_block(blk, &bb.snap.slots) {
            if select_or_swap(ctl, bb, &t2).unwrap_or(false) {
                bb.snap.state.held = Some(t2);
            }
        }
    } else if let Some(held) = bb.snap.state.held.clone() {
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
    true
}

fn clear_falling_collapse(ctl: &dyn HorizonClient, bb: &mut Blackboard, pos: BlockPos) {
    for _ in 0..6 {
        let Ok(cur) = ctl.block(pos) else { break };
        if is_air_like(&cur) || is_passable(&cur) {
            break;
        }
        let _ = ctl.break_block(pos, 3);
        bb.world.clear_block(pos);
    }
    let head = bb.snap.state.block_pos.offset(0, 1, 0);
    if head != pos {
        if let Ok(hb) = ctl.block(head) {
            if matches!(hb.as_str(), "gravel" | "sand" | "red_sand") {
                let _ = ctl.break_block(head, 3);
                bb.world.clear_block(head);
            }
        }
    }
}

/// Break one block with optimal tool selection, update `WorldCache`, and guard against exposed lava.
pub fn break_block_cached(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
    pos: BlockPos,
    timeout_s: u64,
) -> bool {
    if bb.snap.state.user_takeover_active {
        return false;
    }
    let blk = bb.world.name_at(pos).to_string();
    if is_air_like(&blk) || is_passable(&blk) {
        return true;
    }
    if !can_harvest(&blk, &bb.snap.slots) || !select_tool_for_break(ctl, bb, &blk) {
        return false;
    }
    if let Ok(v) = ctl.break_block(pos, timeout_s) {
        let failed = v.get("ok").and_then(|x| x.as_bool()) == Some(false)
            || v.get("broken").and_then(|x| x.as_bool()) == Some(false);
        if failed {
            if let Ok(live) = ctl.block(pos) {
                if is_air_like(&live) || is_passable(&live) {
                    bb.world.clear_block(pos);
                    let _ = check_exposed_lava(ctl, bb, pos);
                    return true;
                }
            }
            trace::break_event(bb, false, pos, &blk);
            return false;
        }
        bb.world.clear_block(pos);
        trace::break_event(bb, true, pos, &blk);
        if matches!(blk.as_str(), "gravel" | "sand" | "red_sand") {
            clear_falling_collapse(ctl, bb, pos);
        }
        let _ = check_exposed_lava(ctl, bb, pos);
        true
    } else {
        if let Ok(live) = ctl.block(pos) {
            if is_air_like(&live) || is_passable(&live) {
                bb.world.clear_block(pos);
                let _ = check_exposed_lava(ctl, bb, pos);
                return true;
            }
        }
        trace::break_event(bb, false, pos, &blk);
        false
    }
}

fn check_batch_occlusion(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
    target: BlockPos,
    todo: &[(BlockPos, String)],
    looking_at: Option<&(BlockPos, String, f64)>,
) {
    let Some((seen_pos, seen_blk, _)) = looking_at else {
        return;
    };
    if *seen_pos != target
        && !todo.iter().any(|(tp, _)| *tp == *seen_pos)
        && !is_air_like(seen_blk)
        && !is_passable(seen_blk)
        && seen_pos.dist(target) <= 3.5
        && bb.world.is_safe_break(*seen_pos)
        && can_harvest(seen_blk, &bb.snap.slots)
    {
        let _ = ctl.look_at(
            seen_pos.x as f64 + 0.5,
            seen_pos.y as f64 + 0.5,
            seen_pos.z as f64 + 0.5,
        );
    }
}

/// Break multiple blocks in a continuous `mouse left down` sweep, aborting immediately on
/// `user_takeover_active`, survival reflexes, or newly exposed lava.
pub fn break_batch_continuous(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
    targets: &[BlockPos],
    hold_w: bool,
    per_block_ms: u64,
) -> usize {
    if bb.snap.state.user_takeover_active {
        return 0;
    }
    let mut todo: Vec<(usize, BlockPos, String)> = Vec::with_capacity(targets.len());
    let mut stop_idx = targets.len();
    for (ti, &p) in targets.iter().enumerate() {
        let blk = bb.world.name_at(p).to_string();
        if is_air_like(&blk) || is_passable(&blk) {
            continue;
        }
        if !can_harvest(&blk, &bb.snap.slots) {
            stop_idx = ti;
            break;
        }
        todo.push((ti, p, blk));
    }
    if todo.is_empty() {
        return stop_idx;
    }
    let _ = select_tool_for_break(ctl, bb, &todo[0].2);
    let first = todo[0].1;
    let _ = ctl.look_at(
        first.x as f64 + 0.5,
        first.y as f64 + 0.5,
        first.z as f64 + 0.5,
    );
    let _ = ctl.run_raw(&["mouse", "left", "down"]);
    if hold_w {
        let _ = ctl.run_raw(&["key", "w", "down"]);
    }

    let mut cleared = stop_idx;
    let mut aborted = false;
    let per_limit = Duration::from_millis(per_block_ms.max(800));
    let mut last_reflex = Instant::now();
    let todo_pos: Vec<(BlockPos, String)> = todo.iter().map(|(_, p, b)| (*p, b.clone())).collect();

    for (idx, (ti, pos, blk)) in todo.iter().enumerate() {
        if bb.snap.state.user_takeover_active {
            cleared = *ti;
            break;
        }
        if idx > 0 {
            let _ = select_tool_for_break(ctl, bb, blk);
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
            if let Ok(st) = ctl.state() {
                if st.user_takeover_active {
                    aborted = true;
                    break;
                }
                check_batch_occlusion(ctl, bb, *pos, &todo_pos, st.looking_at_block.as_ref());
                let head = st.block_pos.offset(0, 1, 0);
                if ctl
                    .block(head)
                    .is_ok_and(|b| matches!(b.as_str(), "gravel" | "sand" | "red_sand"))
                {
                    let _ = ctl.look_at(
                        head.x as f64 + 0.5,
                        head.y as f64 + 0.5,
                        head.z as f64 + 0.5,
                    );
                }
            }
            if last_reflex.elapsed() >= Duration::from_millis(180) {
                last_reflex = Instant::now();
                if bb.refresh(ctl).is_ok()
                    && (bb.snap.state.user_takeover_active
                        || !matches!(evaluate_reflexes(ctl, bb), Ok(ReflexOutcome::Clear)))
                {
                    aborted = true;
                    break;
                }
            }
            if hold_w && last_aim.elapsed() >= Duration::from_millis(120) {
                let _ = ctl.look_at(pos.x as f64 + 0.5, pos.y as f64 + 0.5, pos.z as f64 + 0.5);
                last_aim = Instant::now();
            }
            std::thread::sleep(Duration::from_millis(45));
        }
        if aborted {
            cleared = *ti;
            break;
        }
        if popped {
            bb.world.clear_block(*pos);
            trace::break_event(bb, true, *pos, blk);
            if matches!(blk.as_str(), "gravel" | "sand" | "red_sand") {
                clear_falling_collapse(ctl, bb, *pos);
            }
            if check_exposed_lava(ctl, bb, *pos) {
                cleared = ti + 1;
                break;
            }
        } else {
            trace::break_event(bb, false, *pos, blk);
            cleared = *ti;
            break;
        }
    }

    if hold_w {
        let _ = ctl.run_raw(&["key", "w", "up"]);
    }
    let _ = ctl.run_raw(&["mouse", "left", "up"]);
    cleared
}

#[cfg(test)]
mod tests {
    use super::*;
    use mb_protocol::client::MockClient;
    use mb_protocol::types::InventorySlot;
    use serde_json::json;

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

    #[test]
    fn break_batch_aborts_on_exposed_nether_lava() {
        let mock = MockClient::default();
        mock.set_response(
            "state",
            json!({"dimension": "minecraft:the_nether", "player": {"pos": [0.5, 64.0, 0.5], "health": 20.0, "food": 20}}),
        );
        mock.set_response(
            "inventory",
            json!({"slots": [
                {"slot": 1, "item": "minecraft:stone_pickaxe", "count": 1},
                {"slot": 5, "item": "minecraft:cobblestone", "count": 8}
            ]}),
        );
        mock.set_response(
            "blocks",
            json!({"blocks": [[2, 64, 0, "minecraft:lava[level=1]"], [0, 63, 0, "minecraft:netherrack"]]}),
        );
        let mut bb = Blackboard::new(true, 8.0);
        bb.refresh(&mock).expect("refresh");
        let (b1, b2) = (BlockPos::new(1, 64, 0), BlockPos::new(2, 64, 0));
        bb.world.set_block(b1, "minecraft:netherrack");
        bb.world.set_block(b2, "minecraft:netherrack");
        assert_eq!(
            break_batch_continuous(&mock, &mut bb, &[b1, b2], true, 1000),
            1
        );
        let cmds = mock.recorded_commands();
        assert!(cmds.iter().any(|c| c == "mouse left up") && cmds.iter().any(|c| c == "key w up"));
    }
}
