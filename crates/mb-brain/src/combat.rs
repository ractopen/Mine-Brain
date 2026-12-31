//! Tactical hostile combat & counterplay: Piglin Brute pillar/evade, Piglin gold-armor &
//! Bastion chest/gold sight guard, Wither Skeleton 2-high choke + shield, Hoglin edge evade,
//! Creeper blast shield, and pillbox sealing.

use crate::blackboard::Blackboard;
use crate::blaze_combat::try_nether_ranged_shield;
use crate::inventory::select_or_swap;
use crate::nav_vertical::execute_pillar_step;
use crate::portal::is_on_edge;
use crate::reflex::{
    HOSTILES, RANGED_HOSTILES, ReflexOutcome, close_gui, flee_hostile_or_barricade,
    pick_safe_escape_bearing, try_pillbox,
};
use mb_protocol::client::HorizonClient;
use mb_protocol::types::{BlockPos, CtlResult, EntityInfo};
use mb_world::blocks::is_air_like;

pub use crate::stages_nether_fort::{has_gold_armor, is_bastion_interact_safe};

type Threats = (usize, usize, usize, bool, usize);

fn mob_los(bb: &Blackboard, from: (f64, f64, f64), p: (f64, f64, f64)) -> bool {
    bb.world.has_line_of_sight(from, (p.0, p.1 + 1.4, p.2))
        || bb.world.has_line_of_sight(from, (p.0, p.1 + 0.6, p.2))
}

fn is_active_hostile(bb: &Blackboard, mob: &str, dist: f64, dmg: bool) -> bool {
    if mob == "piglin" {
        return !has_gold_armor(bb)
            || ((dmg || bb.events.recent_hurt(4).is_some()) && dist <= 10.0);
    }
    HOSTILES.contains(&mob)
}

fn evade_dir(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
    mpos: (f64, f64, f64),
    secs: &str,
    tag: &'static str,
) -> ReflexOutcome {
    bb.set_shield(ctl, false);
    close_gui(ctl, bb);
    let _ = ctl.stop();
    let (ax, az) = pick_safe_escape_bearing(bb, mpos);
    let _ = ctl.look_at(ax, bb.snap.state.pos.1 + 1.0, az);
    let _ = ctl.run_raw(&["move", "forward", secs, "--sprint", "--jump"]);
    ReflexOutcome::Handled(tag)
}

fn try_wither_2high_choke(ctl: &dyn HorizonClient, bb: &mut Blackboard, mpos: (f64, f64, f64)) {
    let me = bb.snap.state.block_pos;
    let air = |p| is_air_like(bb.world.name_at(p));
    if !air(me.offset(0, 2, 0)) {
        return;
    }
    let dirs = [(1, 0), (-1, 0), (0, 1), (0, -1)];
    if let Some(choke) = dirs
        .into_iter()
        .map(|(dx, dz)| me.offset(dx, 0, dz))
        .find(|&p| {
            air(p)
                && air(p.offset(0, 1, 0))
                && !air(p.offset(0, 2, 0))
                && !bb.world.is_hazard_at(p.offset(0, -1, 0))
                && (p.x as f64 + 0.5 - mpos.0).hypot(p.z as f64 + 0.5 - mpos.2) >= 1.5
        })
    {
        let _ = ctl.goto(choke, 0.4, false, 2);
        return;
    }
    let cap = me.offset(0, 2, 0);
    if dirs.iter().any(|&(dx, dz)| !air(cap.offset(dx, 0, dz))) {
        if let Some(blk) = bb
            .throwaway_block()
            .filter(|b| select_or_swap(ctl, bb, b).unwrap_or(false))
        {
            if ctl.place(cap, Some(&blk), false).is_ok() {
                bb.world.set_block(cap, format!("minecraft:{blk}"));
            }
        }
    }
}

fn pick_nearest_hostile(bb: &Blackboard, dmg: bool) -> Option<EntityInfo> {
    let st = &bb.snap.state;
    let eye = (st.pos.0, st.pos.1 + 1.5, st.pos.2);
    bb.snap
        .entities
        .iter()
        .filter(|e| {
            let r = RANGED_HOSTILES.contains(&e.mob_type.as_str());
            let md = if r && dmg {
                20.0
            } else if r {
                16.0
            } else if dmg {
                12.0
            } else if e.mob_type == "piglin_brute" {
                10.0
            } else {
                7.5
            };
            is_active_hostile(bb, &e.mob_type, e.distance, dmg)
                && e.distance <= md
                && (e.pos.1 - st.pos.1).abs() <= if r { 8.0 } else { 4.0 }
                && (e.distance <= 1.2 || mob_los(bb, eye, e.pos))
        })
        .min_by(|a, b| a.distance.total_cmp(&b.distance))
        .cloned()
}

fn execute_melee_duel(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
    mob: &EntityInfo,
    dmg: bool,
    crowd: usize,
) -> CtlResult<ReflexOutcome> {
    let (mt, mid, mdist, mpos) = (mob.mob_type.as_str(), &mob.id, mob.distance, mob.pos);
    let sh = bb.has_shield_equipped();
    let hp = bb.snap.state.health;
    bb.set_shield(ctl, false);
    close_gui(ctl, bb);
    let _ = ctl.stop();
    if mt == "wither_skeleton" {
        try_wither_2high_choke(ctl, bb, mpos);
    }
    let w = bb.best_weapon().or_else(|| {
        "diamond_pickaxe,iron_pickaxe,stone_pickaxe,wooden_pickaxe"
            .split(',')
            .find(|k| bb.count(k) > 0)
            .map(str::to_string)
    });
    if let Some(ref wn) = w {
        let _ = select_or_swap(ctl, bb, wn);
    }
    let (mut tpos, mut reach) = (mpos, mdist <= 2.9);
    if !reach {
        let gp = BlockPos::from_f64(mpos.0, mpos.1, mpos.2);
        if ctl.goto(gp, 2.2, true, 2).is_err() && !dmg {
            return Ok(ReflexOutcome::Clear);
        }
        if let Some(lv) = ctl
            .entities(6)
            .ok()
            .and_then(|v| v.into_iter().find(|e| e.id == *mid))
        {
            (tpos, reach) = (lv.pos, lv.distance <= 3.0);
        }
    }
    if !reach {
        return Ok(if dmg {
            ReflexOutcome::Handled("melee_defense")
        } else {
            ReflexOutcome::Clear
        });
    }
    let _ = ctl.look_at(tpos.0, tpos.1 + 1.0, tpos.2);
    let _ = ctl.attack(mid);
    if sh && (mt == "wither_skeleton" || (mt == "blaze" && (crowd >= 2 || hp < 11.0))) {
        bb.set_shield(ctl, true);
    }
    if !RANGED_HOSTILES.contains(&mt) {
        let back = if mt == "wither_skeleton" {
            "0.5"
        } else {
            "0.22"
        };
        let _ = ctl.run_raw(&["move", "back", back]);
    }
    let wait = if mt == "blaze" {
        "6"
    } else if w.as_deref().is_some_and(|s| s.ends_with("_axe")) {
        "18"
    } else {
        "13"
    };
    let _ = ctl.run_raw(&["wait", wait]);
    Ok(ReflexOutcome::Handled("melee_defense"))
}

fn threat_stats(bb: &Blackboard, dmg: bool) -> Threats {
    let (mut r, mut n, mut c, mut w) = (0, 0, 0, false);
    for e in &bb.snap.entities {
        let mt = e.mob_type.as_str();
        if RANGED_HOSTILES.contains(&mt) && e.distance <= 16.0 {
            r += 1;
        }
        if is_active_hostile(bb, mt, e.distance, dmg) && e.distance <= 10.0 {
            n += 1;
            if e.distance <= 8.0 {
                c += usize::from(mt != "creeper");
                w |= mt == "wither_skeleton";
            }
        }
    }
    let arm = bb.snap.armor.iter().filter(|(_, a)| a.is_some()).count();
    (r, n, c, w, arm)
}

fn can_melee_mob(
    bb: &Blackboard,
    mt: &str,
    md: f64,
    (r, n, c, _, armor): Threats,
    hunting: bool,
) -> bool {
    let (hp, sh, has_w) = (
        bb.snap.state.health,
        bb.has_shield_equipped(),
        bb.best_weapon().is_some(),
    );
    let rush = (!(bb.snap.state.is_nether() || bb.snap.state.is_end()) || md <= 5.5)
        && (r <= 1 || (!hunting && armor >= 2 && hp >= 14.0));
    let blz = hunting
        && ((md <= 2.2 && hp >= 1.5)
            || (c <= 1 && md <= 3.2 && hp >= if armor >= 3 { 7.5 } else { 11.0 })
            || (c <= 2 && md <= 3.0 && hp >= 4.5));
    if has_w
        && (blz
            || (sh && hp >= 10.0 && md <= 14.0 && rush)
            || (hp >= 12.0 && md <= 10.0 && n <= 2 && r <= 1)
            || (mt == "wither_skeleton" && hp >= 6.0 && md <= 6.5)
            || (matches!(mt, "zombie" | "husk" | "drowned")
                && hp >= 5.0
                && md <= 4.0
                && n <= 1
                && r == 0))
    {
        return true;
    }
    !RANGED_HOSTILES.contains(&mt)
        && !matches!(mt, "creeper" | "spider" | "cave_spider")
        && hp >= 12.0
        && md <= 5.0
        && n <= 1
}

pub(crate) fn handle_hostile_combat(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
    dmg: bool,
) -> CtlResult<Option<ReflexOutcome>> {
    let Some(mob) = pick_nearest_hostile(bb, dmg) else {
        return Ok(None);
    };
    let (st, shielded) = (bb.snap.state.clone(), bb.has_shield_equipped());
    let (mt, mdist, mpos) = (mob.mob_type.as_str(), mob.distance, mob.pos);
    if mt == "creeper" && mdist <= bb.params.creeper_dist {
        if shielded && mdist <= 3.0 {
            let _ = ctl.look_at(mpos.0, mpos.1 + 1.0, mpos.2);
            let _ = ctl.run_raw(&["mouse", "right", "down"]);
            let _ = ctl.run_raw(&["wait", "14"]);
            let _ = ctl.run_raw(&["mouse", "right", "up"]);
        }
        return Ok(Some(evade_dir(ctl, bb, mpos, "1.1", "creeper_reflex")));
    }
    if mt == "piglin_brute" {
        let can_pil = mdist >= 2.2;
        if let Some(blk) = bb.throwaway_block().filter(|b| can_pil && bb.count(b) >= 2) {
            if execute_pillar_step(ctl, bb, st.block_pos, &blk).unwrap_or(false) {
                let _ = execute_pillar_step(ctl, bb, st.block_pos.offset(0, 1, 0), &blk);
                return Ok(Some(ReflexOutcome::Handled("pillar_evade")));
            }
        }
        return Ok(Some(evade_dir(ctl, bb, mpos, "1.2", "brute_evade")));
    }
    if mt == "hoglin" && is_on_edge(bb, st.block_pos) {
        return Ok(Some(evade_dir(ctl, bb, mpos, "0.9", "hoglin_edge_evade")));
    }
    let hunting = bb.current_stage == "06_nether_fortress_and_blazes" && mt == "blaze";
    let t @ (ranged, _, crowd, wither, armor) = threat_stats(bb, dmg);
    let magma_sp = mt == "magma_cube"
        && crowd >= 2
        && !bb
            .world
            .find_named(&["spawner"], st.block_pos, 10.0)
            .is_empty();
    let min_hunt = if armor >= 3 { 11.0 } else { 14.0 };
    let hunt_ok = hunting && st.health >= min_hunt;
    let g = if armor >= 3 { 10.5 } else { 13.5 };
    let seal = magma_sp
        || (crowd >= 1 && st.health < g)
        || (crowd >= 2 && st.health < g + 3.0)
        || ((wither || ranged >= 2) && st.health < g + 2.0)
        || (ranged >= 1 && !shielded && st.health < g);
    let can_heal_or_ranged =
        st.food >= 18 || bb.best_food().is_some() || ranged >= 1 || wither || magma_sp;
    if can_heal_or_ranged
        && (seal || (crowd >= 1 && st.health < if armor >= 3 { 16.5 } else { 18.0 }))
        && mdist >= 2.2
        && bb.throwaway_block().is_some()
    {
        if let Some(out) = try_pillbox(ctl, bb, mpos, seal) {
            return Ok(Some(out));
        }
    }
    let low_eat = (st.health <= 12.0 && st.food < 19 && mdist >= if hunting { 9.5 } else { 5.5 })
        || (hunting
            && st.health >= min_hunt
            && st.health < 16.0
            && st.food < 18
            && (ranged <= 1 || mdist > 6.5));
    if low_eat && (shielded || ranged == 0 || mdist > 14.0) {
        if let Some(food) = bb.best_food() {
            bb.set_shield(ctl, false);
            close_gui(ctl, bb);
            return Ok(Some(ReflexOutcome::RequestEat(food)));
        }
    }
    if hunt_ok {
        return Ok(Some(ReflexOutcome::Clear));
    }
    if mdist <= 8.0 || dmg {
        let _ = bb.world.sync_box(ctl, st.block_pos, 5, 3);
    }
    let los = mob_los(bb, (st.pos.0, st.pos.1 + 1.5, st.pos.2), mpos);
    let min_bhp = if mt != "blaze" {
        12.0
    } else if mdist >= 6.5 || st.health < 11.0 {
        0.0
    } else {
        14.0
    };
    let pt_blank = hunting
        && bb.best_weapon().is_some()
        && ((mdist <= 1.8 && st.health >= 1.5) || (mdist <= 2.8 && crowd <= 2 && st.health >= 5.5));
    if (st.is_nether() || st.is_end())
        && shielded
        && st.health >= min_bhp
        && RANGED_HOSTILES.contains(&mt)
        && los
        && (st.health < 11.0 || mdist > 4.2)
        && mdist <= if mt == "blaze" { 7.5 } else { 16.0 }
        && !pt_blank
    {
        return Ok(try_nether_ranged_shield(
            ctl, bb, mt, mdist, mpos, ranged, hunting,
        ));
    }
    if los && mt != "creeper" && !magma_sp && can_melee_mob(bb, mt, mdist, t, hunting) {
        return Ok(Some(execute_melee_duel(ctl, bb, &mob, dmg, crowd)?));
    }
    Ok(Some(flee_hostile_or_barricade(ctl, bb, mt, mpos)))
}
