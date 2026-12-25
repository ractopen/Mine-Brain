//! Protocol defaults: state, inventory, and world queries.

use crate::trait_ctl::{CtlClient, CtlResult, InventoryView};
use mb_core::types::{BlockPos, InventorySlot, PlayerState, remaining_durability, strip_mc_prefix};
use serde_json::Value;
use std::collections::HashMap;

pub fn state<C: CtlClient + ?Sized>(c: &C) -> CtlResult<PlayerState> {
    let v = c.run_raw(&["state"])?;
    let p = v.get("player").unwrap_or(&v);
    let pos_arr = p.get("position").and_then(|x| x.as_array());
    let (px, py, pz) = match pos_arr {
        Some(a) if a.len() >= 3 => (
            a[0].as_f64().unwrap_or(0.0),
            a[1].as_f64().unwrap_or(64.0),
            a[2].as_f64().unwrap_or(0.0),
        ),
        _ => (0.0, 64.0, 0.0),
    };
    Ok(PlayerState {
        health: p.get("health").and_then(|x| x.as_f64()).unwrap_or(20.0),
        food: p.get("food").and_then(|x| x.as_i64()).unwrap_or(20) as i32,
        air: p.get("air").and_then(|x| x.as_i64()).unwrap_or(300) as i32,
        pos: (px, py, pz),
        block_pos: BlockPos::from_f64(px, py, pz),
        yaw: p
            .get("yaw")
            .or_else(|| v.get("yaw"))
            .and_then(|x| x.as_f64())
            .unwrap_or(0.0),
        pitch: p
            .get("pitch")
            .or_else(|| v.get("pitch"))
            .and_then(|x| x.as_f64())
            .unwrap_or(0.0),
        dimension: v
            .get("dimension")
            .and_then(|x| x.as_str())
            .unwrap_or("overworld")
            .to_string(),
        screen: v
            .get("screen")
            .and_then(|x| x.as_str())
            .unwrap_or("playing")
            .to_string(),
        held: v
            .get("held")
            .and_then(|h| h.get("item"))
            .and_then(|x| x.as_str())
            .map(|s| strip_mc_prefix(s).to_string()),
        busy: v.get("busy").and_then(|x| x.as_str()).map(str::to_string),
        mining: v.get("mining").is_some_and(|m| !m.is_null()),
        time_of_day: v
            .get("time")
            .and_then(|t| t.get("time_of_day"))
            .or_else(|| v.get("day_time"))
            .and_then(|x| x.as_i64())
            .unwrap_or(6000),
    })
}

pub fn inventory<C: CtlClient + ?Sized>(c: &C) -> CtlResult<InventoryView> {
    let v = c.run_raw(&["inventory"])?;
    let mut slots = Vec::new();
    for key in ["hotbar", "main"] {
        if let Some(arr) = v.get(key).and_then(|x| x.as_array()) {
            for entry in arr {
                let Some(item_raw) = entry.get("item").and_then(|x| x.as_str()) else {
                    continue;
                };
                let count = entry.get("count").and_then(|x| x.as_i64()).unwrap_or(1) as i32;
                let slot = entry.get("slot").and_then(|x| x.as_i64()).unwrap_or(0) as i32;
                let dmg = entry
                    .get("damage")
                    .and_then(|x| x.as_i64())
                    .map(|d| d as i32);
                let clean = strip_mc_prefix(item_raw).to_string();
                let mut enchants = Vec::new();
                if let Some(earr) = entry.get("enchantments").and_then(|x| x.as_array()) {
                    for e in earr {
                        if let Some(id) = e
                            .get("id")
                            .or_else(|| e.get("name"))
                            .and_then(|x| x.as_str())
                        {
                            let lvl = e
                                .get("level")
                                .or_else(|| e.get("lvl"))
                                .and_then(|x| x.as_i64())
                                .unwrap_or(1) as i32;
                            enchants.push((strip_mc_prefix(id).to_string(), lvl));
                        }
                    }
                }
                slots.push(InventorySlot {
                    slot,
                    remaining_durability: remaining_durability(&clean, dmg),
                    item: clean,
                    count,
                    damage: dmg.unwrap_or(0),
                    enchantments: enchants,
                });
            }
        }
    }
    let mut armor = Vec::new();
    if let Some(arr) = v.get("armor").and_then(|x| x.as_array()) {
        for entry in arr {
            let slot = entry.get("slot").and_then(|x| x.as_i64()).unwrap_or(500) as i32;
            let item = entry
                .get("item")
                .and_then(|x| x.as_str())
                .map(|s| strip_mc_prefix(s).to_string());
            armor.push((slot, item));
        }
    }
    let offhand = v
        .get("offhand")
        .and_then(|o| o.get("item"))
        .and_then(|x| x.as_str())
        .map(|s| strip_mc_prefix(s).to_string());
    Ok((slots, armor, offhand))
}

fn clean_block_name(raw: &str) -> String {
    let base = raw.split('[').next().unwrap_or(raw);
    strip_mc_prefix(base).to_string()
}

pub fn block<C: CtlClient + ?Sized>(c: &C, pos: BlockPos) -> CtlResult<String> {
    let xs = pos.x.to_string();
    let ys = pos.y.to_string();
    let zs = pos.z.to_string();
    let v = c.run_raw(&["block", &xs, &ys, &zs])?;
    let raw = v.get("block").and_then(|x| x.as_str()).unwrap_or("air");
    Ok(clean_block_name(raw))
}

/// Bulk-read all non-air blocks in `[min..=max]` via Horizon's `blocks` command (up to 32,768 blocks/call).
/// Strips both `minecraft:` prefixes and `[prop=val]` blockstate suffixes (e.g. `oak_log[axis=y]` -> `oak_log`).
pub fn blocks_box<C: CtlClient + ?Sized>(
    c: &C,
    min: BlockPos,
    max: BlockPos,
) -> CtlResult<HashMap<BlockPos, String>> {
    let (x1, x2) = (min.x.min(max.x).to_string(), min.x.max(max.x).to_string());
    let (y1, y2) = (min.y.min(max.y).to_string(), min.y.max(max.y).to_string());
    let (z1, z2) = (min.z.min(max.z).to_string(), min.z.max(max.z).to_string());
    let v = c.run_raw(&["blocks", &x1, &y1, &z1, &x2, &y2, &z2])?;
    let mut map = HashMap::new();
    if let Some(arr) = v.get("blocks").and_then(|x| x.as_array()) {
        for entry in arr {
            if let Some(a) = entry.as_array()
                && a.len() >= 4
                && let (Some(x), Some(y), Some(z), Some(raw)) =
                    (a[0].as_i64(), a[1].as_i64(), a[2].as_i64(), a[3].as_str())
            {
                map.insert(
                    BlockPos {
                        x: x as i32,
                        y: y as i32,
                        z: z as i32,
                    },
                    clean_block_name(raw),
                );
            }
        }
    }
    Ok(map)
}

/// Query sky light (`0..=15`) at `pos` via Horizon's `light` command (`15` = full open sky).
pub fn sky_light<C: CtlClient + ?Sized>(c: &C, pos: BlockPos) -> CtlResult<u8> {
    let xs = pos.x.to_string();
    let ys = pos.y.to_string();
    let zs = pos.z.to_string();
    let v = c.run_raw(&["light", &xs, &ys, &zs, &xs, &ys, &zs])?;
    let ch = v
        .get("sky")
        .and_then(|x| x.as_str())
        .and_then(|s| s.chars().next())
        .unwrap_or('0');
    Ok(ch.to_digit(16).unwrap_or(0) as u8)
}

pub fn find_block<C: CtlClient + ?Sized>(
    c: &C,
    name: &str,
    radius: i32,
) -> CtlResult<Vec<BlockPos>> {
    let r = radius.clamp(1, 64).to_string();
    let v = c.run_raw(&["find-block", strip_mc_prefix(name), &r])?;
    let mut out = Vec::new();
    if let Some(arr) = v.get("nearest").and_then(|x| x.as_array()) {
        for item in arr {
            if let Some(p) = item.get("pos").and_then(|x| x.as_array())
                && p.len() >= 3
            {
                out.push(BlockPos {
                    x: p[0].as_i64().unwrap_or(0) as i32,
                    y: p[1].as_i64().unwrap_or(0) as i32,
                    z: p[2].as_i64().unwrap_or(0) as i32,
                });
            }
        }
    }
    Ok(out)
}

pub fn goto<C: CtlClient + ?Sized>(
    c: &C,
    pos: BlockPos,
    near: f64,
    sprint: bool,
    timeout_s: u32,
) -> CtlResult<()> {
    let xs = pos.x.to_string();
    let ys = pos.y.to_string();
    let zs = pos.z.to_string();
    let ns = format!("{near:.2}");
    let ts = timeout_s.to_string();
    let mut args = vec!["goto", &xs, &ys, &zs, "--near", &ns, "--timeout", &ts];
    if sprint {
        args.push("--sprint");
    }
    c.run_raw(&args).map(|_| ())
}

pub fn break_block<C: CtlClient + ?Sized>(c: &C, pos: BlockPos) -> CtlResult<Value> {
    let xs = pos.x.to_string();
    let ys = pos.y.to_string();
    let zs = pos.z.to_string();
    c.run_raw(&["break", &xs, &ys, &zs])
}

pub fn place<C: CtlClient + ?Sized>(
    c: &C,
    pos: BlockPos,
    item: Option<&str>,
    sneak: bool,
) -> CtlResult<()> {
    let xs = pos.x.to_string();
    let ys = pos.y.to_string();
    let zs = pos.z.to_string();
    let mut args = vec!["place", &xs, &ys, &zs];
    if let Some(it) = item {
        args.extend(["--item", strip_mc_prefix(it)]);
    }
    if sneak {
        args.push("--sneak");
    }
    c.run_raw(&args).map(|_| ())
}

pub fn select<C: CtlClient + ?Sized>(c: &C, item_or_slot: &str) -> CtlResult<()> {
    c.run_raw(&["select", strip_mc_prefix(item_or_slot)])
        .map(|_| ())
}

pub fn collect<C: CtlClient + ?Sized>(c: &C, radius: i32) -> CtlResult<Value> {
    let rs = radius.to_string();
    c.run_raw(&["collect", &rs])
}

pub fn open_inventory<C: CtlClient + ?Sized>(c: &C) -> CtlResult<()> {
    c.run_raw(&["open-inventory"]).map(|_| ())
}

pub fn click_slot<C: CtlClient + ?Sized>(
    c: &C,
    slot: i32,
    right: bool,
    shift: bool,
) -> CtlResult<()> {
    let ss = slot.to_string();
    let mut args = vec!["click-slot", &ss];
    if right {
        args.push("right");
    }
    if shift {
        args.push("shift");
    }
    c.run_raw(&args).map(|_| ())
}

pub fn close_screen<C: CtlClient + ?Sized>(c: &C) -> CtlResult<()> {
    c.run_raw(&["close"]).map(|_| ())
}
