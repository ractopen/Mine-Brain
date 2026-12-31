//! Non-blocking Terminal TUI for Mine-Brain (`minebrain tui`).
//!
//! Runs `BrainEngine::step_once` on a scoped worker thread while keeping stdin
//! polling and frame rendering on the UI thread at `<= 50ms` cadence.

use crate::{format_tui_frame, lbl, snapshot};
use mb_brain::stages_early::select_stage;
use mb_brain::{Blackboard, BrainConfig, BrainEngine};
use mb_protocol::client::HorizonClient;
use mb_protocol::socket::HorizonSocket;
use mb_protocol::types::BlockPos;
use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

struct RawTermGuard;
impl Drop for RawTermGuard {
    fn drop(&mut self) {
        let _ = Command::new("stty").args(["icanon", "echo"]).status();
        println!("\x1b[?25h\x1b[0m");
        let _ = io::stdout().flush();
    }
}

struct InTickGuard<'a>(&'a AtomicBool);
impl Drop for InTickGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TuiCmd {
    ToggleRun,
    ToggleCheat,
    ToggleLlm,
    ToggleAutoSnap,
    Snapshot,
    Rollback,
    Refresh,
    Quit,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct TuiView {
    pub(crate) running: bool,
    pub(crate) stage: &'static str,
    pub(crate) dim: String,
    pub(crate) pos: BlockPos,
    pub(crate) hp: f64,
    pub(crate) food: i32,
    pub(crate) free: usize,
    pub(crate) takeover: bool,
    pub(crate) user_age_s: Option<f64>,
    pub(crate) decision: String,
    pub(crate) last_evt: String,
    pub(crate) cheat: bool,
    pub(crate) llm: bool,
    pub(crate) auto_snap: bool,
}

impl TuiView {
    pub(crate) fn from_bb(bb: &Blackboard, running: bool, cfg: &BrainConfig) -> Self {
        let st = &bb.snap.state;
        Self {
            running,
            stage: select_stage(bb).label(),
            dim: st.dimension.clone(),
            pos: st.block_pos,
            hp: st.health,
            food: st.food,
            free: bb.free_slots(),
            takeover: st.user_takeover_active,
            user_age_s: st.last_user_age_s,
            decision: bb.last_decision.clone(),
            last_evt: bb.events.last_event_summary.clone(),
            cheat: cfg.cheat_locate,
            llm: cfg.enable_llm,
            auto_snap: bb.params.auto_checkpoint,
        }
    }
}

struct TuiShared {
    view: TuiView,
    logs: VecDeque<String>,
    rev: u64,
}

struct Worker<'a> {
    ctl: &'a dyn HorizonClient,
    engine: BrainEngine,
    cfg: BrainConfig,
    running: Arc<AtomicBool>,
    quit: Arc<AtomicBool>,
    in_tick: Arc<AtomicBool>,
    shared: Arc<Mutex<TuiShared>>,
}

impl<'a> Worker<'a> {
    fn new(ctl: &'a dyn HorizonClient, cfg: BrainConfig, init_log: Option<&str>) -> Self {
        let engine = BrainEngine::new(cfg.clone());
        let logs: VecDeque<String> = init_log.into_iter().map(str::to_string).collect();
        let shared = Arc::new(Mutex::new(TuiShared {
            view: TuiView::from_bb(&engine.bb, false, &cfg),
            logs,
            rev: 1,
        }));
        Self {
            ctl,
            engine,
            cfg,
            shared,
            running: Arc::new(AtomicBool::new(false)),
            quit: Arc::new(AtomicBool::new(false)),
            in_tick: Arc::new(AtomicBool::new(false)),
        }
    }

    fn sync(&self, log: Option<String>) {
        let run = self.running.load(Ordering::Acquire);
        let mut s = self.shared.lock().unwrap_or_else(|p| p.into_inner());
        s.view = TuiView::from_bb(&self.engine.bb, run, &self.cfg);
        if let Some(m) = log {
            if s.logs.len() >= 8 {
                s.logs.pop_front();
            }
            s.logs.push_back(m);
        }
        s.rev = s.rev.saturating_add(1);
    }

    fn stop(&mut self) {
        self.running.store(false, Ordering::Release);
        if let Some(act) = self.engine.active.take() {
            act.cancel(self.ctl);
        }
        if self.engine.bb.shield_held {
            self.engine.bb.set_shield(self.ctl, false);
        }
        if self.engine.bb.drowning_swimming {
            let _ = self.ctl.run_raw(&["key", "space", "up"]);
            self.engine.bb.drowning_swimming = false;
        }
        let _ = self.ctl.stop();
    }

    fn cmd(&mut self, cmd: TuiCmd) {
        let msg = match cmd {
            TuiCmd::Quit => {
                self.quit.store(true, Ordering::Release);
                self.stop();
                None
            }
            TuiCmd::ToggleRun if !self.running.load(Ordering::Acquire) => {
                self.running.store(true, Ordering::Release);
                Some("Engine RUNNING (20 Hz autonomous).".into())
            }
            TuiCmd::ToggleRun => {
                self.stop();
                Some("Engine PAUSED (keys released).".into())
            }
            TuiCmd::ToggleCheat => {
                let c = !self.cfg.cheat_locate;
                self.cfg.cheat_locate = c;
                self.engine.cfg.cheat_locate = c;
                self.engine.bb.cheat_locate = c;
                Some(format!("Cheat: {}", lbl(c, "ON", "OFF")))
            }
            TuiCmd::ToggleLlm => {
                let l = !self.cfg.enable_llm;
                self.cfg.enable_llm = l;
                self.engine.cfg.enable_llm = l;
                let s = lbl(l, "ON (backup)", "OFF (autonomous)");
                Some(format!("LLM: {s}"))
            }
            TuiCmd::ToggleAutoSnap => {
                let p = &mut self.engine.bb.params.auto_checkpoint;
                *p = !*p;
                Some(format!("Auto-Snap: {}", lbl(*p, "ON", "OFF (manual)")))
            }
            TuiCmd::Snapshot => match snapshot::resolve_world(self.ctl, None)
                .and_then(|w| snapshot::save_snapshot(self.ctl, &w))
            {
                Ok(p) => Some(format!("Saved: {}", p.display())),
                Err(e) => Some(format!("Snap err: {e}")),
            },
            TuiCmd::Rollback => {
                self.stop();
                match snapshot::resolve_world(self.ctl, None)
                    .and_then(|w| snapshot::rollback_snapshot(self.ctl, &w))
                {
                    Ok(()) => {
                        let b = &mut self.engine.bb;
                        b.world.clear();
                        b.bad_targets.clear();
                        b.target_queue.clear();
                        b.last_decision.clear();
                        let _ = b.refresh(self.ctl);
                        Some("Rolled back.".into())
                    }
                    Err(e) => Some(format!("Rollback err: {e}")),
                }
            }
            TuiCmd::Refresh => match self.engine.bb.refresh(self.ctl) {
                Ok(()) => Some("Refreshed.".into()),
                Err(e) => Some(format!("Socket: {}", e.0)),
            },
        };
        self.sync(msg);
    }

    fn run(&mut self, rx: &Receiver<TuiCmd>) {
        while !self.quit.load(Ordering::Acquire) {
            while let Ok(c) = rx.try_recv() {
                self.cmd(c);
            }
            if self.quit.load(Ordering::Acquire) {
                break;
            }
            let wait = if self.running.load(Ordering::Acquire) {
                let t0 = Instant::now();
                self.in_tick.store(true, Ordering::Release);
                let res = {
                    let _tk = InTickGuard(&self.in_tick);
                    self.engine.step_once(self.ctl)
                };
                let msg = match res {
                    Ok(true) => Some("Victory reached!".into()),
                    Ok(false) => None,
                    Err(e) => Some(format!("Paused: {}", e.0)),
                };
                if msg.is_some() {
                    self.stop();
                }
                self.sync(msg);
                Duration::from_millis(self.cfg.tick_ms.clamp(20, 100)).saturating_sub(t0.elapsed())
            } else {
                Duration::from_millis(35)
            };
            if !wait.is_zero() {
                if let Ok(c) = rx.recv_timeout(wait) {
                    self.cmd(c);
                }
            }
        }
        self.stop();
    }
}

fn map_key(b: u8) -> Option<TuiCmd> {
    match b.to_ascii_lowercase() as char {
        'q' | '\x03' => Some(TuiCmd::Quit),
        'r' => Some(TuiCmd::ToggleRun),
        'c' => Some(TuiCmd::ToggleCheat),
        'l' => Some(TuiCmd::ToggleLlm),
        'a' => Some(TuiCmd::ToggleAutoSnap),
        'k' => Some(TuiCmd::Snapshot),
        'b' => Some(TuiCmd::Rollback),
        's' => Some(TuiCmd::Refresh),
        _ => None,
    }
}

pub fn run_tui(sock: &HorizonSocket, cfg: BrainConfig) -> Result<(), String> {
    let _guard = Command::new("stty")
        .args(["-icanon", "-echo", "min", "0", "time", "0"])
        .status()
        .is_ok_and(|s| s.success())
        .then(|| {
            print!("\x1b[?25l\x1b[2J");
            let _ = io::stdout().flush();
            RawTermGuard
        });
    let ep = format!("{:?}", sock.endpoint());
    let mut w = Worker::new(sock, cfg, Some("TUI ready. Press [R] to run."));
    let (running, quit) = (Arc::clone(&w.running), Arc::clone(&w.quit));
    let (in_tick, shared) = (Arc::clone(&w.in_tick), Arc::clone(&w.shared));
    let (cmd_tx, cmd_rx) = mpsc::channel::<TuiCmd>();
    std::thread::scope(|scope| {
        scope.spawn(move || w.run(&cmd_rx));
        let (mut stdin, mut buf) = (io::stdin(), [0u8; 8]);
        let (mut last_rev, mut last_draw) = (0u64, Instant::now() - Duration::from_secs(1));
        while !quit.load(Ordering::Acquire) {
            if let Ok(n) = stdin.read(&mut buf) {
                for c in buf[..n].iter().filter_map(|&b| map_key(b)) {
                    if c == TuiCmd::Quit {
                        quit.store(true, Ordering::Release);
                    }
                    let _ = cmd_tx.send(c);
                }
            }
            if quit.load(Ordering::Acquire) {
                break;
            }
            let (rev, mut v, logs) = {
                let s = shared.lock().unwrap_or_else(|p| p.into_inner());
                (s.rev, s.view.clone(), s.logs.clone())
            };
            let act = running.load(Ordering::Acquire) || in_tick.load(Ordering::Acquire);
            let cad = Duration::from_millis(if act { 50 } else { 200 });
            if rev != last_rev || last_draw.elapsed() >= cad {
                v.running = running.load(Ordering::Acquire);
                print!("{}", format_tui_frame(&ep, &v, &logs));
                let _ = io::stdout().flush();
                last_rev = rev;
                last_draw = Instant::now();
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        drop(cmd_tx);
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use mb_brain::action::ActiveAction;
    use mb_protocol::MockClient;

    #[test]
    fn worker_stop_cancels_active_action_and_releases_shield() {
        let mock = MockClient::default();
        let mut w = Worker::new(&mock, BrainConfig::default(), None);
        w.running.store(true, Ordering::Release);
        w.engine.active = Some(ActiveAction::Eat {
            food: "cooked_beef".into(),
            started: Instant::now(),
            hp0: 20.0,
            holding: true,
        });
        w.engine.bb.shield_held = true;
        w.engine.bb.drowning_swimming = true;
        w.stop();
        assert!(!w.running.load(Ordering::Acquire) && w.engine.active.is_none());
        assert!(!w.engine.bb.shield_held && !w.engine.bb.drowning_swimming);
        let cmds = mock.recorded_commands();
        for exp in ["mouse right up", "key space up", "stop"] {
            assert!(cmds.iter().any(|c| c == exp), "missing {exp} in {cmds:?}");
        }
    }
}
