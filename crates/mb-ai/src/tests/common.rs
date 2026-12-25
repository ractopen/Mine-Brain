//! Shared test helpers.
#![allow(unused_imports)]

use crate::types::{BlockPos, InventorySlot, PlayerState};

pub fn make_slot(slot: i32, item: &str, count: i32) -> InventorySlot {
    InventorySlot {
        slot,
        item: item.into(),
        count,
        damage: 0,
        remaining_durability: None,
        enchantments: vec![],
    }
}

pub fn base_state(dim: &str) -> PlayerState {
    PlayerState {
        health: 20.0,
        food: 20,
        air: 300,
        pos: (0.0, 64.0, 0.0),
        block_pos: BlockPos { x: 0, y: 64, z: 0 },
        yaw: 0.0,
        pitch: 0.0,
        dimension: dim.into(),
        screen: "playing".into(),
        held: None,
        busy: None,
        mining: false,
        time_of_day: 6000,
    }
}
