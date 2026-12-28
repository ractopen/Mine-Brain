//! Priority Reflex Layer (`Reflex > Combat > Goal`) evaluated EVERY tick at 10-20 Hz.

use crate::blackboard::Blackboard;
use crate::inventory::select_or_swap;
use mb_protocol::client::HorizonClient;
use mb_protocol::types::{BlockPos, CtlResult};
use mb_world::blocks::is_air_like;
use mb_world::mlg::{ClutchConfig, plan_water_clutch, safe_escape_bearing};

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
    "polar_bear",
];

const RANGED_HOSTILES: &[&str] = &[
    "skeleton", "stray", "bogged", "pillager", "witch", "blaze", "ghast",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReflexOutcome {
    Clear,
    Handled(&'static str),
    RequestEat(String),
}

fn close_gui(ctl: &dyn HorizonClient, bb: &Blackboard) {
    if bb.snap.state.screen != "playing" && !bb.snap.state.is_dead() {
        let _ = ctl.close_screen();
    }
}

/// Sample 8 terrain-aware escape bearings away from ALL nearby hostiles (breaks 2-mob pinball!).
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
    for dy in -3_i32..=2 {
        for dx in -4_i32..=4 {
            for dz in -4_i32..=4 {
                let b = bb.world.name_at(bp.offset(dx, dy, dz));
                if b.contains("lava")
                    || b == "fire"
                    || b == "soul_fire"
                    || b == "cactus"
                    || (b == "magma_block" && dx.abs() <= 2 && dz.abs() <= 2)
                {
                    return true;
                }
            }
        }
    }
    false
}

fn is_unrecoverable_death(ctl: &dyn HorizonClient, bb: &mut Blackboard) -> Option<&'static str> {
    let st = &bb.snap.state;
    let bp = st.block_pos;
    if (st.is_end() && bp.y < 10) || bp.y < -64 {
        return Some("void");
    }
    if has_fatal_hazard_nearby(bb, bp) {
        return Some("near_lava_fire_or_cactus");
    }
    let _ = bb.world.sync_box(ctl, bp, 4, 3);
    if has_fatal_hazard_nearby(bb, bp) {
        return Some("near_lava_fire_or_cactus");
    }
    None
}

/// Evaluate all survival reflexes in strict priority order on every tick.
pub fn evaluate_reflexes(ctl: &dyn HorizonClient, bb: &mut Blackboard) -> CtlResult<ReflexOutcome> {
    let st = bb.snap.state.clone();
    // 1. Death -> persist death coordinates ONLY if recoverable (not near lava/fire/void/cactus/explosion).
    if st.is_dead() {
        let wid = bb.world_id().to_string();
        let dp = st.block_pos;
        let dim = st.dimension.clone();
        let unrec = is_unrecoverable_death(ctl, bb);
        if bb.params.auto_restore_checkpoint {
            if let Ok(home) = std::env::var("HOME") {
                let mut wname = st.world_name.trim().to_string();
                if wname.is_empty() {
                    if let Ok(v) = ctl.run_raw(&["worlds"]) {
                        if let Some(f) = v
                            .get("worlds")
                            .and_then(|w| w.as_array())
                            .and_then(|a| a.first())
                            .and_then(|o| o.get("folder").and_then(|s| s.as_str()))
                        {
                            wname = f.to_string();
                        }
                    }
                }
                if !wname.is_empty() {
                    let manual_src = std::path::PathBuf::from(&home)
                        .join(".local/state/horizon-mine/checkpoints")
                        .join(format!("manual_{wname}"));
                    if manual_src.is_dir() {
                        println!(
                            "[Rollback] Death at ({},{},{}) in {dim}; restoring manual_{wname}...",
                            dp.x, dp.y, dp.z
                        );
                        let saves =
                            std::path::PathBuf::from(&home).join(".local/share/horizon/saves");
                        let dst = saves.join(&wname);
                        let tmp = saves.join(format!(".tmp_restore_{wname}"));
                        if st.is_dead() {
                            let _ = ctl.respawn();
                            std::thread::sleep(std::time::Duration::from_millis(800));
                        }
                        let _ = ctl.run_raw(&["pause"]);
                        let _ = ctl.run_raw(&["click", "save-and-quit-to-title"]);
                        std::thread::sleep(std::time::Duration::from_millis(2000));
                        let _ = std::fs::remove_dir_all(&tmp);
                        if std::process::Command::new("cp")
                            .arg("-a")
                            .arg(&manual_src)
                            .arg(&tmp)
                            .status()
                            .is_ok_and(|s| s.success())
                        {
                            let _ = std::fs::remove_dir_all(&dst);
                            if std::fs::rename(&tmp, &dst).is_ok() {
                                let _ = ctl.run_raw(&["open", &wname]);
                                std::thread::sleep(std::time::Duration::from_secs(3));
                                return Ok(ReflexOutcome::Handled("manual_rollback"));
                            }
                        }
                    }
                }
            }
        }
        if bb.params.auto_restore_checkpoint
            && !bb.params.checkpoint_world.trim().is_empty()
            && (unrec.is_some() || !dim.contains("overworld"))
        {
            if let Ok(home) = std::env::var("HOME") {
                let latest_file = std::path::PathBuf::from(&home)
                    .join(".local/state/horizon-mine/checkpoints/.latest_auto");
                let script = std::path::PathBuf::from(&home)
                    .join("Personal/Mine-Brain/scripts/ws2_checkpoint.sh");
                if let Ok(tag) = std::fs::read_to_string(&latest_file) {
                    let tag = tag.trim();
                    if !tag.is_empty() && script.is_file() {
                        println!(
                            "[Checkpoint] Unrecoverable death at ({},{},{}) in {dim}; auto-restoring '{tag}'...",
                            dp.x, dp.y, dp.z
                        );
                        let _ = std::process::Command::new(&script)
                            .arg("restore")
                            .arg(tag)
                            .env("HORIZON_WORLD", bb.params.checkpoint_world.trim())
                            .spawn();
                        std::thread::sleep(std::time::Duration::from_secs(2));
                        return Ok(ReflexOutcome::Handled("checkpoint_restore"));
                    }
                }
            }
        }
        if bb.had_gear && unrec.is_none() {
            bb.run_state.set_last_death(&wid, dp, &dim);
            bb.save_run_state();
        } else if let Some(reason) = unrec {
            bb.run_state.clear_last_death(&wid);
            bb.save_run_state();
            println!(
                "[Reflex] Skipping loot recovery for ({},{},{}) ({reason})",
                dp.x, dp.y, dp.z
            );
        }
        bb.had_gear = false;
        bb.damage_taken = None;
        println!(
            "[Reflex] Player died at ({},{},{}) in {}; respawning...",
            dp.x, dp.y, dp.z, dim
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

    // 2.5. Suffocation escape (buried by falling sand/gravel or solid head block): dig head free immediately!
    let foot_pos = st.block_pos;
    let head_pos = foot_pos.offset(0, 1, 0);
    let head_name = bb.world.name_at(head_pos).to_string();
    if !is_air_like(&head_name)
        && !mb_world::blocks::is_passable(&head_name)
        && !mb_world::blocks::is_liquid(&head_name)
    {
        let live_h = ctl.block(head_pos).unwrap_or_else(|_| head_name.clone());
        if !is_air_like(&live_h)
            && !mb_world::blocks::is_passable(&live_h)
            && !mb_world::blocks::is_liquid(&live_h)
        {
            close_gui(ctl, bb);
            let _ = ctl.stop();
            bb.world.set_block(head_pos, format!("minecraft:{live_h}"));
            let _ = crate::action::break_block_cached(ctl, bb, head_pos, 4);
            let foot_b = ctl.block(foot_pos).unwrap_or_default();
            if !is_air_like(&foot_b)
                && !mb_world::blocks::is_passable(&foot_b)
                && !mb_world::blocks::is_liquid(&foot_b)
            {
                let _ = crate::action::break_block_cached(ctl, bb, foot_pos, 4);
            }
            return Ok(ReflexOutcome::Handled("suffocation_escape"));
        } else {
            bb.world.clear_block(head_pos);
        }
    }

    // 3. Live-verified, dry-shore-targeted Lava / Fire / Magma escape (never runs blind `move back` into lava!).
    let foot = bb.world.name_at(st.block_pos).to_string();
    let below = bb.world.name_at(st.block_pos.offset(0, -1, 0)).to_string();
    let blaze_near = st.is_nether()
        && bb
            .nearest_entity(&["blaze", "small_fireball"], 14.0)
            .is_some();
    let live_foot_fire = blaze_near
        && ctl
            .block(st.block_pos)
            .is_ok_and(|b| b.ends_with("fire") && !b.contains("lava"));
    let hurt_live_lava = (bb.damage_taken.is_some() || st.health + 0.1 < bb.last_hp)
        && (ctl.block(st.block_pos).is_ok_and(|b| b.contains("lava"))
            || ctl
                .block(st.block_pos.offset(0, -1, 0))
                .is_ok_and(|b| b.contains("lava")));
    if hurt_live_lava
        || live_foot_fire
        || foot.contains("lava")
        || foot == "fire"
        || foot == "soul_fire"
        || below.contains("lava")
        || below == "magma_block"
    {
        let live_f = if live_foot_fire {
            "fire".to_string()
        } else {
            ctl.block(st.block_pos).unwrap_or_else(|_| foot.clone())
        };
        let live_b = ctl
            .block(st.block_pos.offset(0, -1, 0))
            .unwrap_or_else(|_| below.clone());
        if !(live_f.contains("lava")
            || live_f.ends_with("fire")
            || live_b.contains("lava")
            || live_b == "magma_block")
        {
            let _ = bb.world.sync_box(ctl, st.block_pos, 4, 3);
        } else if live_f.ends_with("fire") && !live_f.contains("lava") && !live_b.contains("lava") {
            // Punch out ground fire at our feet in 1 tick and immediately re-raise shield!
            bb.set_shield(ctl, false);
            let _ = ctl.break_block(st.block_pos, 2);
            bb.world.clear_block(st.block_pos);
            if blaze_near && bb.has_shield_equipped() {
                bb.set_shield(ctl, true);
            }
            return Ok(ReflexOutcome::Handled("extinguish_fire"));
        } else {
            bb.set_shield(ctl, false);
            close_gui(ctl, bb);
            let _ = ctl.stop();
            if !st.is_nether()
                && bb.count("water_bucket") > 0
                && select_or_swap(ctl, bb, "water_bucket")?
            {
                let _ = ctl.look(st.yaw, 85.0);
                let _ = ctl.use_item();
                let _ = ctl.run_raw(&["wait", "4"]);
                let _ = bb.world.sync_box(ctl, st.block_pos, 4, 3);
                return Ok(ReflexOutcome::Handled("lava_escape"));
            }
            // Find nearest dry, solid, non-hazard shore block within 6m and sprint-jump directly onto it!
            let cur = st.block_pos;
            let mut shore: Option<(f64, BlockPos)> = None;
            for dy in -1_i32..=2 {
                for dx in -5_i32..=5 {
                    for dz in -5_i32..=5 {
                        let p = cur.offset(dx, dy, dz);
                        let flr = p.offset(0, -1, 0);
                        if is_air_like(bb.world.name_at(p))
                            && is_air_like(bb.world.name_at(p.offset(0, 1, 0)))
                            && bb.world.height_at(flr) >= 0.5
                            && !bb.world.is_hazard_at(flr)
                            && !bb.world.is_hazard_at(p)
                        {
                            let d = p.dist2(cur);
                            if shore.is_none_or(|(bd, _)| d < bd) {
                                shore = Some((d, p));
                            }
                        }
                    }
                }
            }
            if let Some((_, sp)) = shore {
                let _ = ctl.look_at(sp.x as f64 + 0.5, sp.y as f64 + 0.5, sp.z as f64 + 0.5);
                let _ = ctl.run_raw(&["move", "forward", "0.8", "--sprint", "--jump"]);
            } else if let Some(blk) = bb.throwaway_block() {
                let _ = select_or_swap(ctl, bb, &blk);
                let _ = ctl.run_raw(&["jump"]);
                let _ = ctl.place(cur, Some(&blk), false);
            }
            return Ok(ReflexOutcome::Handled("lava_escape"));
        }
    }

    // 4. Depth-aware drowning escape: estimate ascent time (`depth * 22 + 90` air ticks) so we surface in time!
    let water_depth: i32 = if foot.contains("water") || bb.world.name_at(head_pos).contains("water")
    {
        (1..=14)
            .take_while(|&dy| {
                bb.world
                    .name_at(st.block_pos.offset(0, dy, 0))
                    .contains("water")
            })
            .count() as i32
    } else {
        0
    };
    let air_threshold = (water_depth * 22 + 90).clamp(130, 270);
    if st.air <= air_threshold {
        close_gui(ctl, bb);
        let cur = st.block_pos;
        let head = cur.offset(0, 1, 0);
        let ceil = cur.offset(0, 2, 0);
        // Priority A: step 1 block sideways out of waterfalls/puddles into adjacent dry air!
        let side_air = [(1, 0), (-1, 0), (0, 1), (0, -1)]
            .into_iter()
            .find_map(|(dx, dz)| {
                for dy in [0_i32, 1] {
                    let p = cur.offset(dx, dy, dz);
                    let ph = p.offset(0, 1, 0);
                    let pf = bb.world.name_at(p);
                    if (is_air_like(pf) || pf.contains("water"))
                        && is_air_like(bb.world.name_at(ph))
                    {
                        return Some(p);
                    }
                }
                None
            });
        if let Some(ap) = side_air {
            if !bb.drowning_swimming {
                let _ = ctl.stop();
            }
            let _ = ctl.run_raw(&["key", "space", "up"]);
            bb.drowning_swimming = false;
            let _ = ctl.look_at(ap.x as f64 + 0.5, ap.y as f64 + 1.0, ap.z as f64 + 0.5);
            let _ = ctl.run_raw(&["move", "forward", "0.65", "--jump"]);
            return Ok(ReflexOutcome::Handled("drowning_escape"));
        }
        let roofed =
            !is_air_like(bb.world.name_at(ceil)) && !bb.world.name_at(ceil).contains("water");
        if roofed {
            let _ = ctl.stop();
            let _ = ctl.run_raw(&["key", "space", "up"]);
            bb.drowning_swimming = false;
            if bb.count("bucket") > 0 && select_or_swap(ctl, bb, "bucket").unwrap_or(false) {
                let _ = ctl.look_at(
                    head.x as f64 + 0.5,
                    head.y as f64 + 0.5,
                    head.z as f64 + 0.5,
                );
                let _ = ctl.use_item();
            }
            if crate::action::break_block_cached(ctl, bb, ceil, 4) {
                let _ = ctl.run_raw(&["key", "space", "down"]);
                bb.drowning_swimming = true;
                let _ = ctl.run_raw(&["wait", "8"]);
                if let Some(blk) = bb.throwaway_block() {
                    let _ = select_or_swap(ctl, bb, &blk);
                    let _ = ctl.place(cur, Some(&blk), false);
                }
            } else {
                let _ = ctl.run_raw(&["key", "space", "down"]);
                bb.drowning_swimming = true;
                let _ = ctl.run_raw(&["wait", "8"]);
            }
        } else {
            // Never call `ctl.stop()` on subsequent ticks — `stop` releases `space` and cancels swimming!
            if !bb.drowning_swimming {
                let _ = ctl.stop();
                let _ = ctl.run_raw(&["key", "space", "down"]);
                bb.drowning_swimming = true;
            }
            let _ = ctl.run_raw(&["wait", "8"]);
        }
        return Ok(ReflexOutcome::Handled("drowning_escape"));
    } else if bb.drowning_swimming && (st.air >= 240 || !foot.contains("water")) {
        let _ = ctl.run_raw(&["key", "space", "up"]);
        bb.drowning_swimming = false;
    }

    // 5. Incoming Blaze `small_fireball` shield-block (only if LOS!), Ghast `fireball` deflect, or Dragon's Breath dodge!
    let eye = (st.pos.0, st.pos.1 + 1.5, st.pos.2);
    if let Some(sfb) = bb
        .snap
        .entities
        .iter()
        .filter(|e| {
            e.mob_type == "small_fireball"
                && e.distance <= 9.0
                && bb.world.has_line_of_sight(eye, e.pos)
        })
        .min_by(|a, b| a.distance.total_cmp(&b.distance))
        .cloned()
    {
        let pos = sfb.pos;
        if bb.has_shield_equipped() {
            close_gui(ctl, bb);
            if !bb.shield_held {
                let _ = ctl.stop();
            }
            let _ = ctl.look_at(pos.0, pos.1, pos.2);
            bb.set_shield(ctl, true);
            let _ = ctl.run_raw(&["wait", "4"]);
            return Ok(ReflexOutcome::Handled("block_blaze_fireball"));
        }
        let (ax, az) = pick_safe_escape_bearing(bb, pos);
        let _ = ctl.look_at(ax, st.pos.1 + 1.0, az);
        let _ = ctl.run_raw(&["move", "forward", "0.7", "--sprint"]);
        return Ok(ReflexOutcome::Handled("dodge_blaze_fireball"));
    }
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
    let took_damage = bb.damage_taken.take().is_some() || st.health + 0.25 < bb.last_hp;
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
            let visible = e.distance <= 1.2
                || bb
                    .world
                    .has_line_of_sight(eye, (e.pos.0, e.pos.1 + 1.4, e.pos.2))
                || bb
                    .world
                    .has_line_of_sight(eye, (e.pos.0, e.pos.1 + 0.6, e.pos.2));
            HOSTILES.contains(&e.mob_type.as_str())
                && e.distance <= max_d
                && (e.pos.1 - st.pos.1).abs() <= max_dy
                && visible
        })
        .min_by(|a, b| a.distance.total_cmp(&b.distance))
    {
        let (mtype, mid, mdist, mpos) =
            (mob.mob_type.clone(), mob.id.clone(), mob.distance, mob.pos);
        if mtype == "creeper" && mdist <= bb.params.creeper_dist {
            close_gui(ctl, bb);
            let _ = ctl.stop();
            if shielded && mdist <= 3.0 {
                let _ = ctl.look_at(mpos.0, mpos.1 + 1.0, mpos.2);
                let _ = ctl.run_raw(&["mouse", "right", "down"]);
                let _ = ctl.run_raw(&["wait", "14"]);
                let _ = ctl.run_raw(&["mouse", "right", "up"]);
            }
            let (ax, az) = pick_safe_escape_bearing(bb, mpos);
            let _ = ctl.look_at(ax, st.pos.1 + 1.0, az);
            let _ = ctl.run_raw(&["move", "forward", "1.1", "--sprint", "--jump"]);
            return Ok(ReflexOutcome::Handled("creeper_reflex"));
        }
        // If hurt and food < 19 with enough spacing, eat to keep saturation + fast regen active!
        if st.health <= 12.0
            && st.food < 19
            && mdist
                >= if bb.current_stage == "06_nether_fortress_and_blazes" {
                    9.5
                } else {
                    5.5
                }
        {
            if let Some(food) = bb.best_food() {
                close_gui(ctl, bb);
                return Ok(ReflexOutcome::RequestEat(food));
            }
        }
        let ranged_near = bb
            .snap
            .entities
            .iter()
            .filter(|e| RANGED_HOSTILES.contains(&e.mob_type.as_str()) && e.distance <= 16.0)
            .count();
        let hostiles_near = bb
            .snap
            .entities
            .iter()
            .filter(|e| HOSTILES.contains(&e.mob_type.as_str()) && e.distance <= 10.0)
            .count();
        let armor_pieces = bb.snap.armor.iter().filter(|(_, a)| a.is_some()).count();
        // Pillbox: when hurt and outnumbered, wall ourselves in (4 sides x 2 high + roof) like a
        // human does, heal/eat inside (blocks stop melee, arrows and fireballs), then dig out at
        // >= 18 HP and fight one mob at a time.
        let crowd = bb
            .snap
            .entities
            .iter()
            .filter(|e| {
                HOSTILES.contains(&e.mob_type.as_str())
                    && e.mob_type != "creeper"
                    && e.distance <= 8.0
            })
            .count();
        let wither_near = bb
            .snap
            .entities
            .iter()
            .any(|e| e.mob_type == "wither_skeleton" && e.distance <= 8.0);
        let want_pillbox = if armor_pieces >= 3 {
            (crowd >= 2 && st.health < 11.0)
                || (wither_near && st.health < 8.5)
                || (ranged_near >= 2 && st.health < 8.5)
        } else {
            (crowd >= 2 && st.health < 15.0)
                || (wither_near && st.health < 12.0)
                || (ranged_near >= 2 && st.health < 12.0)
        };
        if (want_pillbox || (crowd >= 1 && st.health < if armor_pieces >= 3 { 16.5 } else { 18.0 }))
            && mdist >= 2.2
            && bb.throwaway_block().is_some()
        {
            let me = st.block_pos;
            let _ = bb.world.sync_box(ctl, me, 2, 3);
            let mut open: Vec<BlockPos> = [(1, 0), (-1, 0), (0, 1), (0, -1)]
                .iter()
                .flat_map(|&(dx, dz)| [0, 1].map(|dy| me.offset(dx, dy, dz)))
                .chain(std::iter::once(me.offset(0, 2, 0)))
                .filter(|&p| is_air_like(bb.world.name_at(p)))
                .collect();
            if want_pillbox && !open.is_empty() {
                if let Some(blk) = bb.throwaway_block() {
                    bb.set_shield(ctl, false);
                    close_gui(ctl, bb);
                    let _ = ctl.stop();
                    if select_or_swap(ctl, bb, &blk).unwrap_or(false) {
                        open.sort_by(|a, b| {
                            let da = (a.x as f64 + 0.5 - mpos.0).hypot(a.z as f64 + 0.5 - mpos.2);
                            let db = (b.x as f64 + 0.5 - mpos.0).hypot(b.z as f64 + 0.5 - mpos.2);
                            da.total_cmp(&db)
                        });
                        let mut placed = 0usize;
                        for p in open.into_iter().take(2) {
                            if ctl.place(p, Some(&blk), false).is_ok() {
                                bb.world.set_block(p, format!("minecraft:{blk}"));
                                placed += 1;
                            }
                        }
                        if shielded {
                            let _ = ctl.look_at(mpos.0, mpos.1 + 1.1, mpos.2);
                            bb.set_shield(ctl, true);
                        }
                        if placed > 0 {
                            return Ok(ReflexOutcome::Handled("pillbox_seal"));
                        }
                    }
                }
            } else if open.is_empty()
                && st.health < 18.0
                && (st.food >= 18 || bb.best_food().is_some())
            {
                close_gui(ctl, bb);
                if st.food < 20 {
                    if let Some(food) = bb.best_food() {
                        bb.set_shield(ctl, false);
                        return Ok(ReflexOutcome::RequestEat(food));
                    }
                }
                if shielded {
                    if let Some(w) = bb.best_weapon() {
                        let _ = select_or_swap(ctl, bb, &w);
                    }
                    let _ = ctl.look_at(mpos.0, mpos.1 + 1.1, mpos.2);
                    bb.set_shield(ctl, true);
                    let _ = ctl.run_raw(&["wait", "10"]);
                } else {
                    let _ = ctl.run_raw(&["wait", "10"]);
                }
                return Ok(ReflexOutcome::Handled("pillbox_rest"));
            }
        }
        let nether_or_end = st.is_nether() || st.is_end();
        let hunting_blazes =
            bb.current_stage == "06_nether_fortress_and_blazes" && mtype == "blaze";
        // During Stage 06 Blaze farming, hand off mid-range Blazes to tactical `step_blaze_combat`
        // when healthy and not actively taking volley hits so we don't passively shield-loop forever!
        let handoff_hp = if armor_pieces >= 3 { 11.0 } else { 14.0 };
        if hunting_blazes && st.health >= handoff_hp {
            if st.health < 16.0 && st.food < 18 && (ranged_near <= 1 || mdist > 6.5) {
                if let Some(food) = bb.best_food() {
                    bb.set_shield(ctl, false);
                    close_gui(ctl, bb);
                    return Ok(ReflexOutcome::RequestEat(food));
                }
            }
            return Ok(ReflexOutcome::Clear);
        }
        let can_rush_ranged = (!nether_or_end || mdist <= 5.5)
            && (ranged_near <= 1 || (!hunting_blazes && armor_pieces >= 2 && st.health >= 14.0));
        // On Nether/End cliffs, block incoming arrows/fireballs from distant shooters instead of
        // blindly sprinting into fire/drops via hostile_flee!
        let min_block_hp = if mtype == "blaze" && (mdist >= 6.5 || st.health < 11.0) {
            0.0
        } else if mtype == "blaze" {
            14.0
        } else {
            12.0
        };
        if mdist <= 8.0 || took_damage {
            let _ = bb.world.sync_box(ctl, st.block_pos, 5, 3);
        }
        let mob_has_los = bb
            .world
            .has_line_of_sight(eye, (mpos.0, mpos.1 + 1.4, mpos.2))
            || bb
                .world
                .has_line_of_sight(eye, (mpos.0, mpos.1 + 0.6, mpos.2));
        let point_blank_blaze_duel = hunting_blazes
            && bb.best_weapon().is_some()
            && ((mdist <= 1.8 && st.health >= 1.5)
                || (mdist <= 2.8 && crowd <= 2 && st.health >= 5.5));
        let max_preempt_dist = if mtype == "blaze" { 7.5 } else { 16.0 };
        if nether_or_end
            && shielded
            && st.health >= min_block_hp
            && RANGED_HOSTILES.contains(&mtype.as_str())
            && mob_has_los
            && (st.health < 11.0 || mdist > 4.2)
            && mdist <= max_preempt_dist
            && !point_blank_blaze_duel
        {
            close_gui(ctl, bb);
            if !bb.shield_held {
                let _ = ctl.stop();
            }
            if st.health < 12.0 && st.food < 19 && (mdist > 9.5 || !mob_has_los) {
                if let Some(food) = bb.best_food() {
                    bb.set_shield(ctl, false);
                    return Ok(ReflexOutcome::RequestEat(food));
                }
            }
            let _ = ctl.look_at(mpos.0, mpos.1 + 1.2, mpos.2);
            if mtype == "blaze" && !bb.shield_held && st.on_ground {
                let _ = ctl.run_raw(&["jump"]);
            }
            bb.set_shield(ctl, true);
            if ranged_near >= 2 && mdist < 5.0 {
                let _ = ctl.run_raw(&["move", "back", "0.45"]);
            } else if hunting_blazes && st.health >= 11.0 && mdist > 3.5 {
                let _ = ctl.run_raw(&["move", "forward", "0.7"]);
            } else {
                let _ = ctl.run_raw(&["wait", "6"]);
            }
            return Ok(ReflexOutcome::Handled("nether_shield_block"));
        }
        // Fight decisively when healthy (`HP >= 12`) against 1-2 mobs (including lone zombie/skeleton)
        // with accurate aim, full weapon cooldown, and knockback spacing!
        let lone_melee_unarmed = !RANGED_HOSTILES.contains(&mtype.as_str())
            && !matches!(mtype.as_str(), "creeper" | "spider" | "cave_spider")
            && st.health >= 12.0
            && mdist <= 5.0
            && hostiles_near <= 1;
        let cornered_lone_zombie = bb.best_weapon().is_some()
            && matches!(mtype.as_str(), "zombie" | "husk" | "drowned")
            && st.health >= 5.0
            && mdist <= 4.0
            && hostiles_near <= 1
            && ranged_near == 0;
        // Wither Skeletons match our speed, so fleeing only hands them free hits (and Wither
        // ticks); trade blows with shield + sword instead (20 HP = ~3 diamond sword hits).
        let wither_duel = mtype == "wither_skeleton"
            && bb.best_weapon().is_some()
            && st.health >= 6.0
            && mdist <= 6.5;
        let close_blaze_finish = bb.current_stage == "06_nether_fortress_and_blazes"
            && mtype == "blaze"
            && bb.best_weapon().is_some()
            && ((mdist <= 2.2 && st.health >= 1.5)
                || (crowd <= 1
                    && mdist <= 3.2
                    && st.health >= if armor_pieces >= 3 { 7.5 } else { 11.0 })
                || (crowd <= 2 && mdist <= 3.0 && st.health >= 4.5));
        let can_fight = mob_has_los
            && mtype != "creeper"
            && (wither_duel
                || close_blaze_finish
                || (bb.best_weapon().is_some()
                    && ((shielded && st.health >= 10.0 && mdist <= 14.0 && can_rush_ranged)
                        || (st.health >= 12.0
                            && mdist <= 10.0
                            && hostiles_near <= 2
                            && ranged_near <= 1)))
                || lone_melee_unarmed
                || cornered_lone_zombie);
        if can_fight {
            bb.set_shield(ctl, false);
            close_gui(ctl, bb);
            let _ = ctl.stop();
            let weapon = bb.best_weapon().or_else(|| {
                [
                    "diamond_pickaxe",
                    "iron_pickaxe",
                    "stone_pickaxe",
                    "wooden_pickaxe",
                ]
                .into_iter()
                .find(|w| bb.count(w) > 0)
                .map(str::to_string)
            });
            if let Some(ref w) = weapon {
                let _ = select_or_swap(ctl, bb, w);
            }
            let mut target_pos = mpos;
            let mut in_reach = mdist <= 2.9;
            if !in_reach {
                let goto_ok = ctl
                    .goto(BlockPos::from_f64(mpos.0, mpos.1, mpos.2), 2.2, true, 2)
                    .is_ok();
                if !goto_ok && !took_damage {
                    return Ok(ReflexOutcome::Clear);
                }
                if let Ok(es) = ctl.entities(6) {
                    if let Some(live) = es.into_iter().find(|e| e.id == mid) {
                        target_pos = live.pos;
                        in_reach = live.distance <= 3.0;
                    }
                }
            }
            if in_reach {
                let _ = ctl.look_at(target_pos.0, target_pos.1 + 1.0, target_pos.2);
                let _ = ctl.attack(&mid);
                let is_axe = weapon.as_deref().is_some_and(|w| w.ends_with("_axe"));
                if shielded && mtype == "wither_skeleton" {
                    bb.set_shield(ctl, true);
                }
                // Knockback spacing: step slightly back out of melee reach during full cooldown!
                if !RANGED_HOSTILES.contains(&mtype.as_str()) {
                    let back = if mtype == "wither_skeleton" {
                        "0.5"
                    } else {
                        "0.22"
                    };
                    let _ = ctl.run_raw(&["move", "back", back]);
                }
                if shielded && mtype == "wither_skeleton" {
                    let _ = ctl.run_raw(&["wait", if is_axe { "18" } else { "13" }]);
                } else if mtype == "blaze" {
                    if shielded && (crowd >= 2 || st.health < 11.0) {
                        bb.set_shield(ctl, true);
                    }
                    let _ = ctl.run_raw(&["wait", "6"]);
                } else {
                    let _ = ctl.run_raw(&["wait", if is_axe { "18" } else { "13" }]);
                }
            } else if !took_damage {
                return Ok(ReflexOutcome::Clear);
            }
            return Ok(ReflexOutcome::Handled("melee_defense"));
        }
        bb.set_shield(ctl, false);
        close_gui(ctl, bb);
        let _ = ctl.stop();
        let (ax, az) = pick_safe_escape_bearing(bb, mpos);
        let p0 = st.pos;
        // On Overworld hilly surface, use native `goto` first (auto-steps 1-block hills cleanly).
        // In the Nether/End, NEVER use `ctl.goto` to flee — its pathfinder can detour around a
        // tunnel wall straight through the Blazes! Sprint directly away or drop a 2-high barricade.
        let mut moved = false;
        if st.is_overworld() && p0.1 >= 55.0 {
            let _ = ctl.goto(BlockPos::from_f64(ax, p0.1, az), 2.5, true, 3);
            moved = ctl
                .state()
                .map(|s| (s.pos.0 - p0.0).hypot(s.pos.2 - p0.2) >= 3.0)
                .unwrap_or(false);
        }
        if !moved {
            let _ = ctl.look_at(ax, p0.1 + 1.0, az);
            let flee_secs = if st.is_nether() {
                "1.1"
            } else if RANGED_HOSTILES.contains(&mtype.as_str()) {
                "2.0"
            } else {
                "1.5"
            };
            let _ = ctl.run_raw(&["move", "forward", flee_secs, "--sprint", "--jump"]);
            moved = ctl
                .state()
                .map(|s| (s.pos.0 - p0.0).hypot(s.pos.2 - p0.2) >= 2.2)
                .unwrap_or(false);
        }
        if !moved {
            if st.is_overworld() {
                let _ = ctl.goto(BlockPos::from_f64(ax, p0.1, az), 2.0, true, 2);
            }
            let still_stuck = ctl
                .state()
                .map(|s| (s.pos.0 - p0.0).hypot(s.pos.2 - p0.2) < 1.5)
                .unwrap_or(true);
            if still_stuck {
                // Cornered in a tunnel/dead-end: drop a 2-high barricade toward the threat (or raise shield)!
                if let Some(blk) = bb.throwaway_block() {
                    let sx = (mpos.0 - p0.0).signum() as i32;
                    let sz = (mpos.2 - p0.2).signum() as i32;
                    let (dx, dz) = if (mpos.0 - p0.0).abs() >= (mpos.2 - p0.2).abs() {
                        (sx, 0)
                    } else {
                        (0, sz)
                    };
                    if (dx != 0 || dz != 0) && select_or_swap(ctl, bb, &blk).unwrap_or(false) {
                        for dy in [0, 1] {
                            let bp = st.block_pos.offset(dx, dy, dz);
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
        return Ok(ReflexOutcome::Handled("hostile_flee"));
    } else if took_damage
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

    // 7. Ranked cooked-first interruptible auto-eat (save RAW meats to cook unless starving/low HP!).
    if st.food <= 14 || (st.health < 18.0 && st.food < 18) {
        let emergency = st.food <= 8 || st.health <= 8.0;
        let food_opt = if emergency {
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
        // Surround head with water so there is no dry side exit and vertical swim triggers.
        for dx in -1..=1 {
            for dz in -1..=1 {
                for dy in 0..=2 {
                    bb.world
                        .set_block(BlockPos::new(dx, dy, dz), "minecraft:water[level=0]");
                }
            }
        }
        assert_eq!(
            evaluate_reflexes(&mock, &mut bb).expect("reflex ok"),
            ReflexOutcome::Handled("drowning_escape")
        );
        assert!(bb.drowning_swimming);
        // Second swim tick must NOT call `stop` again (which would release `space`!).
        let stops_before = mock
            .recorded_commands()
            .iter()
            .filter(|c| *c == "stop")
            .count();
        assert_eq!(
            evaluate_reflexes(&mock, &mut bb).expect("reflex ok"),
            ReflexOutcome::Handled("drowning_escape")
        );
        let stops_after = mock
            .recorded_commands()
            .iter()
            .filter(|c| *c == "stop")
            .count();
        assert_eq!(stops_before, stops_after);
        bb.snap.state.air = 280;
        assert_eq!(
            evaluate_reflexes(&mock, &mut bb).expect("reflex ok"),
            ReflexOutcome::Clear
        );
        assert!(!bb.drowning_swimming);
        assert!(mock.recorded_commands().iter().any(|c| c == "key space up"));
    }

    #[test]
    fn waterfall_drowning_steps_sideways_to_air() {
        let mock = MockClient::default();
        let mut bb = Blackboard::new(true, 8.0);
        bb.snap.state.health = 20.0;
        bb.snap.state.food = 20;
        bb.snap.state.air = 90;
        bb.snap.state.block_pos = BlockPos::new(0, 61, 0);
        for dy in 0..=4 {
            bb.world
                .set_block(BlockPos::new(0, 61 + dy, 0), "minecraft:water[level=8]");
        }
        assert_eq!(
            evaluate_reflexes(&mock, &mut bb).expect("reflex ok"),
            ReflexOutcome::Handled("drowning_escape")
        );
        assert!(
            mock.recorded_commands()
                .iter()
                .any(|c| c.starts_with("move forward"))
        );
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
        mock.set_response(
            "getblock 0 40 0",
            serde_json::json!({"block": "minecraft:lava"}),
        );
        let out = evaluate_reflexes(&mock, &mut bb).expect("reflex ok");
        assert_eq!(out, ReflexOutcome::Handled("lava_escape"));
        assert!(!mock.recorded_commands().iter().any(|c| c == "use-item"));
    }

    #[test]
    fn near_lava_death_skips_last_death_save() {
        let mock = MockClient::default();
        let mut bb = Blackboard::new(true, 8.0);
        bb.had_gear = true;
        bb.snap.state.health = 0.0;
        bb.snap.state.block_pos = BlockPos::new(10, -53, 10);
        bb.world
            .set_block(BlockPos::new(13, -54, 10), "minecraft:lava[level=0]");
        let out = evaluate_reflexes(&mock, &mut bb).expect("reflex ok");
        assert_eq!(out, ReflexOutcome::Handled("respawn"));
        assert!(bb.run_state.world(bb.world_id()).last_death.is_none());
    }

    #[test]
    fn stale_lava_chat_never_blocks_grass_death_recovery() {
        let mock = MockClient::default();
        mock.set_response(
            "chat-log",
            serde_json::json!({"chat": ["Player tried to swim in lava"]}),
        );
        let mut bb = Blackboard::new(true, 8.0);
        bb.had_gear = true;
        bb.snap.state.health = 0.0;
        bb.snap.state.dimension = "minecraft:overworld".into();
        bb.snap.state.block_pos = BlockPos::new(10, 72, 10);
        bb.world
            .set_block(BlockPos::new(10, 71, 10), "minecraft:grass_block");
        let out = evaluate_reflexes(&mock, &mut bb).expect("reflex ok");
        assert_eq!(out, ReflexOutcome::Handled("respawn"));
        assert!(bb.run_state.world(bb.world_id()).last_death.is_some());
    }

    #[test]
    fn saves_raw_meat_for_cooking_unless_starving() {
        let mock = MockClient::default();
        let mut bb = Blackboard::new(true, 8.0);
        bb.snap.state.health = 16.0;
        bb.last_hp = 16.0;
        bb.snap.state.food = 13;
        bb.snap.state.air = 300;
        bb.snap.slots.push(mb_protocol::types::InventorySlot {
            slot: 8,
            item: "mutton".into(),
            count: 5,
            damage: 0,
        });
        assert_eq!(
            evaluate_reflexes(&mock, &mut bb).expect("reflex ok"),
            ReflexOutcome::Clear
        );
        bb.snap.state.food = 7;
        assert_eq!(
            evaluate_reflexes(&mock, &mut bb).expect("reflex ok"),
            ReflexOutcome::RequestEat("mutton".into())
        );
    }

    #[test]
    fn lone_zombie_triggers_aimed_melee_not_panic() {
        let mock = MockClient::default();
        let mut bb = Blackboard::new(true, 8.0);
        bb.snap.state.health = 18.0;
        bb.snap.state.food = 20;
        bb.snap.state.air = 300;
        bb.snap.state.pos = (0.0, 64.0, 0.0);
        bb.snap.state.block_pos = BlockPos::new(0, 64, 0);
        bb.snap.entities.push(EntityInfo {
            id: "7".into(),
            kind: "mob".into(),
            mob_type: "zombie".into(),
            pos: (2.2, 64.0, 0.0),
            distance: 2.2,
            health: 20.0,
        });
        let out = evaluate_reflexes(&mock, &mut bb).expect("reflex ok");
        assert_eq!(out, ReflexOutcome::Handled("melee_defense"));
        assert!(mock.recorded_commands().iter().any(|c| c == "attack 7"));
        assert!(
            mock.recorded_commands()
                .iter()
                .any(|c| c.starts_with("move back"))
        );
    }

    #[test]
    fn buried_head_triggers_suffocation_escape() {
        let mock = MockClient::default();
        let mut bb = Blackboard::new(true, 8.0);
        bb.snap.state.health = 18.0;
        bb.snap.state.food = 20;
        bb.snap.state.air = 300;
        bb.snap.state.block_pos = BlockPos::new(0, 60, 0);
        bb.world
            .set_block(BlockPos::new(0, 61, 0), "minecraft:sand");
        mock.set_response(
            "getblock 0 61 0",
            serde_json::json!({"block": "minecraft:sand"}),
        );
        let out = evaluate_reflexes(&mock, &mut bb).expect("reflex ok");
        assert_eq!(out, ReflexOutcome::Handled("suffocation_escape"));
    }

    #[test]
    fn deep_water_triggers_early_drowning_ascent() {
        let mock = MockClient::default();
        let mut bb = Blackboard::new(true, 8.0);
        bb.snap.state.health = 20.0;
        bb.snap.state.food = 20;
        bb.snap.state.air = 220;
        bb.snap.state.block_pos = BlockPos::new(0, 50, 0);
        for dy in 0..=8 {
            bb.world
                .set_block(BlockPos::new(0, 50 + dy, 0), "minecraft:water[level=0]");
        }
        let out = evaluate_reflexes(&mock, &mut bb).expect("reflex ok");
        assert_eq!(out, ReflexOutcome::Handled("drowning_escape"));
    }

    #[test]
    fn walled_skeleton_at_low_hp_does_not_pin_tunnel() {
        let mock = MockClient::default();
        let mut bb = Blackboard::new(true, 8.0);
        bb.snap.state.health = 4.7;
        bb.last_hp = 4.7;
        bb.snap.state.food = 20;
        bb.snap.state.air = 300;
        bb.snap.state.pos = (0.5, 10.0, 0.5);
        bb.snap.state.block_pos = BlockPos::new(0, 10, 0);
        for x in 1..=3 {
            bb.world
                .set_block(BlockPos::new(x, 11, 0), "minecraft:stone");
        }
        bb.snap.entities.push(EntityInfo {
            id: "9".into(),
            kind: "mob".into(),
            mob_type: "skeleton".into(),
            pos: (5.5, 10.0, 0.5),
            distance: 5.0,
            health: 20.0,
        });
        let out = evaluate_reflexes(&mock, &mut bb).expect("reflex ok");
        assert_eq!(out, ReflexOutcome::Clear);
    }

    #[test]
    fn hurt_and_outnumbered_seals_a_pillbox() {
        let mock = MockClient::default();
        let mut bb = Blackboard::new(true, 8.0);
        bb.snap.state.health = 9.0;
        bb.last_hp = 9.0;
        bb.snap.state.food = 20;
        bb.snap.state.air = 300;
        bb.snap.state.pos = (0.5, 64.0, 0.5);
        bb.snap.state.block_pos = BlockPos::new(0, 64, 0);
        bb.snap.slots.push(mb_protocol::types::InventorySlot {
            slot: 3,
            item: "cobblestone".into(),
            count: 32,
            damage: 0,
        });
        for (i, x) in [3.5, -3.5].into_iter().enumerate() {
            bb.snap.entities.push(EntityInfo {
                id: format!("z{i}"),
                kind: "mob".into(),
                mob_type: "zombie".into(),
                pos: (x, 64.0, 0.5),
                distance: 3.0,
                health: 20.0,
            });
        }
        let out = evaluate_reflexes(&mock, &mut bb).expect("reflex ok");
        assert_eq!(out, ReflexOutcome::Handled("pillbox_seal"));
    }

    #[test]
    fn stage06_healthy_midrange_blaze_hands_off_to_tactical_combat() {
        let mock = MockClient::default();
        let mut bb = Blackboard::new(true, 8.0);
        bb.current_stage = "06_nether_fortress_and_blazes";
        bb.snap.state.dimension = "minecraft:the_nether".into();
        bb.snap.state.health = 19.0;
        bb.last_hp = 19.0;
        bb.snap.state.food = 20;
        bb.snap.state.air = 300;
        bb.snap.state.pos = (0.5, 74.0, 0.5);
        bb.snap.state.block_pos = BlockPos::new(0, 74, 0);
        bb.snap.offhand = Some("shield".into());
        bb.snap.entities.push(EntityInfo {
            id: "42".into(),
            kind: "mob".into(),
            mob_type: "blaze".into(),
            pos: (8.5, 75.0, 0.5),
            distance: 8.0,
            health: 20.0,
        });
        let out = evaluate_reflexes(&mock, &mut bb).expect("reflex ok");
        assert_eq!(out, ReflexOutcome::Clear);
    }
}
