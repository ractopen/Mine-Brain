//! Stall detection and auto-unstick for the Baritone monitor loop.

use super::baritone::*;
use super::baritone_monitor::WaitState;
use crate::ctl::{CtlClient, CtlError, CtlResult};
use crate::runlog::record_event;
use crate::types::{BlockPos, PlayerState};

fn is_clearable_unstick_block(blk: &str, has_pick: bool) -> bool {
    let is_soft = blk.ends_with("_leaves")
        || matches!(
            blk,
            "dirt" | "grass_block" | "sand" | "gravel" | "snow" | "clay" | "soul_sand"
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
            ws.stall_polls += 1;
            // Fail fast after 4s if Baritone immediately rejected the command in chat.
            if ws.stall_polls == 4
                && let Ok(msgs) = ctl.messages()
                && let Some(err_line) = msgs.iter().take(4).find(|m| {
                    m.contains("Unable to mine")
                        || m.contains("No path to the goal")
                        || m.contains("Unable to do it")
                })
            {
                let _ = self.stop(ctl);
                record_event(ctl, "rejected", err_line.clone());
                return Err(CtlError(format!("Baritone rejected goal: {err_line}")));
            }
            // Auto-unstick at 12 polls (avoids interrupting 3-5s bare-hand wood/ore breaks).
            if ws.stall_polls == 12 && !ws.unstuck_tried {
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
                // Clear forward blocking blocks at feet/eye/head level.
                let yaw_rad = st.yaw.to_radians();
                let fx = (-yaw_rad.sin()).round() as i32;
                let fz = yaw_rad.cos().round() as i32;
                for dy in [1_i32, 0, 2] {
                    try_clear(
                        ctl,
                        BlockPos {
                            x: st.block_pos.x + fx,
                            y: base_y + dy,
                            z: st.block_pos.z + fz,
                        },
                        has_pick,
                    );
                }
                let _ = ctl.run_raw(&["move", "back", "0.8"]);
                let _ = self.resume(ctl);
            }
            if ws.stall_polls >= 24 {
                let _ = self.stop(ctl);
                record_event(
                    ctl,
                    "stalled",
                    format!(
                        "Stalled 24 polls near ({},{},{})",
                        st.block_pos.x, st.block_pos.y, st.block_pos.z
                    ),
                );
                return Err(CtlError(format!(
                    "Baritone stalled near ({}, {}, {})",
                    st.block_pos.x, st.block_pos.y, st.block_pos.z
                )));
            }
        } else {
            ws.stall_polls = 0;
            ws.unstuck_tried = false;
            ws.anchor_xz = Some((st.block_pos.x, st.block_pos.z));
        }
        Ok(())
    }
}
