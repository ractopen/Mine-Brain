use mb_core::memory::WorldMemory;
use mb_core::runlog::{record_event_to, tail_formatted};
use mb_core::telemetry::TelemetrySource;
use mb_core::types::{BlockPos, InventorySlot, PlayerState};
use serde_json::{Value, json};
use std::collections::BTreeMap;

struct Mock;

impl TelemetrySource for Mock {
    fn state(&self) -> Option<PlayerState> {
        Some(PlayerState {
            health: 18.04,
            food: 15,
            air: 300,
            pos: (1.0, 64.0, 2.0),
            block_pos: BlockPos { x: 1, y: 64, z: 2 },
            yaw: 0.0,
            pitch: 0.0,
            dimension: "overworld".into(),
            screen: "playing".into(),
            held: None,
            busy: None,
            mining: false,
            time_of_day: 1000,
        })
    }
    fn entities(&self, _radius: i32) -> Option<Value> {
        Some(json!({"entities": [
            {"kind": "mob", "type": "minecraft:creeper", "distance": 5.55},
            {"kind": "mob", "type": "minecraft:zombie", "distance": 40.0},
            {"kind": "item", "type": "minecraft:stick", "distance": 1.0}
        ]}))
    }
    fn inventory_slots(&self) -> Option<Vec<InventorySlot>> {
        Some(vec![InventorySlot {
            slot: 0,
            item: "oak_log".into(),
            count: 7,
            damage: 0,
            remaining_durability: None,
            enchantments: vec![],
        }])
    }
}

fn temp_path(name: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!("mb_core_{}_{name}", std::process::id()))
}

#[test]
fn runlog_records_filters_mobs_and_tails() {
    let path = temp_path("run.jsonl");
    let _ = std::fs::remove_file(&path);
    record_event_to(&path, &Mock, "mine", "got logs".into()).unwrap();
    let lines = tail_formatted(&path, 5);
    assert_eq!(lines.len(), 1);
    assert!(lines[0].contains("creeper@5.5m") || lines[0].contains("creeper@5.6m"));
    assert!(!lines[0].contains("zombie"));
    assert!(lines[0].contains("HP=18.0/20"));
    let raw = std::fs::read_to_string(&path).unwrap();
    assert!(raw.contains("\"oak_log\""));
    let _ = std::fs::remove_file(&path);
}

#[test]
fn memory_roundtrip_and_chest_ledger() {
    let path = temp_path("mem.json");
    let _ = std::fs::remove_file(&path);
    let mut mem = WorldMemory::default();
    let mut items = BTreeMap::new();
    items.insert("diamond".to_string(), 5);
    mem.record_chest("W", [1, 2, 3], "overworld", "base", items);
    mem.save(&path).unwrap();
    let loaded = WorldMemory::load(&path);
    assert_eq!(loaded.total_stored_item("W", "diamond"), 5);
    assert_eq!(
        loaded
            .find_chests_with_item("W", "overworld", "diamond")
            .len(),
        1
    );
    let _ = std::fs::remove_file(&path);
}

#[test]
fn missing_log_file_yields_empty_tail() {
    assert!(tail_formatted(&temp_path("absent.jsonl"), 3).is_empty());
}

#[test]
fn incident_classifier_matches_failures_only() {
    use mb_core::runlog::is_incident_event;
    assert!(is_incident_event("player_death"));
    assert!(is_incident_event("known_failure_loop"));
    assert!(is_incident_event("portal_failed"));
    assert!(is_incident_event("stalled"));
    assert!(!is_incident_event("baritone_cmd"));
    assert!(!is_incident_event("goal_done"));
    assert!(!is_incident_event("note"));
}
