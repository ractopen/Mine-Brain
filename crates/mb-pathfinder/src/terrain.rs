//! Terrain queries used by the pathfinder, plus a simple in-memory grid.

use mb_physics::{World, WorldGrid};
use std::collections::HashSet;

/// Integer block position (feet cell).
pub type Pos = (i32, i32, i32);

/// World view with hazard and void information on top of block collision shapes.
pub trait Terrain: World {
    /// Lava, fire, magma, cactus, and similar cells that must never be entered.
    fn is_hazard(&self, _x: i32, _y: i32, _z: i32) -> bool {
        false
    }
    /// Lowest valid build height; anything below is the void.
    fn min_y(&self) -> i32 {
        -64
    }
}

/// `WorldGrid` plus a hazard set and void floor, handy for tests and offline planning.
#[derive(Debug, Clone, Default)]
pub struct PathGrid {
    pub blocks: WorldGrid,
    hazards: HashSet<Pos>,
    min_y: Option<i32>,
}

impl PathGrid {
    pub fn new() -> Self {
        Self::default()
    }

    /// Fill an inclusive box with full blocks.
    pub fn fill(&mut self, a: Pos, b: Pos) {
        self.blocks.fill(a, b);
    }

    pub fn set_solid(&mut self, p: Pos) {
        self.blocks.set_solid(p.0, p.1, p.2);
    }

    pub fn clear(&mut self, p: Pos) {
        self.blocks.clear(p.0, p.1, p.2);
    }

    /// Mark a cell as a hazard (for example lava).
    pub fn set_hazard(&mut self, p: Pos) {
        self.hazards.insert(p);
    }

    pub fn set_min_y(&mut self, y: i32) {
        self.min_y = Some(y);
    }
}

impl World for PathGrid {
    fn block_height(&self, x: i32, y: i32, z: i32) -> f64 {
        self.blocks.block_height(x, y, z)
    }
}

impl Terrain for PathGrid {
    fn is_hazard(&self, x: i32, y: i32, z: i32) -> bool {
        self.hazards.contains(&(x, y, z))
    }
    fn min_y(&self) -> i32 {
        self.min_y.unwrap_or(-64)
    }
}
