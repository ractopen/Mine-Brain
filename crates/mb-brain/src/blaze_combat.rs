//! Tactical Nether Fortress Blaze combat: `simulation()` fireball reaction, `ballistics` bow
//! sniping for hovering/mid-range Blazes, safe eye-level `peek_wall` (never breaches bridge
//! floors), shield-and-sword melee, and Fortress corridor patrolling.

use crate::action::{ActiveAction, break_block_cached};
use crate::blackboard::Blackboard;
use crate::inventory::select_or_swap;
use crate::nav::navigate_step_blocking;
use crate::reflex::{ReflexOutcome, close_gui};
use crate::reflex_env::has_incoming_projectile;
use crate::stages_nether_fort::{find_safe_peek_block, is_junk_drop, safe_step_toward};
use mb_protocol::client::HorizonClient;
use mb_protocol::types::{BlockPos, CtlResult, EntityInfo};
use mb_world::ballistics::{Projectile, aim_at};
use std::time::Instant;

fn melee_blaze(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
    bid: &str,
    bpos: (f64, f64, f64),
    sh: bool,
    close: usize,
    hp: f64,
) {
    bb.set_shield(ctl, false);
    let _ = ctl.look_at(bpos.0, bpos.1 + 1.0, bpos.2);
    let _ = ctl.attack(bid);
    if sh && (close >= 2 || hp < 11.0) {
        bb.set_shield(ctl, true);
    }
    let _ = ctl.run_raw(&["wait", "4"]);
}

pub(crate) fn step_blaze_combat(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
) -> CtlResult<Option<ActiveAction>> {
    let st = bb.snap.state.clone();
    let shielded = bb.has_shield_equipped();

    if has_incoming_projectile(ctl, st.pos) {
        if shielded {
            bb.set_shield(ctl, true);
            let _ = ctl.run_raw(&["wait", "4"]);
            bb.last_decision = "blaze:sim_shield".into();
            return Ok(None);
        }
        let _ = ctl.run_raw(&["move", "left", "0.5"]);
        bb.last_decision = "blaze:sim_dodge".into();
        return Ok(None);
    }

    let blazes: Vec<(String, (f64, f64, f64), f64)> = bb
        .snap
        .entities
        .iter()
        .filter(|e| e.mob_type == "blaze" && e.distance <= 28.0)
        .map(|e| (e.id.clone(), e.pos, e.distance))
        .collect();
    let nearest_blaze = blazes
        .iter()
        .min_by(|a, b| {
            let ka = a.2 + if a.1.1 < st.pos.1 - 4.0 { 20.0 } else { 0.0 };
            let kb = b.2 + if b.1.1 < st.pos.1 - 4.0 { 20.0 } else { 0.0 };
            ka.total_cmp(&kb)
        })
        .cloned();

    let armor_pieces = bb.snap.armor.iter().filter(|(_, a)| a.is_some()).count();
    let blaze_hp_gate = if armor_pieces >= 3 { 8.5 } else { 14.5 };
    if st.health < blaze_hp_gate && (st.food < 19 || bb.best_food().is_some()) {
        if st.food < 20 {
            if let Some(food) = bb.best_food() {
                return Ok(Some(ActiveAction::Eat {
                    food,
                    started: Instant::now(),
                    hp0: st.health,
                    holding: false,
                }));
            }
        }
        if st.food >= 18 {
            if let Some((_, bpos, bdist)) = nearest_blaze {
                if bdist <= 14.0 {
                    let _ = ctl.look_at(bpos.0, bpos.1 + 1.1, bpos.2);
                    if shielded {
                        let _ = ctl.run_raw(&["key", "shift", "down"]);
                        bb.set_shield(ctl, true);
                        for c in [&["move", "back", "0.5"][..], &["wait", "16"]] {
                            let _ = ctl.run_raw(c);
                        }
                        bb.set_shield(ctl, false);
                        let _ = ctl.run_raw(&["key", "shift", "up"]);
                    } else {
                        let _ = ctl.run_raw(&["move", "back", "0.8"]);
                    }
                    return Ok(None);
                }
            }
        }
    }

    let is_valid_drop = |e: &EntityInfo| {
        if e.kind != "item" || e.distance > 10.0 || (e.pos.1 - st.pos.1).abs() > 2.2 {
            return false;
        }
        let ipos = BlockPos::from_f64(e.pos.0, e.pos.1, e.pos.2);
        !is_junk_drop(&e.mob_type)
            && !bb.near_recent_trash(ipos, 4.5)
            && (e.mob_type.contains("blaze")
                || matches!(e.mob_type.as_str(), "item" | "coal" | "bone"))
    };
    if let Some((dpos, ddist)) = bb
        .snap
        .entities
        .iter()
        .filter(|e| is_valid_drop(e))
        .min_by(|a, b| a.distance.total_cmp(&b.distance))
        .map(|e| (e.pos, e.distance))
    {
        let eye = (st.pos.0, st.pos.1 + 1.62, st.pos.2);
        let drop_los = bb
            .world
            .has_line_of_sight(eye, (dpos.0, dpos.1 + 0.3, dpos.2));
        let safe_far = nearest_blaze.as_ref().is_none_or(|b| b.2 > 4.5);
        if drop_los && (ddist <= 3.0 || safe_far) {
            bb.last_decision = format!("blaze:collect(d={ddist:.1})");
            bb.set_shield(ctl, false);
            let _ = ctl.collect(if ddist <= 3.0 { 4 } else { 8 });
            return Ok(None);
        } else if !drop_los && (safe_far || (ddist <= 3.5 && st.health >= 13.0)) {
            bb.last_decision = format!("blaze:nav_drop(d={ddist:.1})");
            bb.set_shield(ctl, false);
            let _ =
                navigate_step_blocking(ctl, bb, BlockPos::from_f64(dpos.0, dpos.1, dpos.2), 1, 3);
            return Ok(None);
        }
    }

    if let Some((bid, bpos, bdist)) = nearest_blaze {
        let close_blazes = blazes.iter().filter(|b| b.2 <= 8.5).count();
        if bdist <= 8.0 {
            let _ = bb.world.sync_box(ctl, st.block_pos, 4, 3);
        }
        let eye = (st.pos.0, st.pos.1 + 1.62, st.pos.2);
        let has_los = bb
            .world
            .has_line_of_sight(eye, (bpos.0, bpos.1 + 1.1, bpos.2));

        // Bow sniping via `mb_world::ballistics::aim_at` when Blaze is hovering or mid/long range.
        if has_los
            && bb.count("bow") > 0
            && bb.count("arrow") > 0
            && bdist >= 5.5
            && (bdist >= 7.0 || bpos.1 - st.pos.1 > 2.5)
            && aim_at(
                &Projectile::ARROW,
                [eye.0, eye.1, eye.2],
                [bpos.0, bpos.1 + 1.0, bpos.2],
            )
            .is_some()
        {
            bb.set_shield(ctl, false);
            bb.last_decision = format!("blaze:bow(d={bdist:.1})");
            let target = [bpos.0, bpos.1 + 1.0, bpos.2];
            return Ok(Some(ActiveAction::DrawBow {
                target,
                started: Instant::now(),
                holding: false,
            }));
        }

        if let Some(weapon) = bb.best_weapon() {
            let _ = select_or_swap(ctl, bb, &weapon);
        }
        let bblock = BlockPos::from_f64(bpos.0, bpos.1, bpos.2);
        if bdist <= 3.1 && has_los {
            bb.last_decision = format!("blaze:melee(d={bdist:.1},n={close_blazes})");
            melee_blaze(ctl, bb, &bid, bpos, shielded, close_blazes, st.health);
        } else if bdist > 3.1
            && bdist <= 4.5
            && has_los
            && (close_blazes <= 2 || st.health >= 11.0)
            && safe_step_toward(bb, st.pos, bpos)
        {
            bb.last_decision = format!("blaze:rush_melee(d={bdist:.1},n={close_blazes})");
            let _ = ctl.look_at(bpos.0, bpos.1 + 1.0, bpos.2);
            bb.set_shield(ctl, false);
            let _ = ctl.run_raw(&["move", "forward", "0.25"]);
        } else if close_blazes >= 3 && has_los {
            bb.last_decision = format!("blaze:3_los_back(d={bdist:.1},n={close_blazes})");
            let _ = ctl.look_at(bpos.0, bpos.1 + 1.1, bpos.2);
            let strafe = if ((bb.tick / 80) & 1) == 0 { "a" } else { "d" };
            bb.set_shield(ctl, shielded);
            let _ = ctl.run_raw(&["key", "s", "down"]);
            let _ = ctl.run_raw(&["key", strafe, "down"]);
            if (bb.tick & 7) == 0 && st.on_ground {
                let _ = ctl.run_raw(&["jump"]);
            }
            let _ = ctl.run_raw(&["wait", "6"]);
            let _ = ctl.run_raw(&["key", strafe, "up"]);
            let _ = ctl.run_raw(&["key", "s", "up"]);
        } else if has_los && bdist <= 14.0 && close_blazes <= 2 {
            if bpos.1 - st.pos.1 > 3.6 {
                bb.last_decision = format!("blaze:overhead_back(d={bdist:.1})");
                let _ = ctl.look_at(bpos.0, bpos.1 + 1.1, bpos.2);
                bb.set_shield(ctl, shielded);
                let _ = ctl.run_raw(&["move", "back", "0.5"]);
            } else if safe_step_toward(bb, st.pos, bpos) {
                bb.last_decision = format!("blaze:shield_walk(d={bdist:.1},n={close_blazes})");
                let p0 = st.pos;
                let _ = ctl.look_at(bpos.0, bpos.1 + 1.0, bpos.2);
                bb.set_shield(ctl, shielded);
                let _ = ctl.run_raw(if shielded {
                    &["move", "forward", "0.75"]
                } else {
                    &["move", "forward", "0.55", "--sprint"]
                });
                if ctl
                    .state()
                    .is_ok_and(|s| (s.pos.0 - p0.0).hypot(s.pos.2 - p0.2) < 0.25)
                {
                    bb.set_shield(ctl, false);
                    let _ = navigate_step_blocking(ctl, bb, bblock, 2, 4);
                }
            } else {
                bb.last_decision = format!("blaze:edge_hold(d={bdist:.1})");
                let _ = ctl.look_at(bpos.0, bpos.1 + 1.0, bpos.2);
                bb.set_shield(ctl, shielded);
                let _ = ctl.run_raw(&["wait", "4"]);
            }
        } else if !has_los && bpos.1 < st.pos.1 - 3.5 {
            bb.last_decision = format!("blaze:skip_deep(d={bdist:.1})");
            if let Some(&spawner) = ctl.find_block("spawner", 128).unwrap_or_default().first() {
                if st.block_pos.dist(spawner) > 9.0 {
                    let _ = navigate_step_blocking(ctl, bb, spawner.offset(4, 0, 4), 4, 15);
                } else {
                    let _ = ctl.run_raw(&["wait", "10"]);
                }
            } else {
                let _ = navigate_step_blocking(ctl, bb, bblock, 2, 10);
            }
        } else if !has_los
            && bdist <= 8.0
            && (bpos.1 - st.pos.1).abs() <= if close_blazes <= 2 { 4.5 } else { 3.8 }
            && (close_blazes <= 2 || (st.health >= 15.0 && bdist <= 5.5))
        {
            bb.last_decision = format!("blaze:peek_wall(d={bdist:.1},n={close_blazes})");
            let (peek_target, has_wall) = find_safe_peek_block(bb, eye, bpos, close_blazes);
            if let Some(w) = peek_target {
                bb.set_shield(ctl, false);
                if !break_block_cached(ctl, bb, w, 6) {
                    bb.bad_targets.insert(w);
                    if close_blazes <= 2 {
                        let _ = navigate_step_blocking(ctl, bb, bblock, 2, 2);
                    }
                }
            } else if bdist <= 3.1 && !has_wall {
                melee_blaze(ctl, bb, &bid, bpos, shielded, close_blazes, st.health);
            } else if bdist <= 6.0 && !has_wall && safe_step_toward(bb, st.pos, bpos) {
                bb.set_shield(ctl, false);
                let _ = ctl.look_at(bpos.0, bpos.1 + 1.0, bpos.2);
                let _ = ctl.run_raw(&["move", "forward", "0.3"]);
            } else if close_blazes <= 2 || st.health >= 14.0 {
                bb.set_shield(ctl, false);
                let _ = navigate_step_blocking(ctl, bb, bblock, 2, 3);
            } else {
                let _ = ctl.look_at(bpos.0, bpos.1 + 1.1, bpos.2);
                bb.set_shield(ctl, shielded);
                let _ = ctl.run_raw(&["move", "back", "0.5"]);
            }
        } else if bdist > 9.0 || close_blazes <= 2 {
            bb.last_decision = format!("blaze:nav_standoff(d={bdist:.1})");
            bb.set_shield(ctl, false);
            let _ = navigate_step_blocking(ctl, bb, bblock, if bdist > 9.0 { 6 } else { 2 }, 2);
        } else {
            bb.last_decision = format!("blaze:3_cover_back(d={bdist:.1})");
            let _ = ctl.look_at(bpos.0, bpos.1 + 1.1, bpos.2);
            let strafe = if ((bb.tick / 80) & 1) == 0 { "a" } else { "d" };
            bb.set_shield(ctl, shielded && has_los);
            for c in [
                &["key", "s", "down"][..],
                &["key", strafe, "down"],
                &["wait", "5"],
                &["key", strafe, "up"],
                &["key", "s", "up"],
            ] {
                let _ = ctl.run_raw(c);
            }
        }
        return Ok(None);
    }

    if let Some(&spawner) = ctl.find_block("spawner", 128).unwrap_or_default().first() {
        if st.block_pos.dist(spawner) > 9.0 {
            let nav_t = ((st.block_pos.dist(spawner) * 0.9) as u64).clamp(20, 60);
            let _ = navigate_step_blocking(ctl, bb, spawner.offset(4, 0, 4), 4, nav_t);
        } else {
            let _ = ctl.run_raw(&["wait", "20"]);
        }
    } else {
        const PATROL: [(i32, i32); 4] = [(24, 0), (0, -24), (-24, 0), (0, 24)];
        let (dx, dz) = PATROL[bb.fortress_patrol_idx % PATROL.len()];
        bb.fortress_patrol_idx = bb.fortress_patrol_idx.wrapping_add(1);
        let bricks: Vec<BlockPos> = ctl
            .find_block("nether_bricks", 96)
            .unwrap_or_default()
            .into_iter()
            .filter(|b| b.y >= 48)
            .collect();
        let target = if let Some(&nb) = bricks.first()
            && st.block_pos.hdist(nb) > 8.0
        {
            nb.offset(0, 1, 0)
        } else if let Some(&far) = bricks.iter().max_by_key(|b| {
            (b.x - st.block_pos.x) * dx.signum() + (b.z - st.block_pos.z) * dz.signum()
        }) {
            far.offset(0, 1, 0)
        } else {
            BlockPos::new(
                st.block_pos.x + dx,
                st.block_pos.y.clamp(56, 68),
                st.block_pos.z + dz,
            )
        };
        bb.last_decision = format!("blaze:patrol({},{},{})", target.x, target.y, target.z);
        let _ = navigate_step_blocking(ctl, bb, target, 4, 25);
    }
    Ok(None)
}

pub(crate) fn try_nether_ranged_shield(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
    mt: &str,
    mdist: f64,
    mpos: (f64, f64, f64),
    ranged: usize,
    hunting: bool,
) -> Option<ReflexOutcome> {
    close_gui(ctl, bb);
    if !bb.shield_held {
        let _ = ctl.stop();
    }
    if bb.snap.state.health < 12.0 && bb.snap.state.food < 19 && mdist > 9.5 {
        if let Some(food) = bb.best_food() {
            bb.set_shield(ctl, false);
            return Some(ReflexOutcome::RequestEat(food));
        }
    }
    let _ = ctl.look_at(mpos.0, mpos.1 + 1.2, mpos.2);
    if mt == "blaze" && !bb.shield_held && bb.snap.state.on_ground {
        let _ = ctl.run_raw(&["jump"]);
    }
    bb.set_shield(ctl, true);
    let armor_n = bb.snap.armor.iter().filter(|(_, a)| a.is_some()).count();
    let walk_hp = if armor_n >= 3 { 11.5 } else { 14.5 };
    let cmd: &[&str] = if ranged >= 2 && mdist < 5.0 {
        &["move", "back", "0.45"]
    } else if hunting
        && bb.snap.state.health >= walk_hp
        && mdist > 3.5
        && safe_step_toward(bb, bb.snap.state.pos, mpos)
    {
        &["move", "forward", "0.7"]
    } else {
        &["wait", "6"]
    };
    let _ = ctl.run_raw(cmd);
    Some(ReflexOutcome::Handled("nether_shield_block"))
}
