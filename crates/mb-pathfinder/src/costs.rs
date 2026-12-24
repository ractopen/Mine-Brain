//! Move cost model.

/// Straight walk onto an adjacent cell.
pub const WALK: f64 = 1.0;
/// Diagonal walk (sqrt 2).
pub const DIAGONAL: f64 = std::f64::consts::SQRT_2;
/// Step up one block (a jump).
pub const STEP_UP: f64 = 2.0;
/// Fixed overhead of a running jump over a gap.
pub const JUMP_OVERHEAD: f64 = 1.5;
/// Place a block underfoot and jump (pillaring up).
pub const PILLAR: f64 = 3.0;
/// Place a block ahead and walk onto it (bridging).
pub const BRIDGE: f64 = 2.5;
/// Extra cost for ending next to a hazard such as lava.
pub const NEAR_HAZARD: f64 = 3.0;

/// Cost of dropping `blocks` blocks: cheap up to 3 blocks, steeply penalized beyond (fall damage).
pub fn fall_cost(blocks: i32) -> f64 {
    let n = blocks.max(0) as f64;
    if blocks <= 3 {
        0.4 * n
    } else {
        0.4 * 3.0 + (n - 3.0) * 6.0
    }
}
