//! Integration-style unit tests.
#![allow(unused_imports)]

use super::common::*;
use crate::baritone::{BaritonePrefix, parse_locate_coords};
use crate::combat::{CombatAction, decide_combat_action};
use crate::dragon_run::{DragonPhase, detect_phase};
use crate::memory::WorldMemory;
use crate::tools::{
    estimate_task_seconds, format_eta, pick_best_tool_in_hotbar, should_craft_tool, should_sprint,
    should_sprint_jump, should_upgrade_to_iron, tool_type_for_block, tool_will_break_soon,
};
use crate::types::{
    BlockPos, InventorySlot, PlayerState, Preset, effective_durability, remaining_durability,
};

#[test]
fn hardline_game_rules_json_blocks_illegal_harvest_and_arbitrates_reflex() {
    use crate::brain::{GameRules, ReflexDecision, arbitrate_combat_reflex};
    let rules = GameRules::load_default().expect("rules/minecraft_26_3.json must load");

    // Hardline harvest law: cannot mine diamond_ore with wooden/stone pickaxe or bare hands!
    assert!(rules.check_can_harvest("diamond_ore", &[]).is_err());
    assert!(
        rules
            .check_can_harvest("diamond_ore", &[make_slot(1, "wooden_pickaxe", 1)])
            .is_err()
    );
    assert!(
        rules
            .check_can_harvest("diamond_ore", &[make_slot(1, "stone_pickaxe", 1)])
            .is_err()
    );
    assert!(
        rules
            .check_can_harvest("diamond_ore", &[make_slot(1, "iron_pickaxe", 1)])
            .is_ok()
    );
    // Cannot mine obsidian with iron_pickaxe; requires diamond_pickaxe!
    assert!(
        rules
            .check_can_harvest("obsidian", &[make_slot(1, "iron_pickaxe", 1)])
            .is_err()
    );
    assert!(
        rules
            .check_can_harvest("obsidian", &[make_slot(1, "diamond_pickaxe", 1)])
            .is_ok()
    );
    // Cannot mine iron_ore with wooden_pickaxe; requires stone+!
    assert!(
        rules
            .check_can_harvest("iron_ore", &[make_slot(1, "wooden_pickaxe", 1)])
            .is_err()
    );
    assert!(
        rules
            .check_can_harvest("iron_ore", &[make_slot(1, "stone_pickaxe", 1)])
            .is_ok()
    );
    // Soft logs always legal bare-handed!
    assert!(rules.check_can_harvest("oak_log", &[]).is_ok());

    // Layer-1 Reflex Arbiter:
    let hist = std::collections::HashMap::new();
    // Spider + skeleton + creeper unshielded -> LeaveImmediately!
    assert!(matches!(
        arbitrate_combat_reflex(
            &rules,
            &[("spider", 4.9), ("skeleton", 7.7), ("creeper", 11.9)],
            20.0,
            Some("stone_sword"),
            0,
            false,
            true,
            &hist
        ),
        ReflexDecision::LeaveImmediately { .. }
    ));
    // Full iron armor + shield + iron_sword vs lone skeleton -> EngageWin!
    assert!(matches!(
        arbitrate_combat_reflex(
            &rules,
            &[("skeleton", 5.0)],
            20.0,
            Some("iron_sword"),
            4,
            true,
            true,
            &hist
        ),
        ReflexDecision::EngageWin { .. }
    ));
    // Creeper at 4m unshielded -> ImmediateEvade!
    assert!(matches!(
        arbitrate_combat_reflex(
            &rules,
            &[("creeper", 4.0)],
            20.0,
            Some("iron_sword"),
            4,
            false,
            true,
            &hist
        ),
        ReflexDecision::ImmediateEvade { .. }
    ));
}
#[test]
fn goap_planner_solves_iron_armor_and_dragon_from_scratch_and_skips_owned() {
    use crate::goap::{GoapLibrary, GoapPlanner};
    let lib = GoapLibrary::load_default().expect("rules/goap_actions.json must load");

    // From empty hands -> iron_armor: must automatically plan wood -> planks -> sticks -> table -> wooden_pick -> cobble -> stone_pick -> furnace -> coal -> iron -> smelt -> iron_armor!
    let empty = std::collections::BTreeMap::new();
    let plan_iron = lib
        .plan(&empty, "iron_armor", 1)
        .expect("GOAP must solve iron_armor");
    let ids: Vec<&str> = plan_iron
        .steps
        .iter()
        .map(|s| s.action_id.as_str())
        .collect();
    assert!(ids.contains(&"chop_wood"));
    assert!(ids.contains(&"craft_wooden_pickaxe"));
    assert!(ids.contains(&"craft_stone_pickaxe"));
    assert!(ids.contains(&"smelt_iron"));
    assert_eq!(ids.last().copied(), Some("craft_iron_armor"));

    // From empty hands -> dragon_defeated: full end-to-end plan solves cleanly!
    let plan_dragon = lib
        .plan(&empty, "dragon_defeated", 1)
        .expect("GOAP must solve dragon_defeated");
    assert!(
        plan_dragon
            .steps
            .iter()
            .any(|s| s.action_id == "mine_obsidian")
    );
    assert!(
        plan_dragon
            .steps
            .iter()
            .any(|s| s.action_id == "farm_blaze_rods")
    );
    assert_eq!(
        plan_dragon.steps.last().map(|s| s.action_id.as_str()),
        Some("kill_ender_dragon")
    );

    // With iron_pickaxe + furnace + crafting_table + coal + raw_iron already in bag -> skips wood/stone completely!
    let mid_state = GoapLibrary::state_from_inventory(
        &[
            make_slot(1, "iron_pickaxe", 1),
            make_slot(2, "crafting_table", 1),
            make_slot(3, "furnace", 1),
            make_slot(4, "coal", 10),
            make_slot(5, "raw_iron", 24),
        ],
        &[],
        None,
    );
    let fast_plan = lib
        .plan(&mid_state, "iron_armor", 1)
        .expect("GOAP must adapt to live bag");
    assert!(!fast_plan.steps.iter().any(|s| s.action_id == "chop_wood"));
    assert!(
        !fast_plan
            .steps
            .iter()
            .any(|s| s.action_id == "craft_stone_pickaxe")
    );
    assert!(fast_plan.total_cost_s < plan_iron.total_cost_s);
}
