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

fn run_status(sock: &HorizonSocket) -> Result<(), String> {
    let mut bb = Blackboard::new(true, 8.0);
    bb.refresh(sock).map_err(|e| e.0)?;
    let st = &bb.snap.state;
    let stage = select_stage(&bb);
    println!(
        "STAGE={} DIM={} POS=[{},{},{}] HP={:.1}/20 FOOD={}/20 AIR={}/300 HELD={} FREE_SLOTS={}",
        stage.label(),
        st.dimension,
        st.block_pos.x,
        st.block_pos.y,
        st.block_pos.z,
        st.health,
        st.food,
        st.air,
        st.held.as_deref().unwrap_or("none"),
        bb.free_slots()
    );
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
