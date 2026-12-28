//! 100% Horizon-Native Late-Mid Stages:
//! - `RecoverLoot`: sprint-avoidance return to saved death coordinates in `run_state.json`.
//! - `06_NetherFortress`: `/locate structure minecraft:fortress` -> lava-safe bridging -> Blaze spawner cover -> 7 Blaze Rods.
//! - `07_PearlsAndEyes`: Warped Forest 3x3 2-high cobblestone canopy Enderman farm (with Piglin gold bartering fallback) -> native portal return -> 14 Eyes of Ender + Bow & Arrows.

use crate::action::{
    ActiveAction, break_block_cached, handle_nav_reflex, mine_targets_until, navigate_step_blocking,
};
use crate::blackboard::{Blackboard, Stage};
use crate::craft::{craft_recipe, start_smelt};
use crate::inventory::{organize_and_pin, prune_clutter, select_or_swap};
use crate::loot::parse_locate_coords;
use crate::nav::climb_to_y;
use crate::portal::safe_dig_down_to;
use crate::portal_build::build_and_enter_portal_to;
use mb_protocol::client::HorizonClient;
use mb_protocol::types::{BlockPos, CtlError, CtlResult};
use mb_world::blocks::is_air_like;

fn is_junk_drop(item: &str) -> bool {
    matches!(
        item,
        "dirt"
            | "cobblestone"
            | "cobbled_deepslate"
            | "tuff"
            | "diorite"
            | "granite"
            | "andesite"
            | "calcite"
            | "gravel"
            | "sand"
            | "netherrack"
            | "leaf_litter"
            | "wheat_seeds"
            | "rotten_flesh"
            | "oak_sapling"
            | "birch_sapling"
            | "spruce_sapling"
            | "dark_oak_sapling"
            | "wildflowers"
            | "bush"
    )
}

/// Native sprint-avoidance death loot recovery using `run_state.json::last_death` (< 5m despawn)
/// and fallback withdrawal from a protected `stash` chest when drops expired or burned.
pub fn step_recover_loot(ctl: &dyn HorizonClient, bb: &mut Blackboard) -> CtlResult<()> {
    let wid = bb.world_id().to_string();
    let w = bb.run_state.world(&wid);
    if w.last_death.is_some() && !w.is_death_fresh(285) {
        println!("[Recover] Skipping expired death pile (>= 5m despawn limit)");
        bb.run_state.clear_last_death(&wid);
        bb.save_run_state();
    }
    if let Some((darr, dim)) = bb.run_state.world(&wid).last_death {
        if !bb.snap.state.dimension.contains(&dim) && dim != bb.snap.state.dimension {
            bb.run_state.clear_last_death(&wid);
            bb.save_run_state();
        } else {
            let dpos = BlockPos::from_array(darr);
            let nav_s = ((bb.snap.state.block_pos.dist(dpos) * 0.75) as u64).clamp(60, 150);
            println!(
                "[Recover] Native sprint recovery to death pos ({},{},{})",
                dpos.x, dpos.y, dpos.z
            );
            let _ = navigate_step_blocking(ctl, bb, dpos, 2, nav_s);
            bb.refresh(ctl)?;
            let arrived = bb.snap.state.block_pos.dist(dpos) <= 8.0;
            let mut cleared_valuable = false;
            if arrived {
                if bb.free_slots() <= 4 {
                    let _ = prune_clutter(ctl, bb, 10);
                }
                let _ = ctl.collect(16);
                for _ in 0..16 {
                    bb.refresh(ctl)?;
                    if handle_nav_reflex(ctl, bb)? {
                        break;
                    }
                    if bb.free_slots() <= 2 {
                        let _ = prune_clutter(ctl, bb, 10);
                    }
                    let Ok(ents) = ctl.entities(24) else { break };
                    let next_drop = ents
                        .into_iter()
                        .filter(|e| {
                            e.kind == "item"
                                && !is_junk_drop(&e.mob_type)
                                && BlockPos::from_f64(e.pos.0, e.pos.1, e.pos.2).dist(dpos) <= 22.0
                        })
                        .min_by(|a, b| a.distance.total_cmp(&b.distance));
                    let Some(it) = next_drop else {
                        cleared_valuable = true;
                        break;
                    };
                    let ipos = BlockPos::from_f64(it.pos.0, it.pos.1, it.pos.2);
                    let _ = navigate_step_blocking(ctl, bb, ipos, 0, 10);
                    let _ = ctl.collect(4);
                }
                bb.refresh(ctl)?;
                let _ = organize_and_pin(ctl, bb);
            }
            bb.recover_attempts = bb.recover_attempts.saturating_add(1);
            if (arrived && cleared_valuable) || bb.recover_attempts >= 3 {
                bb.recover_attempts = 0;
                bb.run_state.clear_last_death(&wid);
                bb.save_run_state();
            }
            return Ok(());
        }
    }
    let _ = crate::loot::withdraw_from_stash(ctl, bb)?;
    Ok(())
}

/// Build a 3x3 cobblestone roof at `y + 2` (2-block clearance) so 3-tall Endermen cannot hit us!
fn build_enderman_canopy(ctl: &dyn HorizonClient, bb: &mut Blackboard) -> BlockPos {
    let cur = bb.snap.state.block_pos;
    if let Some(blk) = bb.throwaway_block() {
        let _ = select_or_swap(ctl, bb, &blk);
        // Pillar anchor at (cur.x + 2, cur.y..=cur.y+2, cur.z) then roof 3x3 at cur.y+2.
        for dy in 0..=2 {
            let p = cur.offset(2, dy, 0);
            if is_air_like(bb.world.name_at(p)) && ctl.place(p, Some(&blk), false).is_ok() {
                bb.world.set_block(p, format!("minecraft:{blk}"));
            }
        }
        for dx in -1..=1 {
            for dz in -1..=1 {
                let p = cur.offset(dx, 2, dz);
                if is_air_like(bb.world.name_at(p)) && ctl.place(p, Some(&blk), false).is_ok() {
                    bb.world.set_block(p, format!("minecraft:{blk}"));
                }
            }
        }
    }
    cur
}

/// Travel long distances in the Nether safely by climbing to the `Y=114` solid Netherrack ceiling
/// highway, tunneling straight above `(tx, tz)`, and safely digging down to `target_y`.
fn nether_highway_travel(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
    tx: i32,
    target_y: i32,
    tz: i32,
    radius: i32,
    max_secs: u64,
) -> CtlResult<bool> {
    let cur = bb.snap.state.block_pos;
    let hdist = ((tx - cur.x) as f64).hypot((tz - cur.z) as f64);
    if hdist > 45.0 && cur.y < 108 {
        let _ = bb.world.sync_box(ctl, cur, 8, 6);
        if let Some(clear_spot) = [(0, -3), (-3, 0), (0, 3), (3, 0), (-2, -2), (2, -2)]
            .into_iter()
            .map(|(dx, dz)| cur.offset(dx, 0, dz))
            .find(|&p| {
                let (dry, _) = bb.world.safe_step_info(p);
                dry && (0..=4).all(|dy| bb.world.name_at(p.offset(0, dy, 0)) != "obsidian")
            })
        {
            let _ = navigate_step_blocking(ctl, bb, clear_spot, 1, 15);
        }
        let _ = climb_to_y(ctl, bb, 114, 90, false)?;
        bb.refresh(ctl)?;
    }
    let cur2 = bb.snap.state.block_pos;
    let hdist2 = ((tx - cur2.x) as f64).hypot((tz - cur2.z) as f64);
    if hdist2 > radius.max(18) as f64 {
        let cruise_y = cur2.y.clamp(110, 118);
        if !navigate_step_blocking(
            ctl,
            bb,
            BlockPos::new(tx, cruise_y, tz),
            radius.max(14),
            max_secs,
        )? {
            return Ok(false);
        }
        bb.refresh(ctl)?;
    }
    if bb.snap.state.block_pos.y > target_y + 6 {
        let _ = safe_dig_down_to(ctl, bb, target_y, 90, false)?;
        bb.refresh(ctl)?;
    }
    Ok(true)
}

/// True when 1.0m and 1.8m ahead toward `target` have solid non-lava footing within 2 blocks down.
fn safe_step_toward(bb: &Blackboard, pos: (f64, f64, f64), target: (f64, f64, f64)) -> bool {
    let dx = target.0 - pos.0;
    let dz = target.2 - pos.2;
    let len = dx.hypot(dz);
    if len < 0.1 {
        return true;
    }
    let ux = dx / len;
    let uz = dz / len;
    [1.0, 1.8].into_iter().all(|step| {
        let ax = pos.0 + ux * step;
        let az = pos.2 + uz * step;
        let p = BlockPos::from_f64(ax, pos.1, az);
        (-2..=0).any(|dy| {
            let n = bb.world.name_at(p.offset(0, dy, 0));
            !is_air_like(n)
                && !mb_world::blocks::is_passable(n)
                && !matches!(n, "lava" | "fire" | "soul_fire")
        })
    })
}

/// Tactical shield-and-sword Blaze combat:
/// 1. Never rushes below `15.5 HP` (eats/regens behind shield/distance first).
/// 2. Collects nearby dropped rods safely when no Blaze is in contact range.
/// 3. Single-target sword melee + shield-block cooldown (`0.6s`), pulling 1 Blaze at a time when
///    2+ Blazes are stacked instead of charging into a lethal multi-Blaze fireball overlap!
fn step_blaze_combat(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
) -> CtlResult<Option<ActiveAction>> {
    let st = bb.snap.state.clone();
    let shielded = bb.has_shield_equipped();
    let blazes: Vec<(String, (f64, f64, f64), f64)> = bb
        .snap
        .entities
        .iter()
        .filter(|e| e.mob_type == "blaze" && e.distance <= 24.0)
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

    // 1. HP regen gate: never rush Blazes at very low HP, and eat if hungry; scale threshold
    // with armor so full diamond armor doesn't stall forever at 11.7 HP when food is already 20.
    let armor_pieces = bb.snap.armor.iter().filter(|(_, a)| a.is_some()).count();
    let blaze_hp_gate = if armor_pieces >= 3 { 8.5 } else { 14.5 };
    if st.health < blaze_hp_gate && (st.food < 19 || bb.best_food().is_some()) {
        if st.food < 20 {
            if let Some(food) = bb.best_food() {
                return Ok(Some(ActiveAction::Eat {
                    food,
                    started: std::time::Instant::now(),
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
                        let _ = ctl.run_raw(&["mouse", "right", "down"]);
                        let _ = ctl.run_raw(&["move", "back", "0.5"]);
                        let _ = ctl.run_raw(&["wait", "16"]);
                        let _ = ctl.run_raw(&["mouse", "right", "up"]);
                        let _ = ctl.run_raw(&["key", "shift", "up"]);
                    } else {
                        let _ = ctl.run_raw(&["move", "back", "0.8"]);
                    }
                    return Ok(None);
                }
            }
        }
    }

    // 2. Collect dropped Blaze Rods safely (ignoring junk/pit drops below us or inside trash zones).
    let is_valid_drop = |e: &mb_protocol::types::EntityInfo| {
        if e.kind != "item" || e.distance > 10.0 || (e.pos.1 - st.pos.1).abs() > 2.2 {
            return false;
        }
        let ipos = BlockPos::from_f64(e.pos.0, e.pos.1, e.pos.2);
        !is_junk_drop(&e.mob_type)
            && !bb.near_recent_trash(ipos, 4.5)
            && (e.mob_type.contains("blaze")
                || e.mob_type == "item"
                || e.mob_type == "coal"
                || e.mob_type == "bone")
    };
    let best_drop = bb
        .snap
        .entities
        .iter()
        .filter(|e| is_valid_drop(e))
        .min_by(|a, b| a.distance.total_cmp(&b.distance))
        .map(|e| (e.pos, e.distance));
    if let Some((dpos, ddist)) = best_drop {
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
        } else if !drop_los && safe_far {
            bb.last_decision = format!("blaze:nav_drop(d={ddist:.1})");
            bb.set_shield(ctl, false);
            let dblock = BlockPos::from_f64(dpos.0, dpos.1, dpos.2);
            let _ = navigate_step_blocking(ctl, bb, dblock, 1, 3);
            return Ok(None);
        }
    }

    // 3. Engage nearest Blaze tactically (never mining straight into a multi-Blaze stack!).
    if let Some((bid, bpos, bdist)) = nearest_blaze {
        let close_blazes = blazes.iter().filter(|b| b.2 <= 8.5).count();
        if bdist <= 8.0 {
            let _ = bb.world.sync_box(ctl, st.block_pos, 4, 3);
        }
        let eye = (st.pos.0, st.pos.1 + 1.62, st.pos.2);
        let has_los = bb
            .world
            .has_line_of_sight(eye, (bpos.0, bpos.1 + 1.1, bpos.2));
        if let Some(weapon) = bb.best_weapon() {
            let _ = select_or_swap(ctl, bb, &weapon);
        }
        if bdist <= 3.1 && has_los {
            bb.last_decision = format!("blaze:melee(d={bdist:.1},n={close_blazes})");
            bb.set_shield(ctl, false);
            let _ = ctl.look_at(bpos.0, bpos.1 + 1.0, bpos.2);
            let _ = ctl.attack(&bid);
            if shielded && (close_blazes >= 2 || st.health < 11.0) {
                bb.set_shield(ctl, true);
            }
            let _ = ctl.run_raw(&["wait", "4"]);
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
        } else if has_los
            && bdist > 3.1
            && bdist <= 6.0
            && bpos.1 - st.pos.1 > 2.3
            && st.health >= 13.0
            && st.on_ground
            && is_air_like(bb.world.name_at(st.block_pos.offset(0, 2, 0)))
            && bb.throwaway_block().is_some()
        {
            if let Some(blk) = bb.throwaway_block() {
                bb.last_decision =
                    format!("blaze:pillar_up(d={bdist:.1},dy={:.1})", bpos.1 - st.pos.1);
                bb.set_shield(ctl, false);
                let _ = select_or_swap(ctl, bb, &blk);
                let _ = ctl.run_raw(&["jump"]);
                let _ = ctl.run_raw(&["wait", "3"]);
                if ctl.place(st.block_pos, Some(&blk), false).is_ok() {
                    bb.world.set_block(st.block_pos, format!("minecraft:{blk}"));
                }
                if shielded {
                    bb.set_shield(ctl, true);
                }
            }
        } else if close_blazes >= 3 && has_los {
            bb.last_decision = format!("blaze:3_los_back(d={bdist:.1},n={close_blazes})");
            // 3+ Blazes in LOS: back up + strafe sideways with shield raised so corners never trap us.
            let _ = ctl.look_at(bpos.0, bpos.1 + 1.1, bpos.2);
            let strafe = if ((bb.tick / 80) & 1) == 0 { "a" } else { "d" };
            if shielded {
                bb.set_shield(ctl, true);
                let _ = ctl.run_raw(&["key", "s", "down"]);
                let _ = ctl.run_raw(&["key", strafe, "down"]);
                if (bb.tick & 7) == 0 && st.on_ground {
                    let _ = ctl.run_raw(&["jump"]);
                }
                let _ = ctl.run_raw(&["wait", "6"]);
                let _ = ctl.run_raw(&["key", strafe, "up"]);
                let _ = ctl.run_raw(&["key", "s", "up"]);
            } else {
                let _ = ctl.run_raw(&["key", "s", "down"]);
                let _ = ctl.run_raw(&["key", strafe, "down"]);
                if (bb.tick & 7) == 0 && st.on_ground {
                    let _ = ctl.run_raw(&["jump"]);
                }
                let _ = ctl.run_raw(&["wait", "6"]);
                let _ = ctl.run_raw(&["key", strafe, "up"]);
                let _ = ctl.run_raw(&["key", "s", "up"]);
            }
        } else if close_blazes == 2
            && has_los
            && st.health >= 14.5
            && safe_step_toward(bb, st.pos, bpos)
        {
            bb.last_decision = format!("blaze:2_los_push(d={bdist:.1})");
            // 2 Blazes in LOS: walk forward WITH shield raised to block fireballs while
            // closing straight into diamond_sword reach!
            let _ = ctl.look_at(bpos.0, bpos.1 + 1.1, bpos.2);
            if shielded {
                bb.set_shield(ctl, true);
                let _ = ctl.run_raw(&["move", "forward", "1.0"]);
            } else {
                let _ = ctl.run_raw(&["move", "forward", "0.6", "--sprint"]);
            }
        } else if has_los && bdist <= 14.0 && close_blazes <= 2 {
            // 1-2 Blazes: if hovering > 3.6m overhead, back up with shield raised to pull them down!
            if bpos.1 - st.pos.1 > 3.6 {
                bb.last_decision = format!(
                    "blaze:overhead_back(d={bdist:.1},dy={:.1})",
                    bpos.1 - st.pos.1
                );
                let _ = ctl.look_at(bpos.0, bpos.1 + 1.1, bpos.2);
                if shielded {
                    bb.set_shield(ctl, true);
                    let _ = ctl.run_raw(&["move", "back", "0.5"]);
                    let _ = ctl.run_raw(&["wait", "2"]);
                } else {
                    let _ = ctl.run_raw(&["move", "back", "0.6"]);
                }
            } else if safe_step_toward(bb, st.pos, bpos) {
                bb.last_decision = format!("blaze:shield_walk(d={bdist:.1},n={close_blazes})");
                let p0 = st.pos;
                let _ = ctl.look_at(bpos.0, bpos.1 + 1.0, bpos.2);
                if shielded {
                    bb.set_shield(ctl, true);
                    let _ = ctl.run_raw(&["move", "forward", "0.75"]);
                } else {
                    let _ = ctl.run_raw(&["move", "forward", "0.55", "--sprint"]);
                }
                if ctl
                    .state()
                    .is_ok_and(|s| (s.pos.0 - p0.0).hypot(s.pos.2 - p0.2) < 0.25)
                {
                    bb.set_shield(ctl, false);
                    let bblock = BlockPos::from_f64(bpos.0, bpos.1, bpos.2);
                    let _ = navigate_step_blocking(ctl, bb, bblock, 2, 4);
                }
            } else {
                bb.last_decision = format!("blaze:edge_hold(d={bdist:.1},n={close_blazes})");
                let _ = ctl.look_at(bpos.0, bpos.1 + 1.0, bpos.2);
                if shielded {
                    bb.set_shield(ctl, true);
                    let _ = ctl.run_raw(&["wait", "4"]);
                }
            }
        } else if has_los && bdist > 5.5 && close_blazes >= 3 {
            bb.last_decision = format!("blaze:3_doorway_shield(d={bdist:.1})");
            // 3+ Blazes in the room: hold doorway/cover with continuous shield at 10 Hz!
            let _ = ctl.look_at(bpos.0, bpos.1 + 1.1, bpos.2);
            if shielded {
                bb.set_shield(ctl, true);
                let _ = ctl.run_raw(&["wait", "2"]);
            } else {
                let _ = ctl.run_raw(&["wait", "2"]);
            }
        } else if !has_los && bpos.1 < st.pos.1 - 3.5 {
            bb.last_decision = format!("blaze:skip_deep(d={bdist:.1},dy={:.1})", bpos.1 - st.pos.1);
            // Never dig a vertical pit down into Netherrack after a Blaze below the Fortress;
            // route toward the spawner or Fortress bricks on our level instead.
            if let Some(&spawner) = ctl.find_block("spawner", 64).unwrap_or_default().first() {
                if st.block_pos.dist(spawner) > 9.0 {
                    let _ = navigate_step_blocking(ctl, bb, spawner.offset(4, 0, 4), 4, 15);
                } else {
                    let _ = ctl.run_raw(&["wait", "10"]);
                }
            }
        } else if !has_los
            && bdist <= 8.0
            && (bpos.1 - st.pos.1).abs() <= if close_blazes <= 2 { 4.5 } else { 3.8 }
            && (close_blazes <= 2 || (st.health >= 15.0 && bdist <= 5.5))
        {
            bb.last_decision = format!("blaze:peek_wall(d={bdist:.1},n={close_blazes})");
            // Open a one-block eye-level firing window: step at 0.2m so we match has_line_of_sight.
            let (dx, dy, dz) = (bpos.0 - eye.0, bpos.1 + 1.1 - eye.1, bpos.2 - eye.2);
            let len = (dx * dx + dy * dy + dz * dz).sqrt().max(0.1);
            let wall = (1..=((len * 5.0) as i32))
                .map(|i| i as f64 * 0.2)
                .find_map(|t| {
                    let p = BlockPos::from_f64(
                        eye.0 + dx / len * t,
                        eye.1 + dy / len * t,
                        eye.2 + dz / len * t,
                    );
                    let n = bb.world.name_at(p);
                    (!is_air_like(n)
                        && !mb_world::blocks::is_passable(n)
                        && !matches!(n, "fire" | "soul_fire")
                        && !bb.bad_targets.contains(&p))
                    .then_some(p)
                });
            let peek_target = wall.and_then(|w| {
                if w.dist(st.block_pos) <= 4.2 && (close_blazes <= 2 || w.y == st.block_pos.y + 1) {
                    Some(w)
                } else {
                    let eye_w = BlockPos::new(w.x, st.block_pos.y + 1, w.z);
                    let n = bb.world.name_at(eye_w);
                    (eye_w != st.block_pos.offset(0, 1, 0)
                        && eye_w.dist(st.block_pos) <= 4.2
                        && !is_air_like(n)
                        && !mb_world::blocks::is_passable(n)
                        && !matches!(n, "fire" | "soul_fire")
                        && !bb.bad_targets.contains(&eye_w))
                    .then_some(eye_w)
                }
            });
            if let Some(w) = peek_target {
                bb.set_shield(ctl, false);
                if !break_block_cached(ctl, bb, w, 6) {
                    bb.bad_targets.insert(w);
                    if close_blazes <= 2 {
                        let bblock = BlockPos::from_f64(bpos.0, bpos.1, bpos.2);
                        let _ = navigate_step_blocking(ctl, bb, bblock, 2, 2);
                    }
                }
            } else if bdist <= 3.1 && wall.is_none() {
                bb.set_shield(ctl, false);
                let _ = ctl.look_at(bpos.0, bpos.1 + 1.0, bpos.2);
                let _ = ctl.attack(&bid);
                if shielded && (close_blazes >= 2 || st.health < 11.0) {
                    bb.set_shield(ctl, true);
                }
                let _ = ctl.run_raw(&["wait", "4"]);
            } else if bdist <= 6.0 && wall.is_none() && safe_step_toward(bb, st.pos, bpos) {
                bb.set_shield(ctl, false);
                let _ = ctl.look_at(bpos.0, bpos.1 + 1.0, bpos.2);
                if st.on_ground && bpos.1 > st.pos.1 + 0.5 {
                    let _ = ctl.run_raw(&["jump"]);
                }
                let _ = ctl.run_raw(&["move", "forward", "0.3"]);
            } else if close_blazes <= 2 {
                bb.set_shield(ctl, false);
                let bblock = BlockPos::from_f64(bpos.0, bpos.1, bpos.2);
                let _ = navigate_step_blocking(ctl, bb, bblock, 2, 2);
            } else if shielded {
                // No LOS behind cover: drop shield and step diagonally to pull Blazes into slit.
                bb.set_shield(ctl, false);
                let strafe = if ((bb.tick / 80) & 1) == 0 { "a" } else { "d" };
                let _ = ctl.look_at(bpos.0, bpos.1 + 1.1, bpos.2);
                let _ = ctl.run_raw(&["key", "s", "down"]);
                let _ = ctl.run_raw(&["key", strafe, "down"]);
                let _ = ctl.run_raw(&["wait", "4"]);
                let _ = ctl.run_raw(&["key", strafe, "up"]);
                let _ = ctl.run_raw(&["key", "s", "up"]);
            }
        } else if bdist > 9.0 || close_blazes <= 2 {
            bb.last_decision = format!("blaze:nav_standoff(d={bdist:.1},n={close_blazes})");
            bb.set_shield(ctl, false);
            // Distant Blaze: route to 6-block standoff; <=2 nearby Blazes behind walls: close to 2m.
            let bblock = BlockPos::from_f64(bpos.0, bpos.1, bpos.2);
            let near = if bdist > 9.0 { 6 } else { 2 };
            let _ = navigate_step_blocking(ctl, bb, bblock, near, 2);
        } else if bdist <= 2.6 {
            bb.last_decision = format!("blaze:point_blank(d={bdist:.1},n={close_blazes})");
            bb.set_shield(ctl, false);
            let _ = ctl.look_at(bpos.0, bpos.1 + 1.0, bpos.2);
            let _ = ctl.attack(&bid);
            if shielded && (close_blazes >= 2 || st.health < 11.0) {
                bb.set_shield(ctl, true);
            }
            let _ = ctl.run_raw(&["wait", "4"]);
        } else {
            // 3+ Blazes right outside cover (<= 9m): back up + strafe with shield raised!
            bb.last_decision =
                format!("blaze:3_cover_back(d={bdist:.1},n={close_blazes},los={has_los})");
            let _ = ctl.look_at(bpos.0, bpos.1 + 1.1, bpos.2);
            let strafe = if ((bb.tick / 80) & 1) == 0 { "a" } else { "d" };
            if shielded && has_los {
                bb.set_shield(ctl, true);
            } else {
                bb.set_shield(ctl, false);
            }
            let _ = ctl.run_raw(&["key", "s", "down"]);
            let _ = ctl.run_raw(&["key", strafe, "down"]);
            if (bb.tick & 7) == 0 && st.on_ground {
                let _ = ctl.run_raw(&["jump"]);
            }
            let _ = ctl.run_raw(&["wait", "5"]);
            let _ = ctl.run_raw(&["key", strafe, "up"]);
            let _ = ctl.run_raw(&["key", "s", "up"]);
        }
        return Ok(None);
    }

    // No Blaze within 24m: approach spawner cautiously (stay 5 blocks clear) or patrol Fortress corridors.
    if let Some(&spawner) = ctl.find_block("spawner", 64).unwrap_or_default().first() {
        let cur = bb.snap.state.block_pos;
        if cur.dist(spawner) > 9.0 {
            let _ = navigate_step_blocking(ctl, bb, spawner.offset(4, 0, 4), 4, 25);
        } else {
            let _ = ctl.run_raw(&["wait", "20"]);
        }
    } else {
        // `find_block` caps at 16 nearest blocks; project 20m through any nearby fence/brick
        // cluster when outside, and otherwise step 24m along cardinal Fortress axes each attempt.
        let fences = ctl.find_block("nether_brick_fence", 64).unwrap_or_default();
        let bricks = ctl.find_block("nether_bricks", 48).unwrap_or_default();
        let nearest_brick_hdist = bricks
            .iter()
            .map(|b| b.hdist(st.block_pos))
            .fold(f64::INFINITY, f64::min);
        let target = if nearest_brick_hdist > 5.0 && (!fences.is_empty() || !bricks.is_empty()) {
            let sample = if !fences.is_empty() { &fences } else { &bricks };
            let n = sample.len() as f64;
            let cx = sample.iter().map(|p| p.x as f64).sum::<f64>() / n;
            let cy = (sample.iter().map(|p| p.y as f64).sum::<f64>() / n).round() as i32;
            let cz = sample.iter().map(|p| p.z as f64).sum::<f64>() / n;
            let dx = cx - st.block_pos.x as f64;
            let dz = cz - st.block_pos.z as f64;
            let len = dx.hypot(dz).max(1.0);
            BlockPos::new(
                st.block_pos.x + (dx / len * 20.0).round() as i32,
                cy.clamp(55, 70),
                st.block_pos.z + (dz / len * 20.0).round() as i32,
            )
        } else {
            const PATROL: [(i32, i32); 4] = [(24, 0), (0, -24), (-24, 0), (0, 24)];
            let idx = bb.fortress_patrol_idx % PATROL.len();
            bb.fortress_patrol_idx = bb.fortress_patrol_idx.wrapping_add(1);
            let (dx, dz) = PATROL[idx];
            BlockPos::new(
                st.block_pos.x + dx,
                st.block_pos.y.clamp(56, 68),
                st.block_pos.z + dz,
            )
        };
        bb.last_decision = format!("blaze:patrol({},{},{})", target.x, target.y, target.z);
        let _ = navigate_step_blocking(ctl, bb, target, 4, 20);
    }
    Ok(None)
}

/// Step-wise cavern descent when `safe_dig_down_to` hits an open ceiling above a Nether Fortress.
fn descend_toward_fortress(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
    nb: BlockPos,
) -> CtlResult<bool> {
    let cur = bb.snap.state.block_pos;
    // Find intermediate solid ledges (`nether_bricks` or `netherrack`) between `nb.y` and `cur.y - 6`
    // so A* can step down 6-14 blocks at a time instead of failing a 45-block vertical drop.
    let mut ledges: Vec<BlockPos> = ctl
        .find_block("nether_bricks", 64)
        .unwrap_or_default()
        .into_iter()
        .chain(ctl.find_block("netherrack", 48).unwrap_or_default())
        .filter(|p| p.y >= nb.y && p.y <= cur.y - 5)
        .collect();
    ledges.sort_by(|a, b| {
        let a_score = (cur.y - a.y) + (a.hdist(nb) as i32);
        let b_score = (cur.y - b.y) + (b.hdist(nb) as i32);
        a_score.cmp(&b_score)
    });
    for ledge in ledges.into_iter().take(4) {
        if navigate_step_blocking(ctl, bb, ledge.offset(0, 1, 0), 3, 35)? {
            let now = bb.snap.state.block_pos;
            if now.y <= nb.y + 8 {
                return Ok(true);
            }
            if now.y < cur.y - 4 {
                let _ = safe_dig_down_to(ctl, bb, nb.y + 2, 90, false)?;
                return Ok(bb.snap.state.block_pos.y <= nb.y + 8);
            }
        }
    }
    Ok(false)
}

pub fn step_nether_stage(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
    stage: Stage,
) -> CtlResult<Option<ActiveAction>> {
    // Preserve a low-durability diamond_pickaxe (<= 410 uses left) by crafting a cheap stone_pickaxe
    // for Netherrack tunneling whenever we have cobbled_deepslate/cobblestone + wood on hand.
    let dia_low = bb
        .snap
        .slots
        .iter()
        .any(|s| s.count > 0 && s.item == "diamond_pickaxe" && s.damage >= 1150);
    // Craft a backup diamond_pickaxe if current one is below ~210 uses and we have 3+ diamonds.
    let dia_critical = bb
        .snap
        .slots
        .iter()
        .all(|s| s.item != "diamond_pickaxe" || s.damage >= 1350);
    if dia_critical
        && bb.count("diamond") >= 3
        && bb.wood_plank_equivalents() >= 2
        && bb
            .nearest_entity(
                &["blaze", "wither_skeleton", "skeleton", "ghast", "zombie"],
                8.0,
            )
            .is_none()
    {
        let _ = craft_recipe(ctl, bb, "diamond_pickaxe");
    }
    if dia_low
        && bb.count("stone_pickaxe") == 0
        && bb.count_any(mb_world::rules::STONE_MATS) >= 3
        && bb.wood_plank_equivalents() >= 2
    {
        let _ = craft_recipe(ctl, bb, "stone_pickaxe");
    }
    // Craft & equip diamond armor (chestplate/leggings/helmet, keeping golden_boots for Piglins)
    // whenever safe and carrying spare diamonds.
    if bb.count("diamond") >= 5
        && bb
            .nearest_entity(
                &["blaze", "wither_skeleton", "skeleton", "ghast", "zombie"],
                8.0,
            )
            .is_none()
    {
        for (piece, cost) in [
            ("diamond_chestplate", 8),
            ("diamond_leggings", 7),
            ("diamond_helmet", 5),
        ] {
            if !bb.has_item_or_equipped(piece)
                && bb.count("diamond") >= cost
                && craft_recipe(ctl, bb, piece).is_ok()
            {
                let _ = organize_and_pin(ctl, bb);
            }
        }
    }
    match stage {
        Stage::NetherFortress => {
            // Eat/rest before tunneling deeper if hurt and hungry; scale threshold with armor.
            let hp = bb.snap.state.health;
            let armor_pieces = bb.snap.armor.iter().filter(|(_, a)| a.is_some()).count();
            let tunnel_hp_gate = if armor_pieces >= 3 { 9.5 } else { 15.5 };
            let threat_near = bb
                .nearest_entity(&["wither_skeleton", "blaze", "ghast", "skeleton"], 7.0)
                .is_some();
            if hp < tunnel_hp_gate && bb.snap.state.food < 20 && !threat_near {
                if let Some(food) = bb.best_food() {
                    return Ok(Some(ActiveAction::Eat {
                        food,
                        started: std::time::Instant::now(),
                        hp0: hp,
                        holding: false,
                    }));
                }
            }
            if bb
                .snap
                .slots
                .iter()
                .map(|s| mb_world::rules::pickaxe_tier(&s.item))
                .max()
                .unwrap_or(0)
                == 0
                && bb.count_any(mb_world::rules::STONE_MATS) >= 3
            {
                let _ = crate::craft::craft_recipe(ctl, bb, "stone_pickaxe");
            }
            let bricks = ctl.find_block("nether_bricks", 72).unwrap_or_default();
            if bricks.is_empty() {
                let reply = ctl.command("locate structure minecraft:fortress")?;
                let Some((fx, fz)) = parse_locate_coords(&reply.to_string()) else {
                    return Err(CtlError("Failed to locate minecraft:fortress".into()));
                };
                println!(
                    "[Nether] Located Fortress at ({fx}, {fz}); climbing to Y=114 ceiling highway..."
                );
                if !nether_highway_travel(ctl, bb, fx, 64, fz, 18, 240)? {
                    return Err(CtlError("Timed out routing to Nether Fortress".into()));
                }
                if bb.snap.state.block_pos.y > 85 {
                    let _ = safe_dig_down_to(ctl, bb, 72, 90, false)?;
                }
            } else if let Some(&nb) = bricks.first() {
                // Still on the Y=114 ceiling highway above the Fortress? Walk over the brick column
                // and safely dig/route down onto the Fortress bridge!
                let cur = bb.snap.state.block_pos;
                if cur.y > nb.y + 8 {
                    let over = BlockPos::new(nb.x, cur.y, nb.z);
                    if cur.hdist(over) > 4.0 {
                        let _ = navigate_step_blocking(ctl, bb, over, 3, 45);
                    }
                    let _ = safe_dig_down_to(ctl, bb, nb.y + 2, 150, false)?;
                    bb.refresh(ctl)?;
                    if bb.snap.state.block_pos.y > nb.y + 8 {
                        let _ = descend_toward_fortress(ctl, bb, nb)?;
                    }
                }
            }
            if bb.count("blaze_rod") < 7 {
                if let Some(act) = step_blaze_combat(ctl, bb)? {
                    return Ok(Some(act));
                }
            }
            organize_and_pin(ctl, bb)?;
        }
        Stage::PearlsAndEyes => {
            if bb.snap.state.is_nether() && bb.count("ender_pearl") < 14 {
                let mut used_warped = false;
                if let Ok(v) = ctl.command("locate biome minecraft:warped_forest") {
                    if let Some((wx, wz)) = parse_locate_coords(&v.to_string()) {
                        let cur = bb.snap.state.block_pos;
                        if ((wx - cur.x) as f64).hypot((wz - cur.z) as f64) <= 300.0 {
                            used_warped = true;
                            let _ = nether_highway_travel(ctl, bb, wx, 64, wz, 16, 180);
                            let safe_spot = build_enderman_canopy(ctl, bb);
                            if let Some(weapon) = bb.best_weapon() {
                                let _ = select_or_swap(ctl, bb, &weapon);
                            }
                            // Execute 1 Enderman lure+strike per tick so 20 Hz reflexes run between every swing!
                            if let Some(em) = bb.nearest_entity(&["enderman"], 24.0) {
                                let (eid, epos) = (em.id.clone(), em.pos);
                                let _ = ctl.look_at(epos.0, epos.1 + 2.5, epos.2);
                                let _ = ctl.goto(safe_spot, 0.5, false, 4);
                                let _ = ctl.attack(&eid);
                                let _ = ctl.collect(6);
                            }
                        }
                    }
                }
                // Piglin bartering fallback if no Warped Forest within 300m: mine >= 16 ingots worth of gold!
                if !used_warped && bb.count("ender_pearl") < 14 {
                    let gold_equiv = bb.count("gold_ingot") + bb.count("gold_nugget") / 9;
                    if gold_equiv < 16 {
                        let need_nuggets = ((16 - bb.count("gold_ingot")).max(1) * 9).min(144);
                        let _ = mine_targets_until(
                            ctl,
                            bb,
                            &["nether_gold_ore"],
                            &["gold_nugget"],
                            need_nuggets,
                            120,
                        );
                    }
                    if bb.count("raw_gold") > 0 {
                        let (furnaces, ends_at) = start_smelt(ctl, bb, "raw_gold")?;
                        return Ok(Some(ActiveAction::SmeltWait {
                            furnaces,
                            ends_at,
                            organized: false,
                        }));
                    }
                    while bb.count("gold_nugget") >= 9 && bb.count("gold_ingot") < 16 {
                        if craft_recipe(ctl, bb, "gold_ingot_from_nuggets").is_err() {
                            break;
                        }
                    }
                    if let Some(pig) = bb.nearest_entity(&["piglin"], 16.0) {
                        let ppos = pig.pos;
                        if select_or_swap(ctl, bb, "gold_ingot")? {
                            let _ = ctl.look_at(ppos.0, ppos.1 + 1.0, ppos.2);
                            let _ = ctl.run_raw(&["drop"]);
                            let _ = ctl.collect(8);
                        }
                    }
                }
            }
            // Return to Overworld via persisted `nether_portal` coordinates (using safe Y=114 highway!).
            if bb.snap.state.is_nether() && bb.count("ender_pearl") >= 12 {
                let wid = bb.world_id().to_string();
                let can_build_return =
                    bb.count("obsidian") >= 10 && bb.count("flint_and_steel") >= 1;
                if let Some(parr) = bb.run_state.world(&wid).nether_portal {
                    let ppos = BlockPos::from_array(parr);
                    if bb.snap.state.block_pos.dist(ppos) > 250.0 && can_build_return {
                        let _ = build_and_enter_portal_to(ctl, bb, false);
                    } else {
                        let _ = nether_highway_travel(ctl, bb, ppos.x, ppos.y, ppos.z, 6, 240);
                        let _ = navigate_step_blocking(ctl, bb, ppos, 1, 45);
                        let _ = ctl.goto(ppos, 0.35, false, 8);
                        bb.refresh(ctl)?;
                    }
                } else if let Some(&p) = ctl
                    .find_block("nether_portal", 48)
                    .unwrap_or_default()
                    .first()
                {
                    let _ = navigate_step_blocking(ctl, bb, p, 1, 60);
                    let _ = ctl.goto(p, 0.35, false, 8);
                } else if can_build_return {
                    let _ = build_and_enter_portal_to(ctl, bb, false);
                }
            }
            // Back in Overworld: craft 14 Blaze Powder + 14 Eyes of Ender + Bow/Arrows if materials exist.
            if bb.snap.state.is_overworld() {
                while bb.count("blaze_powder") < 14 && bb.count("blaze_rod") > 0 {
                    craft_recipe(ctl, bb, "blaze_powder")?;
                }
                while bb.count("ender_eye") < 14
                    && bb.count("ender_pearl") > 0
                    && bb.count("blaze_powder") > 0
                {
                    craft_recipe(ctl, bb, "ender_eye")?;
                }
                if bb.count("bow") == 0 && bb.count("string") >= 3 {
                    let _ = craft_recipe(ctl, bb, "bow");
                }
                while bb.count("arrow") < 32 && bb.count("flint") > 0 && bb.count("feather") > 0 {
                    if craft_recipe(ctl, bb, "arrow").is_err() {
                        break;
                    }
                }
                organize_and_pin(ctl, bb)?;
            }
        }
        _ => {}
    }
    Ok(None)
}
