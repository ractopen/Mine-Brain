//! Pre-cached decision queue, action completion verifier, wait-time utility planner,
//! and anti-repickup trash-zone guard for zero-pause Horizon-Native execution.

use super::horizon_native::count_items_in_inv;
use crate::ctl::{CtlClient, CtlResult};
use crate::types::BlockPos;
use std::collections::{HashSet, VecDeque};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

const TRASH_ZONE_TTL_SECS: u64 = 90;

static TRASH_ZONES: OnceLock<Mutex<Vec<(BlockPos, Instant)>>> = OnceLock::new();

fn trash_store() -> &'static Mutex<Vec<(BlockPos, Instant)>> {
    TRASH_ZONES.get_or_init(|| Mutex::new(Vec::new()))
}

/// Record where non-lava trash was just thrown so `safe_collect` never vacuums it back up.
pub fn record_trash_drop(pos: BlockPos) {
    if let Ok(mut guard) = trash_store().lock() {
        let now = Instant::now();
        guard.retain(|(_, ts)| now.duration_since(*ts).as_secs() < TRASH_ZONE_TTL_SECS);
        guard.push((pos, now));
    }
}

/// True if `pos` is within `radius` blocks of any non-lava trash dropped in the last 90 seconds.
pub fn near_recent_trash(pos: BlockPos, radius: f64) -> bool {
    let r2 = radius * radius;
    if let Ok(mut guard) = trash_store().lock() {
        let now = Instant::now();
        guard.retain(|(_, ts)| now.duration_since(*ts).as_secs() < TRASH_ZONE_TTL_SECS);
        return guard.iter().any(|(tp, _)| tp.dist2(pos) <= r2);
    }
    false
}

/// True only when stepping onto `pos` is dry, non-lava, and has solid footing within 1 block below.
fn is_safe_step_pos(ctl: &dyn CtlClient, pos: BlockPos) -> (bool, bool) {
    let bp = |x, y, z| BlockPos { x, y, z };
    let Ok(w) = ctl.blocks_box(bp(pos.x, pos.y - 2, pos.z), bp(pos.x, pos.y + 1, pos.z)) else {
        return (false, false);
    };
    let at = w.get(&pos).map(String::as_str).unwrap_or("air");
    let head = w
        .get(&bp(pos.x, pos.y + 1, pos.z))
        .map(String::as_str)
        .unwrap_or("air");
    let below1 = w
        .get(&bp(pos.x, pos.y - 1, pos.z))
        .map(String::as_str)
        .unwrap_or("air");
    let below2 = w
        .get(&bp(pos.x, pos.y - 2, pos.z))
        .map(String::as_str)
        .unwrap_or("air");
    let has_lava = [at, head, below1, below2]
        .iter()
        .any(|b| b.contains("lava") || *b == "fire" || *b == "magma_block");
    if has_lava {
        return (false, false);
    }
    let has_water = at.contains("water") || head.contains("water") || below1.contains("water");
    let has_floor =
        !super::horizon_native::is_air_like(below1) || !super::horizon_native::is_air_like(below2);
    (has_floor && !has_water, has_water)
}

/// Pick up drops at `anchor` without re-collecting recently thrown trash or walking into lava/water.
pub fn safe_collect(ctl: &dyn CtlClient, anchor: BlockPos, radius: i32) {
    let (dry_safe, is_water) = is_safe_step_pos(ctl, anchor);
    if !dry_safe && !is_water {
        return;
    }
    if near_recent_trash(anchor, (radius as f64) + 3.0) {
        let near = if is_water { 1.4 } else { 0.45 };
        let _ = ctl.goto(anchor, near, false, 4);
    } else if is_water {
        let _ = ctl.goto(anchor, 1.4, false, 4);
    } else {
        let _ = ctl.collect(radius);
    }
}

/// Verify that mining at `pos` actually increased `count_items` in inventory; if the block broke
/// but the drop is still on the ground, step onto `pos` ONLY if it is dry & lava-free (or stay at
/// the edge if water flowed in, and skip completely if lava/cliff is beneath `pos`).
pub fn verify_drop_collected(
    ctl: &dyn CtlClient,
    pos: BlockPos,
    count_items: &[String],
    before_count: i32,
) -> CtlResult<i32> {
    let after = count_items_in_inv(ctl, count_items)?;
    if after > before_count {
        return Ok(after);
    }
    let (dry_safe, is_water) = is_safe_step_pos(ctl, pos);
    if !dry_safe && !is_water {
        // Lava, fire, or deep pit at `pos` — do NOT walk into it!
        return Ok(after);
    }
    let near = if is_water { 1.4 } else { 0.45 };
    let _ = ctl.goto(pos, near, false, 4);
    std::thread::sleep(Duration::from_millis(140));
    let retry = count_items_in_inv(ctl, count_items)?;
    if retry > before_count || is_water {
        return Ok(retry);
    }
    safe_collect(ctl, pos, 4);
    count_items_in_inv(ctl, count_items)
}

/// Estimated travel + vertical climb/dig cost in seconds between two coordinates.
pub fn estimate_travel_secs(from: BlockPos, to: BlockPos) -> f64 {
    let hdist = (((to.x - from.x).pow(2) + (to.z - from.z).pow(2)) as f64).sqrt();
    let dy = (to.y - from.y).abs() as f64;
    // ~4.3 blocks/s flat walk + extra 0.55s per vertical block (staircasing/mining).
    hdist / 4.3 + dy * 0.55
}

/// Pre-cached, greedy nearest-neighbor TSP route queue for zero-pause multi-target execution.
/// Instead of re-querying `find_block` after every single block/vein, we pre-order all candidates
/// once by estimated completion time and pop consecutive targets immediately.
pub struct TargetQueue {
    queue: VecDeque<BlockPos>,
    cached_at: Instant,
    ttl: Duration,
}

impl TargetQueue {
    pub fn new(ttl_secs: u64) -> Self {
        Self {
            queue: VecDeque::new(),
            cached_at: Instant::now() - Duration::from_secs(ttl_secs + 1),
            ttl: Duration::from_secs(ttl_secs),
        }
    }

    pub fn is_stale(&self) -> bool {
        self.queue.is_empty() || self.cached_at.elapsed() >= self.ttl
    }

    pub fn clear(&mut self) {
        self.queue.clear();
    }

    /// Pre-sort `candidates` into a shortest-time chain starting from `origin` (nearest-neighbor TSP).
    pub fn refill(&mut self, origin: BlockPos, mut candidates: Vec<BlockPos>, max_len: usize) {
        self.queue.clear();
        self.cached_at = Instant::now();
        let mut cursor = origin;
        while !candidates.is_empty() && self.queue.len() < max_len {
            let best_idx = candidates
                .iter()
                .enumerate()
                .min_by(|(_, a), (_, b)| {
                    estimate_travel_secs(cursor, **a).total_cmp(&estimate_travel_secs(cursor, **b))
                })
                .map(|(i, _)| i)
                .unwrap_or(0);
            let next = candidates.swap_remove(best_idx);
            cursor = next;
            self.queue.push_back(next);
        }
    }

    /// Pop the next valid (non-blacklisted) target from the pre-cached queue without any RPC pause.
    pub fn pop_valid(&mut self, bad: &HashSet<BlockPos>) -> Option<BlockPos> {
        while let Some(pos) = self.queue.pop_front() {
            if !bad.contains(&pos) {
                return Some(pos);
            }
        }
        None
    }
}

/// Utility decision for how to spend a known wait window (e.g. furnace smelting `rem_s` seconds).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WaitPlan {
    /// Wait is almost over (< 5s): stay right at the station ready to grab output immediately.
    StayReady,
    /// Medium wait or cluttered inventory: organize hotbar/armor + prune trash (anti-repickup verified).
    OrganizeAndPrune,
    /// Long surface wait & low wood: chop nearby logs and return before finish.
    ChopNearbyWood,
    /// Long underground wait: vein-mine nearby coal/iron ores and return before finish.
    MineNearbyVein,
}

/// Pure, unit-testable wait-time utility chooser ("how long will it take — do useful work or stay & organize?").
pub fn plan_wait_window(
    rem_s: u64,
    free_slots: usize,
    has_clutter: bool,
    needs_wood: bool,
    on_surface: bool,
) -> WaitPlan {
    if rem_s < 5 {
        return WaitPlan::StayReady;
    }
    if free_slots < 8 || has_clutter {
        return WaitPlan::OrganizeAndPrune;
    }
    if rem_s >= 18 && needs_wood && on_surface {
        return WaitPlan::ChopNearbyWood;
    }
    if rem_s >= 14 {
        return WaitPlan::MineNearbyVein;
    }
    if rem_s >= 6 {
        return WaitPlan::OrganizeAndPrune;
    }
    WaitPlan::StayReady
}

/// Execute the wait-time utility loop near a furnace (`fpos`): organizes inventory & prunes trash
/// (with anti-repickup verification), chops nearby wood, or vein-mines ores when time allows,
/// then returns to `fpos` and watches until `wait_s` expires.
pub fn run_furnace_wait_window(ctl: &dyn CtlClient, fpos: BlockPos, wait_s: u64, needs_wood: bool) {
    use super::inventory_prune::{inventory_clutter_status, prune_inventory_clutter};
    let start = Instant::now();
    let total = Duration::from_secs(wait_s);
    let mut organized = false;
    while start.elapsed() < total {
        if ctl.block(fpos).map(|b| b != "furnace").unwrap_or(false) {
            break;
        }
        let rem = total.saturating_sub(start.elapsed()).as_secs();
        let (free_slots, has_clutter) = inventory_clutter_status(ctl);
        let on_surf = super::horizon_native::is_open_sky(ctl, fpos);
        match plan_wait_window(
            rem,
            free_slots,
            has_clutter && !organized,
            needs_wood,
            on_surf,
        ) {
            WaitPlan::OrganizeAndPrune if !organized => {
                organized = true;
                println!("[Smelt] Wait window ({rem}s): organizing inventory & pruning clutter...");
                let _ = prune_inventory_clutter(ctl, 10);
                let _ = crate::inventory::organize_inventory(ctl);
            }
            WaitPlan::ChopNearbyWood => {
                let logs = ["oak_log", "birch_log", "spruce_log", "dark_oak_log"]
                    .map(str::to_string)
                    .to_vec();
                println!("[Smelt] Wait window ({rem}s): opportunistic wood chop...");
                let _ = super::horizon_native::native_chop_trees(
                    ctl,
                    6,
                    &logs,
                    &logs,
                    rem.saturating_sub(6).min(24),
                    8.0,
                );
                break;
            }
            WaitPlan::MineNearbyVein => {
                let ores = ["coal_ore", "iron_ore"].map(str::to_string).to_vec();
                let items = ["coal", "raw_iron"].map(str::to_string).to_vec();
                let (_, mined) =
                    super::horizon_native::native_mine_nearby_vein(ctl, &ores, &items, 99, 8.0)
                        .unwrap_or((false, 0));
                if mined == 0 {
                    if !organized {
                        let _ = prune_inventory_clutter(ctl, 10);
                        let _ = crate::inventory::organize_inventory(ctl);
                    }
                    break;
                }
            }
            _ => break,
        }
    }
    if ctl
        .state()
        .map(|s| s.block_pos.dist2(fpos) > 12.0)
        .unwrap_or(false)
        && ctl.goto(fpos, 2.5, false, 10).is_err()
    {
        let _ = super::horizon_path::native_navigate_to(ctl, fpos, 2, 12, 8.0);
    }
    while start.elapsed() < total {
        if ctl.block(fpos).map(|b| b != "furnace").unwrap_or(false) {
            break;
        }
        std::thread::sleep(
            total
                .saturating_sub(start.elapsed())
                .min(Duration::from_secs(2)),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn target_queue_orders_nearest_neighbor_chain() {
        let mut q = TargetQueue::new(30);
        let origin = BlockPos { x: 0, y: 0, z: 0 };
        let pts = vec![
            BlockPos { x: 20, y: 0, z: 0 },
            BlockPos { x: 3, y: 0, z: 0 },
            BlockPos { x: 6, y: 0, z: 0 },
            BlockPos { x: 18, y: 0, z: 0 },
        ];
        q.refill(origin, pts, 8);
        let bad = HashSet::new();
        assert_eq!(q.pop_valid(&bad), Some(BlockPos { x: 3, y: 0, z: 0 }));
        assert_eq!(q.pop_valid(&bad), Some(BlockPos { x: 6, y: 0, z: 0 }));
        assert_eq!(q.pop_valid(&bad), Some(BlockPos { x: 18, y: 0, z: 0 }));
        assert_eq!(q.pop_valid(&bad), Some(BlockPos { x: 20, y: 0, z: 0 }));
    }

    #[test]
    fn wait_window_chooses_right_utility_action() {
        assert_eq!(
            plan_wait_window(3, 12, false, true, true),
            WaitPlan::StayReady
        );
        assert_eq!(
            plan_wait_window(25, 4, true, true, true),
            WaitPlan::OrganizeAndPrune
        );
        assert_eq!(
            plan_wait_window(24, 15, false, true, true),
            WaitPlan::ChopNearbyWood
        );
        assert_eq!(
            plan_wait_window(16, 15, false, false, false),
            WaitPlan::MineNearbyVein
        );
        assert_eq!(
            plan_wait_window(9, 15, false, false, false),
            WaitPlan::OrganizeAndPrune
        );
    }
}
