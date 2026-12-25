//! Priority Reflex Layer (`Reflex > Combat > Goal`) evaluated EVERY tick at 10-20 Hz.
//!
//! Handles: death detection (+ `run_state.json` death save), live `mlg::plan_water_clutch`,
//! Nether-aware single-click lava/fire escape, drowning escape, shielded Creeper block+retreat,
//! Ghast fireball deflection/cover, close hostile defense + 6-bearing hazard-checked sprint-away,
//! Dragon's Breath (`area_effect_cloud`) dodge, and ranked cooked-first interruptible auto-eat.

use crate::blackboard::Blackboard;
use crate::inventory::select_or_swap;
use mb_protocol::client::HorizonClient;
use mb_protocol::types::{BlockPos, CtlResult};
use mb_world::blocks::{is_air_like, is_hazard, is_liquid};
use mb_world::mlg::{ClutchConfig, plan_water_clutch};

const HOSTILES: &[&str] = &[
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
];

const RANGED_HOSTILES: &[&str] = &[
    "skeleton", "stray", "bogged", "pillager", "witch", "blaze", "ghast",
];

/// Result of running the priority reflex layer for one tick.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReflexOutcome {
    /// No urgent hazard — goal / active action may continue.
    Clear,
    /// Reflex acted this tick (active goal action should yield or cancel).
    Handled(&'static str),
    /// Request the engine to start an interruptible auto-eat action for `food`.
    RequestEat(String),
}

fn close_gui(ctl: &dyn HorizonClient, bb: &Blackboard) {
    if bb.snap.state.screen != "playing" && !bb.snap.state.is_dead() {
        let _ = ctl.close_screen();
    }
}

/// Sample 6 escape bearings against `WorldCache` so sprint-away NEVER runs off cliffs or into lava.
pub fn pick_safe_escape_bearing(bb: &Blackboard, threat: (f64, f64, f64)) -> (f64, f64) {
    let pos = bb.snap.state.pos;
    let bp = bb.snap.state.block_pos;
    let base = (pos.2 - threat.2).atan2(pos.0 - threat.0);
    for off in [0.0_f64, 0.78, -0.78, 1.57, -1.57, std::f64::consts::PI] {
        let ang = base + off;
        let (dx, dz) = (ang.cos(), ang.sin());
        let ok = (1..=3).all(|step| {
            let tx = (pos.0 + dx * (step as f64)).floor() as i32;
            let tz = (pos.2 + dz * (step as f64)).floor() as i32;
            let f = bb.world.name_at(BlockPos::new(tx, bp.y, tz));
            let h = bb.world.name_at(BlockPos::new(tx, bp.y + 1, tz));
            let solid_below = (1..=3).any(|d| {
                let b = bb.world.name_at(BlockPos::new(tx, bp.y - d, tz));
                !is_air_like(b) && !is_liquid(b)
            });
            is_air_like(f) && is_air_like(h) && !is_hazard(f) && solid_below
        });
        if ok {
            return (pos.0 + dx * 6.0, pos.2 + dz * 6.0);
        }
    }
    (2.0 * pos.0 - threat.0, 2.0 * pos.2 - threat.2)
}

/// Evaluate all survival reflexes in strict priority order on every tick.
pub fn evaluate_reflexes(ctl: &dyn HorizonClient, bb: &mut Blackboard) -> CtlResult<ReflexOutcome> {
    let st = &bb.snap.state;
    // 1. Death -> persist death coordinates in world-keyed `run_state.json` (only if carrying gear!) & respawn.
    if st.is_dead() {
        let wid = bb.world_id().to_string();
        if bb.snap.slots.len() >= 3 || bb.snap.armor.iter().any(|(_, a)| a.is_some()) {
            bb.run_state
                .set_last_death(&wid, st.block_pos, &st.dimension);
            bb.save_run_state();
        }
        println!(
            "[Reflex] Player died at ({},{},{}) in {}; respawning...",
            st.block_pos.x, st.block_pos.y, st.block_pos.z, st.dimension
        );
        let _ = ctl.respawn();
        if std::env::var("MINEBRAIN_FULLBRIGHT").as_deref() == Ok("1") {
            let _ = ctl.command("effect give @s minecraft:night_vision infinite 0 true");
        }
        return Ok(ReflexOutcome::Handled("respawn"));
    }

    // 2. MLG Water Clutch (wired directly to `mb_world::mlg::plan_water_clutch`!).
    if !st.is_nether() && !st.on_ground && st.vel.1 < -0.35 && bb.count("water_bucket") > 0 {
        let mut ground_y = None;
        for d in 1..=14 {
            let b = bb.world.name_at(st.block_pos.offset(0, -d, 0));
            if !is_air_like(b) {
                if b.contains("water") {
                    ground_y = None;
                } else {
                    ground_y = Some((st.block_pos.y - d + 1) as f64);
                }
                break;
            }
        }
        if let Some(gy) = ground_y {
            if let Some(plan) = plan_water_clutch(st.pos.1, st.vel.1, gy, &ClutchConfig::default())
            {
                if plan.place_in_ticks <= 4 && select_or_swap(ctl, bb, "water_bucket")? {
                    let _ = ctl.look(st.yaw, 90.0);
                    let _ = ctl.use_item();
                    println!(
                        "[Reflex] MLG water clutch from {:.1}m fall",
                        plan.fall_distance
                    );
                    return Ok(ReflexOutcome::Handled("mlg_clutch"));
                }
            }
        }
    }

    // 3. Nether-aware single-click Lava / Fire escape (never double-clicks & re-scoops!).
    let foot = bb.world.name_at(st.block_pos);
    let below = bb.world.name_at(st.block_pos.offset(0, -1, 0));
    if foot.contains("lava") || foot == "fire" || below.contains("lava") {
        close_gui(ctl, bb);
        let _ = ctl.stop();
        if !st.is_nether()
            && bb.count("water_bucket") > 0
            && select_or_swap(ctl, bb, "water_bucket")?
        {
            let _ = ctl.look(st.yaw, 85.0);
            let _ = ctl.use_item();
        } else if let Some(blk) = bb.throwaway_block() {
            let _ = select_or_swap(ctl, bb, &blk);
            let _ = ctl.run_raw(&["jump"]);
            let _ = ctl.place(st.block_pos, Some(&blk), false);
        }
        let _ = ctl.run_raw(&["move", "back", "0.7", "--jump"]);
        return Ok(ReflexOutcome::Handled("lava_escape"));
    }

    // 4. Drowning escape (`air <= 90` -> swim straight up; release `space` as soon as safe!).
    if st.air <= 90 {
        close_gui(ctl, bb);
        let _ = ctl.stop();
        let _ = ctl.run_raw(&["key", "space", "down"]);
        bb.drowning_swimming = true;
        return Ok(ReflexOutcome::Handled("drowning_escape"));
    } else if bb.drowning_swimming && (st.air >= 240 || !foot.contains("water")) {
        let _ = ctl.run_raw(&["key", "space", "up"]);
        bb.drowning_swimming = false;
    }

    // 5. Dragon's Breath (`area_effect_cloud`) or incoming Ghast `fireball` dodge/deflect!
    if let Some(fb) = bb.nearest_entity(&["fireball", "dragon_fireball"], 6.5) {
        let id = fb.id.clone();
        let pos = fb.pos;
        if fb.mob_type == "fireball" && fb.distance <= 4.5 {
            let _ = ctl.attack(&id);
            return Ok(ReflexOutcome::Handled("deflect_fireball"));
        }
        let (ax, az) = pick_safe_escape_bearing(bb, pos);
        let _ = ctl.look_at(ax, st.pos.1 + 1.0, az);
        let _ = ctl.run_raw(&["move", "forward", "0.8", "--sprint", "--jump"]);
        return Ok(ReflexOutcome::Handled("dodge_fireball"));
    }
    if let Some(cloud) = bb.nearest_entity(&["area_effect_cloud"], 4.5) {
        let (ax, az) = pick_safe_escape_bearing(bb, cloud.pos);
        let _ = ctl.look_at(ax, st.pos.1 + 1.0, az);
        let _ = ctl.run_raw(&["move", "forward", "0.9", "--sprint", "--jump"]);
        return Ok(ReflexOutcome::Handled("dodge_breath"));
    }

    // 6. Shielded Creeper, ranged shooter (16m / 20m on hit), and close hostile reflex (no 4.5-7.5m dead zone!).
    let shielded = bb.has_shield_equipped();
    let took_damage = st.health + 0.25 < bb.last_hp;
    if let Some(mob) = bb
        .snap
        .entities
        .iter()
        .filter(|e| {
            let is_ranged = RANGED_HOSTILES.contains(&e.mob_type.as_str());
            let max_d = if took_damage && is_ranged {
                20.0
            } else if is_ranged {
                16.0
            } else if took_damage {
                12.0
            } else {
                7.5
            };
            let max_dy = if is_ranged { 8.0 } else { 4.0 };
            HOSTILES.contains(&e.mob_type.as_str())
                && e.distance <= max_d
                && (e.pos.1 - st.pos.1).abs() <= max_dy
        })
        .min_by(|a, b| a.distance.total_cmp(&b.distance))
    {
        let (mtype, mid, mdist, mpos) =
            (mob.mob_type.clone(), mob.id.clone(), mob.distance, mob.pos);
        if mtype == "creeper" && mdist <= bb.params.creeper_dist {
            close_gui(ctl, bb);
            let _ = ctl.stop();
            let _ = ctl.look_at(mpos.0, mpos.1 + 1.0, mpos.2);
            if shielded {
                let _ = ctl.run_raw(&["mouse", "right", "down"]);
                let _ = ctl.run_raw(&["move", "back", "0.9"]);
                let _ = ctl.run_raw(&["mouse", "right", "up"]);
            } else {
                let (ax, az) = pick_safe_escape_bearing(bb, mpos);
                let _ = ctl.look_at(ax, st.pos.1 + 1.0, az);
                let _ = ctl.run_raw(&["move", "forward", "1.2", "--sprint", "--jump"]);
            }
            return Ok(ReflexOutcome::Handled("creeper_reflex"));
        }
        if mtype != "creeper" && shielded && st.health >= 10.0 && mdist <= 14.0 {
            close_gui(ctl, bb);
            let _ = ctl.stop();
            if let Some(weapon) = bb.best_weapon() {
                let _ = select_or_swap(ctl, bb, &weapon);
            }
            if mdist > 4.5 {
                let _ = ctl.look_at(mpos.0, mpos.1 + 1.0, mpos.2);
                let _ = ctl.run_raw(&["mouse", "right", "down"]);
                let _ = ctl.goto(BlockPos::from_f64(mpos.0, mpos.1, mpos.2), 2.5, true, 3);
                let _ = ctl.run_raw(&["mouse", "right", "up"]);
            }
            let _ = ctl.attack(&mid);
            return Ok(ReflexOutcome::Handled("melee_defense"));
        }
        close_gui(ctl, bb);
        let _ = ctl.stop();
        let (ax, az) = pick_safe_escape_bearing(bb, mpos);
        let _ = ctl.look_at(ax, st.pos.1 + 1.0, az);
        let _ = ctl.run_raw(&["move", "forward", "1.2", "--sprint", "--jump"]);
        return Ok(ReflexOutcome::Handled("hostile_flee"));
    } else if took_damage && st.health < 18.0 {
        close_gui(ctl, bb);
        let _ = ctl.stop();
        let _ = ctl.run_raw(&["move", "forward", "1.0", "--sprint", "--jump"]);
        return Ok(ReflexOutcome::Handled("damage_evade"));
    }

    // 7. Ranked cooked-first interruptible auto-eat (`food <= 14` or regen needed).
    if st.food <= 14 || (st.health < 18.0 && st.food < 18) {
        if let Some(food) = bb.best_food() {
            close_gui(ctl, bb);
            return Ok(ReflexOutcome::RequestEat(food));
        }
    }

    Ok(ReflexOutcome::Clear)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mb_protocol::client::MockClient;
    use mb_protocol::types::EntityInfo;

    #[test]
    fn shielded_creeper_always_triggers_block_retreat() {
        let mock = MockClient::default();
        let mut bb = Blackboard::new(true, 8.0);
        bb.snap.state.health = 20.0;
        bb.snap.state.food = 20;
        bb.snap.state.air = 300;
        bb.snap.state.pos = (0.0, 64.0, 0.0);
        bb.snap.state.block_pos = BlockPos::new(0, 64, 0);
        bb.snap.offhand = Some("shield".into());
        bb.snap.entities.push(EntityInfo {
            id: "42".into(),
            kind: "mob".into(),
            mob_type: "creeper".into(),
            pos: (3.0, 64.0, 0.0),
            distance: 3.0,
            health: 20.0,
        });
        let out = evaluate_reflexes(&mock, &mut bb).expect("reflex ok");
        assert_eq!(out, ReflexOutcome::Handled("creeper_reflex"));
        assert!(
            mock.recorded_commands()
                .iter()
                .any(|c| c == "mouse right down")
        );
    }

    #[test]
    fn drowning_escape_releases_space_when_surfaced() {
        let mock = MockClient::default();
        let mut bb = Blackboard::new(true, 8.0);
        bb.snap.state.health = 20.0;
        bb.snap.state.food = 20;
        bb.snap.state.air = 60;
        assert_eq!(
            evaluate_reflexes(&mock, &mut bb).expect("reflex ok"),
            ReflexOutcome::Handled("drowning_escape")
        );
        assert!(bb.drowning_swimming);
        bb.snap.state.air = 280;
        assert_eq!(
            evaluate_reflexes(&mock, &mut bb).expect("reflex ok"),
            ReflexOutcome::Clear
        );
        assert!(!bb.drowning_swimming);
        assert!(mock.recorded_commands().iter().any(|c| c == "key space up"));
    }

    #[test]
    fn nether_lava_escape_never_uses_water_bucket() {
        let mock = MockClient::default();
        let mut bb = Blackboard::new(true, 8.0);
        bb.snap.state.health = 20.0;
        bb.snap.state.food = 20;
        bb.snap.state.air = 300;
        bb.snap.state.dimension = "minecraft:the_nether".into();
        bb.snap.state.block_pos = BlockPos::new(0, 40, 0);
        bb.world
            .set_block(BlockPos::new(0, 40, 0), "minecraft:lava[level=0]");
        let out = evaluate_reflexes(&mock, &mut bb).expect("reflex ok");
        assert_eq!(out, ReflexOutcome::Handled("lava_escape"));
        assert!(!mock.recorded_commands().iter().any(|c| c == "use-item"));
    }
}
