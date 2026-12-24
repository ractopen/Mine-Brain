//! Extra commands: `bench`, `deaths`, and `mcp`.

use crate::ctx::Ctx;
use mb_ai::ctl::CtlClient;
use mb_core::runlog::{RunEvent, default_log_path};
use mb_transport::McpHttp;
use std::time::Instant;

/// Measure `state` round-trip latency over the active backend.
pub fn cmd_bench(cx: &mut Ctx) -> i32 {
    let n: u32 = cx
        .args
        .get(2)
        .and_then(|s| s.parse().ok())
        .unwrap_or(50)
        .clamp(1, 10_000);
    let mut samples = Vec::with_capacity(n as usize);
    for _ in 0..n {
        let t = Instant::now();
        if let Err(e) = cx.ctl.state() {
            eprintln!("bench: state call failed: {e}");
            return 1;
        }
        samples.push(t.elapsed().as_secs_f64() * 1000.0);
    }
    samples.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let avg = samples.iter().sum::<f64>() / samples.len() as f64;
    let p95 = samples[(samples.len() * 95 / 100).min(samples.len() - 1)];
    println!(
        "bench: {n} calls  avg={avg:.2}ms  min={:.2}ms  p95={p95:.2}ms  max={:.2}ms",
        samples[0],
        samples[samples.len() - 1]
    );
    0
}

/// List recorded player deaths from the run log.
pub fn cmd_deaths(cx: &mut Ctx) -> i32 {
    let limit: usize = cx.args.get(2).and_then(|s| s.parse().ok()).unwrap_or(10);
    let raw = std::fs::read_to_string(default_log_path()).unwrap_or_default();
    let deaths: Vec<RunEvent> = raw
        .lines()
        .filter_map(|l| serde_json::from_str::<RunEvent>(l).ok())
        .filter(|e| e.event == "player_death")
        .collect();
    println!("Recorded deaths: {}", deaths.len());
    let skip = deaths.len().saturating_sub(limit);
    for e in &deaths[skip..] {
        let pos = e
            .pos
            .map(|p| format!("({},{},{})", p[0], p[1], p[2]))
            .unwrap_or_else(|| "(?)".into());
        let dim = e.dim.clone().unwrap_or_else(|| "?".into());
        println!("  [{}] {dim} {pos} - {}", e.ts_unix, e.detail);
    }
    0
}

/// `mcp status` probes the MCP server; `mcp tool <name> [json]` calls a tool.
pub fn cmd_mcp(cx: &mut Ctx) -> i32 {
    let client = match McpHttp::from_env() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("mcp: {e}");
            return 1;
        }
    };
    let (name, args) = match cx.args.get(2).map(String::as_str) {
        Some("status") | None => ("getGameState".to_string(), serde_json::json!({})),
        Some("tool") => {
            let Some(name) = cx.args.get(3) else {
                eprintln!("Usage: minebrain mcp tool <name> [json_args]");
                return 2;
            };
            let parsed = match cx.args.get(4) {
                Some(raw) => serde_json::from_str(raw),
                None => Ok(serde_json::json!({})),
            };
            match parsed {
                Ok(v) => (name.clone(), v),
                Err(e) => {
                    eprintln!("mcp: invalid JSON arguments: {e}");
                    return 2;
                }
            }
        }
        Some(_) => {
            eprintln!("Usage: minebrain mcp status | mcp tool <name> [json_args]");
            return 2;
        }
    };
    match client.call_tool(&name, args) {
        Ok(v) => {
            println!("{v}");
            0
        }
        Err(e) => {
            eprintln!("mcp: {e}");
            1
        }
    }
}
