//! Moves that change the world: tunnel mining, digging down, pillaring, and bridging.

use crate::costs;
use crate::moves::{Edge, MoveConfig, MoveKind, clear};
use crate::terrain::{Pos, Terrain};

const CARDINALS: [(i32, i32); 4] = [(1, 0), (-1, 0), (0, 1), (0, -1)];

/// Breaking a block is unsafe if liquid hazards touch it (lava would flow in).
fn mine_safe(t: &dyn Terrain, x: i32, y: i32, z: i32) -> bool {
    const N: [(i32, i32, i32); 6] = [
        (1, 0, 0),
        (-1, 0, 0),
        (0, 1, 0),
        (0, -1, 0),
        (0, 0, 1),
        (0, 0, -1),
    ];
    !N.iter()
        .any(|&(dx, dy, dz)| t.is_hazard(x + dx, y + dy, z + dz))
}

fn solid_floor(t: &dyn Terrain, x: i32, y: i32, z: i32) -> bool {
    y > t.min_y() && t.block_height(x, y - 1, z) >= 1.0 && !t.is_hazard(x, y - 1, z)
}

/// Append mining, pillaring, and bridging moves enabled in `cfg`.
pub fn extra_moves(t: &dyn Terrain, p: Pos, cfg: &MoveConfig, out: &mut Vec<Edge>) {
    let (x, y, z) = p;

    if let Some(policy) = &cfg.mining {
        for &(dx, dz) in &CARDINALS {
            let (tx, tz) = (x + dx, z + dz);
            if !solid_floor(t, tx, y, tz) {
                continue;
            }
            let (mut cost, mut mined, mut ok) = (0.0, 0u8, true);
            for cy in [y, y + 1] {
                if clear(t, tx, cy, tz) {
                    continue;
                }
                let breakable = t.block_height(tx, cy, tz) > 0.0 && !t.is_hazard(tx, cy, tz);
                match policy.cost(t.block_name(tx, cy, tz)) {
                    Some(c) if breakable && mine_safe(t, tx, cy, tz) => {
                        cost += c;
                        mined += 1;
                    }
                    _ => ok = false,
                }
            }
            if ok && mined > 0 {
                out.push(Edge {
                    to: (tx, y, tz),
                    cost: costs::WALK + cost,
                    kind: MoveKind::Mine,
                    mined,
                    placed: 0,
                });
            }
        }
        // Dig straight down one block (needs a solid block below the one removed).
        let below = (x, y - 1, z);
        if below.1 - 1 > t.min_y()
            && t.block_height(below.0, below.1, below.2) > 0.0
            && !t.is_hazard(below.0, below.1, below.2)
            && mine_safe(t, below.0, below.1, below.2)
            && solid_floor(t, below.0, below.1, below.2)
            && let Some(c) = policy.cost(t.block_name(below.0, below.1, below.2))
        {
            out.push(Edge {
                to: below,
                cost: costs::WALK + c + costs::fall_cost(1),
                kind: MoveKind::Mine,
                mined: 1,
                placed: 0,
            });
        }
    }

    if cfg.pillar && clear(t, x, y + 1, z) && clear(t, x, y + 2, z) {
        out.push(Edge {
            to: (x, y + 1, z),
            cost: costs::PILLAR,
            kind: MoveKind::Pillar,
            mined: 0,
            placed: 1,
        });
    }

    if cfg.bridge {
        for &(dx, dz) in &CARDINALS {
            let (tx, tz) = (x + dx, z + dz);
            if y > t.min_y()
                && clear(t, tx, y, tz)
                && clear(t, tx, y + 1, tz)
                && clear(t, tx, y - 1, tz)
            {
                out.push(Edge {
                    to: (tx, y, tz),
                    cost: costs::BRIDGE,
                    kind: MoveKind::Bridge,
                    mined: 0,
                    placed: 1,
                });
            }
        }
    }
}
