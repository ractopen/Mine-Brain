//! Priority Reflex Layer (`Reflex > Combat > Goal`) evaluated EVERY tick at 10-20 Hz.

use crate::blackboard::Blackboard;
use crate::combat::handle_hostile_combat;
use crate::inventory::select_or_swap;
use crate::reflex_env::{
    try_drowning_escape, try_fall_clutch, try_lava_fire_escape, try_projectile_reflex,
    try_suffocation_escape,
};
use mb_protocol::checkpoint::{resolve_world, rollback_world_snapshot};
use mb_protocol::client::HorizonClient;
use mb_protocol::types::{BlockPos, CtlResult};
use mb_world::blocks::is_air_like;
use mb_world::mlg::safe_escape_bearing;

pub const HOSTILES: &[&str] = &[
    "zombie",
    "husk",
    "drowned",
    "zombie_villager",
    "skeleton",
    "stray",
    "bogged",
    "wither_skeleton",
    "spider",
    "cave_spider",
    "silverfish",
    "witch",
    "slime",
    "magma_cube",
    "blaze",
    "phantom",
    "pillager",
    "vindicator",
    "hoglin",
    "zoglin",
    "creeper",
    "ghast",
    "piglin_brute",
    "polar_bear",
];

pub const RANGED_HOSTILES: &[&str] = &[
    "skeleton", "stray", "bogged", "pillager", "witch", "blaze", "ghast",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReflexOutcome {
    Clear,
    Handled(&'static str),
    RequestEat(String),
}

pub(crate) fn close_gui(ctl: &dyn HorizonClient, bb: &Blackboard) {
    if bb.snap.state.screen != "playing" && !bb.snap.state.is_dead() {
        let _ = ctl.close_screen();
    }
}

pub(crate) fn flee_hostile_or_barricade(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
    mtype: &str,
    mpos: (f64, f64, f64),
) -> ReflexOutcome {
    let (p0, bp0) = (bb.snap.state.pos, bb.snap.state.block_pos);
    let (is_ow, is_nether, shielded) = (
        bb.snap.state.is_overworld(),
        bb.snap.state.is_nether(),
        bb.has_shield_equipped(),
    );
    bb.set_shield(ctl, false);
    close_gui(ctl, bb);
    let _ = ctl.stop();
    let (ax, az) = pick_safe_escape_bearing(bb, mpos);
    let mut moved = false;
    if is_ow && p0.1 >= 55.0 {
        let _ = ctl.goto(BlockPos::from_f64(ax, p0.1, az), 2.5, true, 3);
        moved = ctl
            .state()
            .is_ok_and(|s| (s.pos.0 - p0.0).hypot(s.pos.2 - p0.2) >= 3.0);
    }
    if !moved {
        let _ = ctl.look_at(ax, p0.1 + 1.0, az);
        let secs = if is_nether {
            "1.1"
        } else if RANGED_HOSTILES.contains(&mtype) {
            "2.0"
        } else {
            "1.5"
        };
        let _ = ctl.run_raw(&["move", "forward", secs, "--sprint", "--jump"]);
        moved = ctl
            .state()
            .is_ok_and(|s| (s.pos.0 - p0.0).hypot(s.pos.2 - p0.2) >= 2.2);
    }
    if !moved {
        if is_ow {
            let _ = ctl.goto(BlockPos::from_f64(ax, p0.1, az), 2.0, true, 2);
        }
        if ctl
            .state()
            .is_ok_and(|s| (s.pos.0 - p0.0).hypot(s.pos.2 - p0.2) < 1.5)
        {
            if let Some(blk) = bb.throwaway_block() {
                let (sx, sz) = (
                    (mpos.0 - p0.0).signum() as i32,
                    (mpos.2 - p0.2).signum() as i32,
                );
                let (dx, dz) = if (mpos.0 - p0.0).abs() >= (mpos.2 - p0.2).abs() {
                    (sx, 0)
                } else {
                    (0, sz)
                };
                if (dx != 0 || dz != 0) && select_or_swap(ctl, bb, &blk).unwrap_or(false) {
                    for dy in [0, 1] {
                        let bp = bp0.offset(dx, dy, dz);
                        if is_air_like(bb.world.name_at(bp))
                            && ctl.place(bp, Some(&blk), false).is_ok()
                        {
                            bb.world.set_block(bp, format!("minecraft:{blk}"));
                        }
                    }
                }
            } else if shielded {
                let _ = ctl.look_at(mpos.0, mpos.1 + 1.0, mpos.2);
                let _ = ctl.run_raw(&["mouse", "right", "down"]);
                let _ = ctl.run_raw(&["wait", "10"]);
                let _ = ctl.run_raw(&["mouse", "right", "up"]);
            }
        }
    }
    ReflexOutcome::Handled("hostile_flee")
}

pub(crate) fn try_pillbox(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
    mpos: (f64, f64, f64),
    want_seal: bool,
) -> Option<ReflexOutcome> {
    let (me, shielded) = (bb.snap.state.block_pos, bb.has_shield_equipped());
    let _ = bb.world.sync_box(ctl, me, 2, 3);
    let mut open: Vec<BlockPos> = [(1, 0), (-1, 0), (0, 1), (0, -1)]
        .iter()
        .flat_map(|&(dx, dz)| [0, 1].map(|dy| me.offset(dx, dy, dz)))
        .chain(std::iter::once(me.offset(0, 2, 0)))
        .filter(|&p| is_air_like(bb.world.name_at(p)))
        .collect();
    let finish_seal = want_seal || (open.len() <= 5 && bb.snap.state.health < 16.0);
    if finish_seal && !open.is_empty() {
        let blk = bb.throwaway_block()?;
        bb.set_shield(ctl, false);
        close_gui(ctl, bb);
        let _ = ctl.stop();
        if select_or_swap(ctl, bb, &blk).unwrap_or(false) {
            open.sort_by(|a, b| {
                a.y.cmp(&b.y).then_with(|| {
                    (a.x as f64 + 0.5 - mpos.0)
                        .hypot(a.z as f64 + 0.5 - mpos.2)
                        .total_cmp(&(b.x as f64 + 0.5 - mpos.0).hypot(b.z as f64 + 0.5 - mpos.2))
                })
            });
            let placed = open
                .into_iter()
                .take(4)
                .filter(|&p| {
                    let ok = ctl.place(p, Some(&blk), false).is_ok();
                    if ok {
                        bb.world.set_block(p, format!("minecraft:{blk}"));
                    }
                    ok
                })
                .count();
            if shielded {
                let _ = ctl.look_at(mpos.0, mpos.1 + 1.1, mpos.2);
                bb.set_shield(ctl, true);
            }
            if placed > 0 {
                return Some(ReflexOutcome::Handled("pillbox_seal"));
            }
        }
    } else if open.is_empty()
        && bb.snap.state.health < 18.0
        && (bb.snap.state.food >= 18 || bb.best_food().is_some())
    {
        close_gui(ctl, bb);
        if bb.snap.state.food < 20 {
            if let Some(food) = bb.best_food() {
                bb.set_shield(ctl, false);
                return Some(ReflexOutcome::RequestEat(food));
            }
        }
        if shielded {
            if let Some(w) = bb.best_weapon() {
                let _ = select_or_swap(ctl, bb, &w);
            }
            let _ = ctl.look_at(mpos.0, mpos.1 + 1.1, mpos.2);
            bb.set_shield(ctl, true);
        }
        let _ = ctl.run_raw(&["wait", "10"]);
        return Some(ReflexOutcome::Handled("pillbox_rest"));
    }
    None
}

/// Sample 8 terrain-aware escape bearings away from ALL nearby hostiles.
pub fn pick_safe_escape_bearing(bb: &Blackboard, threat: (f64, f64, f64)) -> (f64, f64) {
    let pos = bb.snap.state.pos;
    let (mut rx, mut rz) = (0.0_f64, 0.0_f64);
    for e in &bb.snap.entities {
        if HOSTILES.contains(&e.mob_type.as_str()) && e.distance <= 18.0 {
            let w = 1.0 / e.distance.max(1.0).powi(2);
            rx += (pos.0 - e.pos.0) * w;
            rz += (pos.2 - e.pos.2) * w;
        }
    }
    let eff = if rx.hypot(rz) > 1e-4 {
        (pos.0 - rx * 8.0, pos.1, pos.2 - rz * 8.0)
    } else {
        threat
    };
    safe_escape_bearing(&bb.world, pos, bb.snap.state.block_pos, eff)
}

fn has_fatal_hazard_nearby(bb: &Blackboard, bp: BlockPos) -> bool {
    (-3_i32..=2).any(|dy| {
        (-4_i32..=4).any(|dx| {
            (-4_i32..=4).any(|dz| {
                let b = bb.world.name_at(bp.offset(dx, dy, dz));
                b.contains("lava")
                    || b == "fire"
                    || b == "soul_fire"
                    || b == "cactus"
                    || (b == "magma_block" && dx.abs() <= 2 && dz.abs() <= 2)
            })
        })
    })
}

fn is_unrecoverable_death(ctl: &dyn HorizonClient, bb: &mut Blackboard) -> Option<&'static str> {
    let (st, bp) = (&bb.snap.state, bb.snap.state.block_pos);
    if (st.is_end() && bp.y < 10) || bp.y < -64 {
        return Some("void");
    }
    if has_fatal_hazard_nearby(bb, bp) {
        return Some("near_lava_fire_or_cactus");
    }
    let _ = bb.world.sync_box(ctl, bp, 4, 3);
    has_fatal_hazard_nearby(bb, bp).then_some("near_lava_fire_or_cactus")
}

fn handle_death(ctl: &dyn HorizonClient, bb: &mut Blackboard) -> CtlResult<ReflexOutcome> {
    let (st, wid) = (bb.snap.state.clone(), bb.world_id().to_string());
    let (dp, dim) = (st.block_pos, st.dimension.clone());
    let unrec = is_unrecoverable_death(ctl, bb);
    if bb.params.auto_restore_checkpoint {
        let hint = (!bb.params.checkpoint_world.trim().is_empty())
            .then_some(bb.params.checkpoint_world.trim())
            .or(Some(st.world_name.as_str()));
        if let Ok(wname) = resolve_world(ctl, hint) {
            let ckpt = if unrec.is_some() || !dim.contains("overworld") {
                format!("auto_{wname}")
            } else {
                format!("manual_{wname}")
            };
            if rollback_world_snapshot(ctl, &wname, &ckpt).is_ok()
                || rollback_world_snapshot(ctl, &wname, &format!("manual_{wname}")).is_ok()
            {
                std::thread::sleep(std::time::Duration::from_secs(3));
                return Ok(ReflexOutcome::Handled("checkpoint_restore"));
            }
        }
    }
    if bb.had_gear && unrec.is_none() {
        bb.run_state.set_last_death(&wid, dp, &dim);
        bb.save_run_state();
    } else if let Some(reason) = unrec {
        bb.run_state.clear_last_death(&wid);
        bb.save_run_state();
        println!("[Reflex] Skipping loot recovery ({reason})");
    }
    bb.had_gear = false;
    bb.damage_taken = None;
    println!(
        "[Reflex] Player died at ({},{},{}) in {dim}; respawning...",
        dp.x, dp.y, dp.z
    );
    let _ = ctl.respawn();
    if std::env::var("MINEBRAIN_FULLBRIGHT").as_deref() == Ok("1") {
        let _ = ctl.command("effect give @s minecraft:night_vision infinite 0 true");
    }
    Ok(ReflexOutcome::Handled("respawn"))
}

/// Evaluate all survival reflexes in strict priority order on every tick.
pub fn evaluate_reflexes(ctl: &dyn HorizonClient, bb: &mut Blackboard) -> CtlResult<ReflexOutcome> {
    if bb.snap.state.is_dead() {
        return handle_death(ctl, bb);
    }
    if let Some(out) = try_fall_clutch(ctl, bb)? {
        return Ok(out);
    }
    if let Some(out) = try_suffocation_escape(ctl, bb)? {
        return Ok(out);
    }
    if let Some(out) = try_lava_fire_escape(ctl, bb)? {
        return Ok(out);
    }
    if let Some(out) = try_drowning_escape(ctl, bb)? {
        return Ok(out);
    }
    if let Some(out) = try_projectile_reflex(ctl, bb)? {
        return Ok(out);
    }
    let st = bb.snap.state.clone();
    let took_damage = bb.damage_taken.take().is_some() || st.health + 0.25 < bb.last_hp;
    if let Some(out) = handle_hostile_combat(ctl, bb, took_damage)? {
        return Ok(out);
    }
    if took_damage
        && st.health < 18.0
        && !(bb.current_stage == "06_nether_fortress_and_blazes" && bb.has_shield_equipped())
    {
        bb.set_shield(ctl, false);
        close_gui(ctl, bb);
        let _ = ctl.stop();
        let rad = st.yaw.to_radians();
        let (ax, az) =
            pick_safe_escape_bearing(bb, (st.pos.0 - rad.sin(), st.pos.1, st.pos.2 + rad.cos()));
        let _ = ctl.look_at(ax, st.pos.1 + 1.0, az);
        let _ = ctl.run_raw(&["move", "forward", "1.2", "--sprint"]);
        return Ok(ReflexOutcome::Handled("damage_evade"));
    }
    if st.food <= 14 || (st.health < 18.0 && st.food < 18) {
        let food_opt = if st.food <= 8 || st.health <= 8.0 {
            bb.best_food()
        } else {
            bb.best_cooked_food()
        };
        if let Some(food) = food_opt {
            bb.set_shield(ctl, false);
            close_gui(ctl, bb);
            return Ok(ReflexOutcome::RequestEat(food));
        }
    }
    if bb.current_stage != "06_nether_fortress_and_blazes" {
        bb.set_shield(ctl, false);
    }
    Ok(ReflexOutcome::Clear)
}
