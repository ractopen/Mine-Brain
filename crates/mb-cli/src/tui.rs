//! Clean, flat, zero-dependency Terminal TUI for Mine-Brain (`minebrain tui`).
//!
//! Single-screen layout with direct 1-key toggles (no nested menus):
//! - `[R]` Start / Pause 20 Hz autonomous engine
//! - `[C]` Toggle Cheat Locate (`ON` / `OFF`)
//! - `[L]` Toggle LLM Backup (`OFF` by default / `ON` fallback)
//! - `[A]` Toggle Auto-Snapshot (`OFF` by default / `ON`)
//! - `[K]` Save manual snapshot now
//! - `[B]` Rollback to last manual snapshot
//! - `[S]` Refresh live status snapshot
//! - `[Q]` Quit cleanly (releasing all held keys)

use crate::snapshot;

use mb_brain::stages_early::select_stage;
use mb_brain::{Blackboard, BrainConfig, BrainEngine};
use mb_protocol::client::HorizonClient;
use mb_protocol::input::InputController;
use mb_protocol::socket::HorizonSocket;
use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::process::Command;
use std::time::{Duration, Instant};

struct RawTermGuard;

impl RawTermGuard {
    fn enter() -> Option<Self> {
        let ok = Command::new("stty")
            .args(["-icanon", "-echo", "min", "0", "time", "0"])
            .status()
            .is_ok_and(|s| s.success());
        if ok {
            print!("\x1b[?25l\x1b[2J");
            let _ = io::stdout().flush();
            Some(Self)
        } else {
            None
        }
    }
}

impl Drop for RawTermGuard {
    fn drop(&mut self) {
        let _ = Command::new("stty").args(["icanon", "echo"]).status();
        println!("\x1b[?25h\x1b[0m");
        let _ = io::stdout().flush();
    }
}

fn push_log(logs: &mut VecDeque<String>, msg: impl Into<String>) {
    if logs.len() >= 8 {
        logs.pop_front();
    }
    logs.push_back(msg.into());
}

pub fn run_tui(sock: &HorizonSocket, mut cfg: BrainConfig) -> Result<(), String> {
    let _guard = RawTermGuard::enter();
    let mut engine = BrainEngine::new(cfg.clone());
    let mut input = InputController::new();
    let mut running = false;
    let mut logs: VecDeque<String> = VecDeque::with_capacity(8);
    push_log(
        &mut logs,
        "TUI ready. Press [R] to start autonomous 20 Hz loop.",
    );

    let mut stdin = io::stdin();
    let mut buf = [0u8; 8];
    let mut last_draw = Instant::now() - Duration::from_secs(1);

    loop {
        if let Ok(n) = stdin.read(&mut buf) {
            for &b in &buf[..n] {
                match b as char {
                    'q' | 'Q' | '\x03' => {
                        input.release_all(sock);
                        return Ok(());
                    }
                    'r' | 'R' => {
                        running = !running;
                        if !running {
                            input.release_all(sock);
                            let _ = sock.stop();
                            push_log(&mut logs, "Engine PAUSED (keys released).");
                        } else {
                            push_log(&mut logs, "Engine RUNNING (20 Hz autonomous).");
                        }
                        last_draw = Instant::now() - Duration::from_secs(1);
                    }
                    'c' | 'C' => {
                        cfg.cheat_locate = !cfg.cheat_locate;
                        engine.cfg.cheat_locate = cfg.cheat_locate;
                        engine.bb.cheat_locate = cfg.cheat_locate;
                        push_log(
                            &mut logs,
                            format!(
                                "Cheat Locate: {}",
                                if cfg.cheat_locate { "ON" } else { "OFF" }
                            ),
                        );
                        last_draw = Instant::now() - Duration::from_secs(1);
                    }
                    'l' | 'L' => {
                        cfg.enable_llm = !cfg.enable_llm;
                        engine.cfg.enable_llm = cfg.enable_llm;
                        push_log(
                            &mut logs,
                            format!(
                                "LLM Backup: {}",
                                if cfg.enable_llm {
                                    "ON (fallback)"
                                } else {
                                    "OFF (autonomous)"
                                }
                            ),
                        );
                        last_draw = Instant::now() - Duration::from_secs(1);
                    }
                    'a' | 'A' => {
                        engine.bb.params.auto_checkpoint = !engine.bb.params.auto_checkpoint;
                        push_log(
                            &mut logs,
                            format!(
                                "Auto-Snapshot: {}",
                                if engine.bb.params.auto_checkpoint {
                                    "ON"
                                } else {
                                    "OFF (manual)"
                                }
                            ),
                        );
                        last_draw = Instant::now() - Duration::from_secs(1);
                    }
                    'k' | 'K' => {
                        match snapshot::resolve_world(sock, None)
                            .and_then(|w| snapshot::save_snapshot(sock, &w))
                        {
                            Ok(p) => {
                                push_log(&mut logs, format!("Snapshot saved: {}", p.display()))
                            }
                            Err(e) => push_log(&mut logs, format!("Snapshot err: {e}")),
                        }
                        last_draw = Instant::now() - Duration::from_secs(1);
                    }
                    'b' | 'B' => {
                        running = false;
                        input.release_all(sock);
                        match snapshot::resolve_world(sock, None)
                            .and_then(|w| snapshot::rollback_snapshot(sock, &w))
                        {
                            Ok(()) => push_log(&mut logs, "Rolled back to manual snapshot."),
                            Err(e) => push_log(&mut logs, format!("Rollback err: {e}")),
                        }
                        last_draw = Instant::now() - Duration::from_secs(1);
                    }
                    's' | 'S' => {
                        match engine.bb.refresh(sock) {
                            Ok(()) => push_log(&mut logs, "Status refreshed."),
                            Err(e) => push_log(&mut logs, format!("Socket: {}", e.0)),
                        }
                        last_draw = Instant::now() - Duration::from_secs(1);
                    }
                    _ => {}
                }
            }
        }

        if running {
            match engine.step_once(sock) {
                Ok(true) => {
                    running = false;
                    input.release_all(sock);
                    push_log(&mut logs, "Victory reached! Engine stopped.");
                }
                Ok(false) => {}
                Err(e) => {
                    running = false;
                    input.release_all(sock);
                    push_log(&mut logs, format!("Paused on error: {}", e.0));
                }
            }
        }

        if last_draw.elapsed() >= Duration::from_millis(200) {
            draw_frame(&engine.bb, sock, running, &cfg, &logs);
            last_draw = Instant::now();
        }
        std::thread::sleep(Duration::from_millis(cfg.tick_ms.clamp(20, 100)));
    }
}

fn draw_frame(
    bb: &Blackboard,
    sock: &HorizonSocket,
    running: bool,
    cfg: &BrainConfig,
    logs: &VecDeque<String>,
) {
    let st = &bb.snap.state;
    let stage = select_stage(bb);
    let mode = if running { "RUNNING (20 Hz)" } else { "PAUSED" };
    let cheat = if cfg.cheat_locate { "ON" } else { "OFF" };
    let llm = if cfg.enable_llm {
        "ON (backup)"
    } else {
        "OFF (autonomous)"
    };

    let mut out = String::from("\x1b[H\x1b[J");
    out.push_str("========================================================================\r\n");
    out.push_str("  MINE-BRAIN TUI  |  Horizon-Native Autonomous Engine (MC 26.4.1+)\r\n");
    out.push_str("========================================================================\r\n");
    out.push_str(&format!("  Socket : {:?}\r\n", sock.endpoint()));
    out.push_str(&format!(
        "  State  : {mode}   |  Stage: {}\r\n",
        stage.label()
    ));
    out.push_str(&format!(
        "  Player : {}  POS=[{}, {}, {}]  HP={:.1}/20  FOOD={}/20  FREE={}\r\n",
        st.dimension,
        st.block_pos.x,
        st.block_pos.y,
        st.block_pos.z,
        st.health,
        st.food,
        bb.free_slots()
    ));
    let auto_snap = if bb.params.auto_checkpoint {
        "ON"
    } else {
        "OFF (manual)"
    };
    out.push_str(&format!(
        "  Toggles: [C] Cheat: {cheat:<4}  [L] LLM: {llm}  [A] Auto-Snap: {auto_snap}\r\n"
    ));
    out.push_str("------------------------------------------------------------------------\r\n");
    out.push_str(
        "  Keys: [R] Run/Pause  [C] Cheat  [L] LLM  [A] AutoSnap  [K] Snap  [B] Rollback  [Q] Quit\r\n",
    );
    out.push_str("------------------------------------------------------------------------\r\n");
    for line in logs {
        out.push_str(&format!("  > {line}\r\n"));
    }
    print!("{out}");
    let _ = io::stdout().flush();
}
