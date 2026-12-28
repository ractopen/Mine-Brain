//! Unified Reactive FSM — Early Overworld Stages (`00_Wood` through `05_NetherPortal`).

use crate::action::{
    ActiveAction, handle_nav_reflex, mine_targets_until, navigate_step_blocking, surface_to_sky,
};
use crate::blackboard::{Blackboard, Stage};
use crate::craft::{craft_recipe, start_smelt};
use crate::inventory::{organize_and_pin, select_or_swap};
use crate::loot::prescan_and_loot;
use crate::portal::{build_and_enter_nether_portal, gather_obsidian, safe_dig_down_to};
use mb_protocol::client::HorizonClient;
use mb_protocol::types::CtlResult;
use mb_world::blocks::{is_air_like, is_passable};
use mb_world::rules::{ALL_LOGS, RAW_MEATS, STONE_MATS, pickaxe_tier};

fn smelt_act(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
    item: &str,
) -> CtlResult<Option<ActiveAction>> {
    let (furnaces, ends_at) = start_smelt(ctl, bb, item)?;
    Ok(Some(ActiveAction::SmeltWait {
        furnaces,
        ends_at,
        organized: false,
    }))
}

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
                let dp = mb_protocol::types::BlockPos::from_array(dpos);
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
                && st
                    .block_pos
                    .dist(mb_protocol::types::BlockPos::from_array(c.pos))
                    <= 300.0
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

pub fn step_early_stage(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
    stage: Stage,
) -> CtlResult<Option<ActiveAction>> {
    if let Some(opp) = crate::utility::best_opportunity(bb, 65.0) {
        match opp.kind {
            crate::utility::OpportunityKind::IronGolem(_) => {
                let _ = hunt_iron_golem_pillar(ctl, bb);
            }
            crate::utility::OpportunityKind::DiamondVein(p)
            | crate::utility::OpportunityKind::GoldVein(p)
            | crate::utility::OpportunityKind::IronVein(p) => {
                if navigate_step_blocking(ctl, bb, p, 2, 10)? {
                    let _ = crate::action::break_block_cached(ctl, bb, p, 5);
                    let _ = ctl.collect(6);
                    let _ = bb.refresh(ctl);
                } else {
                    bb.bad_targets.insert(p);
                }
            }
            crate::utility::OpportunityKind::ValuableDrop(p) => {
                let _ = navigate_step_blocking(ctl, bb, p, 1, 8);
                let _ = bb.refresh(ctl);
            }
        }
    }
    let _ = crate::loot::pickup_nearby_valuables(ctl, bb, 16.0);
    match stage {
        Stage::WoodBootstrap => {
            let can_craft_stone_now = bb.count_any(STONE_MATS) >= 3
                && (bb.count("stick") >= 2 || bb.wood_plank_equivalents() >= 2)
                && (bb.count("crafting_table") >= 1 || bb.wood_plank_equivalents() >= 6);
            let min_planks = if bb.count("crafting_table") >= 1 {
                if bb.count("stick") >= 2 { 3 } else { 5 }
            } else {
                9
            };
            let need_wood = !can_craft_stone_now && bb.wood_plank_equivalents() < min_planks;
            if need_wood {
                if bb.snap.state.block_pos.y < 60 {
                    surface_to_sky(ctl, bb, 63, 90)?;
                }
                mine_targets_until(ctl, bb, ALL_LOGS, ALL_LOGS, 3, 90)?;
            }
            if bb.count_any(STONE_MATS) >= 3 {
                craft_recipe(ctl, bb, "stone_pickaxe")?;
            } else if bb.wood_plank_equivalents() >= 3 {
                craft_recipe(ctl, bb, "wooden_pickaxe")?;
            }
            organize_and_pin(ctl, bb)?;
        }
        Stage::StoneAndLoot => {
            const ST: [&str; 2] = ["stone", "deepslate"];
            let cur = bb.snap.state.block_pos;
            if bb.count_any(STONE_MATS) < 15
                && cur.y >= 62
                && !bb
                    .world
                    .find_named(&ST, cur, 8.0)
                    .into_iter()
                    .any(|p| bb.world.has_exposed_face(p))
            {
                let _ = navigate_step_blocking(ctl, bb, cur.offset(4, -4, 0), 1, 18);
            }
            if bb.count_any(&["stone_pickaxe", "iron_pickaxe", "diamond_pickaxe"]) == 0 {
                if bb.count_any(STONE_MATS) < 3 {
                    mine_targets_until(ctl, bb, &ST, STONE_MATS, 3, 90)?;
                }
                if bb.count_any(STONE_MATS) >= 3 {
                    craft_recipe(ctl, bb, "stone_pickaxe")?;
                    organize_and_pin(ctl, bb)?;
                }
            }
            if bb.count_any(STONE_MATS) < 15 {
                mine_targets_until(ctl, bb, &ST, STONE_MATS, 15, 120)?;
            }
            for item in ["stone_sword", "stone_axe", "stone_shovel", "furnace"] {
                if bb.count(item) == 0 {
                    craft_recipe(ctl, bb, item)?;
                }
            }
            if bb.snap.state.is_daytime()
                && bb.count_any(ALL_LOGS) < 8
                && surface_to_sky(ctl, bb, 63, 120)?
            {
                let _ = mine_targets_until(ctl, bb, ALL_LOGS, ALL_LOGS, 8, 90);
            }
            let _ = prescan_and_loot(ctl, bb, bb.params.loot_max_dist);
            organize_and_pin(ctl, bb)?;
        }
        Stage::FoodAndCoal => {
            if bb.free_slots() <= 4 {
                let _ = crate::inventory::prune_clutter(ctl, bb, 8);
            }
            const WOOL_BEDS: [(&str, &str); 5] = [
                ("white_wool", "white_bed"),
                ("light_gray_wool", "light_gray_bed"),
                ("gray_wool", "gray_bed"),
                ("black_wool", "black_bed"),
                ("brown_wool", "brown_bed"),
            ];
            let has_wool_set = |b: &Blackboard| WOOL_BEDS.iter().any(|(w, _)| b.count(w) >= 3);
            let food_goal = bb.params.cooked_food_min.max(10);
            let safe_surface = bb.snap.state.is_daytime()
                || (bb.has_shield_equipped() && bb.snap.state.health >= 12.0)
                || (bb.snap.state.food <= 8 && bb.any_food_count() == 0);
            if safe_surface
                && (bb.any_food_count() < food_goal || (!bb.has_any_bed() && !has_wool_set(bb)))
            {
                surface_to_sky(ctl, bb, 63, 180)?;
                if bb.free_slots() <= 4 {
                    let _ = crate::inventory::prune_clutter(ctl, bb, 8);
                }
                for attempt in 0..16 {
                    bb.refresh(ctl)?;
                    if handle_nav_reflex(ctl, bb)? {
                        continue;
                    }
                    if bb.any_food_count() >= food_goal && (bb.has_any_bed() || has_wool_set(bb)) {
                        break;
                    }
                    if let Some(weapon) = bb.best_weapon() {
                        let _ = select_or_swap(ctl, bb, &weapon);
                    }
                    if ["sheep", "cow", "pig", "chicken"].iter().any(|m| {
                        ctl.hunt(m, 32).is_ok() && {
                            let _ = ctl.collect(10);
                            true
                        }
                    }) {
                        continue;
                    }
                    let cur = bb.snap.state.block_pos;
                    if bb.cheat_locate && bb.nearest_entity(&["sheep"], 20.0).is_none() {
                        let mut summoned = 0u8;
                        for (sx, sz) in [(2, 0), (-2, 0), (0, 2), (0, -2), (3, 0), (-3, 0)] {
                            if summoned >= 3 {
                                break;
                            }
                            if let Some(sp) = [0, -1, 1]
                                .into_iter()
                                .map(|dy| cur.offset(sx, dy, sz))
                                .find(|&p| {
                                    let b = bb.world.name_at(p);
                                    let flr = bb.world.name_at(p.offset(0, -1, 0));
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
                        if summoned > 0 {
                            continue;
                        }
                    }
                    let (dx, dz) = [(18, 0), (0, 18), (-18, 0), (0, -18)][attempt % 4];
                    let _ = ctl.goto(cur.offset(dx, 0, dz), 3.0, true, 6);
                }
            }
            if bb.count_any(&["coal", "charcoal"]) < 12 {
                mine_targets_until(
                    ctl,
                    bb,
                    &["coal_ore", "deepslate_coal_ore"],
                    &["coal", "charcoal"],
                    12,
                    180,
                )?;
            }
            if !bb.has_any_bed() {
                for (wool, recipe) in WOOL_BEDS {
                    if bb.count(wool) >= 3 {
                        let _ = craft_recipe(ctl, bb, recipe);
                        break;
                    }
                }
            }
            if bb.free_slots() >= 2
                && bb.count("torch") < 16
                && bb.count_any(&["coal", "charcoal"]) >= 4
            {
                for _ in 0..4 {
                    let _ = craft_recipe(ctl, bb, "torch");
                }
            }
            for &meat in RAW_MEATS {
                if bb.count(meat) > 0 {
                    return smelt_act(ctl, bb, meat);
                }
            }
            organize_and_pin(ctl, bb)?;
        }
        Stage::FastIronKit => {
            if bb.count_any(&["stone_pickaxe", "iron_pickaxe", "diamond_pickaxe"]) == 0
                && bb.count_any(STONE_MATS) >= 3
            {
                let _ = craft_recipe(ctl, bb, "stone_pickaxe");
            }
            let need_iron = 3 * i32::from(bb.count_any(&["iron_pickaxe", "diamond_pickaxe"]) == 0)
                + 3 * i32::from(bb.count_any(&["bucket", "water_bucket"]) == 0)
                + i32::from(!bb.has_shield_equipped() && bb.count("shield") == 0)
                + i32::from(bb.count("flint_and_steel") == 0);
            if bb.free_slots() <= 4 {
                let _ = crate::inventory::prune_clutter(ctl, bb, 8);
            }
            if bb.count("raw_iron") + bb.count("iron_ingot") < need_iron {
                let _ = hunt_iron_golem_pillar(ctl, bb);
            }
            if bb.count("raw_iron") + bb.count("iron_ingot") < need_iron {
                const IO: [&str; 2] = ["iron_ore", "deepslate_iron_ore"];
                mine_targets_until(ctl, bb, &IO, &["raw_iron", "iron_ingot"], need_iron, 200)?;
            }
            if bb.count("flint_and_steel") == 0 && bb.count("flint") == 0 {
                mine_targets_until(ctl, bb, &["gravel"], &["flint"], 1, 90)?;
            }
            if bb.count("iron_ingot") < need_iron && bb.count("raw_iron") > 0 {
                return smelt_act(ctl, bb, "raw_iron");
            }
            if bb.wood_plank_equivalents() < 8 && surface_to_sky(ctl, bb, 63, 120)? {
                let _ = mine_targets_until(ctl, bb, ALL_LOGS, ALL_LOGS, 4, 90);
            }
            if bb.count("iron_pickaxe") == 0 && bb.count("diamond_pickaxe") == 0 {
                craft_recipe(ctl, bb, "iron_pickaxe")?;
            }
            if !bb.has_shield_equipped() && bb.count("shield") == 0 {
                craft_recipe(ctl, bb, "shield")?;
            }
            if bb.count("flint_and_steel") == 0 {
                craft_recipe(ctl, bb, "flint_and_steel")?;
            }
            if bb.count("bucket") + bb.count("water_bucket") == 0 {
                craft_recipe(ctl, bb, "bucket")?;
            }
            organize_and_pin(ctl, bb)?;
        }
        Stage::DiamondsAndObsidian => {
            if bb.count("diamond_pickaxe") == 0 && bb.count("diamond") >= 3 {
                let _ = craft_recipe(ctl, bb, "diamond_pickaxe");
            }
            if bb.count("diamond_pickaxe") == 0
                && bb.count("stone_pickaxe") == 0
                && bb.count_any(STONE_MATS) >= 3
            {
                let _ = craft_recipe(ctl, bb, "stone_pickaxe");
            }
            let water_skip = mb_protocol::types::BlockPos::new(0, -999, 0);
            if bb.count("water_bucket") == 0
                && bb.count("bucket") > 0
                && bb.snap.state.block_pos.y >= 20
                && bb.snap.state.is_daytime()
                && !bb.bad_targets.contains(&water_skip)
                && !crate::portal::ensure_water_bucket(ctl, bb).unwrap_or(false)
            {
                bb.bad_targets.insert(water_skip);
            }
            let dia_goal = bb.params.diamond_count;
            if bb.count("diamond_pickaxe") == 0 && bb.count("diamond") < dia_goal {
                if bb.count("stone_pickaxe") == 0 && bb.count_any(STONE_MATS) >= 3 {
                    let _ = craft_recipe(ctl, bb, "stone_pickaxe");
                }
                let _ = safe_dig_down_to(ctl, bb, -50, 210, true)?;
                if bb.count("iron_pickaxe") == 0 && bb.count("iron_ingot") >= 3 {
                    let _ = craft_recipe(ctl, bb, "iron_pickaxe");
                }
                mine_targets_until(
                    ctl,
                    bb,
                    &["diamond_ore", "deepslate_diamond_ore"],
                    &["diamond"],
                    dia_goal,
                    360,
                )?;
            }
            if bb.count("diamond_pickaxe") == 0 && bb.count("diamond") >= 3 {
                craft_recipe(ctl, bb, "diamond_pickaxe")?;
            }
            if bb.count("diamond_pickaxe") == 0 {
                return Ok(None);
            }
            if bb.count("diamond_sword") == 0 && bb.count("diamond") >= 2 {
                let _ = craft_recipe(ctl, bb, "diamond_sword");
            }
            if !bb.has_item_or_equipped("diamond_chestplate") && bb.count("diamond") >= 8 {
                let _ = craft_recipe(ctl, bb, "diamond_chestplate");
            }
            if !bb.has_item_or_equipped("golden_boots") {
                const GO: [&str; 2] = ["gold_ore", "deepslate_gold_ore"];
                if bb.count("raw_gold") + bb.count("gold_ingot") < 4 {
                    if bb.snap.state.block_pos.y > 20
                        && ctl
                            .find_block("gold_ore", 32)
                            .unwrap_or_default()
                            .is_empty()
                    {
                        let _ = safe_dig_down_to(ctl, bb, -16, 150, true)?;
                    }
                    mine_targets_until(ctl, bb, &GO, &["raw_gold", "gold_ingot"], 4, 240)?;
                }
                if bb.count("raw_gold") > 0 {
                    return smelt_act(ctl, bb, "raw_gold");
                }
                if bb.count("gold_ingot") >= 4 {
                    craft_recipe(ctl, bb, "golden_boots")?;
                }
            }
            organize_and_pin(ctl, bb)?;
            if bb.count("obsidian") < 10 {
                gather_obsidian(ctl, bb, 10, 360)?;
            }
            organize_and_pin(ctl, bb)?;
        }
        Stage::NetherPortal => {
            let _ = organize_and_pin(ctl, bb);
            let _ = crate::loot::deposit_surplus_to_stash(ctl, bb);
            if !crate::portal::try_repair_and_enter_ruined_portal(ctl, bb)? {
                build_and_enter_nether_portal(ctl, bb)?;
            }
        }
        _ => {}
    }
    Ok(None)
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
    let target = mb_protocol::types::BlockPos::from_f64(golem.pos.0, golem.pos.1, golem.pos.2);
    if !navigate_step_blocking(ctl, bb, target, 3, 14)? {
        return Ok(false);
    }
    let start_y = bb.snap.state.block_pos.y;
    for _ in 0..3 {
        let cur = bb.snap.state.block_pos;
        if cur.y >= start_y + 3 {
            break;
        }
        if !is_air_like(bb.world.name_at(cur.offset(0, 2, 0))) {
            break;
        }
        if !select_or_swap(ctl, bb, &block_item).unwrap_or(false) {
            break;
        }
        let _ = ctl.look(bb.snap.state.yaw, 90.0);
        let _ = ctl.run_raw(&["key", "space", "down"]);
        let _ = ctl.run_raw(&["wait", "4"]);
        let _ = ctl.place(cur, Some(&block_item), false);
        let _ = ctl.run_raw(&["key", "space", "up"]);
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
        if handle_nav_reflex(ctl, bb)? {
            break;
        }
        let Some(g) = bb.nearest_entity(&["iron_golem"], 6.0).cloned() else {
            break;
        };
        let _ = ctl.look_at(g.pos.0, g.pos.1 + 1.4, g.pos.2);
        let _ = ctl.attack(&g.id);
        std::thread::sleep(std::time::Duration::from_millis(650));
    }
    let _ = ctl.collect(7);
    let _ = bb.refresh(ctl);
    Ok(bb.count("iron_ingot") > before_iron)
}

#[cfg(test)]
mod tests {
    use super::*;
    use mb_protocol::MockClient;
    use serde_json::json;

    #[test]
    fn select_stage_prioritizes_fast_iron_when_golem_near_with_stone_pick() {
        let mock = MockClient::default();
        mock.set_response(
            "state",
            json!({"x": 0.0, "y": 64.0, "z": 0.0, "health": 20.0, "food": 20}),
        );
        mock.set_response(
            "inventory",
            json!({
                "slots": [
                    {"slot": 0, "item": "minecraft:stone_axe", "count": 1},
                    {"slot": 1, "item": "minecraft:stone_pickaxe", "count": 1},
                    {"slot": 5, "item": "minecraft:cobblestone", "count": 8}
                ]
            }),
        );
        mock.set_response(
            "entities",
            json!({
                "entities": [
                    {"id": "g1", "type": "minecraft:iron_golem", "x": 10.0, "y": 64.0, "z": 0.0, "distance": 10.0}
                ]
            }),
        );
        let mut bb = Blackboard::new(true, 8.0);
        bb.run_state = Default::default();
        bb.refresh(&mock).expect("refresh");
        assert_eq!(select_stage(&bb), Stage::FastIronKit);
    }
}
