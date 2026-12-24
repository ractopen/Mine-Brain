//! Behaviour ported from the retired Python test-suite (control-protocol parsing).

use mb_ai::ctl::{CtlClient, CtlResult};
use mb_ai::tools::pick_best_tool_in_hotbar;
use mb_ai::types::{BlockPos, InventorySlot, remaining_durability};
use serde_json::{Value, json};

/// Returns one canned payload for every raw command.
struct Canned(Value);

impl CtlClient for Canned {
    fn run_raw(&self, _args: &[&str]) -> CtlResult<Value> {
        Ok(self.0.clone())
    }
}

#[test]
fn looking_at_flat_schema() {
    let c = Canned(json!({"kind": "block", "pos": [12, 64, -5], "state": "minecraft:chest"}));
    assert_eq!(
        c.looking_at().expect("ok"),
        Some((
            BlockPos {
                x: 12,
                y: 64,
                z: -5
            },
            "chest".to_string()
        ))
    );
}

#[test]
fn looking_at_none_kind_is_none() {
    let c = Canned(json!({"kind": "none"}));
    assert_eq!(c.looking_at().expect("ok"), None);
}

#[test]
fn looking_at_nested_real_horizon_schema() {
    let c = Canned(json!({
        "kind": "block",
        "entity": null,
        "block": {
            "block": "minecraft:oak_leaves",
            "pos": [-371, 69, 726],
            "state": "minecraft:oak_leaves[distance=2,persistent=false,waterlogged=false]"
        }
    }));
    assert_eq!(
        c.looking_at().expect("ok"),
        Some((
            BlockPos {
                x: -371,
                y: 69,
                z: 726
            },
            "oak_leaves".to_string()
        ))
    );
}

#[test]
fn nested_player_state_schema() {
    let c =
        Canned(json!({"player": {"health": 17.5, "food": 13, "position": [-398.3, 67.0, 726.7]}}));
    let st = c.state().expect("state");
    assert!((st.health - 17.5).abs() < 1e-9);
    assert_eq!(st.food, 13);
    assert!((st.pos.0 + 398.3).abs() < 1e-9 && (st.pos.2 - 726.7).abs() < 1e-9);
}

#[test]
fn find_block_reads_nearest_list() {
    let c = Canned(json!({
        "block": "minecraft:oak_log",
        "count": 90,
        "nearest": [{"distance": 10.9, "pos": [-388, 68, 725]}]
    }));
    assert_eq!(
        c.find_block("oak_log", 32).expect("ok"),
        vec![BlockPos {
            x: -388,
            y: 68,
            z: 725
        }]
    );
}

fn slot(slot: i32, item: &str, damage: i32) -> InventorySlot {
    InventorySlot {
        slot,
        item: item.into(),
        count: 1,
        damage,
        remaining_durability: remaining_durability(item, Some(damage)),
        enchantments: vec![],
    }
}

#[test]
fn prefers_healthy_stone_pickaxe_over_nearly_broken_iron() {
    // iron_pickaxe has 250 durability: damage 248 leaves 2 uses.
    let slots = vec![slot(0, "iron_pickaxe", 248), slot(1, "stone_pickaxe", 10)];
    let picked = pick_best_tool_in_hotbar(&slots, "pickaxe");
    assert_eq!(picked, Some("stone_pickaxe"));
}
