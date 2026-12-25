//! HTN task engine: step dispatch, task execution, and chaining.

use super::htn_steps::{Step, TaskSpec, load_task_spec};
use crate::baritone::BaritoneClient;
use crate::ctl::{CtlClient, CtlError, CtlResult};
use crate::inventory::organize_inventory;
use crate::runlog::record_event;
use std::path::Path;
use std::time::Duration;

fn ensure_alive(ctl: &dyn CtlClient) -> CtlResult<()> {
    let st = ctl.state()?;
    if st.health <= 0.0 || st.screen.contains("dead") || st.screen.contains("death") {
        println!(
            "[TaskEngine] Player is dead (screen={}); respawning...",
            st.screen
        );
        record_event(
            ctl,
            "auto_respawn",
            format!("Respawning from screen={}", st.screen),
        );
        let _ = ctl.respawn();
        for _ in 0..10 {
            crate::tick::wait(Duration::from_millis(500));
            if let Ok(cur) = ctl.state()
                && cur.health > 0.0
                && !cur.screen.contains("dead")
            {
                return Ok(());
            }
        }
        return Err(CtlError(
            "Failed to respawn player (still health <= 0)".into(),
        ));
    }
    Ok(())
}

pub struct TaskEngine {
    pub baritone: BaritoneClient,
    pub allow_cheat_locate: bool,
    pub min_hp: f64,
}

impl Default for TaskEngine {
    fn default() -> Self {
        Self {
            baritone: BaritoneClient::default(),
            allow_cheat_locate: true,
            min_hp: 8.0,
        }
    }
}

impl TaskEngine {
    pub fn run_step(&self, ctl: &dyn CtlClient, step: &Step) -> CtlResult<()> {
        match step {
            Step::Branch {
                cond,
                then,
                otherwise,
            } => {
                let branch = if self.eval_condition(ctl, cond)? {
                    then
                } else {
                    otherwise
                };
                for s in branch {
                    self.run_step(ctl, s)?;
                }
                Ok(())
            }
            Step::Action(act) => self.run_action(ctl, act),
        }
    }

    /// Execute a single `TaskSpec` (skipping automatically if `skip_if` is already satisfied).
    pub fn run_task(&self, ctl: &dyn CtlClient, spec: &TaskSpec) -> CtlResult<bool> {
        ensure_alive(ctl)?;
        if let Some(skip) = &spec.skip_if
            && self.eval_condition(ctl, skip)?
        {
            println!(
                "[TaskEngine] Skipping {} ({}) — already satisfied.",
                spec.id, spec.name
            );
            record_event(ctl, "task_skip", format!("{} ({})", spec.id, spec.name));
            return Ok(false);
        }
        println!("[TaskEngine] Running {} — {}", spec.id, spec.name);
        record_event(ctl, "task_start", format!("{} — {}", spec.id, spec.name));
        for step in &spec.steps {
            self.run_step(ctl, step)?;
        }
        let _ = organize_inventory(ctl);
        println!("[TaskEngine] Completed {} — {}", spec.id, spec.name);
        record_event(ctl, "task_done", format!("{} — {}", spec.id, spec.name));
        Ok(true)
    }

    /// Run a chain of JSON tasks starting at `start_id`, following each task's `next` link.
    pub fn run_chain(
        &self,
        ctl: &dyn CtlClient,
        dir: &Path,
        start_id: &str,
    ) -> CtlResult<Vec<String>> {
        let mut completed = Vec::new();
        let mut cur = Some(start_id.to_string());
        let mut guard = 0;
        while let Some(id) = cur {
            guard += 1;
            if guard > 32 {
                return Err(CtlError("Cycle detected in JSON task chain".into()));
            }
            let spec = load_task_spec(dir, &id)?;
            self.run_task(ctl, &spec)?;
            completed.push(spec.id.clone());
            cur = spec.next;
        }
        Ok(completed)
    }
}
