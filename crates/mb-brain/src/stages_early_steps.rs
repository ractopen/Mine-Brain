//! Early Overworld stage step implementations (`00_Wood` through `04_DiamondsAndObsidian`)
//! and verified Iron Golem pillar-hunting.

use crate::action::{
    ActiveAction, NavCheck, mine_targets_until, navigate_step_blocking, surface_to_sky,
};
use crate::blackboard::Blackboard;
use crate::craft::{craft_recipe, start_smelt};
use crate::inventory::{organize_and_pin, prune_clutter, select_or_swap};
use crate::loot::prescan_and_loot;
use crate::nav_walk::check_loop_reflex;
use crate::portal::{gather_obsidian, safe_dig_down_to};
use crate::stages_early::{hunt_iron_golem_pillar, try_summon_sheep};
use mb_protocol::client::HorizonClient;
use mb_protocol::types::{BlockPos, CtlResult};
use mb_world::rules::{ALL_LOGS, RAW_MEATS, STONE_MATS};

const ST_ORES: [&str; 2] = ["stone", "deepslate"];
const C_ORES: [&str; 2] = ["coal_ore", "deepslate_coal_ore"];
const I_ORES: [&str; 2] = ["iron_ore", "deepslate_iron_ore"];
const D_ORES: [&str; 2] = ["diamond_ore", "deepslate_diamond_ore"];
const G_ORES: [&str; 2] = ["gold_ore", "deepslate_gold_ore"];
const WOOLS: &str = "white,light_gray,gray,black,brown";

fn take(b: &Blackboard) -> bool {
    b.snap.state.user_takeover_active
}
fn wool_c(b: &Blackboard) -> Option<&'static str> {
    WOOLS
        .split(',')
        .find(|w| b.count(&format!("{w}_wool")) >= 3)
}
fn smelt_act(
    c: &dyn HorizonClient,
    b: &mut Blackboard,
    it: &str,
) -> CtlResult<Option<ActiveAction>> {
    let (furnaces, ends_at) = start_smelt(c, b, it)?;
    Ok(Some(ActiveAction::SmeltWait {
        furnaces,
        ends_at,
        organized: false,
    }))
}
fn surf_y(c: &dyn HorizonClient, b: &mut Blackboard, t: u64) -> CtlResult<bool> {
    Ok(!surface_to_sky(c, b, 63, t)? && take(b) || take(b))
}
fn mine_y(
    c: &dyn HorizonClient,
    b: &mut Blackboard,
    s: (&[&str], &[&str], i32, u64),
) -> CtlResult<bool> {
    Ok(!mine_targets_until(c, b, s.0, s.1, s.2, s.3)? && take(b) || take(b))
}
fn dig_y(c: &dyn HorizonClient, b: &mut Blackboard, y: i32, t: u64) -> CtlResult<bool> {
    let _ = safe_dig_down_to(c, b, y, t, true)?;
    Ok(take(b))
}
fn prune4(c: &dyn HorizonClient, b: &mut Blackboard) {
    if b.free_slots() <= 4 {
        let _ = prune_clutter(c, b, 8);
    }
}
fn pin(c: &dyn HorizonClient, b: &mut Blackboard) -> CtlResult<()> {
    if !take(b) {
        organize_and_pin(c, b)?;
    }
    Ok(())
}

pub(crate) fn step_stone_and_loot(c: &dyn HorizonClient, b: &mut Blackboard) -> CtlResult<()> {
    if take(b) {
        return Ok(());
    }
    let cur = b.snap.state.block_pos;
    if b.count_any(STONE_MATS) < 15 && cur.y >= 62 {
        let exp = b
            .world
            .find_named(&ST_ORES, cur, 8.0)
            .into_iter()
            .any(|p| b.world.has_exposed_face(p));
        if !exp && !navigate_step_blocking(c, b, cur.offset(4, -4, 0), 1, 18)? && take(b) {
            return Ok(());
        }
    }
    if b.count_any(&["stone_pickaxe", "iron_pickaxe", "diamond_pickaxe"]) == 0 {
        if b.count_any(STONE_MATS) < 3 && mine_y(c, b, (&ST_ORES, STONE_MATS, 3, 90))? {
            return Ok(());
        }
        if !take(b) && b.count_any(STONE_MATS) >= 3 {
            craft_recipe(c, b, "stone_pickaxe")?;
            pin(c, b)?;
        }
    }
    if take(b) || (b.count_any(STONE_MATS) < 18 && mine_y(c, b, (&ST_ORES, STONE_MATS, 18, 120))?) {
        return Ok(());
    }
    for it in ["stone_sword", "stone_axe", "stone_shovel", "furnace"] {
        if !take(b) && b.count(it) == 0 {
            craft_recipe(c, b, it)?;
        }
    }
    if b.snap.state.is_daytime()
        && b.count_any(ALL_LOGS) < 8
        && (surf_y(c, b, 120)? || mine_y(c, b, (ALL_LOGS, ALL_LOGS, 8, 90))?)
    {
        return Ok(());
    }
    if !take(b) {
        let _ = prescan_and_loot(c, b, b.params.loot_max_dist);
    }
    pin(c, b)
}

pub(crate) fn step_food_and_coal(
    c: &dyn HorizonClient,
    b: &mut Blackboard,
) -> CtlResult<Option<ActiveAction>> {
    if take(b) {
        return Ok(None);
    }
    prune4(c, b);
    let fg = b.params.cooked_food_min.max(10);
    let safe = b.snap.state.is_daytime()
        || (b.has_shield_equipped() && b.snap.state.health >= 12.0)
        || (b.snap.state.food <= 8 && b.any_food_count() == 0);
    if safe && (b.any_food_count() < fg || (!b.has_any_bed() && wool_c(b).is_none())) {
        if surf_y(c, b, 180)? {
            return Ok(None);
        }
        prune4(c, b);
        for attempt in 0..16 {
            b.refresh(c)?;
            match check_loop_reflex(c, b)? {
                NavCheck::YieldUser => return Ok(None),
                NavCheck::Handled => continue,
                _ => {}
            }
            if b.any_food_count() >= fg && (b.has_any_bed() || wool_c(b).is_some()) {
                break;
            }
            if let Some(w) = b.best_weapon() {
                let _ = select_or_swap(c, b, &w);
            }
            if ["sheep", "cow", "pig", "chicken"]
                .iter()
                .any(|m| c.hunt(m, 32).is_ok() && c.collect(10).is_ok())
            {
                continue;
            }
            let cur = b.snap.state.block_pos;
            let smn = b.cheat_locate
                && b.nearest_entity(&["sheep"], 20.0).is_none()
                && try_summon_sheep(c, b, cur) > 0;
            if !smn {
                let (dx, dz) = [(18, 0), (0, 18), (-18, 0), (0, -18)][attempt % 4];
                let _ = c.goto(cur.offset(dx, 0, dz), 3.0, true, 6);
            }
        }
    }
    if take(b)
        || (b.count_any(&["coal", "charcoal"]) < 12
            && mine_y(c, b, (&C_ORES, &["coal", "charcoal"], 12, 180))?)
    {
        return Ok(None);
    }
    if !take(b)
        && !b.has_any_bed()
        && let Some(w) = wool_c(b)
    {
        let _ = craft_recipe(c, b, &format!("{w}_bed"));
    }
    let has_c = b.count_any(&["coal", "charcoal"]) >= 4;
    if !take(b) && b.free_slots() >= 2 && b.count("torch") < 16 && has_c {
        for _ in 0..4 {
            let _ = craft_recipe(c, b, "torch");
        }
    }
    for &meat in RAW_MEATS {
        if b.count(meat) > 0 && !take(b) {
            return smelt_act(c, b, meat);
        }
    }
    pin(c, b).map(|()| None)
}

pub(crate) fn step_fast_iron_kit(
    c: &dyn HorizonClient,
    b: &mut Blackboard,
) -> CtlResult<Option<ActiveAction>> {
    if take(b) {
        return Ok(None);
    }
    if b.count_any(&["stone_pickaxe", "iron_pickaxe", "diamond_pickaxe"]) == 0
        && b.count_any(STONE_MATS) >= 3
    {
        let _ = craft_recipe(c, b, "stone_pickaxe");
    }
    let np = b.count("iron_pickaxe") == 0 && b.count("diamond_pickaxe") == 0;
    let nb = b.count("bucket") + b.count("water_bucket") == 0;
    let ns = !b.has_shield_equipped() && b.count("shield") == 0;
    let nf = b.count("flint_and_steel") == 0;
    let nc =
        !b.has_item_or_equipped("iron_chestplate") && !b.has_item_or_equipped("diamond_chestplate");
    let nl =
        !b.has_item_or_equipped("iron_leggings") && !b.has_item_or_equipped("diamond_leggings");
    let nh = !b.has_item_or_equipped("iron_helmet") && !b.has_item_or_equipped("diamond_helmet");
    let need = 3 * i32::from(np)
        + 3 * i32::from(nb)
        + i32::from(ns)
        + i32::from(nf)
        + 8 * i32::from(nc)
        + 7 * i32::from(nl)
        + 5 * i32::from(nh);
    prune4(c, b);
    if b.count("raw_iron") + b.count("iron_ingot") < need {
        let _ = hunt_iron_golem_pillar(c, b);
    }
    if take(b) {
        return Ok(None);
    }
    if b.count("raw_iron") + b.count("iron_ingot") < need {
        let night_exposed = !b.snap.state.is_daytime()
            && !b.has_shield_equipped()
            && b.snap.state.block_pos.y >= 50;
        let dry_surface = b.snap.state.block_pos.y >= 40
            && c.find_block("iron_ore", 32).unwrap_or_default().is_empty();
        if (night_exposed || dry_surface) && dig_y(c, b, 16, 120)? {
            return Ok(None);
        }
        if mine_y(c, b, (&I_ORES, &["raw_iron", "iron_ingot"], need, 200))?
            || b.count_any(&["stone_pickaxe", "iron_pickaxe", "diamond_pickaxe"]) == 0
        {
            return Ok(None);
        }
    }
    if nf && b.count("flint") == 0 && mine_y(c, b, (&["gravel"], &["flint"], 1, 90))? {
        return Ok(None);
    }
    if b.count("iron_ingot") < need && b.count("raw_iron") > 0 && !take(b) {
        return smelt_act(c, b, "raw_iron");
    }
    if b.wood_plank_equivalents() < 8
        && (surf_y(c, b, 120)? || mine_y(c, b, (ALL_LOGS, ALL_LOGS, 4, 90))?)
    {
        return Ok(None);
    }
    let items = [
        (np, "iron_pickaxe"),
        (ns, "shield"),
        (nc, "iron_chestplate"),
        (nl, "iron_leggings"),
        (nh, "iron_helmet"),
        (nf, "flint_and_steel"),
        (nb, "bucket"),
    ];
    for (cond, it) in items {
        if cond && !take(b) {
            craft_recipe(c, b, it)?;
        }
    }
    pin(c, b).map(|()| None)
}

pub(crate) fn step_diamonds_and_obsidian(
    c: &dyn HorizonClient,
    b: &mut Blackboard,
) -> CtlResult<Option<ActiveAction>> {
    if take(b) {
        return Ok(None);
    }
    let wsk = BlockPos::new(0, -999, 0);
    let wb_need = b.count("water_bucket") == 0
        && b.count("bucket") > 0
        && b.snap.state.block_pos.y >= 20
        && b.snap.state.is_daytime()
        && !b.bad_targets.contains(&wsk);
    if wb_need && !crate::portal::ensure_water_bucket(c, b).unwrap_or(false) {
        b.bad_targets.insert(wsk);
    }
    if take(b) {
        return Ok(None);
    }
    let dg = b.params.diamond_count;
    if b.count("diamond_pickaxe") == 0 {
        if b.count("diamond") >= 3 {
            craft_recipe(c, b, "diamond_pickaxe")?;
        } else if b.count("diamond") < dg {
            if b.count("stone_pickaxe") == 0 && b.count_any(STONE_MATS) >= 3 {
                let _ = craft_recipe(c, b, "stone_pickaxe");
            }
            if dig_y(c, b, -50, 210)? {
                return Ok(None);
            }
            if b.count("iron_pickaxe") == 0 && b.count("iron_ingot") >= 3 {
                let _ = craft_recipe(c, b, "iron_pickaxe");
            }
            if mine_y(c, b, (&D_ORES, &["diamond"], dg, 360))? {
                return Ok(None);
            }
            if !take(b) && b.count("diamond") >= 3 {
                craft_recipe(c, b, "diamond_pickaxe")?;
            }
        }
        if take(b) || b.count("diamond_pickaxe") == 0 {
            return Ok(None);
        }
    }
    if b.count("diamond_sword") == 0 && b.count("diamond") >= 2 {
        let _ = craft_recipe(c, b, "diamond_sword");
    }
    if !b.has_item_or_equipped("diamond_chestplate") && b.count("diamond") >= 8 {
        let _ = craft_recipe(c, b, "diamond_chestplate");
    }
    if !b.has_item_or_equipped("golden_boots") {
        let ores = b.count("raw_gold") + b.count("gold_ingot") < 4;
        if ores
            && b.snap.state.block_pos.y > 20
            && c.find_block("gold_ore", 32).unwrap_or_default().is_empty()
            && dig_y(c, b, -16, 150)?
        {
            return Ok(None);
        }
        if ores && mine_y(c, b, (&G_ORES, &["raw_gold", "gold_ingot"], 4, 240))? {
            return Ok(None);
        }
        if take(b) {
            return Ok(None);
        }
        if b.count("raw_gold") > 0 {
            return smelt_act(c, b, "raw_gold");
        }
        if b.count("gold_ingot") >= 4 {
            craft_recipe(c, b, "golden_boots")?;
        }
    }
    if !take(b) && b.count("obsidian") < 10 && !gather_obsidian(c, b, 10, 360)? && take(b) {
        return Ok(None);
    }
    pin(c, b).map(|()| None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stages_early::step_wood_bootstrap;
    use mb_protocol::MockClient;
    use serde_json::json;

    #[test]
    fn early_steps_abort_without_mutating_rpc_on_takeover() {
        let is_mut = |c: &String| {
            c == "close"
                || "open-,click-,select ,place "
                    .split(',')
                    .any(|p| c.starts_with(p))
        };
        let st = json!({"player": {"pos": [0.5, 50.0, 0.5], "health": 20.0, "food": 20}, "input": {"last_origin": "user", "last_user_age_s": 0.4}});
        let inv = json!({"slots": [{"slot": 0, "item": "minecraft:stone_pickaxe", "count": 1}, {"slot": 1, "item": "minecraft:diamond_pickaxe", "count": 1}, {"slot": 2, "item": "minecraft:golden_boots", "count": 1}, {"slot": 3, "item": "minecraft:coal", "count": 12}, {"slot": 4, "item": "minecraft:cooked_beef", "count": 10}, {"slot": 5, "item": "minecraft:white_bed", "count": 1}]});
        for stage in 0..4u8 {
            let m = MockClient::default();
            m.set_response("state", st.clone());
            m.set_response("inventory", inv.clone());
            let mut bb = Blackboard::new(false, 8.0);
            bb.refresh(&m).expect("refresh");
            bb.snap.state.block_pos.y = if stage == 1 { 64 } else { 50 };
            let ok = match stage {
                0 => step_wood_bootstrap(&m, &mut bb).is_ok(),
                1 => step_stone_and_loot(&m, &mut bb).is_ok(),
                2 => step_food_and_coal(&m, &mut bb).is_ok(),
                _ => step_diamonds_and_obsidian(&m, &mut bb).is_ok(),
            };
            assert!(ok && !m.recorded_commands().iter().any(is_mut));
        }
    }
}
