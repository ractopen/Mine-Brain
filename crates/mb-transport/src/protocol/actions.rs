//! Protocol defaults: movement, interaction, and combat actions.

use crate::trait_ctl::{CtlClient, CtlError, CtlResult};
use mb_core::types::{BlockPos, strip_mc_prefix};
use serde_json::Value;

pub fn look_at<C: CtlClient + ?Sized>(c: &C, x: f64, y: f64, z: f64) -> CtlResult<()> {
    let xs = format!("{x:.3}");
    let ys = format!("{y:.3}");
    let zs = format!("{z:.3}");
    c.run_raw(&["look-at", &xs, &ys, &zs]).map(|_| ())
}

pub fn looking_at<C: CtlClient + ?Sized>(c: &C) -> CtlResult<Option<(BlockPos, String)>> {
    let v = c.run_raw(&["looking-at"])?;
    if v.get("kind").and_then(|x| x.as_str()) != Some("block") {
        return Ok(None);
    }
    let b = v.get("block").unwrap_or(&v);
    let pos = b.get("pos").and_then(|x| x.as_array());
    let name = b
        .get("block")
        .and_then(|x| x.as_str())
        .or_else(|| b.get("state").and_then(|x| x.as_str()))
        .unwrap_or("")
        .split('[')
        .next()
        .unwrap_or("");
    if let Some(p) = pos
        && p.len() >= 3
    {
        return Ok(Some((
            BlockPos {
                x: p[0].as_i64().unwrap_or(0) as i32,
                y: p[1].as_i64().unwrap_or(0) as i32,
                z: p[2].as_i64().unwrap_or(0) as i32,
            },
            strip_mc_prefix(name).to_string(),
        )));
    }
    Ok(None)
}

pub fn stop<C: CtlClient + ?Sized>(c: &C) -> CtlResult<()> {
    c.run_raw(&["stop"]).map(|_| ())
}

pub fn chat<C: CtlClient + ?Sized>(c: &C, message: &str) -> CtlResult<()> {
    c.run_raw(&["chat", message]).map(|_| ())
}

pub fn command<C: CtlClient + ?Sized>(c: &C, cmd: &str) -> CtlResult<Value> {
    let clean = cmd.strip_prefix('/').unwrap_or(cmd);
    c.run_raw(&["command", clean])
}

pub fn messages<C: CtlClient + ?Sized>(c: &C) -> CtlResult<Vec<String>> {
    let v = c.run_raw(&["messages"])?;
    let mut out = Vec::new();
    for key in ["messages", "chat", "system", "styled"] {
        if let Some(arr) = v.get(key).and_then(|x| x.as_array()) {
            for item in arr {
                if let Some(s) = item.as_str() {
                    out.push(s.to_string());
                } else if let Some(s) = item
                    .get("text")
                    .or_else(|| item.get("message"))
                    .and_then(|x| x.as_str())
                {
                    out.push(s.to_string());
                }
            }
        }
    }
    Ok(out)
}

pub fn entities<C: CtlClient + ?Sized>(c: &C, radius: i32) -> CtlResult<Value> {
    let rs = radius.clamp(1, 128).to_string();
    c.run_raw(&["entities", "--radius", &rs])
        .or_else(|_| c.run_raw(&["entities"]))
}

pub fn hunt<C: CtlClient + ?Sized>(c: &C, id_or_mob: &str, timeout_s: u32) -> CtlResult<Value> {
    let target_id = if id_or_mob.chars().all(|c| c.is_ascii_digit()) && !id_or_mob.is_empty() {
        id_or_mob.to_string()
    } else {
        let want = strip_mc_prefix(id_or_mob);
        let ents = c.entities(48)?;
        let found = ents
            .get("entities")
            .and_then(|x| x.as_array())
            .and_then(|arr| {
                arr.iter().find(|e| {
                    let t = e.get("type").and_then(|x| x.as_str()).unwrap_or("");
                    strip_mc_prefix(t) == want
                })
            })
            .and_then(|e| {
                e.get("id").and_then(|x| {
                    x.as_i64()
                        .map(|n| n.to_string())
                        .or_else(|| x.as_str().map(str::to_string))
                })
            });
        let Some(id) = found else {
            return Err(CtlError(format!("No nearby '{want}' entity found to hunt")));
        };
        id
    };
    let ts = timeout_s.to_string();
    c.run_raw(&["hunt", &target_id, "--timeout", &ts])
}

pub fn use_item<C: CtlClient + ?Sized>(c: &C) -> CtlResult<()> {
    c.run_raw(&["use-item"]).map(|_| ())
}

pub fn interact<C: CtlClient + ?Sized>(c: &C, pos: BlockPos) -> CtlResult<()> {
    let xs = pos.x.to_string();
    let ys = pos.y.to_string();
    let zs = pos.z.to_string();
    c.run_raw(&["interact", &xs, &ys, &zs]).map(|_| ())
}

pub fn screen<C: CtlClient + ?Sized>(c: &C) -> CtlResult<String> {
    let v = c.run_raw(&["screen"])?;
    Ok(v.get("screen")
        .or_else(|| v.get("kind"))
        .and_then(|x| x.as_str())
        .unwrap_or("playing")
        .to_string())
}

pub fn attack<C: CtlClient + ?Sized>(c: &C, entity_id: Option<&str>) -> CtlResult<()> {
    match entity_id {
        Some(id) => c.run_raw(&["attack", id]).map(|_| ()),
        None => c.run_raw(&["attack"]).map(|_| ()),
    }
}

pub fn respawn<C: CtlClient + ?Sized>(c: &C) -> CtlResult<()> {
    c.run_raw(&["respawn"]).map(|_| ())
}
