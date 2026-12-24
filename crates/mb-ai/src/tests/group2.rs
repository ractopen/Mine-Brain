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
fn economical_pickaxe_conserves_iron_and_diamond() {
    // Healthy diamond + iron + stone -> uses diamond_pickaxe (8.0 speed, 1561 dur) instead of slow stone!
    let healthy = vec![
        InventorySlot {
            slot: 1,
            item: "stone_pickaxe".into(),
            count: 1,
            damage: 0,
            remaining_durability: Some(131),
            enchantments: vec![],
        },
        InventorySlot {
            slot: 2,
            item: "iron_pickaxe".into(),
            count: 1,
            damage: 0,
            remaining_durability: Some(250),
            enchantments: vec![],
        },
        InventorySlot {
            slot: 3,
            item: "diamond_pickaxe".into(),
            count: 1,
            damage: 0,
            remaining_durability: Some(1561),
            enchantments: vec![],
        },
    ];
    assert_eq!(
        crate::tools::pick_economical_pickaxe(&healthy, "stone", 0, 0, false),
        Some("diamond_pickaxe")
    );
    assert_eq!(
        crate::tools::pick_economical_pickaxe(&healthy, "obsidian", 0, 0, false),
        Some("diamond_pickaxe")
    );

    // Nearly-worn diamond (80 uses left, 0 spare diamonds):
    // - In legit mode: switches to iron_pickaxe for stone, saves diamond for obsidian.
    // - In X-Ray fast-burn mode: still uses diamond_pickaxe because replacement diamonds are seconds away!
    let low_dia = vec![
        InventorySlot {
            slot: 1,
            item: "stone_pickaxe".into(),
            count: 1,
            damage: 0,
            remaining_durability: Some(131),
            enchantments: vec![],
        },
        InventorySlot {
            slot: 2,
            item: "iron_pickaxe".into(),
            count: 1,
            damage: 0,
            remaining_durability: Some(200),
            enchantments: vec![],
        },
        InventorySlot {
            slot: 3,
            item: "diamond_pickaxe".into(),
            count: 1,
            damage: 1481,
            remaining_durability: Some(80),
            enchantments: vec![],
        },
    ];
    assert_eq!(
        crate::tools::pick_economical_pickaxe(&low_dia, "stone", 0, 0, false),
        Some("iron_pickaxe")
    );
    assert_eq!(
        crate::tools::pick_economical_pickaxe(&low_dia, "stone", 0, 0, true),
        Some("diamond_pickaxe")
    );
    assert_eq!(
        crate::tools::pick_economical_pickaxe(&low_dia, "obsidian", 0, 0, false),
        Some("diamond_pickaxe")
    );
    assert_eq!(
        crate::tools::pick_economical_pickaxe(&low_dia, "stone", 0, 6, false),
        Some("diamond_pickaxe")
    );

    // Nearly-worn iron (30 uses, 0 spare iron) + healthy stone -> saves iron in legit mode, burns iron in X-Ray mode!
    let low_iron = vec![
        InventorySlot {
            slot: 1,
            item: "stone_pickaxe".into(),
            count: 1,
            damage: 0,
            remaining_durability: Some(131),
            enchantments: vec![],
        },
        InventorySlot {
            slot: 2,
            item: "iron_pickaxe".into(),
            count: 1,
            damage: 220,
            remaining_durability: Some(30),
            enchantments: vec![],
        },
    ];
    assert_eq!(
        crate::tools::pick_economical_pickaxe(&low_iron, "stone", 0, 0, false),
        Some("stone_pickaxe")
    );
    assert_eq!(
        crate::tools::pick_economical_pickaxe(&low_iron, "stone", 0, 0, true),
        Some("iron_pickaxe")
    );
    assert_eq!(
        crate::tools::pick_economical_pickaxe(&low_iron, "diamond_ore", 0, 0, false),
        Some("iron_pickaxe")
    );
}
#[test]
fn smart_death_recovery_filters_lava_void_tnt_despawn_and_cheap_gear() {
    use crate::baritone::{RecoveryDecision, evaluate_death_recovery};
    let spawn = BlockPos { x: 0, y: 64, z: 0 };
    let near = BlockPos {
        x: 30,
        y: 55,
        z: -20,
    };
    let deep_far = BlockPos {
        x: 90,
        y: -35,
        z: 60,
    };

    // Lava / Void / TNT -> Skip immediately
    assert!(matches!(
        evaluate_death_recovery(spawn, near, "Player tried to swim in lava", 5, true),
        RecoveryDecision::Skip { .. }
    ));
    assert!(matches!(
        evaluate_death_recovery(spawn, near, "Player fell out of the world", 5, true),
        RecoveryDecision::Skip { .. }
    ));
    assert!(matches!(
        evaluate_death_recovery(spawn, near, "Player was blown up by TNT", 5, true),
        RecoveryDecision::Skip { .. }
    ));
    // Only basic tools lost -> Skip
    assert!(matches!(
        evaluate_death_recovery(spawn, near, "Player was slain by Zombie", 5, false),
        RecoveryDecision::Skip { .. }
    ));
    // Elapsed too close to 300s despawn -> Skip
    assert!(matches!(
        evaluate_death_recovery(spawn, near, "Player was slain by Zombie", 260, true),
        RecoveryDecision::Skip { .. }
    ));
    // Deep far cave -> Skip
    assert!(matches!(
        evaluate_death_recovery(spawn, deep_far, "Player was blown up by Creeper", 10, true),
        RecoveryDecision::Skip { .. }
    ));
    // Nearby surface/shallow cave with valuable gear & fresh timer -> Recover!
    assert!(matches!(
        evaluate_death_recovery(spawn, near, "Player was blown up by Creeper", 10, true),
        RecoveryDecision::Recover { .. }
    ));
}
#[test]
fn stuck_vs_reset_calculator_prefers_fastest_path() {
    use crate::baritone::{StuckDecision, evaluate_stuck_vs_reset};
    // Trapped 15 stone blocks deep with NO pickaxe, NO blocks, NO valuable gear -> 113s bare-hand vs 55s re-gear -> ResetFaster!
    assert!(matches!(
        evaluate_stuck_vs_reset(false, 0, 15, false),
        StuckDecision::ResetFaster { .. }
    ));
    // Same trap WITH a pickaxe (23s) or building blocks (17s) -> Unstick!
    assert!(matches!(
        evaluate_stuck_vs_reset(true, 0, 15, false),
        StuckDecision::Unstick { .. }
    ));
    assert!(matches!(
        evaluate_stuck_vs_reset(false, 20, 15, false),
        StuckDecision::Unstick { .. }
    ));
    // Carrying valuable diamond/iron gear -> NEVER reset, always Unstick!
    assert!(matches!(
        evaluate_stuck_vs_reset(false, 0, 25, true),
        StuckDecision::Unstick { .. }
    ));
}
