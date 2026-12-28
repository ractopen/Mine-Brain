//! Typed Horizon control client trait + deterministic `MockClient` for headless tests.

use crate::parse::{parse_entities, parse_inventory, parse_state};
use crate::types::{
    BlockPos, CtlResult, EntityInfo, InventoryData, InventorySlot, PlayerState, TickSnapshot,
    clean_block_name,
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
        parse_entities(&self.run_raw(&["entities", &r])?)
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
        let v = self.run_raw(&["find-block", block, &r])?;
        let mut out = Vec::new();
        let arr = v
            .get("nearest")
            .or_else(|| v.get("blocks"))
            .and_then(Value::as_array);
        if let Some(arr) = arr {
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

    /// Check open sky above `pos` via a 1x48x1 vertical `blocks` column (returns `15` if clear sky, `0` if roofed).
    fn sky_light(&self, pos: BlockPos) -> CtlResult<i32> {
        let top = BlockPos::new(pos.x, (pos.y + 48).min(200), pos.z);
        let col = self.blocks_box_raw(pos.offset(0, 1, 0), top)?;
        let roofed = col.values().any(|raw| {
            let b = clean_block_name(raw);
            !matches!(b, "" | "air" | "cave_air" | "void_air")
                && !b.ends_with("_leaves")
                && !b.ends_with("_log")
        });
        Ok(if roofed { 0 } else { 15 })
    }

    fn goto(&self, pos: BlockPos, near: f64, sprint: bool, timeout_s: u64) -> CtlResult<Value> {
        let (x, y, z) = (
            format!("{:.2}", pos.x as f64 + 0.5),
            pos.y.to_string(),
            format!("{:.2}", pos.z as f64 + 0.5),
        );
        let n = format!("{near:.2}");
        let t = timeout_s.to_string();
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
        if sneak {
            let _ = self.run_raw(&["key", "shift", "down"]);
        }
        let mut args = vec!["place", &x, &y, &z];
        if let Some(it) = item {
            args.push("--item");
            args.push(it);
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

    /// Parse open menu slot widgets (`ui` command) for crafting/container slot verification.
    fn ui_slots(&self) -> CtlResult<Vec<InventorySlot>> {
        let v = self.run_raw(&["ui"])?;
        let mut out = Vec::new();
        if let Some(widgets) = v.get("widgets").and_then(Value::as_array) {
            for w in widgets {
                let Some(id) = w.get("id").and_then(Value::as_str) else {
                    continue;
                };
                let Some(slot_str) = id.strip_prefix("slot-") else {
                    continue;
                };
                let Ok(slot) = slot_str.parse::<i32>() else {
                    continue;
                };
                let Some(stack) = w.get("stack").and_then(Value::as_object) else {
                    continue;
                };
                let Some(raw_item) = stack.get("item").and_then(Value::as_str) else {
                    continue;
                };
                let count = stack.get("count").and_then(Value::as_i64).unwrap_or(1) as i32;
                out.push(InventorySlot {
                    slot,
                    item: clean_block_name(raw_item).to_string(),
                    count,
                    damage: 0,
                });
            }
        }
        Ok(out)
    }

    fn respawn(&self) -> CtlResult<()> {
        if self.run_raw(&["respawn"]).is_ok() {
            return Ok(());
        }
        let _ = self.run_raw(&["click-button", "Respawn"]);
        // Horizon singleplayer ghost-death recovery: dying while a menu screen closes can leave
        // `health == 0` with `screen == "playing"`, causing `respawn` to fail indefinitely.
        if let Ok(st) = self.state() {
            if st.is_dead() && st.screen == "playing" && !st.world_name.is_empty() {
                let _ = self.run_raw(&["pause"]);
                let _ = self.run_raw(&["click", "save-and-quit-to-title"]);
                std::thread::sleep(std::time::Duration::from_millis(2500));
                let _ = self.run_raw(&["open", &st.world_name]);
                std::thread::sleep(std::time::Duration::from_millis(3500));
                let _ = self.run_raw(&["respawn"]);
            }
        }
        Ok(())
    }

    fn attack(&self, id: &str) -> CtlResult<()> {
        let _ = self.run_raw(&["attack", id])?;
        Ok(())
    }

    /// Native socket hunt: locate nearest reachable `mob` with verified line-of-sight & damage.
    fn hunt(&self, mob: &str, radius: i32) -> CtlResult<Value> {
        let my_y = self.state().map(|s| s.pos.1).unwrap_or(0.0);
        let mut cands: Vec<_> = self
            .entities(radius)?
            .into_iter()
            .filter(|e| e.mob_type == mob)
            .collect();
        cands.sort_by(|a, b| {
            let a_far_y = (a.pos.1 - my_y).abs() > 1.8;
            let b_far_y = (b.pos.1 - my_y).abs() > 1.8;
            a_far_y
                .cmp(&b_far_y)
                .then_with(|| a.distance.total_cmp(&b.distance))
        });
        if cands.is_empty() {
            return Err(crate::types::CtlError(format!(
                "no '{mob}' within {radius}m"
            )));
        }
        let scan_r = radius.max(24);
        for target in cands.into_iter().take(3) {
            let hp0 = target.health;
            let mut last_hp = hp0;
            let tp = BlockPos::from_f64(target.pos.0, target.pos.1, target.pos.2);
            let goto_ok = self.goto(tp, 2.2, true, 6).is_ok();
            let mut dealt = false;
            let mut swung = false;
            let mut blocked = 0u8;
            for _ in 0..5 {
                let cur = self
                    .entities(scan_r)
                    .ok()
                    .and_then(|list| list.into_iter().find(|e| e.id == target.id));
                let Some(m) = cur else {
                    if swung {
                        dealt = true;
                    }
                    break;
                };
                if m.health + 0.1 < last_hp {
                    dealt = true;
                    last_hp = m.health;
                    blocked = 0;
                }
                let cur_y = self.state().map(|s| s.pos.1).unwrap_or(my_y);
                if m.distance > 3.2 || (m.pos.1 - cur_y).abs() > 1.8 {
                    if !goto_ok && !swung {
                        break;
                    }
                    let mp = BlockPos::from_f64(m.pos.0, m.pos.1, m.pos.2);
                    if self.goto(mp, 1.8, true, 3).is_err() {
                        break;
                    }
                    continue;
                }
                let _ = self.look_at(m.pos.0, m.pos.1 + 0.75, m.pos.2);
                // Verify line-of-sight: never swing blindly into a solid wall/pillar blocking the mob!
                let occluded = self.run_raw(&["state"]).ok().is_some_and(|v| {
                    let la = v.get("looking_at");
                    let is_blk =
                        la.and_then(|x| x.get("kind")).and_then(Value::as_str) == Some("block");
                    let bdist = la
                        .and_then(|x| x.get("block"))
                        .and_then(|b| b.get("distance"))
                        .and_then(Value::as_f64)
                        .unwrap_or(99.0);
                    is_blk && bdist + 0.25 < m.distance
                });
                if occluded {
                    blocked += 1;
                    if blocked >= 2 {
                        break;
                    }
                    let mp = BlockPos::from_f64(m.pos.0, m.pos.1, m.pos.2);
                    let _ = self.goto(mp, 1.3, true, 3);
                    continue;
                }
                if self.attack(&target.id).is_ok() {
                    swung = true;
                    let _ = self.run_raw(&["wait", "9"]);
                    let after = self
                        .entities(scan_r)
                        .ok()
                        .and_then(|list| list.into_iter().find(|e| e.id == target.id));
                    match after {
                        None => {
                            dealt = true;
                            break;
                        }
                        Some(am) if am.health + 0.1 < last_hp => {
                            dealt = true;
                            last_hp = am.health;
                            blocked = 0;
                        }
                        _ => {
                            blocked += 1;
                            if blocked >= 2 {
                                break;
                            }
                        }
                    }
                }
            }
            if dealt {
                return Ok(serde_json::json!({ "ok": true, "mob": mob }));
            }
        }
        Err(crate::types::CtlError(format!(
            "'{mob}' unreachable, occluded, or took no damage"
        )))
    }

    /// Native socket drop collector: walks over nearby item entities within `radius`.
    fn collect(&self, radius: i32) -> CtlResult<()> {
        let ents = self.entities(radius).unwrap_or_default();
        for item in ents.into_iter().filter(|e| e.kind == "item").take(6) {
            let p = BlockPos::from_f64(item.pos.0, item.pos.1, item.pos.2);
            let _ = self.goto(p, 0.6, false, 4);
        }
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
