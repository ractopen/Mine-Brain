//! Horizon-Native micro-controllers (`horizon-ctl blocks`, `light`, `goto`, `select`, `break`, `collect`).
//! Replaces clunky `baritone-rs v0.1.0` loops for tree chopping, safe 2x1 staircase stone digging,
//! local ore vein-mining, and true sky-light surface checks with 0ms exact tool selection.

use crate::baritone::find_nearby_hostile;
use crate::combat::{has_shield_equipped, try_block_off};
use crate::ctl::{CtlClient, CtlError, CtlResult};
use crate::inventory::organize_inventory;
use crate::runlog::record_event;
use crate::tools::{FOODS, pick_best_tool_in_hotbar, tool_type_for_block};
use crate::types::{BlockPos, strip_mc_prefix};
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

pub(super) fn is_liquid(blk: &str) -> bool {
    matches!(blk, "water" | "flowing_water" | "lava" | "flowing_lava")
}

pub(super) fn is_air_like(blk: &str) -> bool {
    blk.is_empty() || matches!(blk, "air" | "cave_air" | "void_air")
}

/// True when the cell above `pos` has sky light `>= 12` (genuinely outside under the sky, not in a hillside cave).
pub fn is_open_sky(ctl: &dyn CtlClient, pos: BlockPos) -> bool {
    let head = BlockPos {
        y: pos.y + 1,
        ..pos
    };
    ctl.sky_light(head).map(|s| s >= 12).unwrap_or(false)
}

/// Check that breaking `pos` will not expose adjacent water/lava and is not bedrock.
pub fn is_safe_voxel_break(world: &HashMap<BlockPos, String>, pos: BlockPos) -> bool {
    if let Some(blk) = world.get(&pos)
        && (blk == "bedrock" || is_liquid(blk))
    {
        return false;
    }
    for (dx, dy, dz) in [
        (1, 0, 0),
        (-1, 0, 0),
        (0, 1, 0),
        (0, -1, 0),
        (0, 0, 1),
        (0, 0, -1),
    ] {
        let nb = BlockPos {
            x: pos.x + dx,
            y: pos.y + dy,
            z: pos.z + dz,
        };
        if let Some(nblk) = world.get(&nb)
            && is_liquid(nblk)
        {
            return false;
        }
    }
    true
}

/// 0ms exact tool selection before breaking `blk` (`shovel`/`axe`/`pickaxe`/`sword`).
/// Promotes a matching tool from main inventory (`9..35`) if missing from hotbar.
pub fn select_exact_tool_for_block(ctl: &dyn CtlClient, blk: &str) {
    let kind = tool_type_for_block(blk, "hand");
    if kind == "hand" {
        return;
    }
    if let Ok((mut slots, _, _)) = ctl.inventory() {
        let mut pick = pick_best_tool_in_hotbar(&slots, kind).map(str::to_string);
        if pick.is_none() {
            let _ = organize_inventory(ctl);
            if let Ok((s2, _, _)) = ctl.inventory() {
                slots = s2;
                pick = pick_best_tool_in_hotbar(&slots, kind).map(str::to_string);
            }
        }
        if let Some(tool) = pick
            && ctl.state().ok().and_then(|s| s.held).as_deref() != Some(tool.as_str())
        {
            let _ = ctl.select(&tool);
        }
    }
}

pub(super) fn count_items_in_inv(ctl: &dyn CtlClient, items: &[String]) -> CtlResult<i32> {
    let (slots, _, _) = ctl.inventory()?;
    Ok(slots
        .iter()
        .filter(|s| items.iter().any(|it| strip_mc_prefix(it) == s.item))
        .map(|s| s.count)
        .sum())
}

/// Survival reflex between Horizon-Native micro-steps: death check, low oxygen, auto-eat, creeper/hostile evade.
pub(super) fn check_native_safety(ctl: &dyn CtlClient, min_hp: f64) -> CtlResult<()> {
    let st = ctl.state()?;
    if st.health <= 0.0 || st.screen.contains("dead") || st.screen.contains("death") {
        record_event(
            ctl,
            "player_death",
            "Player died during Horizon-Native step",
        );
        return Err(CtlError("Player died during Horizon-Native step".into()));
    }
    if st.air <= 90 {
        record_event(
            ctl,
            "drowning_escape",
            format!("Native low air={} at {:?}", st.air, st.block_pos),
        );
        let _ = ctl.run_raw(&["key", "space", "down"]);
        for _ in 0..6 {
            crate::tick::wait(Duration::from_millis(500));
            if ctl.state().map(|s| s.air >= 240).unwrap_or(false) {
                break;
            }
        }
        let _ = ctl.run_raw(&["key", "space", "up"]);
    }
    if st.food <= 12
        && let Ok((slots, _, _)) = ctl.inventory()
        && let Some(food) = slots.iter().find(|s| FOODS.contains(&s.item.as_str()))
    {
        let _ = ctl.select(&food.item);
        let _ = ctl.run_raw(&["mouse", "right", "down"]);
        crate::tick::wait(Duration::from_millis(1850));
        let _ = ctl.run_raw(&["mouse", "right", "up"]);
    }
    let skip = HashMap::new();
    if let Some((_, mob, dist, mpos)) = find_nearby_hostile(ctl, st.pos.1, 7.0, &skip) {
        let shielded = has_shield_equipped(ctl);
        if mob == "creeper" && !shielded && dist <= 6.5 {
            if let Ok((slots, _, _)) = ctl.inventory() {
                let _ = try_block_off(ctl, st.block_pos, mpos, &slots);
            }
            let away_x = 2.0 * st.pos.0 - mpos.0;
            let away_z = 2.0 * st.pos.2 - mpos.2;
            let _ = ctl.look_at(away_x, st.pos.1 + 1.0, away_z);
            let _ = ctl.run_raw(&["key", "ctrl", "down"]);
            let _ = ctl.run_raw(&["move", "forward", "1.6"]);
            let _ = ctl.run_raw(&["key", "ctrl", "up"]);
        } else if st.health <= min_hp {
            return Err(CtlError(format!(
                "Native safety stop: HP {:.1} <= {:.1} near '{mob}' ({dist:.1}m)",
                st.health, min_hp
            )));
        }
    }
    Ok(())
}

/// Horizon-Native tree chopper: uses `find_block` + native `goto` (zero `leaf_litter` stalls) +
/// exact 0ms axe select + full vertical trunk sweep (`y..y+4`) + `collect`.
/// Returns `Ok(true)` if `target_count` reached, `Ok(false)` to let caller fall back.
pub fn native_chop_trees(
    ctl: &dyn CtlClient,
    target_count: i32,
    count_items: &[String],
    blocks: &[String],
    timeout_s: u64,
    min_hp: f64,
) -> CtlResult<bool> {
    let start = Instant::now();
    let deadline = Duration::from_secs(timeout_s.min(90));
    let mut bad_bases: HashSet<(i32, i32)> = HashSet::new();
    println!("[Native] Horizon-Native tree chop (target >= {target_count})");

    while start.elapsed() < deadline {
        check_native_safety(ctl, min_hp)?;
        if count_items_in_inv(ctl, count_items)? >= target_count {
            let _ = ctl.collect(8);
            return Ok(true);
        }
        let st = ctl.state()?;
        let mut best: Option<(f64, BlockPos)> = None;
        for blk in blocks {
            if let Ok(hits) = ctl.find_block(blk, 36) {
                for p in hits {
                    if bad_bases.contains(&(p.x, p.z)) || (p.y - st.block_pos.y).abs() > 10 {
                        continue;
                    }
                    let d = st.block_pos.dist2(p);
                    if best.is_none_or(|(bd, _)| d < bd) {
                        best = Some((d, p));
                    }
                }
            }
        }
        let Some((_, base)) = best else {
            return Ok(false);
        };
        let sprint = st.food > 12;
        if ctl.goto(base, 2.5, sprint, 10).is_err() {
            bad_bases.insert((base.x, base.z));
            if bad_bases.len() >= 4 {
                return Ok(false);
            }
            continue;
        }
        let mut broke_any = false;
        for dy in -1..=4 {
            let p = BlockPos {
                x: base.x,
                y: base.y + dy,
                z: base.z,
            };
            let b = ctl.block(p).unwrap_or_default();
            if b.ends_with("_log") {
                select_exact_tool_for_block(ctl, &b);
                if ctl.break_block(p).is_ok() {
                    broke_any = true;
                }
                if count_items_in_inv(ctl, count_items)? >= target_count {
                    break;
                }
            }
        }
        let _ = ctl.collect(8);
        if !broke_any {
            bad_bases.insert((base.x, base.z));
        }
    }
    Ok(count_items_in_inv(ctl, count_items)? >= target_count)
}

pub use super::horizon_native_mine::{native_dig_down_for_stone, native_mine_nearby_vein};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_voxel_break_rejects_adjacent_water_and_lava() {
        let mut world = HashMap::new();
        let target = BlockPos { x: 0, y: 50, z: 0 };
        world.insert(target, "stone".to_string());
        assert!(is_safe_voxel_break(&world, target));

        world.insert(BlockPos { x: 0, y: 51, z: 0 }, "water".to_string());
        assert!(!is_safe_voxel_break(&world, target));

        world.insert(BlockPos { x: 0, y: 51, z: 0 }, "stone".to_string());
        world.insert(BlockPos { x: 1, y: 50, z: 0 }, "lava".to_string());
        assert!(!is_safe_voxel_break(&world, target));
    }
}
