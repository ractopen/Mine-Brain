//! Clean-room Minecraft player physics: gravity, friction, jumping, sprinting, and AABB collision.
//!
//! Implemented from publicly documented game mechanics only.

pub mod aabb;
pub mod kinematics;
pub mod world_grid;

pub use aabb::{Aabb, PLAYER_HEIGHT, PLAYER_WIDTH};
pub use kinematics::{Input, PlayerSim};
pub use world_grid::{World, WorldGrid};
