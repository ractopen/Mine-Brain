//! Non-blocking, multi-threaded Gemini Flash-Lite + lookahead tactical advisor.
//!
//! Runs HTTP calls on a background `std::thread` via `mpsc::Receiver` so the 20 Hz reflex loop
//! never blocks for a single millisecond. Evaluates multiple candidate tactical choices with a
//! short-horizon safety/progress lookahead and persists every decision to `advisor_decisions.jsonl`.

use crate::blackboard::Blackboard;
use crate::trace;
use serde_json::{Value, json};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

static KEY_IDX: AtomicUsize = AtomicUsize::new(0);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Advice {
    Reposition,
    BreakPeek,
    RetreatHeal,
    Continue,
}

impl Advice {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Reposition => "REPOSITION",
            Self::BreakPeek => "BREAK_PEEK",
            Self::RetreatHeal => "RETREAT_HEAL",
            Self::Continue => "CONTINUE",
        }
    }
}

pub struct AdvisorOutcome {
    pub advice: Advice,
    pub source: &'static str,
    pub model: String,
    pub raw_reply: String,
    pub lookahead_best: &'static str,
}

pub struct AdvisorHandle {
    pending: Option<Receiver<AdvisorOutcome>>,
    last_call: Option<Instant>,
}

impl Default for AdvisorHandle {
    fn default() -> Self {
        Self::new()
    }
}

impl AdvisorHandle {
    pub fn new() -> Self {
        Self {
            pending: None,
            last_call: None,
        }
    }

    /// Non-blocking poll for any completed background advisor decision.
    pub fn poll(&mut self, bb: &Blackboard) -> Option<Advice> {
        let rx = self.pending.as_ref()?;
        match rx.try_recv() {
            Ok(out) => {
                self.pending = None;
                persist_decision(bb, &out);
                Some(out.advice)
            }
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => {
                self.pending = None;
                None
            }
        }
    }

    /// Spawn a background multi-choice lookahead + Gemini Flash-Lite evaluation if idle and off cooldown.
    pub fn maybe_spawn(&mut self, bb: &Blackboard, stalled: bool) {
        if self.pending.is_some() {
            return;
        }
        let cooldown = if stalled { 16 } else { 28 };
        if self
            .last_call
            .is_some_and(|t| t.elapsed() < Duration::from_secs(cooldown))
        {
            return;
        }
        let hostiles = trace::nearest_hostiles_json(bb, 16.0, 4);
        if !stalled && hostiles.len() < 2 {
            return;
        }
        self.last_call = Some(Instant::now());

        let stage = bb.current_stage;
        let pos = bb.snap.state.block_pos.as_array();
        let hp = bb.snap.state.health;
        let food = bb.snap.state.food;
        let shield = bb.shield_held;
        let rods = bb.count("blaze_rod");
        let pearls = bb.count("ender_pearl");
        let decision = bb.last_decision.clone();
        let lookahead = score_lookahead(hp, food, hostiles.len(), &decision, stalled);

        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        std::thread::spawn(move || {
            let outcome = evaluate_async(
                stage, pos, hp, food, shield, rods, pearls, &decision, &hostiles, lookahead,
            );
            let _ = tx.send(outcome);
        });
    }
}

/// Multi-choice future-state lookahead scorer (predicts 5s HP/progress utility of each action).
fn score_lookahead(hp: f64, food: i32, hostile_n: usize, decision: &str, stalled: bool) -> Advice {
    let mut scores = [
        (Advice::RetreatHeal, 0.0_f64),
        (Advice::BreakPeek, 0.0_f64),
        (Advice::Reposition, 0.0_f64),
        (Advice::Continue, 0.0_f64),
    ];
    // 1. RetreatHeal: high utility when HP < 13 or outnumbered + hurt.
    scores[0].1 += if hp < 10.0 {
        9.0
    } else if hp < 14.0 && hostile_n >= 2 {
        6.5
    } else {
        1.0
    };
    if food < 18 {
        scores[0].1 += 2.0;
    }
    // 2. BreakPeek: high utility when healthy behind cover/peek_wall or standoff.
    if hp >= 14.0 && (decision.contains("peek") || decision.contains("los=false")) {
        scores[1].1 += 7.5;
    }
    // 3. Reposition: high utility when stalled or crowded (3+ hostiles).
    if stalled {
        scores[2].1 += 6.0;
    }
    if hostile_n >= 3 && hp >= 10.0 {
        scores[2].1 += 3.5;
    }
    // 4. Continue: only good when not stalled and actively fighting 1-2 mobs at high HP.
    if !stalled && hp >= 15.0 && hostile_n <= 2 {
        scores[3].1 += 7.0;
    }
    scores
        .into_iter()
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .map_or(Advice::Continue, |(a, _)| a)
}

#[allow(clippy::too_many_arguments)]
fn evaluate_async(
    stage: &'static str,
    pos: [i32; 3],
    hp: f64,
    food: i32,
    shield: bool,
    rods: i32,
    pearls: i32,
    decision: &str,
    hostiles: &[Value],
    lookahead: Advice,
) -> AdvisorOutcome {
    let keys = load_keys();
    let model = std::env::var("MINEBRAIN_GEMINI_MODEL")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "gemini-2.5-flash-lite".to_string());
    if keys.is_empty() {
        return AdvisorOutcome {
            advice: lookahead,
            source: "offline_lookahead",
            model: "local".to_string(),
            raw_reply: String::new(),
            lookahead_best: lookahead.as_str(),
        };
    }

    let prompt = format!(
        "Minecraft AI multi-choice lookahead. Stage={stage} Pos={pos:?} HP={hp:.1} Food={food} Shield={shield} Rods={rods} Pearls={pearls} Decision={decision} Hostiles={} LocalBest={}. Pick the best next 5s action (REPOSITION, BREAK_PEEK, RETREAT_HEAL, or CONTINUE). Reply ONE word only.",
        Value::Array(hostiles.to_vec()),
        lookahead.as_str(),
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
        let Ok(v) = serde_json::from_slice::<Value>(&out.stdout) else {
            continue;
        };
        if v.get("error").is_some() {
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
        } else if text.contains("CONTINUE") {
            Advice::Continue
        } else {
            lookahead
        };
        return AdvisorOutcome {
            advice,
            source: "gemini",
            model,
            raw_reply: text,
            lookahead_best: lookahead.as_str(),
        };
    }
    AdvisorOutcome {
        advice: lookahead,
        source: "offline_lookahead",
        model,
        raw_reply: String::new(),
        lookahead_best: lookahead.as_str(),
    }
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

fn persist_decision(bb: &Blackboard, out: &AdvisorOutcome) {
    let st = &bb.snap.state;
    let line = json!({
        "stage": bb.current_stage,
        "pos": st.block_pos.as_array(),
        "hp": (st.health * 10.0).round() / 10.0,
        "food": st.food,
        "rods": bb.count("blaze_rod"),
        "pearls": bb.count("ender_pearl"),
        "decision": bb.last_decision,
        "advice": out.advice.as_str(),
        "lookahead": out.lookahead_best,
        "source": out.source,
        "model": out.model,
        "reply": out.raw_reply,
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
