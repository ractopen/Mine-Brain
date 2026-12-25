//! HTN action-step execution.

use super::htn_runner::TaskEngine;
use super::htn_steps::ActionStep;
use crate::actions::horizon_native::is_open_sky;
use crate::actions::horizon_path::{
    native_explore_step, native_navigate_to, native_surface_to_sky,
};
use crate::baritone::locate_structure;
use crate::craft::{craft_3x3, smelt_items};
use crate::ctl::{CtlClient, CtlError, CtlResult};
use crate::inventory::organize_inventory;
use crate::runlog::record_event;
use crate::types::{BlockPos, strip_mc_prefix};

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
                let st0 = ctl.state()?;
                if st0.block_pos.y >= *min_y && is_open_sky(ctl, st0.block_pos) {
                    return Ok(());
                }
                record_event(ctl, "surface_start", format!("min_y={min_y}"));
                if native_surface_to_sky(ctl, *min_y, *timeout_s, self.min_hp)? {
                    Ok(())
                } else {
                    Err(CtlError(format!(
                        "Horizon-Native surface did not reach open sky (y >= {min_y})"
                    )))
                }
            }
            ActionStep::Descend { max_y, timeout_s } => {
                let st0 = ctl.state()?;
                if st0.block_pos.y <= *max_y {
                    return Ok(());
                }
                // Fill an empty bucket with water BEFORE descending deep underground so we have
                // lava safety on the way down and can cast obsidian at Y=-54 without climbing back up!
                if st0.block_pos.y > 10 {
                    let _ = crate::actions::horizon_portal::ensure_water_bucket(ctl, self.min_hp);
                }
                record_event(ctl, "descend_start", format!("max_y={max_y}"));
                let start = std::time::Instant::now();
                let deadline = std::time::Duration::from_secs((*timeout_s).max(30));
                const DIRS: [(i32, i32); 4] = [(1, 0), (0, 1), (-1, 0), (0, -1)];
                let mut dir_idx = 0usize;
                while start.elapsed() < deadline {
                    let cur = ctl.state()?.block_pos;
                    if cur.y <= *max_y {
                        return Ok(());
                    }
                    let dy = (cur.y - *max_y).clamp(4, 10);
                    let (dx, dz) = DIRS[dir_idx % 4];
                    let leg = BlockPos {
                        x: cur.x + dx * dy,
                        y: (cur.y - dy).max(-58),
                        z: cur.z + dz * dy,
                    };
                    let rem_s = deadline
                        .saturating_sub(start.elapsed())
                        .as_secs()
                        .clamp(8, 35);
                    let _ = native_navigate_to(ctl, leg, 1, rem_s, self.min_hp)?;
                    let after = ctl.state()?.block_pos;
                    if after.y <= *max_y {
                        return Ok(());
                    }
                    if after.y >= cur.y - 1 {
                        dir_idx += 1;
                        if dir_idx % 4 == 0 {
                            let (ex, ez) = DIRS[(dir_idx / 4) % 4];
                            let esc = BlockPos {
                                x: after.x + ex * 10,
                                y: after.y,
                                z: after.z + ez * 10,
                            };
                            let _ = native_navigate_to(ctl, esc, 2, 20, self.min_hp);
                        }
                    }
                }
                Err(CtlError(format!(
                    "Horizon-Native descend did not reach y <= {max_y}"
                )))
            }
            ActionStep::Bmine {
                target_count,
                count_items,
                blocks,
                timeout_s,
            } => self.run_bmine(ctl, *target_count, count_items, blocks, *timeout_s),
            ActionStep::Bgoto { x, y, z, timeout_s } => {
                let pos = BlockPos {
                    x: *x,
                    y: *y,
                    z: *z,
                };
                if native_navigate_to(ctl, pos, 3, *timeout_s, self.min_hp)? {
                    Ok(())
                } else {
                    Err(CtlError(format!(
                        "Horizon-Native goto failed to reach ({},{},{})",
                        pos.x, pos.y, pos.z
                    )))
                }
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
                for attempt in 0..(*max_attempts) {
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
                        // Horizon-Native chunk exploration (zero Baritone required).
                        native_explore_step(ctl, attempt);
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
                        "[TaskEngine] Located {target} at ({x}, {z}); routing via Horizon-Native..."
                    );
                    record_event(ctl, "locate_hit", format!("{target} -> ({x}, {z})"));
                    let cur_y = ctl.state().map(|s| s.block_pos.y).unwrap_or(64);
                    let _ = native_navigate_to(
                        ctl,
                        BlockPos { x, y: cur_y, z },
                        24,
                        *timeout_s,
                        self.min_hp,
                    )?;
                }
                Ok(())
            }
            ActionStep::Collect { radius } => {
                let _ = ctl.collect(*radius);
                let _ = organize_inventory(ctl);
                Ok(())
            }
            ActionStep::BuildNetherPortal => {
                let msg = crate::actions::horizon_portal::native_build_and_enter_nether_portal(
                    ctl,
                    self.min_hp,
                )?;
                println!("[TaskEngine] {msg}");
                record_event(ctl, "nether_portal", msg);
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
            ActionStep::LootNearbyStructures {
                max_risk,
                max_distance,
                timeout_s,
            } => {
                let risk = crate::storage::RiskLevel::parse(max_risk);
                let got = crate::actions::horizon_loot::prescan_and_loot_structures(
                    ctl,
                    risk,
                    *max_distance,
                    self.allow_cheat_locate,
                    *timeout_s,
                    self.min_hp,
                )?;
                if got > 0 {
                    println!("[TaskEngine] Looted {got} useful item(s) from nearby structure(s)");
                }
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
