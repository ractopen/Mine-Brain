//! craft (continued): items split to keep files small.

use super::craft::*;
use crate::ctl::{CtlClient, CtlError, CtlResult};
use crate::types::BlockPos;
use std::time::Duration;

/// Check whether a station block position has water directly on top or at player standing level.
pub(super) fn is_station_dry(ctl: &dyn CtlClient, pos: BlockPos) -> bool {
    let above = ctl
        .block(BlockPos {
            x: pos.x,
            y: pos.y + 1,
            z: pos.z,
        })
        .unwrap_or_default();
    if above == "water" || above == "flowing_water" {
        return false;
    }
    // Check if at least one adjacent horizontal standing spot is dry.
    [(1, 0, 0), (-1, 0, 0), (0, 0, 1), (0, 0, -1)]
        .iter()
        .any(|(dx, dy, dz)| {
            let b = ctl
                .block(BlockPos {
                    x: pos.x + dx,
                    y: pos.y + dy,
                    z: pos.z + dz,
                })
                .unwrap_or_default();
            b != "water" && b != "flowing_water"
        })
}

/// Cost-benefit max distance (blocks) to walk to an existing placed station instead of crafting/placing one here.
/// Compares travel time (~d / 4.3 s) against crafting/placing cost (~1.5 s) weighted by resource scarcity.
pub fn max_station_reuse_distance(
    station: &str,
    has_station_in_inv: bool,
    wood_planks: i32,
    stone_count: i32,
) -> f64 {
    if has_station_in_inv {
        // Placing a station we already hold takes ~0.5s; only walk if one is right next to us.
        return 6.0;
    }
    match station {
        "crafting_table" => {
            if wood_planks >= 16 {
                10.0 // Abundant wood: crafting right here (~1.5s) beats a >10m detour.
            } else if wood_planks >= 4 {
                16.0 // Moderate wood: worth a short walk to avoid burning 4 planks.
            } else {
                28.0 // Low/zero wood: saves chopping a tree.
            }
        }
        "furnace" => {
            if stone_count >= 24 {
                12.0 // Abundant cobble: craft locally if farther than 12m.
            } else {
                28.0 // Conserve cobble.
            }
        }
        _ => 12.0,
    }
}

/// Ensure a `crafting_table` or `furnace` is within reach using cost-benefit distance budgeting:
/// 1. Compute `max_dist` from current inventory abundance (if we have abundant wood/stone or already hold
///    the station, don't waste time walking far — craft/place right here instead!).
/// 2. Scan within `max_dist` for an existing DRY station and walk/pathfind to it only if faster.
/// 3. Otherwise craft & place a new station on dry ground.
///
/// Returns `(pos, placed_new)`.
pub fn ensure_station(ctl: &dyn CtlClient, station: &str) -> CtlResult<(BlockPos, bool)> {
    let cur_pos = ctl
        .state()
        .map(|s| s.block_pos)
        .unwrap_or(BlockPos { x: 0, y: 64, z: 0 });
    let has_in_inv = ctl
        .inventory()
        .map(|(slots, _, _)| slots.iter().any(|s| s.item == station && s.count > 0))
        .unwrap_or(false);
    let wood_planks = wood_plank_equivalents(ctl);
    let stone_count = total_matching(ctl, STONE_MATS).unwrap_or(0);
    let max_dist = max_station_reuse_distance(station, has_in_inv, wood_planks, stone_count);
    let scan_radius = (max_dist.ceil() as i32).clamp(6, 28);

    if let Ok(mut found) = ctl.find_block(station, scan_radius) {
        // Keep only dry stations within our cost-benefit distance budget.
        found.retain(|p| cur_pos.dist2(*p).sqrt() <= max_dist && is_station_dry(ctl, *p));
        if !found.is_empty() {
            found.sort_by_key(|p| (cur_pos.dist2(*p) * 10.0) as i64);
            for &pos in found.iter().take(2) {
                let dist = cur_pos.dist2(pos).sqrt();
                let _ = ctl.goto(pos, 2.5, false, 10);
                if let Ok(st) = ctl.state()
                    && st.block_pos.dist2(pos).sqrt() <= 4.2
                {
                    return Ok((pos, false));
                }
                // Terrain/ledge blocked straight-line goto: use Baritone pathfinding only if still within budget.
                if dist <= max_dist {
                    let b = crate::baritone::BaritoneClient::default();
                    let _ = b.goto_xyz(ctl, pos);
                    let wait_res = b.wait_while(ctl, 15, 500, 6.0, |c| {
                        let st = c.state()?;
                        Ok(st.block_pos.dist2(pos).sqrt() <= 4.0)
                    });
                    let _ = b.stop(ctl);
                    if wait_res.is_ok() {
                        return Ok((pos, false));
                    }
                    if let Ok(st) = ctl.state()
                        && st.block_pos.dist2(pos).sqrt() <= 4.2
                    {
                        return Ok((pos, false));
                    }
                }
            }
        }
    }
    if ensure_in_hotbar(ctl, station).is_err() {
        if station == "crafting_table" {
            if find_slot_matching(ctl, PLANKS, 4)?.is_none()
                && find_slot_matching(ctl, LOGS, 1)?.is_some()
            {
                let _ = craft_2x2(ctl, "planks");
            }
            let _ = craft_2x2(ctl, "crafting_table");
            let _ = ensure_in_hotbar(ctl, station);
        } else if station == "furnace" && total_matching(ctl, STONE_MATS)? >= 8 {
            let _ = craft_3x3(ctl, "furnace");
            let _ = ensure_in_hotbar(ctl, station);
        }
    }
    let st = ctl.state()?;
    let mut candidates = Vec::new();
    for dy in [0_i32, 1, -1] {
        for dx in -2_i32..=2 {
            for dz in -2_i32..=2 {
                if dx == 0 && dz == 0 && (dy == 0 || dy == 1) {
                    continue;
                }
                if dx.abs() + dz.abs() > 3 {
                    continue;
                }
                candidates.push(BlockPos {
                    x: st.block_pos.x + dx,
                    y: st.block_pos.y + dy,
                    z: st.block_pos.z + dz,
                });
            }
        }
    }
    // Prefer dry, well-supported air spots (never place a station submerged or with water above our head).
    for pos in &candidates {
        let blk = ctl.block(*pos).unwrap_or_default();
        let above = ctl
            .block(BlockPos {
                x: pos.x,
                y: pos.y + 1,
                z: pos.z,
            })
            .unwrap_or_default();
        if above == "water" || above == "flowing_water" {
            continue;
        }
        if matches!(
            blk.as_str(),
            "air"
                | "cave_air"
                | "short_grass"
                | "tall_grass"
                | "fern"
                | "leaf_litter"
                | "snow"
                | "dead_bush"
        ) && ctl.place(*pos, Some(station), false).is_ok()
        {
            std::thread::sleep(Duration::from_millis(150));
            return Ok((*pos, true));
        }
    }
    // Fallback: clear one adjacent dry block (never break into water — mining underwater is 5x-25x slower and floods the pocket!).
    let slots = ctl.inventory().ok().map(|(s, _, _)| s).unwrap_or_default();
    let pick_opt = crate::tools::pick_best_tool_in_hotbar(&slots, "pickaxe").map(str::to_string);
    let foot_blk = ctl.block(st.block_pos).unwrap_or_default();
    let head_blk = ctl
        .block(BlockPos {
            x: st.block_pos.x,
            y: st.block_pos.y + 1,
            z: st.block_pos.z,
        })
        .unwrap_or_default();
    let submerged = foot_blk == "water"
        || foot_blk == "flowing_water"
        || head_blk == "water"
        || head_blk == "flowing_water";
    for (dx, dy, dz) in [(1, 0, 0), (-1, 0, 0), (0, 0, 1), (0, 0, -1)] {
        if submerged {
            break;
        }
        let pos = BlockPos {
            x: st.block_pos.x + dx,
            y: st.block_pos.y + dy,
            z: st.block_pos.z + dz,
        };
        let blk = ctl.block(pos).unwrap_or_default();
        let adj_water = [(1, 0, 0), (-1, 0, 0), (0, 1, 0), (0, 0, 1), (0, 0, -1)]
            .iter()
            .any(|(nx, ny, nz)| {
                let nb = ctl
                    .block(BlockPos {
                        x: pos.x + nx,
                        y: pos.y + ny,
                        z: pos.z + nz,
                    })
                    .unwrap_or_default();
                nb == "water" || nb == "flowing_water"
            });
        if adj_water {
            continue;
        }
        let is_soft = blk.ends_with("_leaves")
            || matches!(
                blk.as_str(),
                "dirt" | "grass_block" | "sand" | "gravel" | "netherrack"
            );
        let is_stone = matches!(
            blk.as_str(),
            "stone" | "deepslate" | "andesite" | "diorite" | "granite" | "tuff" | "cobblestone"
        );
        if is_soft || (is_stone && pick_opt.is_some()) {
            if is_stone && let Some(ref p) = pick_opt {
                let _ = ctl.select(p);
            }
            if ctl.break_block(pos).is_ok() {
                let _ = ensure_in_hotbar(ctl, station);
                if ctl.place(pos, Some(station), false).is_ok() {
                    std::thread::sleep(Duration::from_millis(150));
                    return Ok((pos, true));
                }
            }
        }
    }
    Err(CtlError(format!("Could not find or place {station}")))
}
