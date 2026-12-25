//! Binary-heap A* over standing cells.

use crate::moves::{Edge, MoveConfig, MoveKind, neighbors, standable};
use crate::terrain::{Pos, Terrain};
use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap};
use std::hash::{BuildHasherDefault, Hasher};

/// Why a search failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PathError {
    /// The start cell is not a standable position.
    StartInvalid,
    /// No route exists within the explored space.
    NoPath,
    /// The node budget was exhausted before a route was found.
    BudgetExceeded,
}

/// One step of a planned path.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PathStep {
    pub pos: Pos,
    pub kind: MoveKind,
    pub mined: u8,
    pub placed: u8,
}

/// A planned path (excludes the start cell).
#[derive(Debug, Clone)]
pub struct Path {
    pub steps: Vec<PathStep>,
    pub cost: f64,
    pub expanded: usize,
}

impl Path {
    /// Total blocks that must be broken along the path.
    pub fn blocks_mined(&self) -> u32 {
        self.steps.iter().map(|s| u32::from(s.mined)).sum()
    }

    /// Total blocks that must be placed along the path.
    pub fn blocks_placed(&self) -> u32 {
        self.steps.iter().map(|s| u32::from(s.placed)).sum()
    }
}

/// Search limits and goal tolerance.
#[derive(Debug, Clone)]
pub struct SearchConfig {
    pub moves: MoveConfig,
    pub max_nodes: usize,
    /// Goal counts as reached within this horizontal (Chebyshev) radius and +-1 vertically.
    pub goal_radius: i32,
}

impl Default for SearchConfig {
    fn default() -> Self {
        Self {
            moves: MoveConfig::default(),
            max_nodes: 300_000,
            goal_radius: 0,
        }
    }
}

#[derive(Default)]
struct PosHasher(u64);

impl Hasher for PosHasher {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 = (self.0.rotate_left(5) ^ u64::from(b)).wrapping_mul(0x517c_c1b7_2722_0a95);
        }
    }
    fn write_i32(&mut self, i: i32) {
        self.0 = (self.0.rotate_left(5) ^ (i as u32 as u64)).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
}

type PosMap<V> = HashMap<Pos, V, BuildHasherDefault<PosHasher>>;

struct Entry {
    f: f64,
    g: f64,
    pos: Pos,
}

impl PartialEq for Entry {
    fn eq(&self, o: &Self) -> bool {
        self.cmp(o) == Ordering::Equal
    }
}
impl Eq for Entry {}
impl PartialOrd for Entry {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Entry {
    fn cmp(&self, o: &Self) -> Ordering {
        // Min-heap on f; prefer larger g (deeper) on ties.
        o.f.partial_cmp(&self.f)
            .unwrap_or(Ordering::Equal)
            .then(self.g.partial_cmp(&o.g).unwrap_or(Ordering::Equal))
    }
}

struct Node {
    g: f64,
    parent: Option<Pos>,
    kind: MoveKind,
    mined: u8,
    placed: u8,
}

/// Admissible heuristic: octile horizontal distance plus one unit per block of ascent.
fn heuristic(a: Pos, b: Pos) -> f64 {
    let dx = f64::from((a.0 - b.0).abs());
    let dz = f64::from((a.2 - b.2).abs());
    let (lo, hi) = if dx < dz { (dx, dz) } else { (dz, dx) };
    let horizontal = hi + (std::f64::consts::SQRT_2 - 1.0) * lo;
    let up = f64::from((b.1 - a.1).max(0));
    horizontal + up
}

fn reached(p: Pos, goal: Pos, radius: i32) -> bool {
    if radius <= 0 {
        return p == goal;
    }
    (p.0 - goal.0).abs() <= radius && (p.2 - goal.2).abs() <= radius && (p.1 - goal.1).abs() <= 1
}

/// Find the cheapest path from `start` to `goal`.
pub fn find_path(
    world: &dyn Terrain,
    start: Pos,
    goal: Pos,
    cfg: &SearchConfig,
) -> Result<Path, PathError> {
    if !standable(world, start.0, start.1, start.2) {
        return Err(PathError::StartInvalid);
    }
    let mut nodes: PosMap<Node> = PosMap::default();
    let mut open = BinaryHeap::new();
    nodes.insert(
        start,
        Node {
            g: 0.0,
            parent: None,
            kind: MoveKind::Walk,
            mined: 0,
            placed: 0,
        },
    );
    open.push(Entry {
        f: heuristic(start, goal),
        g: 0.0,
        pos: start,
    });
    let mut edges: Vec<Edge> = Vec::with_capacity(32);
    let mut expanded = 0usize;

    while let Some(cur) = open.pop() {
        let best_g = nodes.get(&cur.pos).map_or(f64::INFINITY, |n| n.g);
        if cur.g > best_g + 1e-9 {
            continue; // stale entry
        }
        if reached(cur.pos, goal, cfg.goal_radius) {
            return Ok(rebuild(&nodes, cur.pos, expanded));
        }
        expanded += 1;
        if expanded > cfg.max_nodes {
            return Err(PathError::BudgetExceeded);
        }
        edges.clear();
        neighbors(world, cur.pos, &cfg.moves, &mut edges);
        let prev_dir = nodes
            .get(&cur.pos)
            .and_then(|n| n.parent)
            .map(|p| ((cur.pos.0 - p.0).signum(), (cur.pos.2 - p.2).signum()));
        for e in &edges {
            // Small turn penalty eliminates unnecessary zig-zags so paths pick straight, fast sprint lanes.
            let turn_pen = match prev_dir {
                Some((pdx, pdz))
                    if (e.to.0 - cur.pos.0).signum() != pdx
                        || (e.to.2 - cur.pos.2).signum() != pdz =>
                {
                    0.08
                }
                _ => 0.0,
            };
            let g = cur.g + e.cost + turn_pen;
            let better = nodes.get(&e.to).is_none_or(|n| g + 1e-9 < n.g);
            if better {
                nodes.insert(
                    e.to,
                    Node {
                        g,
                        parent: Some(cur.pos),
                        kind: e.kind,
                        mined: e.mined,
                        placed: e.placed,
                    },
                );
                open.push(Entry {
                    f: g + heuristic(e.to, goal),
                    g,
                    pos: e.to,
                });
            }
        }
    }
    Err(PathError::NoPath)
}

fn rebuild(nodes: &PosMap<Node>, end: Pos, expanded: usize) -> Path {
    let cost = nodes.get(&end).map_or(0.0, |n| n.g);
    let mut steps = Vec::new();
    let mut cur = end;
    while let Some(n) = nodes.get(&cur) {
        let Some(parent) = n.parent else { break };
        steps.push(PathStep {
            pos: cur,
            kind: n.kind,
            mined: n.mined,
            placed: n.placed,
        });
        cur = parent;
    }
    steps.reverse();
    Path {
        steps,
        cost,
        expanded,
    }
}
