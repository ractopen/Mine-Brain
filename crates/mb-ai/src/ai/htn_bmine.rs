//! HTN `Bmine` step executor: prefers Horizon-Native controllers (tree chopper, safe 2x1 staircase
//! stone dig-down, and local ore vein miner) before falling back to Baritone for distant cave routing.

use super::htn_runner::TaskEngine;
use crate::actions::horizon_native::{native_chop_trees, native_dig_down_for_stone};
use crate::actions::horizon_path::native_mine_ore_targets;
use crate::actions::horizon_portal::native_gather_obsidian;
use crate::ctl::{CtlClient, CtlError, CtlResult};
use crate::inventory::organize_inventory;
use crate::runlog::record_event;
use crate::tools::select_tool_for_looking;
use crate::types::strip_mc_prefix;
use std::time::Duration;

fn use_baritone_fallback() -> bool {
    std::env::var("MINEBRAIN_USE_BARITONE")
        .map(|v| matches!(v.trim(), "1" | "true" | "yes"))
        .unwrap_or(false)
}

impl TaskEngine {
    pub(super) fn run_bmine(
        &self,
        ctl: &dyn CtlClient,
        target_count: i32,
        count_items: &[String],
        blocks: &[String],
        timeout_s: u64,
    ) -> CtlResult<()> {
        let soft_only = blocks.iter().all(|blk| {
            blk.ends_with("_log")
                || blk.ends_with("_leaves")
                || matches!(
                    blk.as_str(),
                    "dirt" | "grass_block" | "sand" | "gravel" | "clay"
                )
        });
        let _ = organize_inventory(ctl);
        if let Ok(rules) = crate::brain::GameRules::load_default()
            && let Ok((slots, _, _)) = ctl.inventory()
        {
            for blk in blocks {
                if let Err(reason) = rules.check_can_harvest(blk, &slots) {
                    return Err(CtlError(reason));
                }
            }
        }
        if !soft_only && !crate::baritone::has_any_pickaxe(ctl) {
            return Err(CtlError(format!(
                "Refusing to mine {:?} bare-handed! Craft a wooden_pickaxe first.",
                blocks
            )));
        }

        // 100% Horizon-Native execution (zero Baritone / Mors mod required):
        let is_logs = blocks.iter().all(|b| b.ends_with("_log"));
        let is_stone = blocks.len() == 1 && blocks[0] == "stone";
        let is_obsidian = blocks.len() == 1 && blocks[0] == "obsidian";
        let native_ok = if is_logs {
            native_chop_trees(
                ctl,
                target_count,
                count_items,
                blocks,
                timeout_s,
                self.min_hp,
            )?
        } else if is_stone {
            native_dig_down_for_stone(ctl, target_count, count_items, timeout_s, self.min_hp)?
        } else if is_obsidian {
            native_gather_obsidian(ctl, target_count, timeout_s, self.min_hp)?
        } else {
            native_mine_ore_targets(
                ctl,
                target_count,
                count_items,
                blocks,
                timeout_s,
                self.min_hp,
            )?
        };
        if native_ok {
            let _ = organize_inventory(ctl);
            return Ok(());
        }
        if !use_baritone_fallback() {
            let _ = organize_inventory(ctl);
            return Err(CtlError(format!(
                "Horizon-Native bmine did not reach {:?} >= {target_count} within {timeout_s}s",
                count_items
            )));
        }

        // Fallback to Baritone for long-range cave/ore routing when no local vein/tree was reachable.
        if soft_only {
            let _ = self.baritone.configure_survival(ctl, false);
            let _ = self.baritone.exec(ctl, "set allowBreak true");
            let _ = self.baritone.exec(ctl, "set allowPlace true");
            if let Ok((slots, _, _)) = ctl.inventory() {
                let want_axe = blocks.iter().any(|b| b.ends_with("_log"));
                let underground = ctl.state().map(|s| s.block_pos.y < 62).unwrap_or(false);
                let preferred = if underground {
                    crate::tools::pick_best_tool_in_hotbar(&slots, "pickaxe")
                } else if want_axe {
                    crate::tools::pick_best_tool_in_hotbar(&slots, "axe")
                } else {
                    crate::tools::pick_best_tool_in_hotbar(&slots, "shovel")
                };
                if let Some(tool) = preferred {
                    let _ = ctl.select(tool);
                }
            }
            crate::tick::wait(Duration::from_millis(200));
        } else {
            let _ = self.baritone.configure_survival(ctl, false);
            let _ = self.baritone.exec(ctl, "set autoTool false");
            if let Ok((slots, _, _)) = ctl.inventory()
                && let Some(pick) = crate::tools::pick_best_tool_in_hotbar(&slots, "pickaxe")
            {
                let _ = ctl.select(pick);
            }
            crate::tick::wait(Duration::from_millis(200));
        }
        let blk_refs: Vec<&str> = blocks.iter().map(String::as_str).collect();
        let probabilistic = count_items.iter().any(|it| it == "flint");
        let baritone_qty = if probabilistic {
            None
        } else {
            Some(target_count + 4)
        };
        let sent = self.baritone.mine(ctl, baritone_qty, &blk_refs)?;
        println!(
            "[TaskEngine] {sent} (target {:?} >= {target_count})",
            count_items
        );
        record_event(
            ctl,
            "bmine_start",
            format!("{sent} (target {count_items:?} >= {target_count})"),
        );
        let fallback_tool = if !soft_only {
            Some("pickaxe")
        } else if blocks.iter().any(|b| b.ends_with("_log")) {
            Some("axe")
        } else {
            Some("shovel")
        };
        let rules = crate::brain::GameRules::load_default().ok();
        let res = self
            .baritone
            .wait_while(ctl, timeout_s, 250, self.min_hp, |c| {
                let (mut slots, _, _) = c.inventory()?;
                if !soft_only && crate::tools::pick_best_tool_in_hotbar(&slots, "pickaxe").is_none()
                {
                    let _ = organize_inventory(c);
                    slots = c.inventory()?.0;
                    if crate::tools::pick_best_tool_in_hotbar(&slots, "pickaxe").is_none() {
                        let _ = self.baritone.stop(c);
                        return Err(CtlError(format!(
                            "Pickaxe broke mid-mine on {blocks:?}; aborting to craft replacement"
                        )));
                    }
                }
                if !soft_only && let Some(r) = &rules {
                    for blk in blocks {
                        if let Err(reason) = r.check_can_harvest(blk, &slots) {
                            let _ = self.baritone.stop(c);
                            return Err(CtlError(format!(
                                "Pickaxe tier dropped mid-mine: {reason}"
                            )));
                        }
                    }
                }
                select_tool_for_looking(c, &slots, fallback_tool);
                let sum: i32 = slots
                    .iter()
                    .filter(|s| count_items.iter().any(|it| strip_mc_prefix(it) == s.item))
                    .map(|s| s.count)
                    .sum();
                Ok(sum >= target_count)
            });
        let _ = ctl.collect(8);
        let _ = organize_inventory(ctl);
        res
    }
}
