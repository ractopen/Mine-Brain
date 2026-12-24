//! Neighbour generation: walk, diagonal, step-up, jump, and fall moves.

use crate::costs;
use crate::terrain::{Pos, Terrain};

/// Kind of movement an edge represents.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MoveKind {
    Walk,
    Diagonal,
    StepUp,
    Jump,
    Fall,
    /// Break blocks to advance (tunnel or dig down).
    Mine,
    /// Jump and place a block underfoot.
    Pillar,
    /// Place a block ahead and walk onto it.
    Bridge,
}

/// Directed edge to a neighbouring standing cell.
#[derive(Debug, Clone, Copy)]
pub struct Edge {
    pub to: Pos,
    pub cost: f64,
    pub kind: MoveKind,
    /// Blocks broken along this edge.
    pub mined: u8,
    /// Blocks placed along this edge.
    pub placed: u8,
}

/// Movement limits.
#[derive(Debug, Clone)]
pub struct MoveConfig {
    /// Largest gap (in blocks) the player may jump across.
    pub max_gap: i32,
    /// Largest drop allowed.
    pub max_fall: i32,
    pub allow_diagonals: bool,
    /// Enable breaking blocks, using this policy for costs and legality.
    pub mining: Option<crate::mining::MiningPolicy>,
    /// Allow pillaring up by placing blocks underfoot.
    pub pillar: bool,
    /// Allow bridging across gaps by placing blocks ahead.
    pub bridge: bool,
}

impl Default for MoveConfig {
    fn default() -> Self {
        Self {
            max_gap: 3,
            max_fall: 12,
            allow_diagonals: true,
            mining: None,
            pillar: false,
            bridge: false,
        }
    }
}

const CARDINALS: [(i32, i32); 4] = [(1, 0), (-1, 0), (0, 1), (0, -1)];
const DIAGONALS: [(i32, i32); 4] = [(1, 1), (1, -1), (-1, 1), (-1, -1)];

/// Passable, non-hazardous cell.
pub fn clear(t: &dyn Terrain, x: i32, y: i32, z: i32) -> bool {
    t.block_height(x, y, z) <= 0.0 && !t.is_hazard(x, y, z)
}

/// Safe cell to stand in: body space clear and a full, non-hazard block below.
pub fn standable(t: &dyn Terrain, x: i32, y: i32, z: i32) -> bool {
    y > t.min_y()
        && clear(t, x, y, z)
        && clear(t, x, y + 1, z)
        && t.block_height(x, y - 1, z) >= 1.0
        && !t.is_hazard(x, y - 1, z)
}

fn hazard_penalty(t: &dyn Terrain, p: Pos) -> f64 {
    let near = CARDINALS.iter().any(|&(dx, dz)| {
        t.is_hazard(p.0 + dx, p.1, p.2 + dz) || t.is_hazard(p.0 + dx, p.1 - 1, p.2 + dz)
    });
    if near { costs::NEAR_HAZARD } else { 0.0 }
}

/// Append all moves available from `p`.
pub fn neighbors(t: &dyn Terrain, p: Pos, cfg: &MoveConfig, out: &mut Vec<Edge>) {
    let (x, y, z) = p;
    let mut push = |to: Pos, base: f64, kind: MoveKind| {
        out.push(Edge {
            to,
            cost: base + hazard_penalty(t, to),
            kind,
            mined: 0,
            placed: 0,
        });
    };

    for &(dx, dz) in &CARDINALS {
        let (tx, tz) = (x + dx, z + dz);
        // Plain walk.
        if standable(t, tx, y, tz) {
            push((tx, y, tz), costs::WALK, MoveKind::Walk);
        }
        // Step up one block (needs head room above the current cell).
        if clear(t, x, y + 2, z) && standable(t, tx, y + 1, tz) && !standable(t, tx, y, tz) {
            push((tx, y + 1, tz), costs::STEP_UP, MoveKind::StepUp);
        }
        // Walk off an edge and fall.
        if clear(t, tx, y, tz) && clear(t, tx, y + 1, tz) && !standable(t, tx, y, tz) {
            let mut ny = y - 1;
            while ny > t.min_y() && y - ny <= cfg.max_fall && clear(t, tx, ny, tz) {
                if standable(t, tx, ny, tz) {
                    let drop = y - ny;
                    push(
                        (tx, ny, tz),
                        costs::WALK + costs::fall_cost(drop),
                        MoveKind::Fall,
                    );
                    break;
                }
                ny -= 1;
            }
        }
        // Running jumps across gaps (only when the adjacent cell is not walkable).
        if cfg.max_gap >= 1 && !standable(t, tx, y, tz) && clear(t, tx, y, tz) {
            jump_moves(t, p, (dx, dz), cfg, &mut push);
        }
    }

    if cfg.allow_diagonals {
        for &(dx, dz) in &DIAGONALS {
            let (tx, tz) = (x + dx, z + dz);
            let sides_clear = clear(t, x + dx, y, z)
                && clear(t, x + dx, y + 1, z)
                && clear(t, x, y, z + dz)
                && clear(t, x, y + 1, z + dz);
            if sides_clear && standable(t, tx, y, tz) {
                push((tx, y, tz), costs::DIAGONAL, MoveKind::Diagonal);
            }
        }
    }
    crate::dig::extra_moves(t, p, cfg, out);
}

fn jump_moves(
    t: &dyn Terrain,
    p: Pos,
    dir: (i32, i32),
    cfg: &MoveConfig,
    push: &mut impl FnMut(Pos, f64, MoveKind),
) {
    let (x, y, z) = p;
    for k in 2..=cfg.max_gap + 1 {
        let (tx, tz) = (x + dir.0 * k, z + dir.1 * k);
        // The arc needs head room over the whole run-up and landing.
        let blocked = (1..=k).any(|i| {
            let (cx, cz) = (x + dir.0 * i, z + dir.1 * i);
            !(clear(t, cx, y, cz) && clear(t, cx, y + 1, cz) && clear(t, cx, y + 2, cz))
        });
        if blocked {
            // Landing one block higher still needs the cells at y+1.. clear, so stop scanning
            // only when the straight run itself is obstructed at feet level.
            if (1..k).any(|i| !clear(t, x + dir.0 * i, y, z + dir.1 * i)) {
                break;
            }
        } else if standable(t, tx, y, tz) {
            push((tx, y, tz), k as f64 + costs::JUMP_OVERHEAD, MoveKind::Jump);
        } else if standable(t, tx, y - 1, tz) {
            let c = k as f64 + costs::JUMP_OVERHEAD + costs::fall_cost(1);
            push((tx, y - 1, tz), c, MoveKind::Jump);
        }
        // Landing one block higher (shorter reach).
        if k <= cfg.max_gap
            && clear(t, x, y + 2, z)
            && (1..k).all(|i| clear(t, x + dir.0 * i, y + 2, z + dir.1 * i))
            && standable(t, tx, y + 1, tz)
        {
            let c = k as f64 + costs::JUMP_OVERHEAD + 0.5;
            push((tx, y + 1, tz), c, MoveKind::Jump);
        }
    }
}
