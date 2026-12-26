//! 100% Horizon-Native Late-Mid Stages:
//! - `RecoverLoot`: sprint-avoidance return to saved death coordinates in `run_state.json`.
//! - `06_NetherFortress`: `/locate structure minecraft:fortress` -> lava-safe bridging -> Blaze spawner cover -> 7 Blaze Rods.
//! - `07_PearlsAndEyes`: Warped Forest 3x3 2-high cobblestone canopy Enderman farm (with Piglin gold bartering fallback) -> native portal return -> 14 Eyes of Ender + Bow & Arrows.

use crate::action::{ActiveAction, handle_nav_reflex, mine_targets_until, navigate_step_blocking};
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
                let _ = ctl.collect(12);
                for _ in 0..14 {
                    bb.refresh(ctl)?;
                    if handle_nav_reflex(ctl, bb)? {
                        break;
                    }
                    if bb.free_slots() <= 2 {
                        let _ = prune_clutter(ctl, bb, 10);
                    }
                    let Ok(ents) = ctl.entities(20) else { break };
                    let next_drop = ents
                        .into_iter()
                        .filter(|e| {
                            e.kind == "item"
                                && !is_junk_drop(&e.mob_type)
                                && BlockPos::from_f64(e.pos.0, e.pos.1, e.pos.2).dist(dpos) <= 16.0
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

pub fn step_nether_stage(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
    stage: Stage,
) -> CtlResult<Option<ActiveAction>> {
    // Preserve a low-durability diamond_pickaxe (<= 260 uses left) by crafting a cheap stone_pickaxe
    // for Netherrack tunneling whenever we have cobbled_deepslate/cobblestone + wood on hand.
    let dia_low = bb
        .snap
        .slots
        .iter()
        .any(|s| s.count > 0 && s.item == "diamond_pickaxe" && s.damage >= 1300);
    if dia_low
        && bb.count("stone_pickaxe") == 0
        && bb.count_any(mb_world::rules::STONE_MATS) >= 3
        && bb.wood_plank_equivalents() >= 2
    {
        let _ = craft_recipe(ctl, bb, "stone_pickaxe");
    }
    match stage {
        Stage::NetherFortress => {
            if ctl
                .find_block("nether_bricks", 48)
                .unwrap_or_default()
                .is_empty()
            {
                let reply = ctl.command("locate structure minecraft:fortress")?;
                let Some((fx, fz)) = parse_locate_coords(&reply.to_string()) else {
                    return Err(CtlError("Failed to locate minecraft:fortress".into()));
                };
                println!(
                    "[Nether] Located Fortress at ({fx}, {fz}); climbing to Y=114 ceiling highway..."
                );
                // Step clear of the Nether portal frame first, then pillar straight up to `Y=114`
                // solid Netherrack (above Soul Sand Valley caverns, Ghasts, and lava oceans!).
                let cur = bb.snap.state.block_pos;
                let hdist = ((fx - cur.x) as f64).hypot((fz - cur.z) as f64);
                if hdist > 45.0 && cur.y < 108 {
                    let _ = bb.world.sync_box(ctl, cur, 8, 6);
                    if let Some(clear_spot) = [(0, -3), (-3, 0), (0, 3), (3, 0), (-2, -2), (2, -2)]
                        .into_iter()
                        .map(|(dx, dz)| cur.offset(dx, 0, dz))
                        .find(|&p| {
                            let (dry, _) = bb.world.safe_step_info(p);
                            dry && (0..=4)
                                .all(|dy| bb.world.name_at(p.offset(0, dy, 0)) != "obsidian")
                        })
                    {
                        let _ = navigate_step_blocking(ctl, bb, clear_spot, 1, 15);
                    }
                    let _ = climb_to_y(ctl, bb, 114, 90, false)?;
                    bb.refresh(ctl)?;
                }
                let cur2 = bb.snap.state.block_pos;
                let hdist2 = ((fx - cur2.x) as f64).hypot((fz - cur2.z) as f64);
                if hdist2 > 24.0 {
                    let target = BlockPos::new(fx, cur2.y.clamp(110, 118), fz);
                    if !navigate_step_blocking(ctl, bb, target, 18, 240)? {
                        return Err(CtlError("Timed out routing to Nether Fortress".into()));
                    }
                    bb.refresh(ctl)?;
                }
                // Above Fortress horizontal range -> safely dig down to Fortress bridge level (`Y=64`).
                if bb.snap.state.block_pos.y > 70 {
                    let _ = safe_dig_down_to(ctl, bb, 64, 90, false)?;
                }
            }
            // Route to Blaze spawner natively via `find_block("spawner", 64)`.
            if let Some(&spawner) = ctl.find_block("spawner", 64).unwrap_or_default().first() {
                let _ = navigate_step_blocking(ctl, bb, spawner.offset(2, 0, 2), 4, 60);
            }
            // Farm 1 Blaze per tick so the 20 Hz engine runs lava/fireball/eat reflexes between every swing!
            if let Some(weapon) = bb.best_weapon() {
                let _ = select_or_swap(ctl, bb, &weapon);
            }
            if bb.count("blaze_rod") < 7 {
                if ctl.hunt("blaze", 28).is_ok() {
                    let _ = ctl.collect(10);
                } else {
                    let cur = bb.snap.state.block_pos;
                    let _ = ctl.goto(cur.offset(8, 0, 0), 2.5, false, 6);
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
                            let _ = navigate_step_blocking(
                                ctl,
                                bb,
                                BlockPos::new(wx, cur.y, wz),
                                16,
                                180,
                            );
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
            // Return to Overworld via persisted `nether_portal` coordinates (or emergency return portal).
            if bb.snap.state.is_nether() && bb.count("ender_pearl") >= 12 {
                let wid = bb.world_id().to_string();
                let can_build_return =
                    bb.count("obsidian") >= 10 && bb.count("flint_and_steel") >= 1;
                if let Some(parr) = bb.run_state.world(&wid).nether_portal {
                    let ppos = BlockPos::from_array(parr);
                    if bb.snap.state.block_pos.dist(ppos) > 250.0 && can_build_return {
                        let _ = build_and_enter_portal_to(ctl, bb, false);
                    } else {
                        let _ = navigate_step_blocking(ctl, bb, ppos, 2, 180);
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
