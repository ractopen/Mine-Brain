//! Typed Horizon control client trait + deterministic `MockClient` for headless tests.

use crate::parse::{parse_entities, parse_inventory, parse_state};
use crate::types::{
    BlockPos, CtlResult, EntityInfo, InventoryData, PlayerState, TickSnapshot, clean_block_name,
};
use serde_json::Value;
use std::collections::HashMap;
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
        let r = radius.to_string();
        parse_entities(&self.run_raw(&["entities", "--radius", &r])?)
    }

    /// Fetch a complete tick snapshot (state + inventory + nearby entities) over the persistent socket.
    fn snapshot(&self, entity_radius: i32) -> CtlResult<TickSnapshot> {
        let state = self.state()?;
        let (slots, armor, offhand) = self.inventory().unwrap_or_default();
        let entities = self.entities(entity_radius).unwrap_or_default();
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
        let mut map = HashMap::new();
        if let Some(arr) = v.get("blocks").and_then(Value::as_array) {
            for row in arr {
                if let Some(r) = row.as_array() {
                    if r.len() >= 4 {
                        if let (Some(x), Some(y), Some(z), Some(raw)) =
                            (r[0].as_i64(), r[1].as_i64(), r[2].as_i64(), r[3].as_str())
                        {
                            map.insert(
                                BlockPos::new(x as i32, y as i32, z as i32),
                                raw.to_string(),
                            );
                        }
                    }
                }
            }
        }
        Ok(map)
    }

    fn block(&self, pos: BlockPos) -> CtlResult<String> {
        let (x, y, z) = (pos.x.to_string(), pos.y.to_string(), pos.z.to_string());
        let v = self.run_raw(&["getblock", &x, &y, &z])?;
        let raw = v
            .get("block")
            .or_else(|| v.get("state"))
            .and_then(Value::as_str)
            .unwrap_or("air");
        Ok(clean_block_name(raw).to_string())
    }

    fn find_block(&self, block: &str, radius: i32) -> CtlResult<Vec<BlockPos>> {
        let r = radius.to_string();
        let v = self.run_raw(&["find-block", block, "--radius", &r])?;
        let mut out = Vec::new();
        if let Some(arr) = v.get("blocks").and_then(Value::as_array) {
            for item in arr {
                if let Some(pos) = item.get("pos").and_then(Value::as_array) {
                    if pos.len() >= 3 {
                        if let (Some(x), Some(y), Some(z)) =
                            (pos[0].as_i64(), pos[1].as_i64(), pos[2].as_i64())
                        {
                            out.push(BlockPos::new(x as i32, y as i32, z as i32));
                        }
                    }
                }
            }
        }
        Ok(out)
    }

    fn sky_light(&self, pos: BlockPos) -> CtlResult<i32> {
        let (x, y, z) = (pos.x.to_string(), pos.y.to_string(), pos.z.to_string());
        let v = self.run_raw(&["light", &x, &y, &z])?;
        Ok(v.get("sky").and_then(Value::as_i64).unwrap_or(0) as i32)
    }

    fn goto(&self, pos: BlockPos, near: f64, sprint: bool, timeout_s: u64) -> CtlResult<Value> {
        let (x, y, z) = (pos.x.to_string(), pos.y.to_string(), pos.z.to_string());
        let n = format!("{near:.2}");
        let t = timeout_s.to_string();
        let mut args = vec!["goto", &x, &y, &z, "--near", &n, "--timeout", &t];
        if sprint {
            args.push("--sprint");
        }
        self.run_raw(&args)
    }

    fn stop(&self) -> CtlResult<()> {
        let _ = self.run_raw(&["stop"]);
        Ok(())
    }

    fn look(&self, yaw: f64, pitch: f64) -> CtlResult<()> {
        let (y, p) = (format!("{yaw:.2}"), format!("{pitch:.2}"));
        let _ = self.run_raw(&["look", &y, &p])?;
        Ok(())
    }

    fn look_at(&self, x: f64, y: f64, z: f64) -> CtlResult<()> {
        let (xs, ys, zs) = (format!("{x:.2}"), format!("{y:.2}"), format!("{z:.2}"));
        let _ = self.run_raw(&["look-at", &xs, &ys, &zs])?;
        Ok(())
    }

    fn break_block(&self, pos: BlockPos, timeout_s: u64) -> CtlResult<Value> {
        let (x, y, z, t) = (
            pos.x.to_string(),
            pos.y.to_string(),
            pos.z.to_string(),
            timeout_s.to_string(),
        );
        self.run_raw(&["break", &x, &y, &z, "--timeout", &t])
    }

    fn place(&self, pos: BlockPos, item: Option<&str>, sneak: bool) -> CtlResult<Value> {
        let (x, y, z) = (pos.x.to_string(), pos.y.to_string(), pos.z.to_string());
        let mut args = vec!["place", &x, &y, &z];
        if let Some(it) = item {
            args.push("--item");
            args.push(it);
        }
        if sneak {
            args.push("--sneak");
        }
        self.run_raw(&args)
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
        let _ = self.run_raw(&["close"]);
        Ok(())
    }

    fn respawn(&self) -> CtlResult<()> {
        let _ = self.run_raw(&["respawn"]);
        Ok(())
    }

    fn attack(&self, id: &str) -> CtlResult<()> {
        let _ = self.run_raw(&["attack", id])?;
        Ok(())
    }

    fn hunt(&self, mob: &str, radius: i32) -> CtlResult<Value> {
        let r = radius.to_string();
        self.run_raw(&["hunt", mob, "--radius", &r])
    }

    fn collect(&self, radius: i32) -> CtlResult<()> {
        let r = radius.to_string();
        let _ = self.run_raw(&["collect", "--radius", &r]);
        Ok(())
    }

    fn command(&self, cmd: &str) -> CtlResult<Value> {
        self.run_raw(&["command", cmd])
    }
}

/// Deterministic mock client for unit-testing reflexes, actions, and FSM transitions offline.
#[derive(Default)]
pub struct MockClient {
    pub responses: Mutex<HashMap<String, Value>>,
    pub commands: Mutex<Vec<String>>,
}

impl MockClient {
    pub fn set_response(&self, cmd: &str, val: Value) {
        if let Ok(mut g) = self.responses.lock() {
            g.insert(cmd.to_string(), val);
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
        if let Ok(g) = self.responses.lock() {
            if let Some(v) = g.get(&joined) {
                return Ok(v.clone());
            }
            if let Some(first) = args.first().and_then(|k| g.get(*k)) {
                return Ok(first.clone());
            }
        }
        Ok(serde_json::json!({ "ok": true }))
    }
}
