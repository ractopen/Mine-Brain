//! Axis-aligned bounding boxes and swept-axis collision against block shapes.

use crate::world_grid::World;

/// Player width in blocks.
pub const PLAYER_WIDTH: f64 = 0.6;
/// Player height in blocks (standing).
pub const PLAYER_HEIGHT: f64 = 1.8;
const EPS: f64 = 1e-7;

/// Axis index: 0 = X, 1 = Y, 2 = Z.
pub type Axis = usize;

/// Axis-aligned box given by its min and max corners.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Aabb {
    pub min: [f64; 3],
    pub max: [f64; 3],
}

impl Aabb {
    /// Player box with feet position `pos` (center of the bottom face).
    pub fn player(pos: [f64; 3]) -> Self {
        let h = PLAYER_WIDTH / 2.0;
        Self {
            min: [pos[0] - h, pos[1], pos[2] - h],
            max: [pos[0] + h, pos[1] + PLAYER_HEIGHT, pos[2] + h],
        }
    }

    /// Box translated by `d`.
    pub fn offset(&self, d: [f64; 3]) -> Self {
        Self {
            min: [self.min[0] + d[0], self.min[1] + d[1], self.min[2] + d[2]],
            max: [self.max[0] + d[0], self.max[1] + d[1], self.max[2] + d[2]],
        }
    }

    /// True when the interiors overlap.
    pub fn intersects(&self, o: &Aabb) -> bool {
        (0..3).all(|a| self.min[a] < o.max[a] - EPS && self.max[a] > o.min[a] + EPS)
    }
}

/// Collision boxes of every solid block overlapping `region`.
fn blocks_in(world: &dyn World, region: &Aabb) -> Vec<Aabb> {
    let lo = |a: usize| region.min[a].floor() as i32;
    let hi = |a: usize| region.max[a].floor() as i32;
    let mut out = Vec::new();
    for x in lo(0)..=hi(0) {
        for y in lo(1)..=hi(1) {
            for z in lo(2)..=hi(2) {
                let h = world.block_height(x, y, z);
                if h > 0.0 {
                    out.push(Aabb {
                        min: [x as f64, y as f64, z as f64],
                        max: [x as f64 + 1.0, y as f64 + h, z as f64 + 1.0],
                    });
                }
            }
        }
    }
    out
}

/// Clip a desired movement `delta` along `axis` so `bb` does not enter solid blocks.
pub fn collide_axis(world: &dyn World, bb: &Aabb, axis: Axis, delta: f64) -> f64 {
    if delta == 0.0 {
        return 0.0;
    }
    let mut sweep = [0.0; 3];
    sweep[axis] = delta;
    let region = Aabb {
        min: [
            bb.min[0].min(bb.min[0] + sweep[0]),
            bb.min[1].min(bb.min[1] + sweep[1]),
            bb.min[2].min(bb.min[2] + sweep[2]),
        ],
        max: [
            bb.max[0].max(bb.max[0] + sweep[0]),
            bb.max[1].max(bb.max[1] + sweep[1]),
            bb.max[2].max(bb.max[2] + sweep[2]),
        ],
    };
    let mut d = delta;
    for b in blocks_in(world, &region) {
        let others_overlap = (0..3)
            .filter(|&a| a != axis)
            .all(|a| bb.min[a] < b.max[a] - EPS && bb.max[a] > b.min[a] + EPS);
        if !others_overlap {
            continue;
        }
        if d > 0.0 && bb.max[axis] <= b.min[axis] + EPS {
            d = d.min(b.min[axis] - bb.max[axis]);
        } else if d < 0.0 && bb.min[axis] >= b.max[axis] - EPS {
            d = d.max(b.max[axis] - bb.min[axis]);
        }
    }
    d
}

/// True when `bb` overlaps any solid block.
pub fn collides(world: &dyn World, bb: &Aabb) -> bool {
    blocks_in(world, bb).iter().any(|b| b.intersects(bb))
}
