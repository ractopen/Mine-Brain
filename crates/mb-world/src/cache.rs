//! Single shared chunk-indexed incremental `WorldCache` (LRU ring buffer of 16x16 chunks).
//!
//! Pathing, survival reflexes, obsidian casting, and structure loot scans ALL read this shared
//! cache in microseconds with zero redundant 24k-block RPCs.

use crate::blocks::{block_height, is_air_like, is_hazard, is_liquid, is_passable, is_unbreakable};
use mb_protocol::client::HorizonClient;
use mb_protocol::types::{BlockPos, CtlResult, clean_block_name};
use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

const MAX_CHUNKS: usize = 64;

#[derive(Debug, Clone)]
struct ChunkData {
    blocks: HashMap<BlockPos, String>,
    updated_at: Instant,
}

/// Shared incremental voxel cache keyed by `(chunk_x, chunk_z)` with automatic LRU eviction.
pub struct WorldCache {
    chunks: HashMap<(i32, i32), ChunkData>,
    order: VecDeque<(i32, i32)>,
    last_sync_center: Option<BlockPos>,
    last_sync_at: Instant,
}

impl Default for WorldCache {
    fn default() -> Self {
        Self::new()
    }
}

impl WorldCache {
    pub fn new() -> Self {
        Self {
            chunks: HashMap::new(),
            order: VecDeque::new(),
            last_sync_center: None,
            last_sync_at: Instant::now() - Duration::from_secs(60),
        }
    }

    pub fn clear(&mut self) {
        self.chunks.clear();
        self.order.clear();
        self.last_sync_center = None;
    }

    fn chunk_key(p: BlockPos) -> (i32, i32) {
        (p.x.div_euclid(16), p.z.div_euclid(16))
    }

    fn touch_chunk(&mut self, key: (i32, i32)) {
        if !self.chunks.contains_key(&key) {
            if self.chunks.len() >= MAX_CHUNKS {
                if let Some(evict) = self.order.pop_front() {
                    self.chunks.remove(&evict);
                }
            }
            self.order.push_back(key);
            self.chunks.insert(
                key,
                ChunkData {
                    blocks: HashMap::new(),
                    updated_at: Instant::now(),
                },
            );
        }
    }

    /// Incrementally refresh a local volume around `center` ONLY when the player moved >= `margin`
    /// blocks or the cache is older than `max_age_s` seconds.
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

    /// Pull one bulk `blocks` box from Horizon and merge into chunk columns, purging any stale
    /// cached blocks inside `[min..=max]` that are now air (since Horizon omits air from `blocks`).
    pub fn sync_box(
        &mut self,
        ctl: &dyn HorizonClient,
        center: BlockPos,
        rx: i32,
        ry: i32,
    ) -> CtlResult<()> {
        let min = BlockPos::new(center.x - rx, (center.y - ry).max(-64), center.z - rx);
        let max = BlockPos::new(center.x + rx, (center.y + ry).min(319), center.z + rx);
        let raw = ctl.blocks_box_raw(min, max)?;
        let now = Instant::now();
        // Clear stale entries inside [min..=max] so broken blocks never stay as phantom solids.
        let (cx0, cx1) = (min.x.div_euclid(16), max.x.div_euclid(16));
        let (cz0, cz1) = (min.z.div_euclid(16), max.z.div_euclid(16));
        for cx in cx0..=cx1 {
            for cz in cz0..=cz1 {
                if let Some(ch) = self.chunks.get_mut(&(cx, cz)) {
                    ch.blocks.retain(|p, _| {
                        p.x < min.x
                            || p.x > max.x
                            || p.y < min.y
                            || p.y > max.y
                            || p.z < min.z
                            || p.z > max.z
                    });
                }
            }
        }
        for (pos, state) in raw {
            let ck = Self::chunk_key(pos);
            self.touch_chunk(ck);
            if let Some(ch) = self.chunks.get_mut(&ck) {
                ch.blocks.insert(pos, state);
                ch.updated_at = now;
            }
        }
        self.last_sync_center = Some(center);
        self.last_sync_at = now;
        Ok(())
    }

    /// Mutate a single cached block immediately after local break/place (zero RPC needed).
    pub fn set_block(&mut self, pos: BlockPos, raw_state: impl Into<String>) {
        let ck = Self::chunk_key(pos);
        self.touch_chunk(ck);
        if let Some(ch) = self.chunks.get_mut(&ck) {
            ch.blocks.insert(pos, raw_state.into());
            ch.updated_at = Instant::now();
        }
    }

    pub fn clear_block(&mut self, pos: BlockPos) {
        self.set_block(pos, "minecraft:air");
    }

    pub fn raw_at(&self, pos: BlockPos) -> Option<&str> {
        let ck = Self::chunk_key(pos);
        self.chunks.get(&ck)?.blocks.get(&pos).map(String::as_str)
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

    /// True if at least one of the 6 cardinal neighbors of `pos` is air or passable (exposed face).
    pub fn has_exposed_face(&self, pos: BlockPos) -> bool {
        const N6: [(i32, i32, i32); 6] = [
            (1, 0, 0),
            (-1, 0, 0),
            (0, 1, 0),
            (0, -1, 0),
            (0, 0, 1),
            (0, 0, -1),
        ];
        N6.iter().any(|&(dx, dy, dz)| {
            let b = self.name_at(pos.offset(dx, dy, dz));
            is_air_like(b) || is_passable(b)
        })
    }

    /// Coarse DDA/raycheck against cached blocks so underground/walled-off mobs don't trigger false flees.
    pub fn has_line_of_sight(&self, a: (f64, f64, f64), b: (f64, f64, f64)) -> bool {
        let dist = ((b.0 - a.0).powi(2) + (b.1 - a.1).powi(2) + (b.2 - a.2).powi(2)).sqrt();
        let steps = (dist * 1.5).ceil().clamp(2.0, 28.0) as i32;
        for i in 1..steps {
            let t = (i as f64) / (steps as f64);
            let p = BlockPos::from_f64(
                a.0 + (b.0 - a.0) * t,
                a.1 + (b.1 - a.1) * t,
                a.2 + (b.2 - a.2) * t,
            );
            let name = self.name_at(p);
            if !is_air_like(name) && !is_passable(name) && !name.ends_with("_leaves") {
                return false;
            }
        }
        true
    }

    /// True if breaking `pos` will NOT expose adjacent lava/water or hit bedrock/portal frames.
    pub fn is_safe_break(&self, pos: BlockPos) -> bool {
        if let Some(raw) = self.raw_at(pos) {
            if is_liquid(raw) || is_unbreakable(raw) {
                return false;
            }
        }
        const N6: [(i32, i32, i32); 6] = [
            (1, 0, 0),
            (-1, 0, 0),
            (0, 1, 0),
            (0, -1, 0),
            (0, 0, 1),
            (0, 0, -1),
        ];
        !N6.iter()
            .any(|&(dx, dy, dz)| self.raw_at(pos.offset(dx, dy, dz)).is_some_and(is_liquid))
    }

    /// True if `pos` is `obsidian` with ZERO lava on all 6 orthogonal faces.
    pub fn is_safe_obsidian(&self, pos: BlockPos) -> bool {
        if self.name_at(pos) != "obsidian" {
            return false;
        }
        const N6: [(i32, i32, i32); 6] = [
            (1, 0, 0),
            (-1, 0, 0),
            (0, 1, 0),
            (0, -1, 0),
            (0, 0, 1),
            (0, 0, -1),
        ];
        !N6.iter().any(|&(dx, dy, dz)| {
            self.raw_at(pos.offset(dx, dy, dz))
                .is_some_and(|b| b.contains("lava"))
        })
    }

    /// Query all cached blocks matching exact raw blockstate (e.g. `minecraft:water[level=0]`).
    pub fn find_raw_state(&self, want: &str, center: BlockPos, max_dist: f64) -> Vec<BlockPos> {
        let r2 = max_dist * max_dist;
        let mut out = Vec::new();
        for ch in self.chunks.values() {
            for (&pos, state) in &ch.blocks {
                if state == want && pos.dist2(center) <= r2 {
                    out.push(pos);
                }
            }
        }
        out.sort_by_key(|p| (p.dist2(center) * 10.0) as i64);
        out
    }

    /// Query all cached blocks whose clean name matches any entry in `names`.
    pub fn find_named(&self, names: &[&str], center: BlockPos, max_dist: f64) -> Vec<BlockPos> {
        let r2 = max_dist * max_dist;
        let mut out = Vec::new();
        for ch in self.chunks.values() {
            for (&pos, state) in &ch.blocks {
                let clean = clean_block_name(state);
                if names.contains(&clean) && pos.dist2(center) <= r2 {
                    out.push(pos);
                }
            }
        }
        out.sort_by_key(|p| (p.dist2(center) * 10.0) as i64);
        out
    }

    /// Check if `pos` is dry, non-lava, and has solid footing within 1 block below.
    pub fn safe_step_info(&self, pos: BlockPos) -> (bool, bool) {
        let checks = [
            self.name_at(pos),
            self.name_at(pos.offset(0, 1, 0)),
            self.name_at(pos.offset(0, -1, 0)),
            self.name_at(pos.offset(0, -2, 0)),
        ];
        if checks
            .iter()
            .any(|b| b.contains("lava") || *b == "fire" || *b == "magma_block")
        {
            return (false, false);
        }
        let water = checks[..3].iter().any(|b| b.contains("water"));
        let floor = !is_air_like(checks[2]) || !is_air_like(checks[3]);
        (floor && !water, water)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn incremental_cache_tracks_fluid_sources_and_safe_obsidian() {
        let mut c = WorldCache::new();
        let o = BlockPos::new(10, -54, 10);
        c.set_block(o, "minecraft:obsidian");
        assert!(c.is_safe_obsidian(o));
        c.set_block(o.offset(0, -1, 0), "minecraft:lava[level=0]");
        assert!(!c.is_safe_obsidian(o));
        let lavas = c.find_raw_state("minecraft:lava[level=0]", o, 5.0);
        assert_eq!(lavas, vec![o.offset(0, -1, 0)]);
    }
}
