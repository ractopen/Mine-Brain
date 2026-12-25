//! Horizon-Native micro-controllers (`horizon-ctl blocks`, `light`, `goto`, `select`, `break`, `collect`).
//! Zero-pause execution: caches hotbar tools (`ToolCache`), throttles safety checks (`SafetyClock`),
//! and reads `break` replies directly to detect tool breakage in 0ms without redundant RPCs.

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

/// Zero-pause hotbar tool cache: eliminates redundant `inventory()` + `state()` RPCs before every block break.
#[derive(Debug, Default)]
pub struct ToolCache {
    pub held: Option<String>,
    best: HashMap<&'static str, String>,
}

impl ToolCache {
    pub fn sync(ctl: &dyn CtlClient) -> Self {
        let mut tc = Self::default();
        tc.refresh(ctl, false);
        tc
    }

    pub fn refresh(&mut self, ctl: &dyn CtlClient, promote_missing: bool) {
        if promote_missing {
            let _ = organize_inventory(ctl);
        }
        self.best.clear();
        if let Ok((slots, _, _)) = ctl.inventory() {
            for kind in ["pickaxe", "shovel", "axe", "sword"] {
                if let Some(t) = pick_best_tool_in_hotbar(&slots, kind) {
                    self.best.insert(kind, t.to_string());
                }
            }
        }
        self.held = ctl.state().ok().and_then(|s| s.held);
    }

    /// Ensure the exact tool for `blk` is selected (0 RPCs if already held, 1 `select` RPC on switch).
    pub fn ensure_for_block(&mut self, ctl: &dyn CtlClient, blk: &str) {
        let kind = tool_type_for_block(blk, "hand");
        if kind == "hand" {
            return;
        }
        if !self.best.contains_key(kind) {
            self.refresh(ctl, true);
        }
        if let Some(tool) = self.best.get(kind).cloned()
            && self.held.as_deref() != Some(tool.as_str())
            && ctl.select(&tool).is_ok()
        {
            self.held = Some(tool);
        }
    }

    /// Select exact tool, break `pos`, and update `held` directly from `horizon-ctl break`'s JSON reply.
    pub fn break_block_fast(&mut self, ctl: &dyn CtlClient, pos: BlockPos, blk: &str) -> bool {
        let want_tool = tool_type_for_block(blk, "hand") != "hand";
        self.ensure_for_block(ctl, blk);
        let Ok(reply) = ctl.break_block(pos) else {
            return false;
        };
        let after_held = reply
            .get("held")
            .and_then(|h| h.get("item"))
            .and_then(|v| v.as_str())
            .map(|s| strip_mc_prefix(s).to_string());
        if want_tool && self.held.is_some() && after_held.is_none() {
            // Tool broke on this block -> promote any backup from main inventory immediately.
            self.refresh(ctl, true);
        } else if after_held.is_some() {
            self.held = after_held;
        }
        true
    }
}

/// Throttles safety scans so back-to-back block breaks never pause for `entities()` RPCs.
pub struct SafetyClock {
    last: Instant,
    interval: Duration,
}

impl SafetyClock {
    pub fn new(ms: u64) -> Self {
        Self {
            last: Instant::now() - Duration::from_secs(10),
            interval: Duration::from_millis(ms),
        }
    }

    pub fn tick(&mut self, ctl: &dyn CtlClient, min_hp: f64, force: bool) -> CtlResult<()> {
        if force || self.last.elapsed() >= self.interval {
            self.last = Instant::now();
            check_native_safety(ctl, min_hp)?;
        }
        Ok(())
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

/// Survival reflex between Horizon-Native hops: death check, oxygen, auto-eat, creeper sprint-away.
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

/// Horizon-Native zero-pause tree chopper: walks to trunk base, fetches one `7x9x7` box around the tree,
/// chops all reachable trunk logs back-to-back using `ToolCache` (0ms between logs), then `collect(8)` once.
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
    let mut tools = ToolCache::sync(ctl);
    let mut safety = SafetyClock::new(1500);
    println!("[Native] Horizon-Native tree chop (target >= {target_count})");

    while start.elapsed() < deadline {
        safety.tick(ctl, min_hp, false)?;
        let cur_count = count_items_in_inv(ctl, count_items)?;
        if cur_count >= target_count {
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
        let goto_ok = ctl.goto(base, 2.2, st.food > 12, 8).is_ok();
        let after_pos = ctl.state().map(|s| s.block_pos).unwrap_or(st.block_pos);
        if !goto_ok || (after_pos.y - base.y).abs() > 2 || after_pos.dist2(base) > 16.0 {
            // Walled in a pit or blocked by terrain: use 3D mb-pathfinder to dig/pillar out to the tree!
            let _ = super::horizon_path::native_navigate_to(ctl, base, 2, 16, min_hp);
        }
        // Snapshot the whole trunk column in ONE RPC and chop all reachable logs continuously.
        let tree_box = ctl
            .blocks_box(
                BlockPos {
                    x: base.x - 1,
                    y: base.y - 1,
                    z: base.z - 1,
                },
                BlockPos {
                    x: base.x + 1,
                    y: base.y + 5,
                    z: base.z + 1,
                },
            )
            .unwrap_or_default();
        let mut logs: Vec<(BlockPos, String)> = tree_box
            .into_iter()
            .filter(|(_, b)| b.ends_with("_log"))
            .collect();
        logs.sort_by_key(|(p, _)| (p.x != base.x || p.z != base.z, p.y));
        let mut broke = 0i32;
        let need = target_count - cur_count;
        for (p, b) in logs {
            if broke >= need {
                break;
            }
            if tools.break_block_fast(ctl, p, &b) {
                broke += 1;
            }
        }
        let _ = ctl.collect(8);
        if broke == 0 {
            bad_bases.insert((base.x, base.z));
            if bad_bases.len() >= 5 {
                return Ok(false);
            }
        }
    }
    Ok(count_items_in_inv(ctl, count_items)? >= target_count)
}

pub use super::horizon_native_mine::{
    is_open_sky, native_dig_down_for_stone, native_mine_nearby_vein,
};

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
