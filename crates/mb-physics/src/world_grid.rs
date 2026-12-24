//! Block-shape queries and a simple sparse voxel grid.

use std::collections::HashMap;

/// Source of block collision shapes.
pub trait World {
    /// Collision height of the block at integer coordinates:
    /// `0.0` passable, `1.0` full block, `0.5` bottom slab, and so on.
    fn block_height(&self, x: i32, y: i32, z: i32) -> f64;
}

/// Sparse voxel grid. Unlisted blocks are passable.
#[derive(Debug, Clone, Default)]
pub struct WorldGrid {
    blocks: HashMap<(i32, i32, i32), f64>,
}

impl WorldGrid {
    pub fn new() -> Self {
        Self::default()
    }

    /// Place a full block.
    pub fn set_solid(&mut self, x: i32, y: i32, z: i32) {
        self.blocks.insert((x, y, z), 1.0);
    }

    /// Place a block with collision height `h` (`0 < h <= 1`).
    pub fn set_height(&mut self, x: i32, y: i32, z: i32, h: f64) {
        self.blocks.insert((x, y, z), h.clamp(0.0, 1.0));
    }

    /// Remove a block.
    pub fn clear(&mut self, x: i32, y: i32, z: i32) {
        self.blocks.remove(&(x, y, z));
    }

    /// Fill the inclusive box `[a, b]` with full blocks.
    pub fn fill(&mut self, a: (i32, i32, i32), b: (i32, i32, i32)) {
        for x in a.0.min(b.0)..=a.0.max(b.0) {
            for y in a.1.min(b.1)..=a.1.max(b.1) {
                for z in a.2.min(b.2)..=a.2.max(b.2) {
                    self.set_solid(x, y, z);
                }
            }
        }
    }
}

impl World for WorldGrid {
    fn block_height(&self, x: i32, y: i32, z: i32) -> f64 {
        self.blocks.get(&(x, y, z)).copied().unwrap_or(0.0)
    }
}
