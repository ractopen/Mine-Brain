//! Lightweight NDJSON flight recorder (`MINEBRAIN_TRACE_PATH`, or sibling `ws2_trace.jsonl`).
//!
//! Records compact single-line diagnostics (`ts_ms`, `stage`, `pos`, `hp`, `food`, `held`)
//! for `hp_drop`, `reflex`, `nav_stall`/`nav_oscillate`, `break_fail`/`break_ok`, `action`,
//! and 2s/2m `breadcrumb`s so stalls, ping-pong, and combat deaths pinpoint the exact code line.

use crate::blackboard::Blackboard;
use mb_protocol::types::BlockPos;
use serde_json::{Value, json};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_TRACE_BYTES: u64 = 512 * 1024;
const TRACE_HOSTILES: &[&str] = &[
    "zombie",
    "husk",
    "drowned",
    "skeleton",
    "stray",
    "bogged",
    "wither_skeleton",
    "spider",
    "cave_spider",
    "witch",
    "blaze",
    "pillager",
    "vindicator",
    "creeper",
    "ghast",
    "hoglin",
    "piglin_brute",
    "enderman",
    "silverfish",
    "phantom",
];

fn trace_path() -> Option<PathBuf> {
    if let Ok(p) = std::env::var("MINEBRAIN_TRACE_PATH") {
        let t = p.trim();
        if !t.is_empty() {
            return Some(PathBuf::from(t));
        }
    }
    if let Ok(p) = std::env::var("MINEBRAIN_LOG_PATH") {
        let t = p.trim();
        if !t.is_empty() {
            let pb = PathBuf::from(t);
            return Some(pb.with_file_name("ws2_trace.jsonl"));
        }
    }
    None
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub fn nearest_hostiles_json(bb: &Blackboard, max_dist: f64, limit: usize) -> Vec<Value> {
    let mut hits: Vec<_> = bb
        .snap
        .entities
        .iter()
        .filter(|e| TRACE_HOSTILES.contains(&e.mob_type.as_str()) && e.distance <= max_dist)
        .collect();
    hits.sort_by(|a, b| a.distance.total_cmp(&b.distance));
    hits.into_iter()
        .take(limit)
        .map(|e| {
            json!([
                e.mob_type,
                (e.distance * 10.0).round() / 10.0,
                [
                    e.pos.0.floor() as i32,
                    e.pos.1.floor() as i32,
                    e.pos.2.floor() as i32
                ]
            ])
        })
        .collect()
}

/// Append one compact NDJSON trace line, auto-rotating once over 512 KiB.
pub fn emit(bb: &Blackboard, ev: &str, data: Value) {
    let Some(path) = trace_path() else {
        return;
    };
    if fs::metadata(&path).is_ok_and(|m| m.len() > MAX_TRACE_BYTES) {
        let _ = fs::rename(&path, path.with_extension("jsonl.old"));
    }
    let st = &bb.snap.state;
    let line = json!({
        "ts_ms": now_ms(),
        "ev": ev,
        "stage": bb.current_stage,
        "pos": st.block_pos.as_array(),
        "hp": (st.health * 10.0).round() / 10.0,
        "food": st.food,
        "held": st.held,
        "shield": bb.shield_held,
        "d": data,
    })
    .to_string();
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "{line}");
    }
}

pub fn hp_drop(bb: &Blackboard, from_hp: f64, to_hp: f64) {
    emit(
        bb,
        "hp_drop",
        json!({
            "from": (from_hp * 10.0).round() / 10.0,
            "to": (to_hp * 10.0).round() / 10.0,
            "hostiles": nearest_hostiles_json(bb, 20.0, 3),
        }),
    );
}

pub fn reflex(bb: &Blackboard, tag: &str) {
    emit(
        bb,
        "reflex",
        json!({
            "tag": tag,
            "target": nearest_hostiles_json(bb, 20.0, 1).into_iter().next(),
        }),
    );
}

pub fn nav_event(bb: &Blackboard, ev: &str, kind: &str, goal: BlockPos, best_dist2: f64) {
    let cur = bb.snap.state.block_pos;
    emit(
        bb,
        ev,
        json!({
            "kind": kind,
            "goal": goal.as_array(),
            "cur": cur.as_array(),
            "best_d": (best_dist2.sqrt() * 10.0).round() / 10.0,
            "feet": bb.world.name_at(cur),
            "head": bb.world.name_at(cur.offset(0, 1, 0)),
        }),
    );
}

pub fn break_event(bb: &Blackboard, ok: bool, target: BlockPos, blk: &str) {
    let dist = (bb.snap.state.block_pos.dist(target) * 10.0).round() / 10.0;
    emit(
        bb,
        if ok { "break_ok" } else { "break_fail" },
        json!({
            "target": target.as_array(),
            "blk": blk,
            "dist": dist,
            "bad_n": bb.bad_targets.len(),
        }),
    );
}

pub fn action(bb: &Blackboard, kind: &str, detail: &str) {
    emit(bb, "action", json!({ "kind": kind, "detail": detail }));
}

pub fn breadcrumb(bb: &Blackboard, active: &str) {
    emit(
        bb,
        "breadcrumb",
        json!({
            "active": active,
            "decision": bb.last_decision,
            "rods": bb.count("blaze_rod"),
            "pearls": bb.count("ender_pearl"),
            "eyes": bb.count("ender_eye"),
            "hostile": nearest_hostiles_json(bb, 20.0, 1).into_iter().next(),
        }),
    );
}
