//! Clean-room 3D A* pathfinder over `mb-physics` block shapes.
//!
//! Moves: walk, diagonal, step-up, running jumps over 1-3 block gaps, and falls, with lava/void
//! avoidance and fall-damage cost weighting.

pub mod astar;
pub mod costs;
pub mod dig;
pub mod mining;
pub mod moves;
pub mod terrain;

pub use astar::{Path, PathError, PathStep, SearchConfig, find_path};
pub use mining::MiningPolicy;
pub use moves::{MoveConfig, MoveKind};
pub use terrain::{PathGrid, Pos, Terrain};
