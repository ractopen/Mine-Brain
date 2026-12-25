//! dragon_run (continued): main step loop with death recovery and failure-loop detection.

use super::dragon_run::*;
use crate::ctl::{CtlClient, CtlError, CtlResult};
use crate::memory::WorldMemory;
use crate::runlog::record_event;
use crate::tasks::Task;
use std::time::Duration;

fn inventory_signature(slots: &[crate::types::InventorySlot]) -> (i32, usize) {
    let total: i32 = slots.iter().map(|s| s.count).sum();
    (total, slots.len())
}

impl Task for DragonRunTask {
    fn name(&self) -> &str {
        "dragon-run"
    }

    fn run(&mut self, ctl: &dyn CtlClient, _memory: &mut WorldMemory) -> CtlResult<String> {
        if self.config.dry_run {
            return self.summarize_plan(ctl);
        }
        let mut logs = Vec::new();
        let mut last_phase: Option<DragonPhase> = None;
        let mut last_sig: Option<(i32, usize)> = None;
        let mut stuck_repeats: u32 = 0;

        for step in 0..self.max_steps {
            let st = ctl.state()?;
            if st.health <= 0.0 || st.screen.contains("death") || st.screen.contains("dead") {
                record_event(
                    ctl,
                    "player_death",
                    format!("DragonRun step {step}: player dead; respawning"),
                );
                let _ = ctl.respawn();
                crate::tick::wait(Duration::from_secs(2));
                continue;
            }
            let (slots, armor, offhand) = ctl.inventory()?;
            let phase = detect_phase(&st, &slots, &armor, offhand.as_deref());
            let sig = inventory_signature(&slots);

            if last_phase == Some(phase) && last_sig == Some(sig) {
                stuck_repeats += 1;
                if stuck_repeats >= 2 {
                    let msg = format!(
                        "known_failure_loop: phase {} repeated {} times with unchanged inventory {:?}",
                        phase.code(),
                        stuck_repeats + 1,
                        sig
                    );
                    record_event(ctl, "known_failure_loop", msg.clone());
                    return Err(CtlError(msg));
                }
            } else {
                stuck_repeats = 0;
                last_phase = Some(phase);
                last_sig = Some(sig);
            }

            println!("[DragonRun] Executing {} - {}", phase.code(), phase.title());
            match self.execute_phase(ctl, phase) {
                Ok(msg) => {
                    println!("[DragonRun] {msg}");
                    logs.push(msg);
                }
                Err(e) => {
                    record_event(
                        ctl,
                        "task_error",
                        format!("{} failed: {}", phase.code(), e.0),
                    );
                    return Err(e);
                }
            }
            if phase == DragonPhase::G11KillEnderDragon {
                break;
            }
        }
        Ok(logs.join("\n"))
    }
}
