//! tasks (continued): items split to keep files small.

use super::tasks::*;
use crate::ctl::{CtlClient, CtlError, CtlResult};
use crate::memory::WorldMemory;
use crate::types::BlockPos;

impl GoalRunner {
    /// Execute `tasks` sequentially, advancing to the next goal automatically.
    pub fn run_all(
        &self,
        tasks: &mut [Box<dyn Task>],
        ctl: &dyn CtlClient,
        memory: &mut WorldMemory,
    ) -> CtlResult<Vec<String>> {
        let mut results = Vec::new();
        for task in tasks.iter_mut() {
            let st = ctl.state()?;
            if st.health <= self.min_hp {
                let _ = ctl.stop();
                return Err(CtlError(format!(
                    "Aborted before '{}': low HP ({:.1} <= {:.1})",
                    task.name(),
                    st.health,
                    self.min_hp
                )));
            }
            let msg = task.run(ctl, memory)?;
            results.push(format!("{}: {}", task.name(), msg));
        }
        Ok(results)
    }

    /// Poll Horizon every `check_interval_s` (5s) for HP, hunger, and stuck-goto detection.
    pub fn check_once(
        &self,
        ctl: &dyn CtlClient,
        last_pos: &mut Option<BlockPos>,
        stuck_ticks: &mut u32,
    ) -> CtlResult<String> {
        let st = ctl.state()?;
        if st.health <= self.min_hp {
            let _ = ctl.stop();
            return Err(CtlError(format!(
                "Low HP ({:.1} <= {:.1}); stopped.",
                st.health, self.min_hp
            )));
        }
        if st.busy.as_deref() == Some("goto") && *last_pos == Some(st.block_pos) {
            *stuck_ticks += 1;
            if *stuck_ticks >= 3 {
                let _ = ctl.stop();
                *stuck_ticks = 0;
                return Ok(format!(
                    "[Check] Stuck in goto at ({},{},{}); cancelled to recover",
                    st.block_pos.x, st.block_pos.y, st.block_pos.z
                ));
            }
        } else {
            *stuck_ticks = 0;
        }
        *last_pos = Some(st.block_pos);
        Ok(format!(
            "[Check] Pos=({},{},{}) HP={:.1}/20 Food={}/20 Busy={}",
            st.block_pos.x,
            st.block_pos.y,
            st.block_pos.z,
            st.health,
            st.food,
            st.busy.as_deref().unwrap_or("idle")
        ))
    }
}
