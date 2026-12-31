//! Unit tests for `BrainEngine` tick execution and manual-takeover coexistence.

use crate::action::{ActionStatus, ActiveAction, NavCheck, handle_nav_reflex};
use crate::blackboard::Blackboard;
use crate::engine::{BrainConfig, BrainEngine};
use mb_protocol::client::MockClient;
use mb_protocol::types::BlockPos;
use serde_json::json;
use std::time::{Duration, Instant};

#[test]
fn engine_ticks_cleanly_with_mock_client() {
    let mock = MockClient::default();
    mock.set_response(
        "state",
        json!({
            "dimension": "minecraft:overworld",
            "screen": "playing",
            "player": { "health": 16.0, "food": 10, "air": 300, "pos": [0.0, 64.0, 0.0], "on_ground": true }
        }),
    );
    mock.set_response(
        "inventory",
        json!({
            "hotbar": [{ "slot": 8, "item": "minecraft:cooked_beef", "count": 4 }]
        }),
    );
    let mut engine = BrainEngine::new(BrainConfig {
        max_ticks: Some(1),
        ..Default::default()
    });
    assert_eq!(engine.step_once(&mock).ok(), Some(false));
    assert_eq!(engine.bb.tick, 1);
    assert!(
        mock.recorded_commands()
            .iter()
            .any(|c| c == "use-item --hold 1.75")
    );
}

#[test]
fn user_takeover_yields_without_closing_screen_and_resyncs_on_return() {
    let mock = MockClient::default();
    // Tick 1: user just pressed a key and opened their own inventory screen!
    mock.queue_response(
        "state",
        json!({
            "dimension": "minecraft:overworld",
            "screen": "inventory",
            "input": { "last_origin": "user", "last_user_age_s": 0.3, "user_since_agent": 1 },
            "player": { "health": 20.0, "food": 20, "pos": [1.5, 64.0, 2.5], "on_ground": true }
        }),
    );
    // Tick 2: still under manual takeover (user opened chest).
    mock.queue_response(
        "state",
        json!({
            "dimension": "minecraft:overworld",
            "screen": "chest",
            "input": { "last_origin": "user", "last_user_age_s": 1.1, "user_since_agent": 2 },
            "player": { "health": 20.0, "food": 20, "pos": [3.5, 64.0, 2.5], "on_ground": true }
        }),
    );
    // Tick 3: user stopped interacting (`last_user_age_s >= 2.5`), control returns to agent.
    mock.set_response(
        "state",
        json!({
            "dimension": "minecraft:overworld",
            "screen": "playing",
            "input": { "last_origin": "user", "last_user_age_s": 3.0, "user_since_agent": 0 },
            "player": { "health": 16.0, "food": 10, "pos": [8.5, 64.0, 4.5], "on_ground": true }
        }),
    );
    mock.set_response(
        "inventory",
        json!({
            "hotbar": [{ "slot": 8, "item": "minecraft:cooked_beef", "count": 4 }]
        }),
    );

    let mut engine = BrainEngine::new(BrainConfig::default());
    engine.active = Some(ActiveAction::Eat {
        food: "cooked_beef".into(),
        started: Instant::now(),
        hp0: 16.0,
        holding: true,
    });
    engine.bb.drowning_swimming = true;

    // Tick 1 (false -> true): cancels only agent-held active action/keys, sends ZERO close/stop/sync_box.
    assert_eq!(engine.step_once(&mock).ok(), Some(false));
    assert!(engine.active.is_none());
    assert!(!engine.bb.drowning_swimming);
    let cmds_t1 = mock.recorded_commands();
    assert!(!cmds_t1.iter().any(|c| c == "close" || c == "stop"));
    assert!(!cmds_t1.iter().any(|c| c.starts_with("blocks ")));
    assert!(cmds_t1.iter().any(|c| c == "mouse right up"));
    assert!(cmds_t1.iter().any(|c| c == "key space up"));

    // Tick 2 (while true): sends ZERO mutating RPCs and ZERO sync_box spam.
    if let Ok(mut g) = mock.commands.lock() {
        g.clear();
    }
    assert_eq!(engine.step_once(&mock).ok(), Some(false));
    let cmds_t2 = mock.recorded_commands();
    assert!(
        !cmds_t2.iter().any(|c| c == "close"
            || c == "stop"
            || c.starts_with("blocks ")
            || c.starts_with("mouse ")
            || c.starts_with("key ")),
        "unexpected commands during manual takeover: {cmds_t2:?}"
    );

    // Seed stale navigation/combat state to verify full reset on true -> false transition.
    engine.bb.bad_targets.insert(BlockPos::new(1, 64, 1));
    engine
        .bb
        .target_queue
        .refill(BlockPos::new(0, 64, 0), vec![BlockPos::new(5, 64, 5)], 4);
    engine.bb.visited_cells.insert((9, 9));
    engine.bb.damage_taken = Some((20.0, 12.0));

    // Tick 3 (true -> false): clears stale state, re-syncs 18x10 box, and resumes tick.
    if let Ok(mut g) = mock.commands.lock() {
        g.clear();
    }
    assert_eq!(engine.step_once(&mock).ok(), Some(false));
    assert!(engine.bb.bad_targets.is_empty());
    assert!(engine.bb.target_queue.is_stale());
    assert!(!engine.bb.visited_cells.contains(&(9, 9)));
    assert!(engine.bb.damage_taken.is_none());
    let cmds_t3 = mock.recorded_commands();
    assert!(
        cmds_t3.iter().any(|c| c == "blocks -10 54 -14 26 74 22"),
        "must sync 18x10 surroundings on return from takeover: {cmds_t3:?}"
    );
    assert_eq!(
        cmds_t3.iter().filter(|c| c.starts_with("blocks ")).count(),
        1,
        "must not duplicate 18x10 blocks sync on return: {cmds_t3:?}"
    );
}

#[test]
fn takeover_resync_rechecks_takeover_before_closing_screen() {
    let mock = MockClient::default();
    // Tick 1: user takes control (age = 0.5).
    mock.queue_response(
        "state",
        json!({
            "dimension": "minecraft:overworld",
            "screen": "playing",
            "input": { "last_origin": "user", "last_user_age_s": 0.5 },
            "player": { "health": 20.0, "food": 20, "pos": [0.5, 64.0, 0.5] }
        }),
    );
    // Tick 2 initial state: takeover briefly expired (age = 2.6), then user opens chest during re-sync (age = 0.1)!
    mock.queue_response(
        "state",
        json!({
            "dimension": "minecraft:overworld",
            "screen": "playing",
            "input": { "last_origin": "user", "last_user_age_s": 2.6 },
            "player": { "health": 20.0, "food": 20, "pos": [0.5, 64.0, 0.5] }
        }),
    );
    mock.queue_response(
        "state",
        json!({
            "dimension": "minecraft:overworld",
            "screen": "chest",
            "input": { "last_origin": "user", "last_user_age_s": 0.1 },
            "player": { "health": 20.0, "food": 20, "pos": [0.5, 64.0, 0.5] }
        }),
    );

    let mut engine = BrainEngine::new(BrainConfig::default());
    assert_eq!(engine.step_once(&mock).ok(), Some(false));
    if let Ok(mut g) = mock.commands.lock() {
        g.clear();
    }
    assert_eq!(engine.step_once(&mock).ok(), Some(false));
    let cmds = mock.recorded_commands();
    assert!(
        !cmds.iter().any(|c| c == "close"),
        "must not close user chest when takeover resumes during re-sync: {cmds:?}"
    );
    assert_eq!(engine.bb.last_decision, "user_takeover");
}

#[test]
fn smelt_wait_and_handle_nav_reflex_yield_cleanly_on_takeover() {
    let mock = MockClient::default();
    mock.set_response(
        "state",
        json!({
            "dimension": "minecraft:overworld",
            "input": { "last_origin": "user", "last_user_age_s": 0.4 },
            "player": { "health": 20.0, "food": 20, "pos": [0.5, 64.0, 0.5] }
        }),
    );
    let mut bb = Blackboard::new(true, 8.0);
    bb.refresh(&mock).expect("refresh");
    assert_eq!(
        handle_nav_reflex(&mock, &mut bb).expect("no error on takeover"),
        NavCheck::YieldUser
    );

    let fpos = BlockPos::new(1, 64, 0);
    bb.world.set_block(fpos, "minecraft:furnace");
    bb.world
        .set_block(BlockPos::new(2, 64, 0), "minecraft:coal_ore");
    let mut act = ActiveAction::SmeltWait {
        furnaces: vec![fpos],
        ends_at: Instant::now() + Duration::from_secs(30),
        organized: true,
    };
    let st = act
        .tick(&mock, &mut bb)
        .expect("tick yields cleanly without Err");
    assert_eq!(st, ActionStatus::Done);
}

#[test]
fn mine_targets_until_expands_radius_and_explores_when_empty() {
    let mock = MockClient::default();
    mock.set_response(
        "state",
        json!({
            "dimension": "minecraft:overworld",
            "screen": "playing",
            "player": { "health": 20.0, "food": 20, "pos": [0.5, 134.0, 0.5] }
        }),
    );
    mock.set_response("inventory", json!({"slots": []}));
    mock.set_response("entities", json!({"entities": []}));
    let mut bb = Blackboard::new(true, 8.0);
    bb.refresh(&mock).expect("refresh");
    let _ = crate::nav::mine_targets_until(&mock, &mut bb, &["oak_log"], &["oak_log"], 3, 1);
    let cmds = mock.recorded_commands();
    assert!(
        cmds.iter().any(|c| c == "find-block oak_log 128"),
        "must expand find-block radius to 128m when 48m is empty: {cmds:?}"
    );
    assert!(
        cmds.iter().any(|c| c.starts_with("goto ")),
        "must issue exploration movement when no targets within 128m: {cmds:?}"
    );
}
