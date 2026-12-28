//! Horizon JSON response parsers (`state`, `inventory`, `entities`).

use crate::types::{
    BlockPos, CtlError, CtlResult, EntityInfo, InventoryData, InventorySlot, PlayerState,
    strip_mc_prefix,
};
use serde_json::Value;

pub fn parse_state(v: &Value) -> CtlResult<PlayerState> {
    if let Some(err) = v.get("error").and_then(Value::as_str) {
        return Err(CtlError(err.to_string()));
    }
    let p = v.get("player").unwrap_or(v);
    let pos = p
        .get("position")
        .or_else(|| p.get("pos"))
        .and_then(Value::as_array)
        .filter(|a| a.len() >= 3)
        .map(|a| {
            (
                a[0].as_f64().unwrap_or(0.0),
                a[1].as_f64().unwrap_or(64.0),
                a[2].as_f64().unwrap_or(0.0),
            )
        })
        .unwrap_or((0.0, 64.0, 0.0));
    let block_pos = p
        .get("block_pos")
        .and_then(Value::as_array)
        .filter(|a| a.len() >= 3)
        .map(|a| {
            BlockPos::new(
                a[0].as_i64().unwrap_or(0) as i32,
                a[1].as_i64().unwrap_or(64) as i32,
                a[2].as_i64().unwrap_or(0) as i32,
            )
        })
        .unwrap_or_else(|| BlockPos::from_f64(pos.0, pos.1, pos.2));
    let vel = p
        .get("velocity")
        .or_else(|| p.get("vel"))
        .and_then(Value::as_array)
        .filter(|a| a.len() >= 3)
        .map(|a| {
            (
                a[0].as_f64().unwrap_or(0.0),
                a[1].as_f64().unwrap_or(0.0),
                a[2].as_f64().unwrap_or(0.0),
            )
        })
        .unwrap_or((0.0, 0.0, 0.0));
    let held = v
        .get("held")
        .and_then(|h| h.get("item").or(Some(h)))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty() && *s != "air" && *s != "minecraft:air")
        .map(|s| strip_mc_prefix(s).to_string());
    let world_name = v
        .get("world")
        .and_then(|w| w.get("name").or(Some(w)))
        .and_then(Value::as_str)
        .unwrap_or("default")
        .to_string();
    Ok(PlayerState {
        health: p.get("health").and_then(Value::as_f64).unwrap_or(20.0),
        food: p.get("food").and_then(Value::as_i64).unwrap_or(20) as i32,
        air: p.get("air").and_then(Value::as_i64).unwrap_or(300) as i32,
        pos,
        vel,
        block_pos,
        yaw: p.get("yaw").and_then(Value::as_f64).unwrap_or(0.0),
        pitch: p.get("pitch").and_then(Value::as_f64).unwrap_or(0.0),
        on_ground: p.get("on_ground").and_then(Value::as_bool).unwrap_or(true),
        dimension: v
            .get("dimension")
            .and_then(Value::as_str)
            .unwrap_or("minecraft:overworld")
            .to_string(),
        world_name,
        screen: v
            .get("screen")
            .and_then(Value::as_str)
            .unwrap_or("playing")
            .to_string(),
        held,
        selected: v.get("selected").and_then(Value::as_i64).unwrap_or(0) as i32,
        busy: v.get("busy").and_then(Value::as_str).map(str::to_string),
        mining: v.get("mining").is_some_and(|m| !m.is_null()),
        using_slot: v
            .get("using")
            .and_then(|u| u.get("slot"))
            .and_then(Value::as_i64)
            .map(|s| s as i32),
        using_ticks: v
            .get("using")
            .and_then(|u| u.get("ticks"))
            .and_then(Value::as_u64)
            .unwrap_or(0) as u32,
        shield_cooldown: p
            .get("shield_cooldown")
            .and_then(Value::as_u64)
            .unwrap_or(0) as u32,
        user_takeover_active: v.get("input").is_some_and(|inp| {
            inp.get("last_origin").and_then(Value::as_str) == Some("user")
                && inp
                    .get("last_user_age_s")
                    .and_then(Value::as_f64)
                    .is_some_and(|age| age < 2.0)
        }),
        has_night_vision: p
            .get("effects")
            .and_then(Value::as_array)
            .is_some_and(|arr| {
                arr.iter().any(|e| {
                    e.get("id")
                        .and_then(Value::as_str)
                        .is_some_and(|id| id.contains("night_vision"))
                })
            }),
        time_of_day: v
            .get("time")
            .and_then(|t| {
                t.get("time_of_day")
                    .or_else(|| t.get("day_time"))
                    .or(Some(t))
            })
            .and_then(Value::as_i64)
            .unwrap_or(1000),
    })
}

pub fn parse_inventory(v: &Value) -> CtlResult<InventoryData> {
    let mut slots = Vec::new();
    for key in ["hotbar", "main", "slots", "inventory"] {
        if let Some(arr) = v.get(key).and_then(Value::as_array) {
            for s in arr {
                let Some(slot) = s.get("slot").and_then(Value::as_i64) else {
                    continue;
                };
                let Some(item) = s.get("item").and_then(Value::as_str) else {
                    continue;
                };
                if item.is_empty() || item == "air" || item == "minecraft:air" {
                    continue;
                }
                let count = s.get("count").and_then(Value::as_i64).unwrap_or(1) as i32;
                let damage = s.get("damage").and_then(Value::as_i64).unwrap_or(0) as i32;
                slots.push(InventorySlot {
                    slot: slot as i32,
                    item: strip_mc_prefix(item).to_string(),
                    count,
                    damage,
                });
            }
        }
    }
    let mut armor = Vec::new();
    if let Some(arr) = v.get("armor").and_then(Value::as_array) {
        for s in arr {
            let sid = s.get("slot").and_then(Value::as_i64).unwrap_or(560) as i32;
            let item = s
                .get("item")
                .and_then(Value::as_str)
                .map(|x| strip_mc_prefix(x).to_string());
            if let Some(ref it) = item {
                slots.push(InventorySlot {
                    slot: sid,
                    item: it.clone(),
                    count: 1,
                    damage: 0,
                });
            }
            armor.push((sid, item));
        }
    }
    let offhand = v
        .get("offhand")
        .and_then(|o| o.get("item").or(Some(o)))
        .and_then(Value::as_str)
        .map(|x| strip_mc_prefix(x).to_string());
    if let Some(ref oh) = offhand {
        slots.push(InventorySlot {
            slot: 564,
            item: oh.clone(),
            count: 1,
            damage: 0,
        });
    }
    Ok((slots, armor, offhand))
}

pub fn parse_entities(v: &Value) -> CtlResult<Vec<EntityInfo>> {
    let mut out = Vec::new();
    if let Some(arr) = v.get("entities").and_then(Value::as_array) {
        for e in arr {
            let id = e
                .get("id")
                .and_then(|x| {
                    x.as_i64()
                        .map(|n| n.to_string())
                        .or_else(|| x.as_str().map(str::to_string))
                })
                .unwrap_or_default();
            let kind = e
                .get("kind")
                .and_then(Value::as_str)
                .unwrap_or("mob")
                .to_string();
            let raw_type = if kind == "item" {
                e.get("item")
                    .and_then(|o| o.get("item"))
                    .and_then(Value::as_str)
                    .or_else(|| e.get("type").and_then(Value::as_str))
                    .unwrap_or("item")
            } else {
                e.get("type").and_then(Value::as_str).unwrap_or("")
            };
            let mob_type = strip_mc_prefix(raw_type).to_string();
            let pos = e
                .get("pos")
                .and_then(Value::as_array)
                .filter(|a| a.len() >= 3)
                .map(|a| {
                    (
                        a[0].as_f64().unwrap_or(0.0),
                        a[1].as_f64().unwrap_or(0.0),
                        a[2].as_f64().unwrap_or(0.0),
                    )
                })
                .unwrap_or((0.0, 0.0, 0.0));
            let distance = e.get("distance").and_then(Value::as_f64).unwrap_or(999.0);
            let health = e.get("health").and_then(Value::as_f64).unwrap_or(20.0);
            out.push(EntityInfo {
                id,
                kind,
                mob_type,
                pos,
                distance,
                health,
            });
        }
    }
    Ok(out)
}
