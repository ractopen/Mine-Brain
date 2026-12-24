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
fn risk_aware_chest_stashing_and_persistent_ledger() {
    use crate::storage::{RiskLevel, select_items_to_stash};
    use std::collections::BTreeMap;

    let slots = vec![
        make_slot(0, "diamond_sword", 1),
        make_slot(1, "diamond_pickaxe", 1),
        make_slot(2, "water_bucket", 1),
        make_slot(3, "cooked_beef", 16),
        make_slot(9, "diamond", 12),
        make_slot(10, "iron_ingot", 20),
        make_slot(11, "blaze_rod", 6),
        make_slot(12, "iron_pickaxe", 1), // spare pickaxe when we have diamond_pickaxe
    ];
    // Low risk -> stash nothing
    assert!(select_items_to_stash(&slots, RiskLevel::Low).is_empty());
    // High risk -> stashes diamonds, iron_ingot, blaze_rod, and spare iron_pickaxe,
    // while KEEPING active diamond_sword, diamond_pickaxe, water_bucket, and food!
    let high = select_items_to_stash(&slots, RiskLevel::High);
    let names: Vec<&str> = high.iter().map(|(_, n, _)| n.as_str()).collect();
    assert!(names.contains(&"diamond"));
    assert!(names.contains(&"iron_ingot"));
    assert!(names.contains(&"blaze_rod"));
    assert!(names.contains(&"iron_pickaxe"));
    assert!(!names.contains(&"diamond_sword"));
    assert!(!names.contains(&"diamond_pickaxe"));
    assert!(!names.contains(&"water_bucket"));
    assert!(!names.contains(&"cooked_beef"));

    // Persistent WorldMemory chest ledger tracks totals across chests + live inventory
    let mut mem = WorldMemory::default();
    let mut chest_items = BTreeMap::new();
    chest_items.insert("diamond".into(), 12);
    chest_items.insert("iron_ingot".into(), 20);
    mem.record_chest(
        "DragonRun",
        [-24, 65, 2],
        "minecraft:overworld",
        "base",
        chest_items,
    );
    assert_eq!(mem.total_stored_item("DragonRun", "diamond"), 12);
    assert_eq!(mem.total_available_item("DragonRun", &slots, "diamond"), 24);
    let hits = mem.find_chests_with_item("DragonRun", "minecraft:overworld", "iron_ingot");
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].pos, [-24, 65, 2]);
}
