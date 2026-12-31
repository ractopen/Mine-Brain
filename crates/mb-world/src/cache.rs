//! Single shared chunk-indexed incremental `WorldCache` (LRU ring buffer of 16x16 chunks).

use crate::blocks::{block_height, is_air_like, is_hazard, is_liquid, is_passable, is_unbreakable};
use mb_protocol::client::HorizonClient;
use mb_protocol::types::{BlockPos, CtlResult, clean_block_name};
use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

const MAX_CHUNKS: usize = 64;
const MAX_SYNCED_BOXES: usize = 12;
const SYNC_TTL: Duration = Duration::from_secs(15);

/// Shared incremental voxel cache keyed by `(chunk_x, chunk_z)` with automatic LRU eviction.
pub struct WorldCache {
    chunks: HashMap<(i32, i32), HashMap<BlockPos, String>>,
    order: VecDeque<(i32, i32)>,
    synced_boxes: Vec<(BlockPos, BlockPos, Instant)>,
    mutated_blocks: HashMap<BlockPos, Instant>,
    has_synced_region: bool,
    last_sync_center: Option<BlockPos>,
    last_sync_at: Instant,
}

impl Default for WorldCache {
    fn default() -> Self {
        Self::new()
    }
}

fn in_box(p: BlockPos, a: BlockPos, b: BlockPos) -> bool {
    p.x >= a.x && p.x <= b.x && p.y >= a.y && p.y <= b.y && p.z >= a.z && p.z <= b.z
}

fn box_bounds(c: BlockPos, rx: i32, ry: i32) -> (BlockPos, BlockPos) {
    (
        BlockPos::new(c.x - rx, (c.y - ry).max(-64), c.z - rx),
        BlockPos::new(c.x + rx, (c.y + ry).min(319), c.z + rx),
    )
}

fn n6(p: BlockPos) -> impl Iterator<Item = BlockPos> {
    [
        (1, 0, 0),
        (-1, 0, 0),
        (0, 1, 0),
        (0, -1, 0),
        (0, 0, 1),
        (0, 0, -1),
    ]
    .into_iter()
    .map(move |(dx, dy, dz)| p.offset(dx, dy, dz))
}

impl WorldCache {
    pub fn new() -> Self {
        Self {
            chunks: HashMap::new(),
            order: VecDeque::new(),
            synced_boxes: Vec::new(),
            mutated_blocks: HashMap::new(),
            has_synced_region: false,
            last_sync_center: None,
            last_sync_at: Instant::now() - Duration::from_secs(60),
        }
    }

    pub fn clear(&mut self) {
        self.chunks.clear();
        self.order.clear();
        self.synced_boxes.clear();
        self.mutated_blocks.clear();
        self.has_synced_region = false;
        self.last_sync_center = None;
    }

    fn chunk_key(p: BlockPos) -> (i32, i32) {
        (p.x.div_euclid(16), p.z.div_euclid(16))
    }

    fn touch_chunk(&mut self, key: (i32, i32)) -> &mut HashMap<BlockPos, String> {
        if !self.chunks.contains_key(&key) {
            if self.chunks.len() >= MAX_CHUNKS {
                if let Some(evict) = self.order.pop_front() {
                    self.chunks.remove(&evict);
                }
            }
            self.order.push_back(key);
            self.chunks.insert(key, HashMap::new());
        }
        self.chunks.entry(key).or_default()
    }

    fn clear_chunks_in_box(&mut self, min: BlockPos, max: BlockPos) {
        let (cx0, cx1) = (min.x.div_euclid(16), max.x.div_euclid(16));
        let (cz0, cz1) = (min.z.div_euclid(16), max.z.div_euclid(16));
        self.chunks
            .iter_mut()
            .filter(|&(&(cx, cz), _)| cx >= cx0 && cx <= cx1 && cz >= cz0 && cz <= cz1)
            .for_each(|(_, ch)| ch.retain(|&p, _| !in_box(p, min, max)));
    }

    pub fn is_synced(&self, pos: BlockPos) -> bool {
        self.mutated_blocks
            .get(&pos)
            .is_some_and(|t| t.elapsed() < SYNC_TTL)
            || self
                .synced_boxes
                .iter()
                .any(|&(a, b, t)| t.elapsed() < SYNC_TTL && in_box(pos, a, b))
    }

    pub fn invalidate_box(&mut self, min: BlockPos, max: BlockPos) {
        self.clear_chunks_in_box(min, max);
        self.mutated_blocks.retain(|&p, _| !in_box(p, min, max));
        self.synced_boxes.retain(|&(a, b, _)| {
            a.x > max.x || b.x < min.x || a.y > max.y || b.y < min.y || a.z > max.z || b.z < min.z
        });
        if self.last_sync_center.is_some_and(|c| in_box(c, min, max)) {
            self.last_sync_center = None;
        }
    }

    pub fn sync_box_if_stale(
        &mut self,
        ctl: &dyn HorizonClient,
        center: BlockPos,
        rx: i32,
        ry: i32,
        max_age_ms: u64,
    ) -> CtlResult<bool> {
        let (req_min, req_max) = box_bounds(center, rx, ry);
        let ttl = Duration::from_millis(max_age_ms);
        if self
            .synced_boxes
            .iter()
            .any(|&(a, b, t)| t.elapsed() < ttl && in_box(req_min, a, b) && in_box(req_max, a, b))
        {
            return Ok(false);
        }
        self.sync_box(ctl, center, rx, ry)?;
        Ok(true)
    }

    pub fn ensure_synced(
        &mut self,
        ctl: &dyn HorizonClient,
        center: BlockPos,
        rx: i32,
        ry: i32,
        margin: i32,
        max_age_s: u64,
    ) -> CtlResult<()> {
        let moved = self.last_sync_center.is_none_or(|c| {
            (c.x - center.x).abs() >= margin
                || (c.z - center.z).abs() >= margin
                || (c.y - center.y).abs() >= (margin / 2).max(4)
        });
        if !moved && self.last_sync_at.elapsed() < Duration::from_secs(max_age_s) {
            return Ok(());
        }
        self.sync_box(ctl, center, rx, ry)
    }

    pub fn sync_box(
        &mut self,
        ctl: &dyn HorizonClient,
        center: BlockPos,
        rx: i32,
        ry: i32,
    ) -> CtlResult<()> {
        let (min, max) = box_bounds(center, rx, ry);
        let raw = ctl.blocks_box_raw(min, max)?;
        let now = Instant::now();
        self.clear_chunks_in_box(min, max);
        for (pos, state) in raw {
            self.touch_chunk(Self::chunk_key(pos)).insert(pos, state);
        }
        self.synced_boxes.retain(|&(b0, b1, t)| {
            t.elapsed() < SYNC_TTL && !(in_box(b0, min, max) && in_box(b1, min, max))
        });
        self.synced_boxes.push((min, max, now));
        if self.synced_boxes.len() > MAX_SYNCED_BOXES {
            self.synced_boxes.remove(0);
        }
        self.has_synced_region = true;
        self.last_sync_center = Some(center);
        self.last_sync_at = now;
        Ok(())
    }

    pub fn set_block(&mut self, pos: BlockPos, raw_state: impl Into<String>) {
        self.touch_chunk(Self::chunk_key(pos))
            .insert(pos, raw_state.into());
        if self.mutated_blocks.len() >= 256 {
            self.mutated_blocks.retain(|_, t| t.elapsed() < SYNC_TTL);
        }
        self.mutated_blocks.insert(pos, Instant::now());
    }

    pub fn clear_block(&mut self, pos: BlockPos) {
        self.set_block(pos, "minecraft:air");
    }

    pub fn raw_at(&self, pos: BlockPos) -> Option<&str> {
        self.chunks
            .get(&Self::chunk_key(pos))?
            .get(&pos)
            .map(String::as_str)
    }

    pub fn name_at(&self, pos: BlockPos) -> &str {
        self.raw_at(pos).map(clean_block_name).unwrap_or("air")
    }

    pub fn height_at(&self, pos: BlockPos) -> f32 {
        self.raw_at(pos).map(block_height).unwrap_or(0.0)
    }

    pub fn is_hazard_at(&self, pos: BlockPos) -> bool {
        self.raw_at(pos).is_some_and(is_hazard)
    }

    pub fn has_exposed_face(&self, pos: BlockPos) -> bool {
        n6(pos).any(|p| is_air_like(self.name_at(p)) || is_passable(self.name_at(p)))
    }

    pub fn has_line_of_sight(&self, a: (f64, f64, f64), b: (f64, f64, f64)) -> bool {
        let (dx, dy, dz) = (b.0 - a.0, b.1 - a.1, b.2 - a.2);
        let steps = ((dx * dx + dy * dy + dz * dz).sqrt() * 4.0)
            .ceil()
            .clamp(4.0, 64.0) as i32;
        (1..steps).all(|i| {
            let t = (i as f64) / (steps as f64);
            let n = self.name_at(BlockPos::from_f64(a.0 + dx * t, a.1 + dy * t, a.2 + dz * t));
            is_air_like(n) || is_passable(n) || n.ends_with("_leaves")
        })
    }

    /// True if breaking `pos` will NOT expose adjacent liquid/unsynced neighbors or hit unbreakables.
    pub fn is_safe_break(&self, pos: BlockPos) -> bool {
        let cov = self.has_synced_region || !self.synced_boxes.is_empty();
        self.raw_at(pos)
            .is_none_or(|r| !is_liquid(r) && !is_unbreakable(r))
            && !n6(pos)
                .any(|nb| (cov && !self.is_synced(nb)) || self.raw_at(nb).is_some_and(is_liquid))
    }

    pub fn is_safe_obsidian(&self, pos: BlockPos) -> bool {
        self.name_at(pos) == "obsidian"
            && n6(pos).all(|nb| !self.raw_at(nb).is_some_and(|b| b.contains("lava")))
    }

    fn find_matching(
        &self,
        center: BlockPos,
        max_dist: f64,
        pred: impl Fn(&str) -> bool,
    ) -> Vec<BlockPos> {
        let (r, r2) = (max_dist.ceil().max(0.0) as i32, max_dist * max_dist);
        let (cx0, cx1) = ((center.x - r).div_euclid(16), (center.x + r).div_euclid(16));
        let (cz0, cz1) = ((center.z - r).div_euclid(16), (center.z + r).div_euclid(16));
        let mut out: Vec<BlockPos> = self
            .chunks
            .iter()
            .filter(|&(&(cx, cz), _)| cx >= cx0 && cx <= cx1 && cz >= cz0 && cz <= cz1)
            .flat_map(|(_, ch)| ch.iter())
            .filter(|&(&p, s)| pred(s) && p.dist2(center) <= r2)
            .map(|(&p, _)| p)
            .collect();
        out.sort_by_key(|p| (p.dist2(center) * 10.0) as i64);
        out
    }

    pub fn find_raw_state(&self, want: &str, center: BlockPos, max_dist: f64) -> Vec<BlockPos> {
        self.find_matching(center, max_dist, |s| s == want)
    }

    pub fn find_named(&self, names: &[&str], center: BlockPos, max_dist: f64) -> Vec<BlockPos> {
        self.find_matching(center, max_dist, |s| names.contains(&clean_block_name(s)))
    }

    pub fn safe_step_info(&self, pos: BlockPos) -> (bool, bool) {
        let c = [0, 1, -1, -2].map(|dy| self.name_at(pos.offset(0, dy, 0)));
        if c.iter()
            .any(|&b| b.contains("lava") || b == "fire" || b == "magma_block")
        {
            return (false, false);
        }
        let water = c[..3].iter().any(|b| b.contains("water"));
        ((!is_air_like(c[2]) || !is_air_like(c[3])) && !water, water)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mb_protocol::MockClient;

    #[test]
    fn incremental_cache_tracks_fluid_sources_and_safe_obsidian() {
        let (mut c, o) = (WorldCache::new(), BlockPos::new(10, -54, 10));
        c.set_block(o, "minecraft:obsidian");
        assert!(c.is_safe_obsidian(o));
        c.set_block(o.offset(0, -1, 0), "minecraft:lava[level=0]");
        assert!(!c.is_safe_obsidian(o));
        let hits = c.find_raw_state("minecraft:lava[level=0]", o, 5.0);
        assert_eq!(hits, [o.offset(0, -1, 0)]);
    }

    #[test]
    fn unsynced_neighbors_block_safe_break_and_invalidation_clears_coverage() {
        let (ctl, mut c, ctr) = (
            MockClient::default(),
            WorldCache::new(),
            BlockPos::new(0, 64, 0),
        );
        assert!(c.sync_box_if_stale(&ctl, ctr, 2, 2, 5000).expect("sync"));
        assert!(!c.sync_box_if_stale(&ctl, ctr, 2, 2, 5000).expect("fresh"));
        assert!(c.is_synced(ctr) && c.is_safe_break(ctr) && !c.is_safe_break(ctr.offset(2, 0, 0)));
        c.invalidate_box(ctr.offset(-1, -1, -1), ctr.offset(1, 1, 1));
        assert!(!c.is_synced(ctr) && !c.is_safe_break(ctr) && !c.is_synced(ctr.offset(2, 0, 0)));
        assert!(c.sync_box_if_stale(&ctl, ctr, 2, 2, 5000).expect("resync"));
    }

    #[test]
    fn smaller_sync_box_does_not_skip_larger_horizon_sync() {
        let (ctl, mut c, ctr) = (
            MockClient::default(),
            WorldCache::new(),
            BlockPos::new(0, 64, 0),
        );
        c.sync_box(&ctl, ctr, 4, 4).expect("small sync");
        assert!(
            c.sync_box_if_stale(&ctl, ctr, 18, 10, 5000)
                .is_ok_and(|b| b)
        );
        assert!(
            c.sync_box_if_stale(&ctl, ctr, 18, 10, 5000)
                .is_ok_and(|b| !b)
        );
        let cmds = ctl.recorded_commands();
        assert_eq!(cmds.len(), 2);
        assert_eq!(cmds[1], "blocks -18 54 -18 18 74 18");
    }
}
