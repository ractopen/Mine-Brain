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
fn baritone_prefix_and_locate_parser() {
    assert_eq!(BaritonePrefix::parse("/b"), BaritonePrefix::SlashB);
    assert_eq!(BaritonePrefix::parse("#"), BaritonePrefix::Hash);
    assert_eq!(
        BaritonePrefix::SlashB.format_command("mine 16 diamond_ore"),
        "/b mine 16 diamond_ore"
    );
    assert_eq!(
        BaritonePrefix::Hash.format_command("goto 10 64 -20"),
        "#goto 10 64 -20"
    );

    assert_eq!(
        parse_locate_coords(
            "The nearest minecraft:fortress is at [128, ~, -352] (412 blocks away)"
        ),
        Some((128, None, -352))
    );
    assert_eq!(
        parse_locate_coords("The nearest minecraft:stronghold is at [-944, 34, 1120]"),
        Some((-944, Some(34), 1120))
    );
    assert_eq!(parse_locate_coords("Could not find structure"), None);
}
#[test]
fn tactical_combat_decision_crit_vs_block_vs_avoid() {
    // Armed + armored + healthy 1v1 against zombie -> CritFight
    assert_eq!(
        decide_combat_action("zombie", 20.0, true, 3, 1, true),
        CombatAction::CritFight
    );
    // Unarmed + healthy -> Avoid (never bare-hand a 20 HP zombie)
    assert_eq!(
        decide_combat_action("zombie", 20.0, false, 0, 1, false),
        CombatAction::Avoid
    );
    // Naked (0 armor) vs skeleton or 2+ mobs -> BlockOff (if blocks) or Avoid (never rush naked!)
    assert_eq!(
        decide_combat_action("skeleton", 20.0, true, 0, 1, true),
        CombatAction::BlockOff
    );
    assert_eq!(
        decide_combat_action("zombie", 20.0, true, 0, 2, false),
        CombatAction::Avoid
    );
    // Outnumbered (3+ hostiles) with blocks -> BlockOff
    assert_eq!(
        decide_combat_action("zombie", 18.0, true, 4, 3, true),
        CombatAction::BlockOff
    );
    // Low HP with blocks -> BlockOff; without blocks -> Avoid
    assert_eq!(
        decide_combat_action("skeleton", 9.0, true, 4, 1, true),
        CombatAction::BlockOff
    );
    assert_eq!(
        decide_combat_action("skeleton", 9.0, true, 4, 1, false),
        CombatAction::Avoid
    );
    // Creeper / Warden -> Avoid
    assert_eq!(
        decide_combat_action("creeper", 20.0, true, 4, 1, true),
        CombatAction::Avoid
    );

    // Tactical threat-score (16m aggro sight):
    use crate::combat::evaluate_tactical_threat;
    // Spider + skeleton@7.7m + creeper@11.9m unarmored -> Avoid (never lock into 1v1!)
    assert_eq!(
        evaluate_tactical_threat(
            &[("spider", 4.9), ("skeleton", 7.7), ("creeper", 11.9)],
            20.0,
            Some("stone_sword"),
            0,
            false,
            true
        ),
        CombatAction::Avoid
    );
    // 3 zombies closing in while unarmored with cobble -> BlockOff!
    assert_eq!(
        evaluate_tactical_threat(
            &[("zombie", 4.0), ("zombie", 6.0), ("zombie", 9.0)],
            20.0,
            Some("stone_sword"),
            0,
            false,
            true
        ),
        CombatAction::BlockOff
    );
    // Lone zombie while unshielded + unarmored -> BlockOff close, Avoid at range (never face-rush!).
    assert_eq!(
        evaluate_tactical_threat(
            &[("zombie", 4.6)],
            20.0,
            Some("stone_sword"),
            0,
            false,
            true
        ),
        CombatAction::BlockOff
    );
    assert_eq!(
        evaluate_tactical_threat(
            &[("zombie", 7.5)],
            20.0,
            Some("stone_sword"),
            0,
            false,
            true
        ),
        CombatAction::Avoid
    );
    // Full diamond armor + shield + diamond_sword vs 2 zombies -> CritFight!
    assert_eq!(
        evaluate_tactical_threat(
            &[("zombie", 4.0), ("zombie", 7.0)],
            20.0,
            Some("diamond_sword"),
            4,
            true,
            true
        ),
        CombatAction::CritFight
    );
}
#[test]
fn all_json_task_specs_parse_and_chain_cleanly() {
    let dir = crate::task_engine::find_tasks_dir();
    let specs = crate::task_engine::list_json_tasks(&dir);
    assert!(
        specs.len() >= 10,
        "expected >= 10 JSON task specs, found {}",
        specs.len()
    );
    // Verify chain from 00_get_wood walks all the way to 09_end_crystals_and_dragon without cycles
    let mut cur = Some("00_get_wood".to_string());
    let mut visited = 0;
    while let Some(id) = cur {
        let spec = crate::task_engine::load_task_spec(&dir, &id).expect("task spec must exist");
        visited += 1;
        assert!(visited <= 12, "cycle in JSON task chain");
        cur = spec.next;
    }
    assert_eq!(visited, 10);
}
