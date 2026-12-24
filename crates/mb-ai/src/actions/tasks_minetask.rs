//! tasks (continued): items split to keep files small.

use super::tasks::*;
use crate::ctl::{CtlClient, CtlError, CtlResult};
use crate::inventory::organize_inventory;
use crate::memory::WorldMemory;
use crate::tools::{
    estimate_task_seconds, format_eta, has_food_in_inventory, pick_best_tool_in_hotbar,
    should_sprint, tool_type_for_block, tool_will_break_soon,
};
use crate::types::{BlockPos, strip_mc_prefix};
use std::collections::{HashSet, VecDeque};

impl Task for MineTask {
    fn name(&self) -> &str {
        &self.name
    }

    fn run(&mut self, ctl: &dyn CtlClient, memory: &mut WorldMemory) -> CtlResult<String> {
        let _st = ctl.state()?;
        if self.dry_run {
            let mut count = 0;
            for b in &self.preset.blocks {
                let found = ctl.find_block(b, self.preset.radius)?;
                for pos in found {
                    if pos.y >= self.preset.y_min
                        && pos.y <= self.preset.y_max
                        && (self.preset.mode != "exposed_only" || Self::is_exposed(ctl, pos))
                    {
                        count += 1;
                    }
                }
            }
            return Ok(format!("Dry-run found {count} matching block(s)"));
        }

        let _ = organize_inventory(ctl);
        if self.preset.max_blocks > 0 {
            let tool_name = ctl.inventory().ok().and_then(|(s, _, _)| {
                pick_best_tool_in_hotbar(&s, &self.preset.tool_type).map(str::to_string)
            });
            let eta = estimate_task_seconds(
                self.preset.max_blocks,
                8.0,
                &self.preset.mode,
                tool_name.as_deref(),
                self.preset.auto_sprint,
            );
            println!(
                "Estimated task duration: {} ({} block(s), mode={})",
                format_eta(eta),
                self.preset.max_blocks,
                self.preset.mode
            );
        }
        let mut mined = 0;
        let mut failed: HashSet<BlockPos> = HashSet::new();
        let mut vein_queue: VecDeque<(BlockPos, String)> = VecDeque::new();

        loop {
            if self.preset.max_blocks > 0 && mined >= self.preset.max_blocks {
                break;
            }
            if self.preset.tool_type != "any"
                && let Ok((slots, _, _)) = ctl.inventory()
            {
                if pick_best_tool_in_hotbar(&slots, &self.preset.tool_type).is_none() {
                    return Err(CtlError(format!(
                        "No {} left in hotbar (stopped before bare-hand mining)",
                        self.preset.tool_type
                    )));
                }
                if tool_will_break_soon(&slots, &self.preset.tool_type, 8) {
                    eprintln!(
                        "Warning: {} durability <= 8; prepare replacement!",
                        self.preset.tool_type
                    );
                }
            }
            let cur_st = ctl.state()?;
            let (target, bname) = if let Some(next) = vein_queue.pop_front() {
                next
            } else {
                let mut candidates: Vec<(f64, BlockPos, String)> = Vec::new();
                for b in &self.preset.blocks {
                    for pos in ctl.find_block(b, self.preset.radius)? {
                        if failed.contains(&pos)
                            || pos.y < self.preset.y_min
                            || pos.y > self.preset.y_max
                        {
                            continue;
                        }
                        candidates.push((
                            pos.dist2(cur_st.block_pos),
                            pos,
                            strip_mc_prefix(b).to_string(),
                        ));
                    }
                }
                candidates
                    .sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
                let picked = candidates.into_iter().find(|(_, p, _)| {
                    self.preset.mode != "exposed_only" || Self::is_exposed(ctl, *p)
                });
                let Some((_, pos, name)) = picked else {
                    break;
                };
                (pos, name)
            };

            if failed.contains(&target) {
                continue;
            }

            let has_food = ctl
                .inventory()
                .map(|(s, _, _)| has_food_in_inventory(&s))
                .unwrap_or(false);
            let dist = target.dist2(cur_st.block_pos).sqrt();
            let sprint = should_sprint(
                cur_st.food,
                cur_st.health,
                has_food,
                dist,
                self.preset.auto_sprint,
            );
            let reached = ctl.goto(target, 2.2, sprint, 15).is_ok()
                || (self.preset.mode == "xray_tunnel" && self.step_tunnel_toward(ctl, target));
            if !reached {
                failed.insert(target);
                continue;
            }

            if !Self::is_safe_to_break(ctl, target, cur_st.block_pos, self.preset.avoid_lava) {
                failed.insert(target);
                continue;
            }

            if let Ok((slots, _, _)) = ctl.inventory() {
                let ttype = tool_type_for_block(&bname, &self.preset.tool_type);
                if let Some(tool) = pick_best_tool_in_hotbar(&slots, ttype) {
                    let _ = ctl.select(tool);
                }
            }

            let mut broke = ctl.break_block(target);
            if broke.is_err() && self.preset.mode == "xray_tunnel" {
                // Clear solid stone occluding the buried ore via looking_at()
                for _ in 0..3 {
                    let _ = ctl.look_at(
                        target.x as f64 + 0.5,
                        target.y as f64 + 0.5,
                        target.z as f64 + 0.5,
                    );
                    let Ok(Some((hpos, hblk))) = ctl.looking_at() else {
                        break;
                    };
                    if hpos == target || HAZARDS.contains(&hblk.as_str()) || hblk == "bedrock" {
                        break;
                    }
                    if !Self::is_safe_to_break(ctl, hpos, cur_st.block_pos, self.preset.avoid_lava)
                    {
                        break;
                    }
                    if let Ok((slots, _, _)) = ctl.inventory() {
                        let ttype = tool_type_for_block(&hblk, &self.preset.tool_type);
                        if let Some(tool) = pick_best_tool_in_hotbar(&slots, ttype) {
                            let _ = ctl.select(tool);
                        }
                    }
                    if ctl.break_block(hpos).is_err() {
                        break;
                    }
                    broke = ctl.break_block(target);
                    if broke.is_ok() {
                        break;
                    }
                }
            }

            match broke {
                Ok(res) => {
                    let ticks = res.get("ticks").and_then(|v| v.as_f64()).unwrap_or(0.0);
                    let got_drop = res.get("picked_up").is_some() || res.get("drops").is_some();
                    let tool_used = cur_st.held.as_deref().unwrap_or("fist");
                    memory.record_break(&self.world_key, &bname, tool_used, ticks, got_drop);
                    let _ = ctl.collect(12);
                    mined += 1;

                    for (dx, dy, dz) in [
                        (1, 0, 0),
                        (-1, 0, 0),
                        (0, 1, 0),
                        (0, -1, 0),
                        (0, 0, 1),
                        (0, 0, -1),
                    ] {
                        let nb = BlockPos {
                            x: target.x + dx,
                            y: target.y + dy,
                            z: target.z + dz,
                        };
                        if !failed.contains(&nb)
                            && let Ok(kind) = ctl.block(nb)
                            && self
                                .preset
                                .blocks
                                .iter()
                                .any(|b| strip_mc_prefix(b) == kind)
                        {
                            vein_queue.push_back((nb, kind));
                        }
                    }
                }
                Err(CtlError(_)) => {
                    failed.insert(target);
                }
            }
        }
        Ok(format!("Mined {mined} block(s)"))
    }
}

/// Runs a sequence of `Task` goals with a periodic (default 5s) health/progress monitor.
pub struct GoalRunner {
    pub check_interval_s: u64,
    pub min_hp: f64,
}

impl Default for GoalRunner {
    fn default() -> Self {
        Self {
            check_interval_s: 5,
            min_hp: 10.0,
        }
    }
}
