//! HTN action-step execution.

use super::htn_runner::TaskEngine;
use super::htn_steps::ActionStep;
use crate::baritone::locate_structure;
use crate::craft::{craft_3x3, smelt_items};
use crate::ctl::{CtlClient, CtlError, CtlResult};
use crate::inventory::organize_inventory;
use crate::runlog::record_event;
use crate::tools::select_tool_for_looking;
use crate::types::{BlockPos, strip_mc_prefix};
use std::time::Duration;

impl TaskEngine {
    pub(super) fn run_action(&self, ctl: &dyn CtlClient, act: &ActionStep) -> CtlResult<()> {
        match act {
            ActionStep::CloseScreen => {
                if let Ok(st) = ctl.state()
                    && (st.health <= 0.0
                        || st.screen.contains("dead")
                        || st.screen.contains("death"))
                {
                    let _ = ctl.respawn();
                    return Ok(());
                }
                let _ = ctl.close_screen();
                Ok(())
            }
            ActionStep::Organize => {
                let moves = organize_inventory(ctl)?;
                println!("[TaskEngine] Organized inventory ({moves} move(s))");
                Ok(())
            }
            ActionStep::ClearDeathWp => {
                self.baritone.clear_death_waypoints(ctl);
                Ok(())
            }
            ActionStep::ConfigureSurvival { legit_mine } => {
                self.baritone.configure_survival(ctl, *legit_mine)
            }
            ActionStep::ConfigureNether => self.baritone.configure_nether(ctl),
            ActionStep::Baritone { cmd } => {
                let sent = self.baritone.exec(ctl, cmd)?;
                println!("[TaskEngine] Baritone: {sent}");
                record_event(ctl, "baritone_cmd", sent);
                Ok(())
            }
            ActionStep::Surface { min_y, timeout_s } => {
                if ctl.state()?.block_pos.y >= *min_y {
                    return Ok(());
                }
                let _ = self.baritone.configure_survival(ctl, false);
                if let Ok((slots, _, _)) = ctl.inventory()
                    && let Some(pick) = crate::tools::pick_best_tool_in_hotbar(&slots, "pickaxe")
                {
                    let _ = ctl.select(pick);
                }
                let mut sent = self.baritone.surface(ctl)?;
                crate::tick::wait(Duration::from_millis(300));
                if let Ok(msgs) = ctl.messages()
                    && msgs
                        .iter()
                        .take(3)
                        .any(|m| m.contains("No higher location found"))
                {
                    // Open-air valley/ravine floor below min_y: `/b surface` sees sky and exits;
                    // climb out via GoalYLevel (`/b goto <min_y>`) instead.
                    sent = self.baritone.exec(ctl, &format!("goto {min_y}"))?;
                }
                println!("[TaskEngine] Surfacing (y >= {min_y}): {sent}");
                record_event(ctl, "surface_start", format!("min_y={min_y}"));
                self.baritone
                    .wait_while(ctl, *timeout_s, 250, self.min_hp, |c| {
                        let st = c.state()?;
                        if let Ok((slots, _, _)) = c.inventory() {
                            select_tool_for_looking(c, &slots, Some("pickaxe"));
                        }
                        Ok(st.block_pos.y >= *min_y)
                    })
            }
            ActionStep::Descend { max_y, timeout_s } => {
                if ctl.state()?.block_pos.y <= *max_y {
                    return Ok(());
                }
                let _ = self.baritone.configure_survival(ctl, false);
                let sent = self.baritone.exec(ctl, &format!("goto {max_y}"))?;
                println!("[TaskEngine] Descending (y <= {max_y}): {sent}");
                record_event(ctl, "descend_start", format!("max_y={max_y}"));
                self.baritone
                    .wait_while(ctl, *timeout_s, 250, self.min_hp, |c| {
                        let st = c.state()?;
                        if let Ok((slots, _, _)) = c.inventory() {
                            select_tool_for_looking(c, &slots, Some("pickaxe"));
                        }
                        Ok(st.block_pos.y <= *max_y)
                    })
            }
            ActionStep::Bmine {
                target_count,
                count_items,
                blocks,
                timeout_s,
            } => {
                let soft_only = blocks.iter().all(|blk| {
                    blk.ends_with("_log")
                        || blk.ends_with("_leaves")
                        || matches!(
                            blk.as_str(),
                            "dirt" | "grass_block" | "sand" | "gravel" | "clay"
                        )
                });
                let _ = organize_inventory(ctl);
                // Enforce hardline Minecraft harvest-tier rules from rules/minecraft_26_3.json BEFORE starting Baritone!
                if let Ok(rules) = crate::brain::GameRules::load_default()
                    && let Ok((slots, _, _)) = ctl.inventory()
                {
                    for blk in blocks {
                        if let Err(reason) = rules.check_can_harvest(blk, &slots) {
                            return Err(CtlError(reason));
                        }
                    }
                }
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
                    if !crate::baritone::has_any_pickaxe(ctl) {
                        return Err(CtlError(format!(
                            "Refusing to mine {:?} bare-handed! Craft a wooden_pickaxe first.",
                            blocks
                        )));
                    }
                    let _ = self.baritone.configure_survival(ctl, false);
                    // baritone-rs v0.1.0 autoTool can select an empty slot and punch stone bare-handed;
                    // disable autoTool and explicitly hold our best hotbar pickaxe instead.
                    let _ = self.baritone.exec(ctl, "set autoTool false");
                    if let Ok((slots, _, _)) = ctl.inventory()
                        && let Some(pick) =
                            crate::tools::pick_best_tool_in_hotbar(&slots, "pickaxe")
                    {
                        let _ = ctl.select(pick);
                    }
                    crate::tick::wait(Duration::from_millis(200));
                }
                let blk_refs: Vec<&str> = blocks.iter().map(String::as_str).collect();
                // For probabilistic drops (e.g., flint from gravel), don't cap Baritone's block count at target+4;
                // let wait_while stop Baritone the instant inventory reaches target_count.
                let probabilistic = count_items.iter().any(|it| it == "flint");
                let baritone_qty = if probabilistic {
                    None
                } else {
                    Some(*target_count + 4)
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
                    .wait_while(ctl, *timeout_s, 1000, self.min_hp, |c| {
                        let (mut slots, _, _) = c.inventory()?;
                        if !soft_only
                            && crate::tools::pick_best_tool_in_hotbar(&slots, "pickaxe").is_none()
                        {
                            // Pull any backup pickaxe from main inventory (9..35) into hotbar slot 1.
                            let _ = organize_inventory(c);
                            slots = c.inventory()?.0;
                            if crate::tools::pick_best_tool_in_hotbar(&slots, "pickaxe").is_none() {
                                let _ = self.baritone.stop(c);
                                return Err(CtlError(format!(
                                    "Pickaxe broke mid-mine on {blocks:?}; aborting to craft replacement"
                                )));
                            }
                        }
                        if !soft_only
                            && let Some(r) = &rules
                        {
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
                        Ok(sum >= *target_count)
                    });
                let _ = ctl.collect(8);
                let _ = organize_inventory(ctl);
                res
            }
            ActionStep::Bgoto { x, y, z, timeout_s } => {
                let pos = BlockPos {
                    x: *x,
                    y: *y,
                    z: *z,
                };
                let sent = self.baritone.goto_xyz(ctl, pos)?;
                println!("[TaskEngine] {sent}");
                self.baritone
                    .wait_while(ctl, *timeout_s, 250, self.min_hp, |c| {
                        Ok(c.state()?.block_pos.manhattan(pos) <= 4)
                    })
            }
            ActionStep::Craft { recipe, repeat } => {
                for _ in 0..(*repeat) {
                    let msg = craft_3x3(ctl, recipe)?;
                    println!("[TaskEngine] {msg}");
                    record_event(ctl, "craft", msg);
                }
                Ok(())
            }
            ActionStep::Smelt { item, wait_s } => {
                let msg = smelt_items(ctl, item, *wait_s)?;
                println!("[TaskEngine] {msg}");
                record_event(ctl, "smelt", msg);
                Ok(())
            }
            ActionStep::HuntUntil {
                mobs,
                count_items,
                target_count,
                max_attempts,
            } => {
                for _ in 0..(*max_attempts) {
                    let (slots, _, _) = ctl.inventory()?;
                    let sum: i32 = slots
                        .iter()
                        .filter(|s| count_items.iter().any(|it| strip_mc_prefix(it) == s.item))
                        .map(|s| s.count)
                        .sum();
                    if sum >= *target_count {
                        println!("[TaskEngine] Hunt target met: {:?} = {sum}", count_items);
                        return Ok(());
                    }
                    if let Some(weapon) = crate::combat::best_hotbar_weapon(&slots) {
                        let _ = ctl.select(&weapon);
                    }
                    let mut hunted = false;
                    for m in mobs {
                        if ctl.hunt(m, 32).is_ok() {
                            hunted = true;
                            let _ = ctl.collect(10);
                            break;
                        }
                    }
                    if !hunted {
                        // With low render distance (rd=3), walk into fresh chunks to find animals instead of idling.
                        let _ = self.baritone.explore(ctl);
                        crate::tick::wait(Duration::from_secs(6));
                        let _ = self.baritone.stop(ctl);
                    }
                }
                Ok(())
            }
            ActionStep::LocateAndGoto {
                kind,
                target,
                timeout_s,
            } => {
                let coords = if kind == "biome" {
                    let reply = ctl.command(&format!("locate biome {target}"))?;
                    crate::baritone::parse_locate_coords(&reply.to_string())
                } else {
                    locate_structure(ctl, target)?
                };
                if let Some((x, _, z)) = coords {
                    println!(
                        "[TaskEngine] Located {target} at ({x}, {z}); routing via Baritone..."
                    );
                    record_event(ctl, "locate_hit", format!("{target} -> ({x}, {z})"));
                    self.baritone.goto_xz(ctl, x, z)?;
                    self.baritone
                        .wait_while(ctl, *timeout_s, 1500, self.min_hp, |c| {
                            let s = c.state()?;
                            Ok((s.block_pos.x - x).abs() <= 24 && (s.block_pos.z - z).abs() <= 24)
                        })?;
                }
                Ok(())
            }
            ActionStep::Collect { radius } => {
                let _ = ctl.collect(*radius);
                let _ = organize_inventory(ctl);
                Ok(())
            }
            ActionStep::UseItem { item } => {
                let _ = ctl.select(item);
                ctl.use_item()
            }
            ActionStep::StashValuables { risk, label } => {
                let r = crate::storage::RiskLevel::parse(risk);
                let msg = crate::storage::stash_valuables_for_risk(ctl, "DragonRun", r, label)?;
                println!("[TaskEngine] {msg}");
                Ok(())
            }
            ActionStep::WithdrawItem { item, count } => {
                let got =
                    crate::storage::withdraw_item_from_chests(ctl, "DragonRun", item, *count)?;
                println!("[TaskEngine] Withdrew {got}x {item} from tracked chest");
                Ok(())
            }
            ActionStep::LogNote { message } => {
                println!("[TaskEngine] {message}");
                record_event(ctl, "note", message.clone());
                Ok(())
            }
        }
    }
}
