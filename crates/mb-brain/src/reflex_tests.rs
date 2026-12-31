//! Reflex & Combat unit tests (existing invariants + Piglin Brute, Bastion sight, Nether Pearl Clutch).

use crate::blackboard::Blackboard;
use crate::combat::is_bastion_interact_safe;
use crate::reflex::{ReflexOutcome, evaluate_reflexes};
use mb_protocol::client::MockClient;
use mb_protocol::types::{BlockPos, EntityInfo, InventorySlot};
use serde_json::json;

fn mk_bb(hp: f64, food: i32, air: i32) -> Blackboard {
    let mut bb = Blackboard::new(true, 8.0);
    bb.run_state = Default::default();
    bb.run_state_path = std::env::temp_dir().join("mb_brain_reflex_test_run_state.json");
    bb.snap.state.world_name = "mb_brain_reflex_test".into();
    bb.snap.state.health = hp;
    bb.last_hp = hp;
    bb.snap.state.food = food;
    bb.snap.state.air = air;
    bb.snap.state.pos = (0.5, 64.0, 0.5);
    bb.snap.state.block_pos = BlockPos::new(0, 64, 0);
    bb
}

fn mob(id: &str, mob_type: &str, x: f64, y: f64, distance: f64) -> EntityInfo {
    let (kind, pos, health) = ("mob".into(), (x, y, 0.5), 20.0);
    EntityInfo {
        id: id.into(),
        kind,
        mob_type: mob_type.into(),
        pos,
        distance,
        health,
    }
}

fn slot(slot: i32, item: &str, count: i32) -> InventorySlot {
    InventorySlot {
        slot,
        item: item.into(),
        count,
        damage: 0,
    }
}

#[test]
fn shielded_creeper_always_triggers_block_retreat() {
    let mock = MockClient::default();
    let mut bb = mk_bb(20.0, 20, 300);
    bb.snap.offhand = Some("shield".into());
    bb.snap.entities.push(mob("42", "creeper", 3.5, 64.0, 3.0));
    assert_eq!(
        evaluate_reflexes(&mock, &mut bb).expect("ok"),
        ReflexOutcome::Handled("creeper_reflex")
    );
    assert!(
        mock.recorded_commands()
            .iter()
            .any(|c| c == "mouse right down")
    );
}

#[test]
fn drowning_escape_releases_space_when_surfaced() {
    let mock = MockClient::default();
    let mut bb = mk_bb(20.0, 20, 60);
    bb.snap.state.block_pos = BlockPos::new(0, 0, 0);
    for (dx, dz, dy) in
        (-1..=1).flat_map(|x| (-1..=1).flat_map(move |z| (0..=2).map(move |y| (x, z, y))))
    {
        bb.world
            .set_block(BlockPos::new(dx, dy, dz), "minecraft:water[level=0]");
    }
    assert_eq!(
        evaluate_reflexes(&mock, &mut bb).expect("ok"),
        ReflexOutcome::Handled("drowning_escape")
    );
    assert!(bb.drowning_swimming);
    let stops = mock
        .recorded_commands()
        .iter()
        .filter(|c| *c == "stop")
        .count();
    assert_eq!(
        evaluate_reflexes(&mock, &mut bb).expect("ok"),
        ReflexOutcome::Handled("drowning_escape")
    );
    assert_eq!(
        stops,
        mock.recorded_commands()
            .iter()
            .filter(|c| *c == "stop")
            .count()
    );
    bb.snap.state.air = 280;
    assert_eq!(
        evaluate_reflexes(&mock, &mut bb).expect("ok"),
        ReflexOutcome::Clear
    );
    assert!(!bb.drowning_swimming && mock.recorded_commands().iter().any(|c| c == "key space up"));
}

#[test]
fn waterfall_drowning_steps_sideways_to_air() {
    let mock = MockClient::default();
    let mut bb = mk_bb(20.0, 20, 90);
    bb.snap.state.block_pos = BlockPos::new(0, 61, 0);
    for dy in 0..=4 {
        bb.world
            .set_block(BlockPos::new(0, 61 + dy, 0), "minecraft:water[level=8]");
    }
    assert_eq!(
        evaluate_reflexes(&mock, &mut bb).expect("ok"),
        ReflexOutcome::Handled("drowning_escape")
    );
    assert!(
        mock.recorded_commands()
            .iter()
            .any(|c| c.starts_with("move forward"))
    );
}

#[test]
fn nether_lava_escape_never_uses_water_bucket() {
    let mock = MockClient::default();
    let mut bb = mk_bb(20.0, 20, 300);
    bb.snap.state.dimension = "minecraft:the_nether".into();
    bb.snap.state.block_pos = BlockPos::new(0, 40, 0);
    bb.world
        .set_block(BlockPos::new(0, 40, 0), "minecraft:lava[level=0]");
    mock.set_response("getblock 0 40 0", json!({"block": "minecraft:lava"}));
    assert_eq!(
        evaluate_reflexes(&mock, &mut bb).expect("ok"),
        ReflexOutcome::Handled("lava_escape")
    );
    assert!(!mock.recorded_commands().iter().any(|c| c == "use-item"));
}

#[test]
fn near_lava_death_skips_last_death_save() {
    let mock = MockClient::default();
    let mut bb = mk_bb(0.0, 20, 300);
    bb.had_gear = true;
    bb.snap.state.block_pos = BlockPos::new(10, -53, 10);
    bb.world
        .set_block(BlockPos::new(13, -54, 10), "minecraft:lava[level=0]");
    assert_eq!(
        evaluate_reflexes(&mock, &mut bb).expect("ok"),
        ReflexOutcome::Handled("respawn")
    );
    assert!(bb.run_state.world(bb.world_id()).last_death.is_none());
}

#[test]
fn stale_lava_chat_never_blocks_grass_death_recovery() {
    let mock = MockClient::default();
    mock.set_response(
        "chat-log",
        json!({"chat": ["Player tried to swim in lava"]}),
    );
    let mut bb = mk_bb(0.0, 20, 300);
    bb.had_gear = true;
    bb.snap.state.dimension = "minecraft:overworld".into();
    bb.snap.state.block_pos = BlockPos::new(10, 72, 10);
    bb.world
        .set_block(BlockPos::new(10, 71, 10), "minecraft:grass_block");
    assert_eq!(
        evaluate_reflexes(&mock, &mut bb).expect("ok"),
        ReflexOutcome::Handled("respawn")
    );
    assert!(bb.run_state.world(bb.world_id()).last_death.is_some());
}

#[test]
fn saves_raw_meat_for_cooking_unless_starving() {
    let mock = MockClient::default();
    let mut bb = mk_bb(16.0, 13, 300);
    bb.snap.slots.push(slot(8, "mutton", 5));
    assert_eq!(
        evaluate_reflexes(&mock, &mut bb).expect("ok"),
        ReflexOutcome::Clear
    );
    bb.snap.state.food = 7;
    assert_eq!(
        evaluate_reflexes(&mock, &mut bb).expect("ok"),
        ReflexOutcome::RequestEat("mutton".into())
    );
}

#[test]
fn lone_zombie_triggers_aimed_melee_not_panic() {
    let mock = MockClient::default();
    let mut bb = mk_bb(18.0, 20, 300);
    bb.snap.entities.push(mob("7", "zombie", 2.7, 64.0, 2.2));
    assert_eq!(
        evaluate_reflexes(&mock, &mut bb).expect("ok"),
        ReflexOutcome::Handled("melee_defense")
    );
    assert!(mock.recorded_commands().iter().any(|c| c == "attack 7"));
    assert!(
        mock.recorded_commands()
            .iter()
            .any(|c| c.starts_with("move back"))
    );
}

#[test]
fn buried_head_triggers_suffocation_escape() {
    let mock = MockClient::default();
    let mut bb = mk_bb(18.0, 20, 300);
    bb.snap.state.block_pos = BlockPos::new(0, 60, 0);
    bb.world
        .set_block(BlockPos::new(0, 61, 0), "minecraft:sand");
    mock.set_response("getblock 0 61 0", json!({"block": "minecraft:sand"}));
    assert_eq!(
        evaluate_reflexes(&mock, &mut bb).expect("ok"),
        ReflexOutcome::Handled("suffocation_escape")
    );
}

#[test]
fn deep_water_triggers_early_drowning_ascent() {
    let mock = MockClient::default();
    let mut bb = mk_bb(20.0, 20, 220);
    bb.snap.state.block_pos = BlockPos::new(0, 50, 0);
    for dy in 0..=8 {
        bb.world
            .set_block(BlockPos::new(0, 50 + dy, 0), "minecraft:water[level=0]");
    }
    assert_eq!(
        evaluate_reflexes(&mock, &mut bb).expect("ok"),
        ReflexOutcome::Handled("drowning_escape")
    );
}

#[test]
fn walled_skeleton_at_low_hp_does_not_pin_tunnel() {
    let mock = MockClient::default();
    let mut bb = mk_bb(4.7, 20, 300);
    bb.snap.state.pos = (0.5, 10.0, 0.5);
    bb.snap.state.block_pos = BlockPos::new(0, 10, 0);
    for x in 1..=3 {
        bb.world
            .set_block(BlockPos::new(x, 11, 0), "minecraft:stone");
    }
    bb.snap.entities.push(mob("9", "skeleton", 5.5, 10.0, 5.0));
    assert_eq!(
        evaluate_reflexes(&mock, &mut bb).expect("ok"),
        ReflexOutcome::Clear
    );
}

#[test]
fn hurt_and_outnumbered_seals_a_pillbox() {
    let mock = MockClient::default();
    let mut bb = mk_bb(9.0, 20, 300);
    bb.snap.slots.push(slot(3, "cobblestone", 32));
    bb.snap.entities.push(mob("z0", "zombie", 3.5, 64.0, 3.0));
    bb.snap.entities.push(mob("z1", "zombie", -2.5, 64.0, 3.0));
    assert_eq!(
        evaluate_reflexes(&mock, &mut bb).expect("ok"),
        ReflexOutcome::Handled("pillbox_seal")
    );
}

#[test]
fn stage06_healthy_midrange_blaze_hands_off_to_tactical_combat() {
    let mock = MockClient::default();
    let mut bb = mk_bb(19.0, 20, 300);
    bb.current_stage = "06_nether_fortress_and_blazes";
    bb.snap.state.dimension = "minecraft:the_nether".into();
    bb.snap.state.pos = (0.5, 74.0, 0.5);
    bb.snap.state.block_pos = BlockPos::new(0, 74, 0);
    bb.snap.offhand = Some("shield".into());
    bb.snap.entities.push(mob("42", "blaze", 8.5, 75.0, 8.0));
    assert_eq!(
        evaluate_reflexes(&mock, &mut bb).expect("ok"),
        ReflexOutcome::Clear
    );
}

#[test]
fn piglin_brute_triggers_evade_or_pillar_not_shield_duel() {
    let mock = MockClient::default();
    let mut bb = mk_bb(20.0, 20, 300);
    bb.snap.state.dimension = "minecraft:the_nether".into();
    bb.snap.offhand = Some("shield".into());
    bb.snap.slots.push(slot(0, "diamond_sword", 1));
    bb.snap
        .entities
        .push(mob("pb1", "piglin_brute", 4.5, 64.0, 4.0));
    let out = evaluate_reflexes(&mock, &mut bb).expect("ok");
    assert!(matches!(
        out,
        ReflexOutcome::Handled("brute_evade" | "pillar_evade")
    ));
    assert!(!mock.recorded_commands().iter().any(|c| c == "attack pb1"));
    assert!(
        !mock
            .recorded_commands()
            .iter()
            .any(|c| c == "mouse right down")
    );
}

#[test]
fn piglin_bastion_avoids_unshielded_chest_mining_aggro() {
    let mut bb = mk_bb(20.0, 20, 300);
    bb.snap.state.dimension = "minecraft:the_nether".into();
    bb.snap.armor.push((563, Some("golden_boots".into())));
    let chest = BlockPos::new(2, 64, 0);
    bb.snap.entities.push(mob("pg1", "piglin", 8.0, 64.0, 7.5));
    assert!(!is_bastion_interact_safe(&bb, chest));
    for x in 4..=5 {
        for y in 64..=66 {
            bb.world
                .set_block(BlockPos::new(x, y, 0), "minecraft:blackstone");
        }
    }
    assert!(is_bastion_interact_safe(&bb, chest));
}

#[test]
fn nether_fall_uses_pearl_clutch_when_available() {
    let mock = MockClient::default();
    let mut bb = mk_bb(20.0, 20, 300);
    bb.snap.state.dimension = "minecraft:the_nether".into();
    bb.snap.state.on_ground = false;
    bb.snap.state.pos = (0.5, 81.0, 0.5);
    bb.snap.state.vel = (0.0, -0.5, 0.0);
    bb.snap.state.block_pos = BlockPos::new(0, 81, 0);
    bb.snap.slots.push(slot(4, "ender_pearl", 2));
    bb.world
        .set_block(BlockPos::new(0, 60, 0), "minecraft:netherrack");
    assert_eq!(
        evaluate_reflexes(&mock, &mut bb).expect("ok"),
        ReflexOutcome::Handled("pearl_clutch")
    );
    assert!(mock.recorded_commands().iter().any(|c| c == "use-item"));
}

#[test]
fn end_portal_above_lava_never_triggers_lava_escape() {
    let mock = MockClient::default();
    let mut bb = mk_bb(20.0, 20, 300);
    bb.snap.slots.push(slot(4, "water_bucket", 1));
    bb.world
        .set_block(BlockPos::new(0, 64, 0), "minecraft:end_portal");
    bb.world
        .set_block(BlockPos::new(0, 63, 0), "minecraft:lava[level=0]");
    assert_eq!(
        evaluate_reflexes(&mock, &mut bb).expect("ok"),
        ReflexOutcome::Clear
    );
    assert!(!mock.recorded_commands().iter().any(|c| c != "simulation"));
    let mock2 = MockClient::default();
    mock2.set_response("getblock 0 64 0", json!({"block": "minecraft:end_portal"}));
    let mut bb2 = mk_bb(20.0, 20, 300);
    bb2.snap.slots.push(slot(4, "water_bucket", 1));
    bb2.world
        .set_block(BlockPos::new(0, 63, 0), "minecraft:lava[level=0]");
    assert_eq!(
        evaluate_reflexes(&mock2, &mut bb2).expect("ok"),
        ReflexOutcome::Clear
    );
}
