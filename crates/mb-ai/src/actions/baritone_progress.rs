//! Stall detection and auto-unstick for the Baritone monitor loop.

use super::baritone::*;
use super::baritone_monitor::WaitState;
use crate::ctl::{CtlClient, CtlError, CtlResult};
use crate::runlog::record_event;
use crate::types::{BlockPos, PlayerState};

fn is_mc26_ground_cover(blk: &str) -> bool {
    matches!(
        blk,
        "leaf_litter" | "wildflowers" | "pink_petals" | "bush" | "firefly_bush" | "moss_carpet"
    )
}

fn is_foliage_obstruction(blk: &str) -> bool {
    is_mc26_ground_cover(blk)
        || blk.ends_with("_leaves")
        || blk.ends_with("_carpet")
        || blk.ends_with("_sapling")
        || matches!(
            blk,
            "short_grass"
                | "tall_grass"
                | "fern"
                | "large_fern"
                | "dead_bush"
                | "sweet_berry_bush"
                | "vine"
                | "snow"
                | "dandelion"
                | "poppy"
                | "azalea"
                | "flowering_azalea"
                | "sugar_cane"
        )
}

fn is_clearable_unstick_block(blk: &str, has_pick: bool) -> bool {
    let is_soft = is_foliage_obstruction(blk)
        || matches!(
            blk,
            "dirt" | "grass_block" | "sand" | "gravel" | "clay" | "soul_sand"
        );
    let is_stone = has_pick
        && (blk.ends_with("_ore")
            || matches!(
                blk,
                "stone"
                    | "cobblestone"
                    | "deepslate"
                    | "cobbled_deepslate"
                    | "andesite"
                    | "diorite"
                    | "granite"
                    | "tuff"
                    | "calcite"
                    | "sandstone"
                    | "netherrack"
            ));
    is_soft || is_stone
}

fn try_clear(ctl: &dyn CtlClient, pos: BlockPos, has_pick: bool) {
    let blk = ctl.block(pos).unwrap_or_default();
    if is_clearable_unstick_block(&blk, has_pick) {
        if let Ok((slots, _, _)) = ctl.inventory()
            && let Some(tool) = crate::tools::pick_best_tool_in_hotbar(
                &slots,
                crate::tools::tool_type_for_block(&blk, "pickaxe"),
            )
        {
            let _ = ctl.select(tool);
        }
        let _ = ctl.break_block(pos);
    }
}

fn try_clear_foliage(ctl: &dyn CtlClient, pos: BlockPos) {
    let blk = ctl.block(pos).unwrap_or_default();
    if is_foliage_obstruction(&blk) {
        let _ = ctl.break_block(pos);
    }
}

impl BaritoneClient {
    /// Track inventory/position progress; auto-unstick, fail fast on rejected goals, and abort stalls.
    pub(super) fn check_progress(
        &self,
        ctl: &dyn CtlClient,
        st: &PlayerState,
        ws: &mut WaitState,
    ) -> CtlResult<()> {
        let cur_inv_total: i32 = ctl
            .inventory()
            .map(|(s, _, _)| s.iter().map(|x| x.count).sum())
            .unwrap_or(ws.last_inv_total);
        let inv_changed = cur_inv_total != ws.last_inv_total;
        ws.last_inv_total = cur_inv_total;

        let near_anchor = ws
            .anchor_xz
            .map(|(ax, az)| (st.block_pos.x - ax).abs() <= 1 && (st.block_pos.z - az).abs() <= 1)
            .unwrap_or(false);

        if near_anchor && !inv_changed {
            let since = *ws.stall_since.get_or_insert_with(std::time::Instant::now);
            let stall_s = since.elapsed().as_secs();
            // Fail fast after 4s only on hard fatal Baritone rejections (e.g. allowBreak=false).
            // "No path to the goal" during MineProcess only blacklists ONE unreachable vein before
            // Baritone automatically re-paths to the next closest vein, so wait until after Unstick (16s).
            if stall_s >= 4 && !ws.hard_reject_checked {
                ws.hard_reject_checked = true;
                if let Ok(msgs) = ctl.messages()
                    && let Some(err_line) = msgs
                        .iter()
                        .take(2)
                        .find(|m| m.contains("Unable to mine") || m.contains("Unable to do it"))
                {
                    let _ = self.stop(ctl);
                    record_event(ctl, "rejected", err_line.clone());
                    return Err(CtlError(format!("Baritone rejected goal: {err_line}")));
                }
            }
            if stall_s >= 16 && !ws.soft_reject_checked {
                ws.soft_reject_checked = true;
                if let Ok(msgs) = ctl.messages()
                    && let Some(err_line) = msgs
                        .iter()
                        .take(2)
                        .find(|m| m.contains("No path to the goal"))
                {
                    let _ = self.stop(ctl);
                    record_event(ctl, "rejected", err_line.clone());
                    return Err(CtlError(format!("Baritone rejected goal: {err_line}")));
                }
            }
            // Fast 5s ground-cover sweep: MC 26.3 leaf_litter/wildflowers freeze baritone-rs in 5s
            // (TimedOut); clearing adjacent 1-tick ground cover early avoids 12-24s forest stalls.
            if stall_s >= 5 && !ws.ground_cover_swept {
                ws.ground_cover_swept = true;
                let mut cleared_any = false;
                for (dx, dz) in [(0, 0), (1, 0), (-1, 0), (0, 1), (0, -1)] {
                    for dy in [0_i32, 1] {
                        let p = BlockPos {
                            x: st.block_pos.x + dx,
                            y: st.block_pos.y + dy,
                            z: st.block_pos.z + dz,
                        };
                        let blk = ctl.block(p).unwrap_or_default();
                        if is_mc26_ground_cover(&blk) {
                            if !cleared_any {
                                let _ = self.pause(ctl);
                                cleared_any = true;
                            }
                            let _ = ctl.break_block(p);
                        }
                    }
                }
                if cleared_any {
                    let _ = self.resume(ctl);
                }
            }
            // Auto-unstick at 12s (avoids interrupting 3-5s bare-hand wood/ore breaks).
            if stall_s >= 12 && !ws.unstuck_tried {
                ws.unstuck_tried = true;
                println!(
                    "[Unstick] Stuck near ({},{},{}) — clearing headroom/pit walls & stepping back...",
                    st.block_pos.x, st.block_pos.y, st.block_pos.z
                );
                record_event(
                    ctl,
                    "auto_unstick",
                    format!(
                        "Stuck near ({},{},{}); clearing headroom + blocking blocks",
                        st.block_pos.x, st.block_pos.y, st.block_pos.z
                    ),
                );
                let _ = self.pause(ctl);
                crate::tick::wait(std::time::Duration::from_millis(150));
                let has_pick = has_any_pickaxe(ctl);
                if has_pick
                    && let Ok((slots, _, _)) = ctl.inventory()
                    && let Some(pick) = crate::tools::pick_best_tool_in_hotbar(&slots, "pickaxe")
                {
                    let _ = ctl.select(pick);
                }
                // Normalize Y if caught mid-jump in a 1x1 pit.
                let below = BlockPos {
                    y: st.block_pos.y - 1,
                    ..st.block_pos
                };
                let base_y = if ctl.block(below).unwrap_or_default() == "air" {
                    st.block_pos.y - 1
                } else {
                    st.block_pos.y
                };
                // Clear MC 26.3 ground-cover/foliage (e.g. leaf_litter) in all 4 cardinal cells around feet/head,
                // since baritone-rs v0.1.0 can get permanently TimedOut-stuck on flat leaf_litter blocks.
                for (dx, dz) in [(0, 0), (1, 0), (-1, 0), (0, 1), (0, -1)] {
                    for dy in [0_i32, 1] {
                        try_clear_foliage(
                            ctl,
                            BlockPos {
                                x: st.block_pos.x + dx,
                                y: base_y + dy,
                                z: st.block_pos.z + dz,
                            },
                        );
                    }
                }
                // Clear overhead ceiling so jump-outs from 1x1 pits cannot bonk head.
                for dy in [2_i32, 3] {
                    try_clear(
                        ctl,
                        BlockPos {
                            x: st.block_pos.x,
                            y: base_y + dy,
                            z: st.block_pos.z,
                        },
                        has_pick,
                    );
                }
                // Clear forward blocking blocks (and orthogonal walls if wedged in a diagonal corner).
                let yaw_rad = st.yaw.to_radians();
                let fx = (-yaw_rad.sin()).round() as i32;
                let fz = yaw_rad.cos().round() as i32;
                let dirs: &[(i32, i32)] = if fx != 0 && fz != 0 {
                    &[(fx, fz), (fx, 0), (0, fz)]
                } else {
                    &[(fx, fz)]
                };
                for &(dx, dz) in dirs {
                    for dy in [1_i32, 0, 2] {
                        try_clear(
                            ctl,
                            BlockPos {
                                x: st.block_pos.x + dx,
                                y: base_y + dy,
                                z: st.block_pos.z + dz,
                            },
                            has_pick,
                        );
                    }
                }
                // Hold shift (sneak) while stepping back so Unstick can never walk backwards off a cliff.
                let _ = ctl.run_raw(&["key", "shift", "down"]);
                let _ = ctl.run_raw(&["move", "back", "0.5"]);
                let _ = ctl.run_raw(&["key", "shift", "up"]);
                let _ = self.resume(ctl);
            }
            if stall_s >= 24 {
                let _ = self.stop(ctl);
                record_event(
                    ctl,
                    "stalled",
                    format!(
                        "Stalled 24s near ({},{},{})",
                        st.block_pos.x, st.block_pos.y, st.block_pos.z
                    ),
                );
                return Err(CtlError(format!(
                    "Baritone stalled near ({}, {}, {})",
                    st.block_pos.x, st.block_pos.y, st.block_pos.z
                )));
            }
        } else {
            ws.stall_since = None;
            ws.ground_cover_swept = false;
            ws.hard_reject_checked = false;
            ws.soft_reject_checked = false;
            ws.unstuck_tried = false;
            ws.anchor_xz = Some((st.block_pos.x, st.block_pos.z));
        }
        Ok(())
    }
}
