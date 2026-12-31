//! Portal edge detection and live `mob`-entity abort unit tests.

use crate::blackboard::Blackboard;
use crate::portal::is_on_edge;
use crate::portal_mine::mine_obsidian_watched;
use mb_protocol::MockClient;
use mb_protocol::types::{BlockPos, InventorySlot};
use serde_json::json;

#[test]
fn edge_detector_spots_adjacent_lava_or_drop() {
    let mut bb = Blackboard::new(true, 10.0);
    let cur = BlockPos::new(0, -54, 0);
    for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
        bb.world
            .set_block(cur.offset(dx, -1, dz), "minecraft:deepslate");
        bb.world.set_block(cur.offset(dx, 0, dz), "minecraft:air");
    }
    assert!(!is_on_edge(&bb, cur));
    bb.world
        .set_block(cur.offset(1, -1, 0), "minecraft:lava[level=0]");
    assert!(is_on_edge(&bb, cur));
}

#[test]
fn mine_obsidian_aborts_on_live_mob_entity() {
    let mock = MockClient::default();
    let obs = BlockPos::new(1, -54, 0);
    mock.set_response(
        "state",
        json!({"player": {"pos": [0.5, -54.0, 0.5], "health": 20.0, "food": 20, "on_ground": true}}),
    );
    mock.set_response(
        "inventory",
        json!({"slots": [{"slot": 1, "item": "minecraft:diamond_pickaxe", "count": 1}]}),
    );
    mock.set_response(
        "entities",
        json!({
            "entities": [
                {"id": "z1", "kind": "mob", "type": "minecraft:zombie", "x": 4.0, "y": -54.0, "z": 0.5, "distance": 3.5}
            ]
        }),
    );
    mock.set_response("getblock 1 -54 0", json!({"block": "minecraft:obsidian"}));

    let mut bb = Blackboard::new(true, 8.0);
    bb.snap.slots.push(InventorySlot {
        slot: 1,
        item: "diamond_pickaxe".into(),
        count: 1,
        damage: 0,
    });
    bb.world
        .set_block(BlockPos::new(0, -55, 0), "minecraft:stone");
    bb.world.set_block(obs, "minecraft:obsidian");

    let mined = mine_obsidian_watched(&mock, &mut bb, obs).expect("watched mine");
    assert!(!mined);
    let cmds = mock.recorded_commands();
    assert!(cmds.iter().any(|c| c == "mouse left up"));
}
