//! Environmental survival reflexes: MLG water & ender-pearl clutch, suffocation escape,
//! lava/fire/magma escape, drowning escape, and `simulation()` projectile defense.

use crate::action::break_block_cached;
use crate::blackboard::Blackboard;
use crate::inventory::select_or_swap;
use crate::reflex::{ReflexOutcome, close_gui, pick_safe_escape_bearing};
use mb_protocol::client::HorizonClient;
use mb_protocol::types::{BlockPos, CtlResult, ProjectileInfo};
use mb_world::blocks::{is_air_like, is_hazard, is_liquid, is_passable};
use mb_world::mlg::{ClutchConfig, plan_pearl_clutch, plan_water_clutch};

/// Evaluate water MLG clutch (Overworld) or Ender Pearl clutch fallback (Nether/End/no water).
pub(crate) fn try_fall_clutch(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
) -> CtlResult<Option<ReflexOutcome>> {
    let st = bb.snap.state.clone();
    if st.on_ground || st.vel.1 >= -0.35 {
        return Ok(None);
    }
    let Some((gy, ground_haz)) = (1..=45).find_map(|d| {
        let b = bb.world.name_at(st.block_pos.offset(0, -d, 0));
        (!is_air_like(b) && !b.contains("water")).then(|| {
            (
                (st.block_pos.y - d + 1) as f64,
                is_hazard(b) || b.contains("lava"),
            )
        })
    }) else {
        return Ok(None);
    };
    if !st.is_nether()
        && !ground_haz
        && bb.count("water_bucket") > 0
        && let Some(p) = plan_water_clutch(st.pos.1, st.vel.1, gy, &ClutchConfig::default())
        && p.place_in_ticks <= 4
        && select_or_swap(ctl, bb, "water_bucket")?
    {
        let _ = ctl.look(st.yaw, 90.0);
        let _ = ctl.use_item();
        return Ok(Some(ReflexOutcome::Handled("mlg_clutch")));
    }
    let no_water = st.is_nether() || st.is_end() || bb.count("water_bucket") == 0 || ground_haz;
    if no_water && bb.count("ender_pearl") > 0 {
        let dy = gy - st.pos.1;
        let mut cands = vec![(st.yaw, 4.0), (st.yaw, 2.5), (st.yaw, 6.0), (st.yaw, 1.5)];
        if ground_haz {
            for (dx, dz) in [(4, 0), (-4, 0), (0, 4), (0, -4), (6, 0), (-6, 0)] {
                let f = BlockPos::new(st.block_pos.x + dx, gy as i32 - 1, st.block_pos.z + dz);
                if !is_air_like(bb.world.name_at(f)) && !is_hazard(bb.world.name_at(f)) {
                    cands.insert(
                        0,
                        (
                            (dz as f64).atan2(dx as f64).to_degrees() - 90.0,
                            (dx as f64).hypot(dz as f64),
                        ),
                    );
                    break;
                }
            }
        }
        for (yaw, dist) in cands {
            if let Some(p) =
                plan_pearl_clutch(st.pos.1, st.vel.1, gy, dist, dy, &ClutchConfig::default())
                && p.throw_in_ticks <= 6
                && select_or_swap(ctl, bb, "ender_pearl")?
            {
                let _ = ctl.look(yaw, p.pitch_deg);
                let _ = ctl.use_item();
                return Ok(Some(ReflexOutcome::Handled("pearl_clutch")));
            }
        }
    }
    Ok(None)
}

pub(crate) fn try_suffocation_escape(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
) -> CtlResult<Option<ReflexOutcome>> {
    let fp = bb.snap.state.block_pos;
    let hp = fp.offset(0, 1, 0);
    let hn = bb.world.name_at(hp).to_string();
    let solid = |b: &str| !is_air_like(b) && !is_passable(b) && !is_liquid(b);
    if !solid(&hn) {
        return Ok(None);
    }
    let live_h = ctl.block(hp).unwrap_or(hn);
    if !solid(&live_h) {
        bb.world.clear_block(hp);
        return Ok(None);
    }
    close_gui(ctl, bb);
    let _ = ctl.stop();
    bb.world.set_block(hp, format!("minecraft:{live_h}"));
    let _ = break_block_cached(ctl, bb, hp, 4);
    if ctl.block(fp).is_ok_and(|fb| solid(&fb)) {
        let _ = break_block_cached(ctl, bb, fp, 4);
    }
    Ok(Some(ReflexOutcome::Handled("suffocation_escape")))
}

fn find_dry_shore(bb: &Blackboard, cur: BlockPos) -> Option<BlockPos> {
    (-1_i32..=2)
        .flat_map(|dy| (-5..=5).flat_map(move |dx| (-5..=5).map(move |dz| cur.offset(dx, dy, dz))))
        .filter(|&p| {
            let f = p.offset(0, -1, 0);
            is_air_like(bb.world.name_at(p))
                && is_air_like(bb.world.name_at(p.offset(0, 1, 0)))
                && bb.world.height_at(f) >= 0.5
                && !bb.world.is_hazard_at(f)
                && !bb.world.is_hazard_at(p)
        })
        .min_by(|a, b| a.dist2(cur).total_cmp(&b.dist2(cur)))
}

fn is_lava_or_fire(b: &str) -> bool {
    b.contains("lava") || b.ends_with("fire") || b == "magma_block"
}

pub(crate) fn try_lava_fire_escape(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
) -> CtlResult<Option<ReflexOutcome>> {
    let st = bb.snap.state.clone();
    let (fp, bp) = (st.block_pos, st.block_pos.offset(0, -1, 0));
    let (foot, below) = (
        bb.world.name_at(fp).to_string(),
        bb.world.name_at(bp).to_string(),
    );
    if foot == "end_portal" {
        return Ok(None);
    }
    let blaze_near = st.is_nether()
        && bb
            .nearest_entity(&["blaze", "small_fireball"], 14.0)
            .is_some();
    let live_fire = blaze_near && ctl.block(fp).is_ok_and(|b| b == "fire" || b == "soul_fire");
    let hurt_lava = (bb.damage_taken.is_some() || st.health + 0.1 < bb.last_hp)
        && (ctl.block(fp).is_ok_and(|b| b.contains("lava"))
            || ctl.block(bp).is_ok_and(|b| b.contains("lava")));
    if !(hurt_lava || live_fire || is_lava_or_fire(&foot) || is_lava_or_fire(&below)) {
        return Ok(None);
    }
    let live_f = if live_fire {
        "fire".into()
    } else {
        ctl.block(fp).unwrap_or(foot)
    };
    if live_f == "end_portal" {
        return Ok(None);
    }
    let live_b = ctl.block(bp).unwrap_or(below);
    if !is_lava_or_fire(&live_f) && !is_lava_or_fire(&live_b) {
        let _ = bb.world.sync_box(ctl, fp, 4, 3);
        return Ok(None);
    }
    if live_f.ends_with("fire") && !live_f.contains("lava") && !live_b.contains("lava") {
        bb.set_shield(ctl, false);
        let _ = ctl.break_block(fp, 2);
        bb.world.clear_block(fp);
        if blaze_near && bb.has_shield_equipped() {
            bb.set_shield(ctl, true);
        }
        return Ok(Some(ReflexOutcome::Handled("extinguish_fire")));
    }
    bb.set_shield(ctl, false);
    close_gui(ctl, bb);
    let _ = ctl.stop();
    if !st.is_nether() && bb.count("water_bucket") > 0 && select_or_swap(ctl, bb, "water_bucket")? {
        let placed = ctl
            .place(fp.offset(0, 1, 0), Some("water_bucket"), false)
            .is_ok()
            || ctl.place(fp, Some("water_bucket"), false).is_ok();
        if !placed {
            let _ = ctl.look(st.yaw, 85.0);
            let _ = ctl.use_item();
        }
        let _ = ctl.run_raw(&["wait", "3"]);
        let _ = bb.world.sync_box(ctl, fp, 4, 3);
    }
    if let Some(sp) = find_dry_shore(bb, fp) {
        let _ = ctl.look_at(sp.x as f64 + 0.5, sp.y as f64 + 0.5, sp.z as f64 + 0.5);
        let _ = ctl.run_raw(&["move", "forward", "0.8", "--sprint", "--jump"]);
    } else if let Some(blk) = bb
        .throwaway_block()
        .filter(|b| select_or_swap(ctl, bb, b).unwrap_or(false))
    {
        let _ = ctl.run_raw(&["jump"]);
        let _ = ctl.place(fp, Some(&blk), false);
    } else {
        let _ = ctl.run_raw(&["move", "forward", "0.8", "--sprint", "--jump"]);
    }
    Ok(Some(ReflexOutcome::Handled("lava_escape")))
}

fn set_swim_space(ctl: &dyn HorizonClient, bb: &mut Blackboard, down: bool) {
    if bb.drowning_swimming != down {
        if down {
            let _ = ctl.stop();
        }
        let _ = ctl.run_raw(&["key", "space", if down { "down" } else { "up" }]);
        bb.drowning_swimming = down;
    }
}

pub(crate) fn try_drowning_escape(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
) -> CtlResult<Option<ReflexOutcome>> {
    let st = bb.snap.state.clone();
    let cur = st.block_pos;
    let (head, ceil) = (cur.offset(0, 1, 0), cur.offset(0, 2, 0));
    let foot = bb.world.name_at(cur).to_string();
    let depth: i32 = if foot.contains("water") || bb.world.name_at(head).contains("water") {
        (1..=14)
            .take_while(|&dy| bb.world.name_at(cur.offset(0, dy, 0)).contains("water"))
            .count() as i32
    } else {
        0
    };
    if st.air <= (depth * 22 + 90).clamp(130, 270) {
        close_gui(ctl, bb);
        let side_air = [(1, 0), (-1, 0), (0, 1), (0, -1)]
            .into_iter()
            .flat_map(|(dx, dz)| [cur.offset(dx, 0, dz), cur.offset(dx, 1, dz)])
            .find(|&p| {
                let pf = bb.world.name_at(p);
                (is_air_like(pf) || pf.contains("water"))
                    && is_air_like(bb.world.name_at(p.offset(0, 1, 0)))
            });
        if let Some(ap) = side_air {
            set_swim_space(ctl, bb, false);
            let _ = ctl.look_at(ap.x as f64 + 0.5, ap.y as f64 + 1.0, ap.z as f64 + 0.5);
            let _ = ctl.run_raw(&["move", "forward", "0.65", "--jump"]);
            return Ok(Some(ReflexOutcome::Handled("drowning_escape")));
        }
        if !is_air_like(bb.world.name_at(ceil)) && !bb.world.name_at(ceil).contains("water") {
            let _ = ctl.stop();
            set_swim_space(ctl, bb, false);
            if bb.count("bucket") > 0 && select_or_swap(ctl, bb, "bucket").unwrap_or(false) {
                let _ = ctl.look_at(st.pos.0, st.pos.1 + 1.5, st.pos.2);
                let _ = ctl.use_item();
            }
            if break_block_cached(ctl, bb, ceil, 4) {
                set_swim_space(ctl, bb, true);
                let _ = ctl.run_raw(&["wait", "8"]);
                if let Some(blk) = bb
                    .throwaway_block()
                    .filter(|b| select_or_swap(ctl, bb, b).unwrap_or(false))
                {
                    let _ = ctl.place(cur, Some(&blk), false);
                }
                return Ok(Some(ReflexOutcome::Handled("drowning_escape")));
            }
        }
        set_swim_space(ctl, bb, true);
        let _ = ctl.run_raw(&["wait", "8"]);
        return Ok(Some(ReflexOutcome::Handled("drowning_escape")));
    } else if bb.drowning_swimming && (st.air >= 240 || !foot.contains("water")) {
        set_swim_space(ctl, bb, false);
    }
    Ok(None)
}

fn block_or_dodge_proj(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
    kind: &str,
    pos: (f64, f64, f64),
) -> ReflexOutcome {
    if bb.has_shield_equipped() && matches!(kind, "small_fireball" | "arrow" | "spectral_arrow") {
        close_gui(ctl, bb);
        if !bb.shield_held {
            let _ = ctl.stop();
        }
        let _ = ctl.look_at(pos.0, pos.1, pos.2);
        bb.set_shield(ctl, true);
        let _ = ctl.run_raw(&["wait", "4"]);
        return ReflexOutcome::Handled("block_blaze_fireball");
    }
    let (ax, az) = pick_safe_escape_bearing(bb, pos);
    let _ = ctl.look_at(ax, bb.snap.state.pos.1 + 1.0, az);
    let _ = ctl.run_raw(&["move", "forward", "0.75", "--sprint"]);
    ReflexOutcome::Handled("dodge_fireball")
}

fn is_incoming_proj(eye: (f64, f64, f64), p: &ProjectileInfo, extra: bool) -> bool {
    const PK: &str = "small_fireball,fireball,arrow,spectral_arrow,dragon_fireball";
    let (dx, dy, dz) = (eye.0 - p.pos.0, eye.1 - p.pos.1, eye.2 - p.pos.2);
    (PK.split(',').any(|k| k == p.kind) || (extra && p.kind == "shulker_bullet"))
        && (dx * dx + dy * dy + dz * dz).sqrt() <= 11.0
        && (dx * p.vel.0 + dy * p.vel.1 + dz * p.vel.2) > 0.0
}

pub(crate) fn has_incoming_projectile(ctl: &dyn HorizonClient, pos: (f64, f64, f64)) -> bool {
    ctl.simulation().is_ok_and(|ps| {
        ps.iter()
            .any(|p| is_incoming_proj((pos.0, pos.1 + 1.0, pos.2), p, true))
    })
}

/// React to incoming projectiles via both `ctl.simulation()` and `bb.snap.entities`, plus breath clouds.
pub(crate) fn try_projectile_reflex(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
) -> CtlResult<Option<ReflexOutcome>> {
    let (px, py, pz) = bb.snap.state.pos;
    let eye = (px, py + 1.5, pz);
    if let Ok(projs) = ctl.simulation() {
        let closest = projs
            .into_iter()
            .filter(|p| is_incoming_proj(eye, p, false))
            .min_by(|a, b| {
                (a.pos.0 - px)
                    .hypot(a.pos.2 - pz)
                    .total_cmp(&(b.pos.0 - px).hypot(b.pos.2 - pz))
            });
        if let Some(p) = closest {
            if p.kind == "fireball"
                && let Some(fb) = bb.nearest_entity(&["fireball"], 5.0)
            {
                let id = fb.id.clone();
                let _ = ctl.attack(&id);
                return Ok(Some(ReflexOutcome::Handled("deflect_fireball")));
            }
            return Ok(Some(block_or_dodge_proj(ctl, bb, &p.kind, p.pos)));
        }
    }
    let ent = bb
        .snap
        .entities
        .iter()
        .filter(|e| {
            (e.mob_type == "small_fireball"
                && e.distance <= 9.0
                && bb.world.has_line_of_sight(eye, e.pos))
                || (matches!(e.mob_type.as_str(), "fireball" | "dragon_fireball")
                    && e.distance <= 6.5)
        })
        .min_by(|a, b| a.distance.total_cmp(&b.distance));
    if let Some(fb) = ent {
        let (mt, fp, fd, fid) = (fb.mob_type.clone(), fb.pos, fb.distance, fb.id.clone());
        if mt == "fireball" && fd <= 4.5 {
            let _ = ctl.attack(&fid);
            return Ok(Some(ReflexOutcome::Handled("deflect_fireball")));
        }
        return Ok(Some(block_or_dodge_proj(ctl, bb, &mt, fp)));
    }
    if let Some(cloud) = bb.nearest_entity(&["area_effect_cloud"], 4.5) {
        let (ax, az) = pick_safe_escape_bearing(bb, cloud.pos);
        let _ = ctl.look_at(ax, py + 1.0, az);
        let _ = ctl.run_raw(&["move", "forward", "0.9", "--sprint", "--jump"]);
        return Ok(Some(ReflexOutcome::Handled("dodge_breath")));
    }
    Ok(None)
}
