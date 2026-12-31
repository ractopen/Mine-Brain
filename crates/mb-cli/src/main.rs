//! Terminal CLI & TUI for Mine-Brain (`minebrain`).
//!
//! Subcommands:
//! - `minebrain tui [--no-locate] [--llm]` — interactive terminal TUI (single-key toggles)
//! - `minebrain run [--no-locate] [--llm] [--tick-ms 50]` — run 20 Hz autonomous engine
//! - `minebrain run-chain [stage]` — compatibility alias for `run`
//! - `minebrain status` — print live Blackboard + FSM stage summary over persistent socket
//! - `minebrain bench [count]` — benchmark persistent Unix/TCP socket latency
//! - `minebrain recover` — run native sprint-avoidance death loot recovery
//! - `minebrain snapshot [world]` — save manual world snapshot
//! - `minebrain rollback [world]` — rollback world to last manual snapshot
//! - `minebrain update [--check]` — update `minebrain` from latest GitHub Release

mod snapshot;
mod tui;
mod update;

use mb_brain::stages_early::select_stage;
use mb_brain::stages_nether::step_recover_loot;
use mb_brain::{Blackboard, BrainConfig, BrainEngine};
use mb_protocol::client::HorizonClient;
use mb_protocol::socket::HorizonSocket;
use std::process::ExitCode;
use std::time::Instant;

fn print_usage() {
    eprintln!("minebrain v0.5.0 (Horizon-Native autonomous TUI/CLI)");
    eprintln!("Usage:");
    eprintln!("  minebrain tui [--no-locate] [--llm]");
    eprintln!("  minebrain run [--no-locate] [--llm] [--tick-ms N]");
    eprintln!("  minebrain run-chain [stage]");
    eprintln!("  minebrain status");
    eprintln!("  minebrain bench [count]");
    eprintln!("  minebrain recover");
    eprintln!("  minebrain snapshot [world]");
    eprintln!("  minebrain rollback [world]");
    eprintln!("  minebrain update [--check]");
}

pub(crate) fn format_status_line(bb: &Blackboard) -> String {
    let st = &bb.snap.state;
    let stage = select_stage(bb);
    let takeover = lbl(st.user_takeover_active, "active", "idle");
    let user_age = st
        .last_user_age_s
        .map(|a| format!("{a:.1}s"))
        .unwrap_or_else(|| "none".into());
    let decision = if !bb.last_decision.trim().is_empty() {
        bb.last_decision.trim().replace(['\n', '\r'], " ")
    } else if let Some((bp, blk, dist)) = &st.looking_at_block {
        format!("look:{blk}@{},{},{}({dist:.1}m)", bp.x, bp.y, bp.z)
    } else if let Some((ent, dist)) = &st.looking_at_entity {
        format!("look_ent:{ent}({dist:.1}m)")
    } else if let Some(busy) = &st.busy {
        format!("busy:{busy}")
    } else {
        "none".into()
    };
    let last_evt = if bb.events.last_event_summary.trim().is_empty() {
        "none".into()
    } else {
        bb.events
            .last_event_summary
            .trim()
            .replace(['\n', '\r'], " ")
    };
    format!(
        "STAGE={} DIM={} POS=[{},{},{}] HP={:.1}/20 FOOD={}/20 AIR={}/300 HELD={} FREE_SLOTS={} TAKEOVER={} USER_AGE={} DECISION={} LAST_EVT={}",
        stage.label(),
        st.dimension,
        st.block_pos.x,
        st.block_pos.y,
        st.block_pos.z,
        st.health,
        st.food,
        st.air,
        st.held.as_deref().unwrap_or("none"),
        bb.free_slots(),
        takeover,
        user_age,
        decision,
        last_evt
    )
}

pub(crate) fn lbl(on: bool, a: &'static str, b: &'static str) -> &'static str {
    if on { a } else { b }
}

fn ne(s: &str) -> &str {
    if s.trim().is_empty() { "none" } else { s }
}

pub(crate) fn format_tui_frame(
    ep: &str,
    v: &tui::TuiView,
    logs: &std::collections::VecDeque<String>,
) -> String {
    let mode = lbl(v.running, "RUNNING (20 Hz)", "PAUSED");
    let cheat = lbl(v.cheat, "ON", "OFF");
    let llm = lbl(v.llm, "ON (backup)", "OFF (autonomous)");
    let snap = lbl(v.auto_snap, "ON", "OFF (manual)");
    let age = v
        .user_age_s
        .map_or_else(|| "none".into(), |a| format!("{a:.1}s"));
    let tk = lbl(v.takeover, "ACTIVE", "idle");
    let (dec, evt) = (ne(&v.decision), ne(&v.last_evt));
    let pos = format!("[{},{},{}]", v.pos.x, v.pos.y, v.pos.z);
    let mut out = format!(
        "\x1b[H\x1b[J========================================================================\r\n\
         \x20 MINE-BRAIN TUI  |  Horizon-Native Autonomous Engine (MC 26.4.1+)\r\n\
         ========================================================================\r\n\
         \x20 Socket  : {ep}\r\n  State   : {mode}  |  Stage: {}\r\n\
         \x20 Player  : {}  POS={pos}  HP={:.1}/20  FOOD={}/20  FREE={}\r\n\
         \x20 Takeover: {tk} ({age})  |  Decision: {dec}\r\n  LastEvt : {evt}\r\n\
         \x20 Toggles : [C] Cheat: {cheat:<4}  [L] LLM: {llm}  [A] Auto-Snap: {snap}\r\n\
         ------------------------------------------------------------------------\r\n\
         \x20 Keys: [R] Run/Pause [C] Cheat [L] LLM [A] AutoSnap [K] Snap [B] Rollback [S] Sync [Q] Quit\r\n\
         ------------------------------------------------------------------------\r\n",
        v.stage, v.dim, v.hp, v.food, v.free
    );
    for line in logs {
        out.push_str(&format!("  > {line}\r\n"));
    }
    out
}

fn status_from_client(ctl: &dyn HorizonClient) -> Result<String, String> {
    let mut bb = Blackboard::new(true, 8.0);
    bb.refresh(ctl).map_err(|e| e.0)?;
    Ok(format_status_line(&bb))
}

fn run_status(sock: &HorizonSocket) -> Result<(), String> {
    println!("{}", status_from_client(sock)?);
    Ok(())
}

fn run_bench(sock: &HorizonSocket, count: usize) -> Result<(), String> {
    let mut samples = Vec::with_capacity(count);
    let t_all = Instant::now();
    for _ in 0..count {
        let t0 = Instant::now();
        let _ = sock.state().map_err(|e| e.0)?;
        samples.push(t0.elapsed().as_secs_f64() * 1000.0);
    }
    samples.sort_by(f64::total_cmp);
    let avg = samples.iter().sum::<f64>() / (samples.len().max(1) as f64);
    let p50 = samples.get(samples.len() / 2).copied().unwrap_or(0.0);
    let p95 = samples
        .get((samples.len() * 95) / 100)
        .copied()
        .unwrap_or(0.0);
    println!(
        "bench: {count} persistent socket state() calls in {:.1}ms | avg={avg:.2}ms p50={p50:.2}ms p95={p95:.2}ms",
        t_all.elapsed().as_secs_f64() * 1000.0
    );
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cmd = args.first().map(String::as_str).unwrap_or("run");
    if matches!(cmd, "-h" | "--help" | "help") {
        print_usage();
        return ExitCode::SUCCESS;
    }
    if cmd == "update" {
        let check_only = args.iter().any(|a| a == "--check");
        return match update::run_update(check_only) {
            Ok(Some(tag)) => {
                if check_only {
                    println!(
                        "Update available: {tag} (current v{})",
                        env!("CARGO_PKG_VERSION")
                    );
                }
                ExitCode::SUCCESS
            }
            Ok(None) => {
                println!(
                    "minebrain v{} is already up to date.",
                    env!("CARGO_PKG_VERSION")
                );
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("update error: {e}");
                ExitCode::FAILURE
            }
        };
    }

    let sock = match HorizonSocket::from_env() {
        Ok(s) => s,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::FAILURE;
        }
    };

    let res: Result<(), String> = match cmd {
        "status" => run_status(&sock),
        "bench" => {
            let n = args
                .get(1)
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap_or(20)
                .clamp(1, 500);
            run_bench(&sock, n)
        }
        "recover" => {
            let mut bb = Blackboard::new(true, 8.0);
            bb.refresh(&sock)
                .and_then(|_| step_recover_loot(&sock, &mut bb))
                .map_err(|e| e.0)
        }
        "snapshot" => snapshot::resolve_world(&sock, args.get(1).map(String::as_str))
            .and_then(|w| snapshot::save_snapshot(&sock, &w))
            .map(|dst| println!("Saved snapshot: {}", dst.display())),
        "rollback" => snapshot::resolve_world(&sock, args.get(1).map(String::as_str))
            .and_then(|w| snapshot::rollback_snapshot(&sock, &w).map(|()| w))
            .map(|w| println!("Rolled back and reopened: {w}")),
        "tui" => {
            update::spawn_background_auto_update();
            let mut cfg = BrainConfig::default();
            for a in args.iter().skip(1) {
                match a.as_str() {
                    "--no-locate" | "--legit" => cfg.cheat_locate = false,
                    "--llm" => cfg.enable_llm = true,
                    _ => {}
                }
            }
            tui::run_tui(&sock, cfg)
        }
        "run" | "run-chain" => {
            update::spawn_background_auto_update();
            let mut cfg = BrainConfig::default();
            let mut i = 1;
            while i < args.len() {
                match args[i].as_str() {
                    "--no-locate" | "--legit" => cfg.cheat_locate = false,
                    "--llm" => cfg.enable_llm = true,
                    "--tick-ms" if i + 1 < args.len() => {
                        if let Ok(ms) = args[i + 1].parse::<u64>() {
                            cfg.tick_ms = ms;
                        }
                        i += 1;
                    }
                    _ => {}
                }
                i += 1;
            }
            println!(
                "[Mine-Brain] Persistent socket {:?} | {} Hz loop | cheat_locate={} | llm_backup={}",
                sock.endpoint(),
                1000 / cfg.tick_ms.max(1),
                cfg.cheat_locate,
                cfg.enable_llm
            );
            let mut engine = BrainEngine::new(cfg);
            engine.run(&sock).map(|_| ()).map_err(|e| e.0)
        }
        other => {
            eprintln!("Unknown subcommand '{other}'");
            print_usage();
            Err(format!("unknown subcommand '{other}'"))
        }
    };

    match res {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("minebrain error: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mb_protocol::types::{BlockPos, InventorySlot};

    #[test]
    fn status_line_includes_takeover_and_stage() {
        let mut bb = Blackboard::new(true, 8.0);
        bb.run_state = Default::default();
        bb.run_state_path = std::env::temp_dir().join("mb_cli_status_test_run_state.json");
        bb.snap.state.health = 18.5;
        bb.snap.state.food = 16;
        bb.snap.state.air = 300;
        bb.snap.state.block_pos = BlockPos::new(12, 64, -8);
        bb.snap.state.dimension = "minecraft:overworld".into();
        bb.snap.state.held = Some("diamond_pickaxe".into());
        bb.snap.state.user_takeover_active = true;
        bb.snap.state.last_user_age_s = Some(0.8);
        bb.snap.state.looking_at_block = Some((BlockPos::new(13, 64, -8), "oak_log".into(), 2.1));
        bb.snap.slots.push(InventorySlot {
            slot: 0,
            item: "oak_log".into(),
            count: 4,
            damage: 0,
        });
        bb.events.last_event_summary = "hurt:minecraft:hot_floor:2.0".into();

        let line = format_status_line(&bb);
        assert!(line.contains("STAGE=00_get_wood"), "got: {line}");
        assert!(line.contains("TAKEOVER=active"), "got: {line}");
        assert!(line.contains("USER_AGE=0.8s"), "got: {line}");
        assert!(
            line.contains("LAST_EVT=hurt:minecraft:hot_floor:2.0"),
            "got: {line}"
        );
        assert!(
            line.contains("DECISION=look:oak_log@13,64,-8(2.1m)"),
            "got: {line}"
        );
    }

    #[test]
    fn tui_frame_displays_takeover_decision_and_last_event() {
        let mut bb = Blackboard::new(true, 8.0);
        bb.snap.state.dimension = "minecraft:the_nether".into();
        bb.snap.state.block_pos = mb_protocol::types::BlockPos::new(10, 64, -20);
        bb.snap.state.health = 16.5;
        bb.snap.state.food = 18;
        bb.snap.state.user_takeover_active = true;
        bb.snap.state.last_user_age_s = Some(1.2);
        bb.last_decision = "blaze:shield_walk(d=6.5,n=1)".into();
        bb.events.last_event_summary = "hurt:lava:2.0".into();

        let view = tui::TuiView::from_bb(&bb, true, &BrainConfig::default());
        let logs = std::collections::VecDeque::from(["Engine RUNNING.".into()]);
        let frame = format_tui_frame("Unix(\"/tmp/h.sock\")", &view, &logs);
        assert!(frame.contains("Takeover: ACTIVE (1.2s)"), "{frame}");
        assert!(
            frame.contains("Decision: blaze:shield_walk(d=6.5,n=1)"),
            "{frame}"
        );
        assert!(frame.contains("LastEvt : hurt:lava:2.0"), "{frame}");
        assert!(
            frame.contains("OFF (autonomous)") && frame.contains("OFF (manual)"),
            "{frame}"
        );
    }
}
