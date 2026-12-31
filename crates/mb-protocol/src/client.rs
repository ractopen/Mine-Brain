//! Typed Horizon control client trait + deterministic `MockClient` for headless tests.

use crate::actions;
use crate::parse::{
    parse_entities, parse_events, parse_inventory, parse_menu_carried, parse_simulation,
    parse_state,
};
use crate::types::{
    BlockPos, CtlError, CtlResult, EntityInfo, EventBatch, InventoryData, InventorySlot,
    PlayerState, ProjectileInfo, TickSnapshot, clean_block_name,
};
use serde_json::Value;
use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;

/// Typed interface to Horizon's persistent control socket.
pub trait HorizonClient: Send + Sync {
    /// Send one raw command line as argument tokens and receive its JSON object reply.
    fn run_raw(&self, args: &[&str]) -> CtlResult<Value>;

    fn state(&self) -> CtlResult<PlayerState> {
        parse_state(&self.run_raw(&["state"])?)
    }
    fn inventory(&self) -> CtlResult<InventoryData> {
        parse_inventory(&self.run_raw(&["inventory"])?)
    }
    fn entities(&self, radius: i32) -> CtlResult<Vec<EntityInfo>> {
        parse_entities(&self.run_raw(&["entities", &radius.to_string()])?)
    }
    fn events(&self, since_seq: Option<u64>) -> CtlResult<EventBatch> {
        let v = match since_seq {
            Some(seq) => self.run_raw(&["events", "--since", &seq.to_string()])?,
            None => self.run_raw(&["events"])?,
        };
        parse_events(&v)
    }
    fn simulation(&self) -> CtlResult<Vec<ProjectileInfo>> {
        parse_simulation(&self.run_raw(&["simulation"])?)
    }
    fn menu_carried(&self) -> CtlResult<Option<(String, i32)>> {
        Ok(parse_menu_carried(&self.run_raw(&["menu"])?))
    }

    /// Fetch a complete tick snapshot, retrying transient `inventory` / `entities` failures once.
    fn snapshot(&self, entity_radius: i32) -> CtlResult<TickSnapshot> {
        let state = self.state()?;
        let (slots, armor, offhand) = self.inventory().or_else(|_| self.inventory())?;
        let entities = self
            .entities(entity_radius)
            .or_else(|_| self.entities(entity_radius))?;
        Ok(TickSnapshot {
            state,
            slots,
            armor,
            offhand,
            entities,
        })
    }

    fn blocks_box_raw(&self, min: BlockPos, max: BlockPos) -> CtlResult<HashMap<BlockPos, String>> {
        let a = [
            min.x.to_string(),
            min.y.max(-64).to_string(),
            min.z.to_string(),
            max.x.to_string(),
            max.y.min(319).to_string(),
            max.z.to_string(),
        ];
        let v = self.run_raw(&["blocks", &a[0], &a[1], &a[2], &a[3], &a[4], &a[5]])?;
        Ok(v.get("blocks")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|row| {
                let r = row.as_array().filter(|r| r.len() >= 4)?;
                Some((
                    BlockPos::new(
                        r[0].as_i64()? as i32,
                        r[1].as_i64()? as i32,
                        r[2].as_i64()? as i32,
                    ),
                    r[3].as_str()?.to_string(),
                ))
            })
            .collect())
    }

    fn block(&self, pos: BlockPos) -> CtlResult<String> {
        let v = self.run_raw(&[
            "getblock",
            &pos.x.to_string(),
            &pos.y.to_string(),
            &pos.z.to_string(),
        ])?;
        let raw = v
            .get("block")
            .or_else(|| v.get("state"))
            .and_then(Value::as_str)
            .unwrap_or("air");
        Ok(clean_block_name(raw).to_string())
    }

    fn find_block(&self, block: &str, radius: i32) -> CtlResult<Vec<BlockPos>> {
        let v = self.run_raw(&["find-block", block, &radius.to_string()])?;
        let arr = v
            .get("nearest")
            .or_else(|| v.get("blocks"))
            .and_then(Value::as_array);
        Ok(arr
            .into_iter()
            .flatten()
            .filter_map(|item| {
                let p = item
                    .get("pos")
                    .and_then(Value::as_array)
                    .filter(|p| p.len() >= 3)?;
                Some(BlockPos::new(
                    p[0].as_i64()? as i32,
                    p[1].as_i64()? as i32,
                    p[2].as_i64()? as i32,
                ))
            })
            .collect())
    }

    fn sky_light(&self, pos: BlockPos) -> CtlResult<i32> {
        actions::sky_light(self, pos)
    }
    fn goto(&self, pos: BlockPos, near: f64, sprint: bool, timeout_s: u64) -> CtlResult<Value> {
        let (x, y, z) = (
            format!("{:.2}", pos.x as f64 + 0.5),
            pos.y.to_string(),
            format!("{:.2}", pos.z as f64 + 0.5),
        );
        let (n, t) = (format!("{near:.2}"), timeout_s.to_string());
        let mut args = vec!["goto", &x, &y, &z, "--near", &n, "--timeout", &t];
        if sprint {
            args.push("--sprint");
            let _ = self.run_raw(&["key", "ctrl", "down"]);
        }
        let res = self.run_raw(&args);
        if sprint {
            let _ = self.run_raw(&["key", "ctrl", "up"]);
        }
        res
    }
    fn stop(&self) -> CtlResult<()> {
        let _ = self.run_raw(&["stop"]);
        Ok(())
    }
    fn look(&self, yaw: f64, pitch: f64) -> CtlResult<()> {
        let _ = self.run_raw(&["look", &format!("{yaw:.2}"), &format!("{pitch:.2}")])?;
        Ok(())
    }
    fn look_at(&self, x: f64, y: f64, z: f64) -> CtlResult<()> {
        let _ = self.run_raw(&[
            "look-at",
            &format!("{x:.2}"),
            &format!("{y:.2}"),
            &format!("{z:.2}"),
        ])?;
        Ok(())
    }
    fn break_block(&self, pos: BlockPos, timeout_s: u64) -> CtlResult<Value> {
        self.run_raw(&[
            "break",
            &pos.x.to_string(),
            &pos.y.to_string(),
            &pos.z.to_string(),
            "--timeout",
            &timeout_s.to_string(),
        ])
    }
    fn place(&self, pos: BlockPos, item: Option<&str>, sneak: bool) -> CtlResult<Value> {
        let (x, y, z) = (pos.x.to_string(), pos.y.to_string(), pos.z.to_string());
        if sneak {
            let _ = self.run_raw(&["key", "shift", "down"]);
        }
        let mut args = vec!["place", &x, &y, &z];
        if let Some(it) = item {
            args.extend(["--item", it]);
        }
        let res = self.run_raw(&args);
        if sneak {
            let _ = self.run_raw(&["key", "shift", "up"]);
        }
        res
    }
    fn interact(&self, pos: BlockPos, face: Option<&str>) -> CtlResult<Value> {
        let (x, y, z) = (pos.x.to_string(), pos.y.to_string(), pos.z.to_string());
        match face {
            Some(f) => self.run_raw(&["interact", &x, &y, &z, f]),
            None => self.run_raw(&["interact", &x, &y, &z]),
        }
    }
    fn use_item(&self) -> CtlResult<()> {
        let _ = self.run_raw(&["use-item"])?;
        Ok(())
    }
    fn select(&self, item_or_slot: &str) -> CtlResult<()> {
        let _ = self.run_raw(&["select", item_or_slot])?;
        Ok(())
    }
    fn open_inventory(&self) -> CtlResult<()> {
        let _ = self.run_raw(&["open-inventory"])?;
        Ok(())
    }
    fn click_slot(&self, slot: i32, right: bool, shift: bool) -> CtlResult<()> {
        let s = slot.to_string();
        let mut args = vec!["click-slot", &s];
        if right {
            args.push("right");
        }
        if shift {
            args.push("shift");
        }
        let _ = self.run_raw(&args)?;
        Ok(())
    }
    fn close_screen(&self) -> CtlResult<()> {
        if self.run_raw(&["close"]).is_err() {
            let _ = self.run_raw(&["key", "esc", "tap"]);
        }
        Ok(())
    }
    fn ui_slots(&self) -> CtlResult<Vec<InventorySlot>> {
        let v = self.run_raw(&["ui"])?;
        Ok(v["widgets"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|w| {
                let slot = w["id"]
                    .as_str()?
                    .strip_prefix("slot-")?
                    .parse::<i32>()
                    .ok()?;
                let item = clean_block_name(w["stack"]["item"].as_str()?).to_string();
                let count = w["stack"]["count"].as_i64().unwrap_or(1) as i32;
                Some(InventorySlot {
                    slot,
                    item,
                    count,
                    damage: 0,
                })
            })
            .collect())
    }
    fn respawn(&self) -> CtlResult<()> {
        actions::respawn(self)
    }
    fn attack(&self, id: &str) -> CtlResult<()> {
        let _ = self.run_raw(&["attack", id])?;
        Ok(())
    }
    fn hunt(&self, mob: &str, radius: i32) -> CtlResult<Value> {
        actions::hunt(self, mob, radius)
    }
    fn collect(&self, radius: i32) -> CtlResult<()> {
        actions::collect(self, radius)
    }
    fn command(&self, cmd: &str) -> CtlResult<Value> {
        self.run_raw(&["command", cmd])
    }
}

/// Deterministic mock client for unit-testing reflexes, actions, and FSM transitions offline.
#[derive(Default)]
pub struct MockClient {
    pub responses: Mutex<HashMap<String, Value>>,
    pub queued: Mutex<HashMap<String, VecDeque<Value>>>,
    pub commands: Mutex<Vec<String>>,
}

impl MockClient {
    pub fn set_response(&self, cmd: &str, val: Value) {
        if let Ok(mut g) = self.responses.lock() {
            g.insert(cmd.to_string(), val);
        }
    }
    pub fn queue_response(&self, cmd: &str, val: Value) {
        if let Ok(mut g) = self.queued.lock() {
            g.entry(cmd.to_string()).or_default().push_back(val);
        }
    }
    pub fn recorded_commands(&self) -> Vec<String> {
        self.commands.lock().map(|g| g.clone()).unwrap_or_default()
    }
}

impl HorizonClient for MockClient {
    fn run_raw(&self, args: &[&str]) -> CtlResult<Value> {
        let joined = args.join(" ");
        if let Ok(mut g) = self.commands.lock() {
            g.push(joined.clone());
        }
        let queued = self.queued.lock().ok().and_then(|mut q| {
            q.get_mut(&joined)
                .and_then(VecDeque::pop_front)
                .or_else(|| {
                    args.first()
                        .and_then(|k| q.get_mut(*k))
                        .and_then(VecDeque::pop_front)
                })
        });
        let val = queued
            .or_else(|| {
                self.responses.lock().ok().and_then(|g| {
                    g.get(&joined)
                        .or_else(|| args.first().and_then(|k| g.get(*k)))
                        .cloned()
                })
            })
            .unwrap_or_else(|| serde_json::json!({ "ok": true }));
        if let Some(err) = val.get("error").and_then(Value::as_str) {
            return Err(CtlError(err.to_string()));
        }
        Ok(val)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn snapshot_surfaces_transient_failure_instead_of_empty_inventory() {
        let mock = MockClient::default();
        mock.set_response("state", json!({ "player": { "health": 20.0 } }));
        mock.queue_response("inventory", json!({ "error": "transient eof" }));
        mock.set_response(
            "inventory",
            json!({ "slots": [{ "slot": 0, "item": "minecraft:iron_pickaxe", "count": 1 }] }),
        );
        let snap = mock
            .snapshot(16)
            .expect("single transient error recovers via retry");
        assert_eq!(
            (snap.slots.len(), snap.slots[0].item.as_str()),
            (1, "iron_pickaxe")
        );

        mock.set_response("inventory", json!({ "error": "socket closed" }));
        let err = mock
            .snapshot(16)
            .expect_err("persistent error must propagate");
        assert!(err.0.contains("socket closed"));
    }
}
