//! Unified Reactive FSM — Early Overworld Stages (`00_Wood` through `05_NetherPortal`).

use crate::action::{
    ActiveAction, NavCheck, break_block_cached, mine_targets_until, navigate_step_blocking,
    safe_collect_drop, surface_to_sky,
};
use crate::blackboard::{Blackboard, Stage};
use crate::craft::craft_recipe;
use crate::inventory::{organize_and_pin, select_or_swap};
use crate::nav_vertical::execute_pillar_step;
use crate::nav_walk::check_loop_reflex;
use crate::stages_early_steps::{
    step_diamonds_and_obsidian, step_fast_iron_kit, step_food_and_coal, step_stone_and_loot,
};
use crate::utility::{OpportunityKind, enter_opportunity, exit_opportunity, poll_opportunity};
use mb_protocol::client::HorizonClient;
use mb_protocol::types::{BlockPos, CtlResult};
use mb_world::blocks::{is_air_like, is_passable};
use mb_world::rules::{ALL_LOGS, STONE_MATS, pickaxe_tier};
use std::time::Duration;

/// Determine the current active stage strictly from live `Blackboard` state (zero stale flags!).
pub fn select_stage(bb: &Blackboard) -> Stage {
    let st = &bb.snap.state;
    if st.is_end() {
        return Stage::EnderDragon;
    }
    if st.is_nether() {
        if bb.count("blaze_rod") < 7 && bb.count("blaze_powder") < 14 && bb.count("ender_eye") < 14
        {
            return Stage::NetherFortress;
        }
        return Stage::PearlsAndEyes;
    }
    let best_pick = bb
        .snap
        .slots
        .iter()
        .map(|s| pickaxe_tier(&s.item))
        .max()
        .unwrap_or(0);
    if best_pick < 3 {
        let w = bb.run_state.world(bb.world_id());
        if w.is_death_fresh(285) {
            if let Some((dpos, dim)) = w.last_death {
                let dp = BlockPos::from_array(dpos);
                if dim.contains("overworld")
                    && (dp.y >= 40 || (st.block_pos.y - dp.y).abs() <= 25)
                    && st.block_pos.dist(dp) <= 500.0
                {
                    return Stage::RecoverLoot;
                }
            }
        }
        let has_stash = w.chests.iter().any(|c| {
            c.label == "stash"
                && !c.items.is_empty()
                && c.dimension == st.dimension
                && st.block_pos.dist(BlockPos::from_array(c.pos)) <= 300.0
        });
        if has_stash {
            return Stage::RecoverLoot;
        }
    }
    if best_pick == 0 {
        return Stage::WoodBootstrap;
    }
    if bb.count("ender_eye") >= 12 {
        return Stage::Stronghold;
    }
    if (bb.count("blaze_rod") >= 7 || bb.count("blaze_powder") >= 14)
        && bb.count("ender_pearl") >= 12
    {
        return Stage::PearlsAndEyes;
    }
    let has_iron_plus = best_pick >= 3;
    let has_dia_plus = best_pick >= 4;
    let has_util = bb.count("bucket") + bb.count("water_bucket") > 0
        && bb.count("flint_and_steel") > 0
        && (bb.has_shield_equipped() || bb.count("shield") > 0);
    if !has_iron_plus && bb.count("iron_ingot") < 3 && !has_util {
        let golem_near = best_pick >= 2
            && bb.nearest_entity(&["iron_golem"], 28.0).is_some()
            && bb.throwaway_block().is_some_and(|b| bb.count(&b) >= 3);
        if golem_near {
            return Stage::FastIronKit;
        }
        let has_stone_kit = best_pick >= 2
            && bb.count_any(&["stone_axe", "iron_axe", "diamond_axe"]) > 0
            && bb.count_any(&["stone_shovel", "iron_shovel", "diamond_shovel"]) > 0
            && (bb.count("furnace") > 0 || bb.furnace_active_at.is_some());
        if !has_stone_kit {
            return Stage::StoneAndLoot;
        }
        let need_coal = bb.count_any(&["coal", "charcoal"]) < 10;
        let need_food = bb.cooked_food_count() < bb.params.cooked_food_min;
        if need_coal || (need_food && (st.is_daytime() || bb.has_shield_equipped() || st.food <= 8))
        {
            return Stage::FoodAndCoal;
        }
    }
    if !has_iron_plus || !has_util {
        return Stage::FastIronKit;
    }
    if bb.cooked_food_count() < 6 && (st.block_pos.y >= 45 || bb.count("obsidian") >= 10) {
        return Stage::FoodAndCoal;
    }
    if !has_dia_plus
        || !bb.has_item_or_equipped("golden_boots")
        || (bb.count("obsidian") < 10 && crate::portal::find_existing_unlit_frame(bb).is_none())
    {
        return Stage::DiamondsAndObsidian;
    }
    Stage::NetherPortal
}

pub(crate) fn maybe_run_opportunity(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
    goal: BlockPos,
    iter: u32,
) -> CtlResult<bool> {
    const SKIP: [&str; 3] = [
        "06_nether_fortress_and_blazes",
        "08_stronghold_and_end_portal",
        "09_end_crystals_and_dragon",
    ];
    if bb.in_opportunity || iter % 10 != 0 || SKIP.contains(&bb.current_stage) {
        return Ok(false);
    }
    let Some(opp) = poll_opportunity(bb, 65.0).filter(|o| o.kind.pos().dist(goal) > 2.5) else {
        return Ok(false);
    };
    run_opportunity(ctl, bb, opp)?;
    Ok(true)
}

pub(crate) fn run_opportunity(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
    opp: crate::utility::ScoredOpportunity,
) -> CtlResult<()> {
    enter_opportunity(bb, opp.kind.pos());
    let res = match opp.kind {
        OpportunityKind::IronGolem(_) => hunt_iron_golem_pillar(ctl, bb).map(|_| ()),
        OpportunityKind::DiamondVein(p)
        | OpportunityKind::GoldVein(p)
        | OpportunityKind::IronVein(p) => {
            if bb.free_slots() <= 2 {
                let _ = crate::inventory::prune_clutter(ctl, bb, 8);
            }
            if navigate_step_blocking(ctl, bb, p, 2, 10)? {
                if break_block_cached(ctl, bb, p, 5) {
                    safe_collect_drop(ctl, bb, p, 6);
                } else {
                    bb.bad_targets.insert(p);
                }
                let _ = bb.refresh(ctl);
            } else {
                bb.bad_targets.insert(p);
            }
            Ok(())
        }
        OpportunityKind::ValuableDrop(p) => {
            if bb.free_slots() <= 1 {
                let _ = crate::inventory::prune_clutter(ctl, bb, 6);
            }
            let _ = navigate_step_blocking(ctl, bb, p, 1, 8);
            let _ = ctl.collect(4);
            let _ = bb.refresh(ctl);
            Ok(())
        }
    };
    exit_opportunity(bb);
    res
}

pub fn step_early_stage(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
    stage: Stage,
) -> CtlResult<Option<ActiveAction>> {
    if let Some(opp) = poll_opportunity(bb, 65.0) {
        run_opportunity(ctl, bb, opp)?;
        if bb.snap.state.user_takeover_active {
            return Ok(None);
        }
    }
    let _ = crate::loot::pickup_nearby_valuables(ctl, bb, 16.0);
    match stage {
        Stage::WoodBootstrap => {
            step_wood_bootstrap(ctl, bb)?;
            Ok(None)
        }
        Stage::StoneAndLoot => {
            step_stone_and_loot(ctl, bb)?;
            Ok(None)
        }
        Stage::FoodAndCoal => step_food_and_coal(ctl, bb),
        Stage::FastIronKit => step_fast_iron_kit(ctl, bb),
        Stage::DiamondsAndObsidian => step_diamonds_and_obsidian(ctl, bb),
        Stage::NetherPortal => {
            let _ = crate::inventory::organize_and_pin(ctl, bb);
            let _ = crate::loot::deposit_surplus_to_stash(ctl, bb);
            if !crate::portal::try_repair_and_enter_ruined_portal(ctl, bb)? {
                crate::portal::build_and_enter_nether_portal(ctl, bb)?;
            }
            Ok(None)
        }
        _ => Ok(None),
    }
}

pub(crate) fn step_wood_bootstrap(c: &dyn HorizonClient, b: &mut Blackboard) -> CtlResult<()> {
    let take = |x: &Blackboard| x.snap.state.user_takeover_active;
    if take(b) {
        return Ok(());
    }
    let (st, pl) = (b.count_any(STONE_MATS), b.wood_plank_equivalents());
    let has_tbl = b.count("crafting_table") >= 1;
    let can_st = st >= 3 && (b.count("stick") >= 2 || pl >= 2) && (has_tbl || pl >= 6);
    let min_p = if !has_tbl {
        9
    } else if b.count("stick") >= 2 {
        3
    } else {
        5
    };
    if !can_st && pl < min_p {
        let surf_y = b.snap.state.block_pos.y < 60 && !surface_to_sky(c, b, 63, 90)? && take(b);
        let mine_y = !surf_y && !mine_targets_until(c, b, ALL_LOGS, ALL_LOGS, 3, 90)? && take(b);
        if surf_y || mine_y || take(b) {
            return Ok(());
        }
        b.refresh(c)?;
    }
    let (st2, pl2) = (b.count_any(STONE_MATS), b.wood_plank_equivalents());
    let has_tbl2 = b.count("crafting_table") >= 1;
    let can_st2 = st2 >= 3 && (b.count("stick") >= 2 || pl2 >= 2) && (has_tbl2 || pl2 >= 6);
    let min_p2 = if !has_tbl2 {
        9
    } else if b.count("stick") >= 2 {
        3
    } else {
        5
    };
    if !take(b) && can_st2 {
        craft_recipe(c, b, "stone_pickaxe")?;
    } else if !take(b) && pl2 >= min_p2 {
        craft_recipe(c, b, "wooden_pickaxe")?;
    }
    if !take(b) {
        organize_and_pin(c, b)?;
    }
    Ok(())
}

/// If a village Iron Golem is within 28m and we have >= 3 solid blocks, pillar 3 blocks up
/// and safely melee it from above for 3-5 instant iron ingots.
pub fn hunt_iron_golem_pillar(ctl: &dyn HorizonClient, bb: &mut Blackboard) -> CtlResult<bool> {
    let Some(golem) = bb.nearest_entity(&["iron_golem"], 28.0).cloned() else {
        return Ok(false);
    };
    let Some(block_item) = bb.throwaway_block() else {
        return Ok(false);
    };
    if bb.count(&block_item) < 3 {
        return Ok(false);
    }
    let target = BlockPos::from_f64(golem.pos.0, golem.pos.1, golem.pos.2);
    if !navigate_step_blocking(ctl, bb, target, 3, 14)? {
        return Ok(false);
    }
    let start_y = bb.snap.state.block_pos.y;
    for _ in 0..3 {
        let cur = bb.snap.state.block_pos;
        if cur.y >= start_y + 3 || !execute_pillar_step(ctl, bb, cur, &block_item)? {
            break;
        }
        let _ = bb.refresh(ctl);
    }
    if bb.snap.state.block_pos.y < start_y + 3 {
        return Ok(false);
    }
    if let Some(weapon) = bb.best_weapon() {
        let _ = select_or_swap(ctl, bb, &weapon);
    }
    let before_iron = bb.count("iron_ingot");
    for _ in 0..14 {
        let _ = bb.refresh(ctl);
        if check_loop_reflex(ctl, bb)? != NavCheck::Clear {
            break;
        }
        let Some(g) = bb.nearest_entity(&["iron_golem"], 6.0).cloned() else {
            break;
        };
        let _ = ctl.look_at(g.pos.0, g.pos.1 + 1.4, g.pos.2);
        let _ = ctl.attack(&g.id);
        std::thread::sleep(Duration::from_millis(650));
    }
    let _ = ctl.collect(7);
    let _ = bb.refresh(ctl);
    Ok(bb.count("iron_ingot") > before_iron)
}

pub(crate) fn try_summon_sheep(ctl: &dyn HorizonClient, bb: &Blackboard, cur: BlockPos) -> u8 {
    let mut summoned = 0u8;
    for (sx, sz) in [(2, 0), (-2, 0), (0, 2), (0, -2), (3, 0), (-3, 0)] {
        if summoned >= 3 {
            break;
        }
        if let Some(sp) = [0, -1, 1]
            .into_iter()
            .map(|dy| cur.offset(sx, dy, sz))
            .find(|&p| {
                let (b, flr) = (bb.world.name_at(p), bb.world.name_at(p.offset(0, -1, 0)));
                (is_air_like(b) || is_passable(b))
                    && is_air_like(bb.world.name_at(p.offset(0, 1, 0)))
                    && !is_air_like(flr)
                    && !is_passable(flr)
                    && !flr.contains("water")
                    && !flr.contains("lava")
                    && !flr.ends_with("_leaves")
            })
        {
            let _ = ctl.command(&format!(
                "summon minecraft:sheep {} {} {} {{Color:0b}}",
                sp.x, sp.y, sp.z
            ));
            summoned += 1;
        }
    }
    summoned
}

#[cfg(test)]
mod tests {
    use super::*;
    use mb_protocol::MockClient;
    use serde_json::json;

    #[test]
    fn select_stage_prioritizes_fast_iron_when_golem_near_with_stone_pick() {
        let m = MockClient::default();
        let st = json!({"x": 0.0, "y": 64.0, "z": 0.0, "health": 20.0, "food": 20});
        let inv = json!({"slots": [{"slot": 0, "item": "minecraft:stone_axe", "count": 1}, {"slot": 1, "item": "minecraft:stone_pickaxe", "count": 1}, {"slot": 5, "item": "minecraft:cobblestone", "count": 8}]});
        let ents = json!({"entities": [{"id": "g1", "type": "minecraft:iron_golem", "x": 10.0, "y": 64.0, "z": 0.0, "distance": 10.0}]});
        m.set_response("state", st);
        m.set_response("inventory", inv);
        m.set_response("entities", ents);
        let mut bb = Blackboard::new(true, 8.0);
        bb.run_state = Default::default();
        bb.refresh(&m).expect("refresh");
        assert_eq!(select_stage(&bb), Stage::FastIronKit);
    }
}
