//! Optional, cooldown-gated Gemini Flash-Lite tactical advisor (`~/.config/minebrain/gemini.env`).
//!
//! Never runs in the 20 Hz reflex hot path; only consulted asynchronously/rarely (>= 20s cooldown)
//! when the agent stalls in place so rate limits on free AI Studio keys are respected.

use crate::blackboard::Blackboard;
use crate::trace;
use serde_json::json;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

static KEY_IDX: AtomicUsize = AtomicUsize::new(0);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Advice {
    Reposition,
    BreakPeek,
    RetreatHeal,
    Continue,
}

fn load_keys() -> Vec<String> {
    let mut keys = Vec::new();
    if let Ok(k) = std::env::var("GEMINI_API_KEY") {
        let t = k.trim();
        if !t.is_empty() {
            keys.push(t.to_string());
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        let path = std::path::PathBuf::from(home).join(".config/minebrain/gemini.env");
        if let Ok(raw) = std::fs::read_to_string(path) {
            for line in raw.lines() {
                let t = line.trim();
                if t.is_empty() || t.starts_with('#') {
                    continue;
                }
                let val = t.split_once('=').map_or(t, |(_, v)| v).trim();
                if !val.is_empty() && !keys.iter().any(|k| k == val) {
                    keys.push(val.to_string());
                }
            }
        }
    }
    keys
}

fn persist_decision(bb: &Blackboard, source: &str, model: &str, advice: Advice, raw_reply: &str) {
    let label = match advice {
        Advice::Reposition => "REPOSITION",
        Advice::BreakPeek => "BREAK_PEEK",
        Advice::RetreatHeal => "RETREAT_HEAL",
        Advice::Continue => "CONTINUE",
    };
    let st = &bb.snap.state;
    let line = json!({
        "stage": bb.current_stage,
        "pos": st.block_pos.as_array(),
        "hp": (st.health * 10.0).round() / 10.0,
        "food": st.food,
        "rods": bb.count("blaze_rod"),
        "pearls": bb.count("ender_pearl"),
        "decision": bb.last_decision,
        "advice": label,
        "source": source,
        "model": model,
        "reply": raw_reply,
    });
    trace::emit(bb, "advisor", line.clone());
    if let Ok(home) = std::env::var("HOME") {
        let path = std::path::PathBuf::from(home)
            .join(".local/state/horizon-mine/advisor_decisions.jsonl");
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
        {
            use std::io::Write;
            let _ = writeln!(f, "{line}");
        }
    }
}

fn offline_fallback(bb: &Blackboard) -> Advice {
    if bb.snap.state.health < 12.0 {
        Advice::RetreatHeal
    } else if bb.last_decision.contains("peek") || bb.last_decision.contains("standoff") {
        Advice::BreakPeek
    } else {
        Advice::Reposition
    }
}

/// Consult Gemini Flash-Lite on a stall (strictly cooldown-gated and 2s timeout),
/// always persisting the chosen decision locally so offline runs still know what to do.
pub fn consult_on_stall(bb: &mut Blackboard, last_call: &mut Option<Instant>) -> Advice {
    if last_call.is_some_and(|t| t.elapsed() < Duration::from_secs(20)) {
        return Advice::Continue;
    }
    *last_call = Some(Instant::now());
    let keys = load_keys();
    if keys.is_empty() {
        let adv = offline_fallback(bb);
        persist_decision(bb, "offline_no_key", "local", adv, "");
        return adv;
    }

    let model = std::env::var("MINEBRAIN_GEMINI_MODEL")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "gemini-2.5-flash-lite".to_string());

    let st = &bb.snap.state;
    let hostiles = trace::nearest_hostiles_json(bb, 16.0, 3);
    let prompt = format!(
        "Minecraft AI stalled 16s. Stage={} Pos={:?} HP={:.1} Food={} Shield={} Rods={} Pearls={} Decision={} Hostiles={}. If HP>=15 and los=false, prefer BREAK_PEEK or REPOSITION (not CONTINUE). Reply ONE word: REPOSITION, BREAK_PEEK, RETREAT_HEAL, or CONTINUE.",
        bb.current_stage,
        st.block_pos.as_array(),
        st.health,
        st.food,
        bb.shield_held,
        bb.count("blaze_rod"),
        bb.count("ender_pearl"),
        bb.last_decision,
        serde_json::Value::Array(hostiles),
    );
    let body = json!({
        "contents": [{ "parts": [{ "text": prompt }] }],
        "generationConfig": { "maxOutputTokens": 8, "temperature": 0.0 }
    })
    .to_string();

    let start = KEY_IDX.fetch_add(1, Ordering::Relaxed);
    for offset in 0..keys.len() {
        let idx = (start + offset) % keys.len();
        let url = format!(
            "https://generativelanguage.googleapis.com/v1beta/models/{model}:generateContent?key={}",
            keys[idx]
        );
        let Ok(out) = Command::new("curl")
            .args([
                "-sS",
                "--max-time",
                "2",
                "-H",
                "Content-Type: application/json",
                "-d",
                &body,
                &url,
            ])
            .output()
        else {
            continue;
        };
        if !out.status.success() {
            continue;
        }
        let Ok(v) = serde_json::from_slice::<serde_json::Value>(&out.stdout) else {
            continue;
        };
        if v.get("error").is_some() {
            KEY_IDX.store((idx + 1) % keys.len(), Ordering::Relaxed);
            continue;
        }
        let text = v["candidates"][0]["content"]["parts"][0]["text"]
            .as_str()
            .unwrap_or("")
            .trim()
            .to_uppercase();
        let advice = if text.contains("REPOSITION") {
            Advice::Reposition
        } else if text.contains("BREAK_PEEK") {
            Advice::BreakPeek
        } else if text.contains("RETREAT_HEAL") {
            Advice::RetreatHeal
        } else {
            Advice::Continue
        };
        persist_decision(bb, "gemini", &model, advice, &text);
        return advice;
    }
    let adv = offline_fallback(bb);
    persist_decision(bb, "offline_fallback", &model, adv, "");
    adv
}
