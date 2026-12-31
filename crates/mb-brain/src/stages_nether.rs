//! 100% Horizon-Native Late-Mid Stages:
//! - `RecoverLoot`: sprint-avoidance return to saved death coordinates in `run_state.json`.
//! - `06_NetherFortress`: `/locate structure minecraft:fortress` -> lava-safe routing -> Blaze rods.
//! - `07_PearlsAndEyes`: Warped Forest Enderman canopy / Piglin barter -> portal return -> Eyes.

use crate::action::{ActiveAction, NavCheck, mine_targets_until, navigate_step_blocking};
use crate::blackboard::{Blackboard, Stage};
use crate::blaze_combat::step_blaze_combat;
use crate::craft::{craft_recipe, start_smelt};
use crate::inventory::{organize_and_pin, prune_clutter, select_or_swap};
use crate::loot::parse_locate_coords;
use crate::nav_walk::check_loop_reflex;
use crate::portal::safe_dig_down_to;
use crate::portal_build::build_and_enter_portal_to;
use crate::stages_nether_fort::{
    build_enderman_canopy, descend_toward_fortress, is_junk_drop, maintain_nether_kit,
    nether_highway_travel, piglin_barter_once,
};
use mb_protocol::client::HorizonClient;
use mb_protocol::types::{BlockPos, CtlError, CtlResult};
use mb_world::rules::{STONE_MATS, pickaxe_tier};

fn took_over(ctl: &dyn HorizonClient, bb: &mut Blackboard) -> bool {
    if bb.snap.state.user_takeover_active || ctl.state().is_ok_and(|s| s.user_takeover_active) {
        bb.snap.state.user_takeover_active = true;
        return true;
    }
    false
}

fn yield_chk(ctl: &dyn HorizonClient, bb: &mut Blackboard, ok: bool) -> CtlResult<bool> {
    if !ok {
        bb.refresh(ctl)?;
    }
    Ok(bb.snap.state.user_takeover_active)
}

fn craft_loop(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
    recipe: &str,
    out_item: &str,
    req: bool,
    need: impl Fn(&Blackboard) -> bool,
) -> CtlResult<bool> {
    for _ in 0..16 {
        if took_over(ctl, bb) {
            return Ok(true);
        }
        if !need(bb) {
            return Ok(false);
        }
        let before = bb.count(out_item);
        match craft_recipe(ctl, bb, recipe) {
            Ok(()) => {
                if took_over(ctl, bb) {
                    return Ok(true);
                }
                if bb.count(out_item) <= before {
                    break;
                }
            }
            Err(e) if req => return Err(e),
            Err(_) => break,
        }
    }
    Ok(bb.snap.state.user_takeover_active)
}

fn clear_death(bb: &mut Blackboard, wid: &str) {
    bb.run_state.clear_last_death(wid);
    bb.save_run_state();
}

pub fn step_recover_loot(ctl: &dyn HorizonClient, bb: &mut Blackboard) -> CtlResult<()> {
    let wid = bb.world_id().to_string();
    let w = bb.run_state.world(&wid);
    if w.last_death.is_some() && !w.is_death_fresh(285) {
        println!("[Recover] Skipping expired death pile (>= 5m despawn limit)");
        clear_death(bb, &wid);
    }
    let Some((darr, dim)) = bb.run_state.world(&wid).last_death else {
        let _ = crate::loot::withdraw_from_stash(ctl, bb)?;
        return Ok(());
    };
    if !bb.snap.state.dimension.contains(&dim) && dim != bb.snap.state.dimension {
        clear_death(bb, &wid);
        let _ = crate::loot::withdraw_from_stash(ctl, bb)?;
        return Ok(());
    }
    let dpos = BlockPos::from_array(darr);
    let nav_s = ((bb.snap.state.block_pos.dist(dpos) * 0.75) as u64).clamp(60, 150);
    println!(
        "[Recover] Native sprint recovery to ({},{},{})",
        dpos.x, dpos.y, dpos.z
    );
    let _ = navigate_step_blocking(ctl, bb, dpos, 2, nav_s);
    bb.refresh(ctl)?;
    if bb.snap.state.user_takeover_active {
        return Ok(());
    }
    let arrived = bb.snap.state.block_pos.dist(dpos) <= 8.0;
    let mut cleared = false;
    if arrived {
        if bb.free_slots() <= 4 {
            let _ = prune_clutter(ctl, bb, 10);
        }
        let _ = ctl.collect(16);
        for _ in 0..16 {
            bb.refresh(ctl)?;
            if check_loop_reflex(ctl, bb)? != NavCheck::Clear {
                break;
            }
            if bb.free_slots() <= 2 {
                let _ = prune_clutter(ctl, bb, 10);
            }
            let Ok(ents) = ctl.entities(24) else { break };
            let Some((ip, _)) = ents
                .into_iter()
                .filter(|e| e.kind == "item" && !is_junk_drop(&e.mob_type))
                .map(|e| (BlockPos::from_f64(e.pos.0, e.pos.1, e.pos.2), e.distance))
                .filter(|(p, _)| p.dist(dpos) <= 22.0)
                .min_by(|a, b| a.1.total_cmp(&b.1))
            else {
                cleared = true;
                break;
            };
            let _ = navigate_step_blocking(ctl, bb, ip, 0, 10);
            let _ = ctl.collect(4);
        }
        bb.refresh(ctl)?;
        let _ = organize_and_pin(ctl, bb);
    }
    bb.recover_attempts = bb.recover_attempts.saturating_add(1);
    if (arrived && cleared) || bb.recover_attempts >= 3 {
        bb.recover_attempts = 0;
        clear_death(bb, &wid);
    }
    Ok(())
}

pub fn step_nether_stage(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
    stage: Stage,
) -> CtlResult<Option<ActiveAction>> {
    if bb.snap.state.user_takeover_active {
        return Ok(None);
    }
    maintain_nether_kit(ctl, bb);
    if bb.free_slots() <= 2
        && bb
            .nearest_entity(
                &[
                    "wither_skeleton",
                    "blaze",
                    "ghast",
                    "skeleton",
                    "piglin_brute",
                ],
                9.0,
            )
            .is_none()
    {
        let _ = prune_clutter(ctl, bb, 10);
    }
    match stage {
        Stage::NetherFortress => {
            let hp = bb.snap.state.health;
            let armor_pieces = bb.snap.armor.iter().filter(|(_, a)| a.is_some()).count();
            let hp_gate = if armor_pieces >= 3 { 9.5 } else { 15.5 };
            let threat = bb.nearest_entity(&["wither_skeleton", "blaze", "ghast", "skeleton"], 7.0);
            if hp < hp_gate
                && bb.snap.state.food < 20
                && threat.is_none()
                && let Some(food) = bb.best_food()
            {
                let started = std::time::Instant::now();
                return Ok(Some(ActiveAction::Eat {
                    food,
                    started,
                    hp0: hp,
                    holding: false,
                }));
            }
            let best_p = bb
                .snap
                .slots
                .iter()
                .map(|s| pickaxe_tier(&s.item))
                .max()
                .unwrap_or(0);
            if best_p == 0 && bb.count_any(STONE_MATS) >= 3 {
                let _ = craft_recipe(ctl, bb, "stone_pickaxe");
            }
            let bricks = ctl.find_block("nether_bricks", 72).unwrap_or_default();
            if bricks.is_empty() {
                let reply = ctl.command("locate structure minecraft:fortress")?;
                let Some((fx, fz)) = parse_locate_coords(&reply.to_string()) else {
                    return Err(CtlError("Failed to locate minecraft:fortress".into()));
                };
                println!("[Nether] Located Fortress at ({fx}, {fz}); routing...");
                if !nether_highway_travel(ctl, bb, fx, 64, fz, 18, 240)? {
                    bb.refresh(ctl)?;
                    if bb.snap.state.user_takeover_active {
                        return Ok(None);
                    }
                    return Err(CtlError("Timed out routing to Nether Fortress".into()));
                }
                if bb.snap.state.block_pos.y > 85 {
                    let _ = safe_dig_down_to(ctl, bb, 72, 90, false)?;
                }
            } else if let Some(&nb) = bricks.first() {
                let cur = bb.snap.state.block_pos;
                if cur.y > nb.y + 8 {
                    let over = BlockPos::new(nb.x, cur.y, nb.z);
                    if cur.hdist(over) > 4.0 && !navigate_step_blocking(ctl, bb, over, 3, 45)? {
                        bb.refresh(ctl)?;
                        if bb.snap.state.user_takeover_active {
                            return Ok(None);
                        }
                    }
                    let _ = safe_dig_down_to(ctl, bb, nb.y + 2, 150, false)?;
                    bb.refresh(ctl)?;
                    if !bb.snap.state.user_takeover_active && bb.snap.state.block_pos.y > nb.y + 8 {
                        let _ = descend_toward_fortress(ctl, bb, nb)?;
                    }
                }
            }
            if bb.snap.state.user_takeover_active {
                return Ok(None);
            }
            if bb.count("blaze_rod") < 7
                && let Some(act) = step_blaze_combat(ctl, bb)?
            {
                return Ok(Some(act));
            }
            organize_and_pin(ctl, bb)?;
        }
        Stage::PearlsAndEyes => {
            if bb.snap.state.is_nether() && bb.count("ender_pearl") < 14 {
                let mut used_warped = false;
                if let Ok(v) = ctl.command("locate biome minecraft:warped_forest")
                    && let Some((wx, wz)) = parse_locate_coords(&v.to_string())
                {
                    let cur = bb.snap.state.block_pos;
                    if ((wx - cur.x) as f64).hypot((wz - cur.z) as f64) <= 300.0 {
                        used_warped = true;
                        let ok = nether_highway_travel(ctl, bb, wx, 64, wz, 16, 180)?;
                        if yield_chk(ctl, bb, ok)? {
                            return Ok(None);
                        }
                        let safe_spot = build_enderman_canopy(ctl, bb);
                        if bb.snap.state.user_takeover_active {
                            return Ok(None);
                        }
                        if let Some(w) = bb.best_weapon() {
                            let _ = select_or_swap(ctl, bb, &w);
                        }
                        if let Some(em) = bb.nearest_entity(&["enderman"], 24.0) {
                            let (eid, epos) = (em.id.clone(), em.pos);
                            let _ = ctl.look_at(epos.0, epos.1 + 2.5, epos.2);
                            if bb.snap.state.user_takeover_active {
                                return Ok(None);
                            }
                            let _ = ctl.goto(safe_spot, 0.5, false, 4);
                            let _ = ctl.attack(&eid);
                            let _ = ctl.collect(6);
                        }
                    }
                }
                if !used_warped && bb.count("ender_pearl") < 14 {
                    let gold_equiv = bb.count("gold_ingot") + bb.count("gold_nugget") / 9;
                    if gold_equiv < 16 {
                        let need_n = ((16 - bb.count("gold_ingot")).max(1) * 9).min(144);
                        let ok = mine_targets_until(
                            ctl,
                            bb,
                            &["nether_gold_ore"],
                            &["gold_nugget"],
                            need_n,
                            120,
                        )?;
                        if yield_chk(ctl, bb, ok)? {
                            return Ok(None);
                        }
                    }
                    if bb.count("raw_gold") > 0 {
                        let (furnaces, ends_at) = start_smelt(ctl, bb, "raw_gold")?;
                        return Ok(Some(ActiveAction::SmeltWait {
                            furnaces,
                            ends_at,
                            organized: false,
                        }));
                    }
                    if craft_loop(
                        ctl,
                        bb,
                        "gold_ingot_from_nuggets",
                        "gold_ingot",
                        false,
                        |b| b.count("gold_nugget") >= 9 && b.count("gold_ingot") < 16,
                    )? {
                        return Ok(None);
                    }
                    if let Some(pig) = bb.nearest_entity(&["piglin"], 16.0) {
                        let ok = piglin_barter_once(ctl, bb, pig.pos, 5500)?;
                        if yield_chk(ctl, bb, ok)? {
                            return Ok(None);
                        }
                    }
                }
            }
            if bb.snap.state.is_nether() && bb.count("ender_pearl") >= 12 {
                let wid = bb.world_id().to_string();
                let can_ret = bb.count("obsidian") >= 10 && bb.count("flint_and_steel") >= 1;
                let enter = |ctl: &dyn HorizonClient,
                             bb: &mut Blackboard,
                             p: BlockPos|
                 -> CtlResult<bool> {
                    let ok = navigate_step_blocking(ctl, bb, p, 1, 45)?;
                    if yield_chk(ctl, bb, ok)? {
                        return Ok(true);
                    }
                    let _ = ctl.goto(p, 0.35, false, 8);
                    Ok(false)
                };
                let near_p = ctl.find_block("nether_portal", 48).unwrap_or_default();
                if let Some(parr) = bb.run_state.world(&wid).nether_portal {
                    let ppos = BlockPos::from_array(parr);
                    if bb.snap.state.block_pos.dist(ppos) > 250.0 && can_ret {
                        let _ = build_and_enter_portal_to(ctl, bb, false);
                    } else {
                        let ok = nether_highway_travel(ctl, bb, ppos.x, ppos.y, ppos.z, 6, 240)?;
                        if yield_chk(ctl, bb, ok)? || enter(ctl, bb, ppos)? {
                            return Ok(None);
                        }
                        bb.refresh(ctl)?;
                    }
                } else if let Some(&p) = near_p.first()
                    && enter(ctl, bb, p)?
                {
                    return Ok(None);
                } else if near_p.is_empty() && can_ret {
                    let _ = build_and_enter_portal_to(ctl, bb, false);
                }
            }
            if bb.snap.state.is_overworld() {
                if craft_loop(ctl, bb, "blaze_powder", "blaze_powder", true, |b| {
                    b.count("blaze_powder") < 14 && b.count("blaze_rod") > 0
                })? || craft_loop(ctl, bb, "ender_eye", "ender_eye", true, |b| {
                    b.count("ender_eye") < 14
                        && b.count("ender_pearl") > 0
                        && b.count("blaze_powder") > 0
                })? {
                    return Ok(None);
                }
                if bb.count("bow") == 0 && bb.count("string") >= 3 {
                    let _ = craft_recipe(ctl, bb, "bow");
                }
                if craft_loop(ctl, bb, "arrow", "arrow", false, |b| {
                    b.count("arrow") < 32 && b.count("flint") > 0 && b.count("feather") > 0
                })? || bb.snap.state.user_takeover_active
                {
                    return Ok(None);
                }
                organize_and_pin(ctl, bb)?;
            }
        }
        _ => {}
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mb_protocol::MockClient;
    use mb_protocol::types::InventorySlot;
    use mb_world::rules::best_tool_for_block;
    use serde_json::json;

    #[test]
    fn piglin_barter_waits_before_collecting_and_uses_stone_pickaxe_for_netherrack() {
        let mk = |slot, item: &str, damage| InventorySlot {
            slot,
            item: item.into(),
            count: 1,
            damage,
        };
        let slots = vec![mk(1, "diamond_pickaxe", 10), mk(6, "stone_pickaxe", 0)];
        assert_eq!(
            best_tool_for_block("netherrack", &slots).as_deref(),
            Some("stone_pickaxe")
        );
        let m = MockClient::default();
        let st = json!({"dimension": "minecraft:the_nether", "player": {"pos": [0.5, 64.0, 0.5], "health": 20.0, "food": 20}});
        let inv = json!({"slots": [{"slot": 4, "item": "minecraft:gold_ingot", "count": 4}]});
        let ent = json!({"entities": [{"id": "p1", "kind": "item", "item": {"item": "minecraft:ender_pearl"}, "x": 3.5, "y": 64.0, "z": 0.5, "distance": 3.0}]});
        m.set_response("state", st);
        m.set_response("inventory", inv);
        m.set_response("entities", ent);
        let mut bb = Blackboard::new(true, 8.0);
        bb.refresh(&m).expect("refresh");
        assert!(piglin_barter_once(&m, &mut bb, (3.5, 64.0, 0.5), 30).expect("barter"));
        let cmds = m.recorded_commands();
        let idx = |p: &str| cmds.iter().position(|c| c.starts_with(p)).expect(p);
        let (di, mi) = (idx("drop"), idx("move forward"));
        let ci = cmds
            .iter()
            .rposition(|c| c == "entities 8")
            .expect("collect");
        assert!(
            di < mi
                && mi < ci
                && cmds[ci..]
                    .iter()
                    .any(|c| c.starts_with("goto 3.50 64 0.50"))
        );
    }

    #[test]
    fn nether_stage_yields_cleanly_on_user_takeover() {
        let m = MockClient::default();
        let st = json!({"dimension": "minecraft:the_nether", "player": {"pos": [0.5, 64.0, 0.5], "health": 20.0, "food": 20}, "input": {"last_origin": "user", "last_user_age_s": 0.4}});
        m.set_response("state", st);
        m.set_response(
            "command locate structure minecraft:fortress",
            json!({"reply": "Located at [500, ~, 500]"}),
        );
        let mut bb = Blackboard::new(true, 8.0);
        bb.refresh(&m).expect("refresh");
        assert!(
            step_nether_stage(&m, &mut bb, Stage::NetherFortress)
                .expect("yield")
                .is_none()
        );
    }
}
