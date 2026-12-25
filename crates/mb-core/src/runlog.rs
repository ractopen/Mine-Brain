//! Structured live telemetry logger for Dragon Run debugging & optimization.
//! Supports `MINEBRAIN_LOG_PATH` (per-instance log file) and `MINEBRAIN_LOG_MODE=incidents`
//! (buffers routine events in memory and writes to disk only on deaths, stalls, or failure loops).

use crate::telemetry::TelemetrySource;
use crate::types::strip_mc_prefix;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

/// Environment variable overriding the JSONL log path.
pub const LOG_PATH_ENV: &str = "MINEBRAIN_LOG_PATH";
/// Environment variable controlling verbosity: `all` (default) or `incidents`.
pub const LOG_MODE_ENV: &str = "MINEBRAIN_LOG_MODE";

const RING_CAP: usize = 5;
static RECENT: Mutex<VecDeque<String>> = Mutex::new(VecDeque::new());

/// Event names always persisted in `incidents` mode.
pub fn is_incident_event(event: &str) -> bool {
    matches!(
        event,
        "player_death"
            | "known_failure_loop"
            | "stalled"
            | "rejected"
            | "timeout"
            | "safety_stop"
            | "portal_failed"
            | "task_error"
            | "auto_unstick"
    )
}

/// True when `MINEBRAIN_LOG_MODE=incidents`.
pub fn incidents_only_mode() -> bool {
    std::env::var(LOG_MODE_ENV)
        .map(|v| v.trim().eq_ignore_ascii_case("incidents"))
        .unwrap_or(false)
}

/// Nearby entity snapshot for combat/danger analysis.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MobSnapshot {
    pub mob: String,
    pub distance: f64,
    pub health: Option<f64>,
    pub hurt_time: Option<i64>,
}

/// Single structured run event written to JSONL for post-run analysis and iteration.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunEvent {
    pub ts_unix: u64,
    pub event: String,
    pub detail: String,
    pub dim: Option<String>,
    pub pos: Option<[i32; 3]>,
    pub hp: Option<f64>,
    pub food: Option<i32>,
    pub held: Option<String>,
    pub screen: Option<String>,
    pub nearby_mobs: Vec<MobSnapshot>,
    pub key_items: Vec<(String, i32)>,
}

pub fn default_log_path() -> PathBuf {
    if let Ok(custom) = std::env::var(LOG_PATH_ENV)
        && !custom.trim().is_empty()
    {
        return PathBuf::from(custom.trim());
    }
    if let Ok(home) = std::env::var("HOME") {
        return PathBuf::from(home).join(".local/state/horizon-mine/run_events.jsonl");
    }
    PathBuf::from("run_events.jsonl")
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn push_breadcrumb(event: &str, detail: &str) {
    if let Ok(mut q) = RECENT.lock() {
        if q.len() >= RING_CAP {
            q.pop_front();
        }
        q.push_back(format!("{event}: {detail}"));
    }
}

fn take_breadcrumbs() -> String {
    let Ok(mut q) = RECENT.lock() else {
        return String::new();
    };
    if q.is_empty() {
        return String::new();
    }
    let joined = q.iter().cloned().collect::<Vec<_>>().join(" -> ");
    q.clear();
    joined
}

/// Capture a live snapshot and append to JSONL (respects `MINEBRAIN_LOG_MODE=incidents`).
pub fn record_event(src: &dyn TelemetrySource, event: &str, detail: impl Into<String>) {
    let detail = detail.into();
    if incidents_only_mode() && !is_incident_event(event) {
        push_breadcrumb(event, &detail);
        return;
    }
    let enriched = if incidents_only_mode() {
        let trail = take_breadcrumbs();
        if trail.is_empty() {
            detail
        } else {
            format!("{detail} | trail=[{trail}]")
        }
    } else {
        detail
    };
    let path = default_log_path();
    let _ = record_event_to(&path, src, event, enriched);
}

pub fn record_event_to(
    path: &Path,
    src: &dyn TelemetrySource,
    event: &str,
    detail: String,
) -> std::io::Result<()> {
    let st = src.state();
    let mut nearby_mobs = Vec::new();
    if let Some(ents) = src.entities(18)
        && let Some(arr) = ents.get("entities").and_then(|x| x.as_array())
    {
        for e in arr {
            if e.get("kind").and_then(|x| x.as_str()) != Some("mob") {
                continue;
            }
            let dist = e.get("distance").and_then(|x| x.as_f64()).unwrap_or(999.0);
            if dist > 16.0 {
                continue;
            }
            let mob = e
                .get("type")
                .and_then(|x| x.as_str())
                .map(strip_mc_prefix)
                .unwrap_or("unknown")
                .to_string();
            let health = e.get("health").and_then(|x| x.as_f64());
            let hurt_time = e.get("hurt_time").and_then(|x| x.as_i64());
            nearby_mobs.push(MobSnapshot {
                mob,
                distance: (dist * 10.0).round() / 10.0,
                health,
                hurt_time,
            });
        }
        nearby_mobs.sort_by(|a, b| {
            a.distance
                .partial_cmp(&b.distance)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        nearby_mobs.truncate(8);
    }

    let mut key_items = Vec::new();
    if let Some(slots) = src.inventory_slots() {
        let mut counts: std::collections::BTreeMap<String, i32> = std::collections::BTreeMap::new();
        for s in slots {
            *counts.entry(s.item).or_insert(0) += s.count;
        }
        for (k, v) in counts {
            if k.ends_with("_log")
                || k.ends_with("_pickaxe")
                || k.ends_with("_sword")
                || matches!(
                    k.as_str(),
                    "cobblestone"
                        | "coal"
                        | "raw_iron"
                        | "iron_ingot"
                        | "diamond"
                        | "obsidian"
                        | "blaze_rod"
                        | "ender_pearl"
                        | "ender_eye"
                        | "water_bucket"
                        | "shield"
                        | "crafting_table"
                        | "furnace"
                )
            {
                key_items.push((k, v));
            }
        }
    }

    let entry = RunEvent {
        ts_unix: unix_now(),
        event: event.to_string(),
        detail,
        dim: st.as_ref().map(|s| s.dimension.clone()),
        pos: st
            .as_ref()
            .map(|s| [s.block_pos.x, s.block_pos.y, s.block_pos.z]),
        hp: st.as_ref().map(|s| (s.health * 10.0).round() / 10.0),
        food: st.as_ref().map(|s| s.food),
        held: st.as_ref().and_then(|s| s.held.clone()),
        screen: st.as_ref().map(|s| s.screen.clone()),
        nearby_mobs,
        key_items,
    };

    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut f = OpenOptions::new().create(true).append(true).open(path)?;
    writeln!(f, "{}", serde_json::to_string(&entry).unwrap_or_default())
}

/// Read the last `limit` events from the telemetry log and format them for human/AI review.
pub fn tail_formatted(path: &Path, limit: usize) -> Vec<String> {
    let Ok(raw) = fs::read_to_string(path) else {
        return Vec::new();
    };
    let lines: Vec<&str> = raw.lines().filter(|l| !l.trim().is_empty()).collect();
    let start = lines.len().saturating_sub(limit);
    lines[start..]
        .iter()
        .filter_map(|line| serde_json::from_str::<RunEvent>(line).ok())
        .map(|ev| {
            let pos = ev
                .pos
                .map(|p| format!("({},{},{})", p[0], p[1], p[2]))
                .unwrap_or_else(|| "(?)".into());
            let hp = ev
                .hp
                .map(|h| format!("{h:.1}"))
                .unwrap_or_else(|| "?".into());
            let food = ev.food.map(|f| f.to_string()).unwrap_or_else(|| "?".into());
            let mobs = if ev.nearby_mobs.is_empty() {
                "none".into()
            } else {
                ev.nearby_mobs
                    .iter()
                    .map(|m| format!("{}@{:.1}m", m.mob, m.distance))
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            format!(
                "[{}] {:<12} | {} | HP={}/20 Food={}/20 | mobs=[{}] | {}",
                ev.ts_unix, ev.event, pos, hp, food, mobs, ev.detail
            )
        })
        .collect()
}
