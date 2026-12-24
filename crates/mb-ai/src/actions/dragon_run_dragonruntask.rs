//! dragon_run (continued): items split to keep files small.

use super::dragon_run::*;
use crate::ctl::{CtlClient, CtlResult};
use crate::memory::WorldMemory;
use crate::tasks::Task;

impl Task for DragonRunTask {
    fn name(&self) -> &str {
        "dragon-run"
    }

    fn run(&mut self, ctl: &dyn CtlClient, _memory: &mut WorldMemory) -> CtlResult<String> {
        if self.config.dry_run {
            return self.summarize_plan(ctl);
        }
        let mut logs = Vec::new();
        for _ in 0..self.max_steps {
            let st = ctl.state()?;
            let (slots, armor, offhand) = ctl.inventory()?;
            let phase = detect_phase(&st, &slots, &armor, offhand.as_deref());
            println!("[DragonRun] Executing {} - {}", phase.code(), phase.title());
            let msg = self.execute_phase(ctl, phase)?;
            println!("[DragonRun] {msg}");
            logs.push(msg);
            if phase == DragonPhase::G11KillEnderDragon {
                break;
            }
        }
        Ok(logs.join("\n"))
    }
}
