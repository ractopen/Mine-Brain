//! 2-tier pathfinder: coarse chunk waypoint stepper + local slab/stair-aware A*.

use crate::blocks::{is_air_like, is_hazard, is_unbreakable};
use crate::cache::WorldCache;
use mb_protocol::types::BlockPos;
use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap, HashSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MoveKind {
    Walk,
    Diagonal,
    StepUp,
    Fall,
    Mine,
    Pillar,
    Bridge,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PathStep {
    pub pos: BlockPos,
    pub kind: MoveKind,
}

#[derive(Debug, Clone)]
pub struct Path {
    pub steps: Vec<PathStep>,
    pub cost: f64,
    pub expanded: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathError {
    NoPath,
    BudgetExceeded,
}

#[derive(Debug, Clone)]
pub struct MoveConfig {
    pub max_fall: i32,
    pub allow_mine: bool,
    pub allow_pillar: bool,
    pub allow_bridge: bool,
    pub max_nodes: usize,
    pub goal_radius: i32,
    pub max_pick_tier: u8,
}

impl Default for MoveConfig {
    fn default() -> Self {
        Self {
            max_fall: 3,
            allow_mine: true,
            allow_pillar: false,
            allow_bridge: false,
            max_nodes: 5_000,
            goal_radius: 1,
            max_pick_tier: 4,
        }
    }
}

/// Coarse chunk-graph waypoint stepper for long-range travel (> 16m): breaks a distant goal
/// into smooth 14-block local sub-goals so local A* never oscillates in U-shaped cliffs.
pub fn coarse_next_waypoint(
    cur: BlockPos,
    goal: BlockPos,
    visited: &HashSet<(i32, i32)>,
) -> BlockPos {
    let dx = (goal.x - cur.x) as f64;
    let dz = (goal.z - cur.z) as f64;
    let hdist = dx.hypot(dz);
    if hdist <= 14.0 {
        return BlockPos::new(goal.x, cur.y + (goal.y - cur.y).clamp(-6, 6), goal.z);
    }
    let base_ang = dz.atan2(dx);
    for off in [0.0_f64, 0.45, -0.45, 0.9, -0.9] {
        let ang = base_ang + off;
        let wx = cur.x + (ang.cos() * 14.0).round() as i32;
        let wz = cur.z + (ang.sin() * 14.0).round() as i32;
        let cell = (wx.div_euclid(8), wz.div_euclid(8));
        if !visited.contains(&cell) {
            return BlockPos::new(wx, cur.y + (goal.y - cur.y).clamp(-6, 6), wz);
        }
    }
    let scale = 14.0 / hdist;
    BlockPos::new(
        cur.x + (dx * scale).round() as i32,
        cur.y + (goal.y - cur.y).clamp(-6, 6),
        cur.z + (dz * scale).round() as i32,
    )
}

fn clear(w: &WorldCache, p: BlockPos) -> bool {
    w.height_at(p) <= 0.0 && !w.is_hazard_at(p)
}

pub fn standable(w: &WorldCache, p: BlockPos) -> bool {
    p.y > -63
        && clear(w, p)
        && clear(w, p.offset(0, 1, 0))
        && w.height_at(p.offset(0, -1, 0)) >= 0.5
        && !w.is_hazard_at(p.offset(0, -1, 0))
}

fn mineable(w: &WorldCache, p: BlockPos, max_pick_tier: u8) -> bool {
    let raw = w.name_at(p);
    !is_unbreakable(raw)
        && !is_hazard(raw)
        && crate::rules::required_pickaxe_tier(raw) <= max_pick_tier
        && w.is_safe_break(p)
}

#[derive(Clone, Copy)]
struct HeapItem {
    f: f64,
    g: f64,
    pos: BlockPos,
}
impl PartialEq for HeapItem {
    fn eq(&self, o: &Self) -> bool {
        self.cmp(o) == Ordering::Equal
    }
}
impl Eq for HeapItem {}
impl PartialOrd for HeapItem {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for HeapItem {
    fn cmp(&self, o: &Self) -> Ordering {
        o.f.partial_cmp(&self.f)
            .unwrap_or(Ordering::Equal)
            .then(self.g.partial_cmp(&o.g).unwrap_or(Ordering::Equal))
    }
}

struct Node {
    g: f64,
    parent: Option<BlockPos>,
    kind: MoveKind,
}

fn heuristic(a: BlockPos, b: BlockPos) -> f64 {
    let dx = (a.x - b.x).abs() as f64;
    let dz = (a.z - b.z).abs() as f64;
    let (lo, hi) = if dx < dz { (dx, dz) } else { (dz, dx) };
    hi + (std::f64::consts::SQRT_2 - 1.0) * lo + ((b.y - a.y).abs() as f64) * 1.1
}

/// Fast local 3D A* (`<= 5,000` nodes) directly over shared `WorldCache`.
pub fn find_path(
    w: &WorldCache,
    start: BlockPos,
    goal: BlockPos,
    cfg: &MoveConfig,
) -> Result<Path, PathError> {
    const D4: [(i32, i32); 4] = [(1, 0), (-1, 0), (0, 1), (0, -1)];
    const D8: [(i32, i32); 4] = [(1, 1), (1, -1), (-1, 1), (-1, -1)];

    let h_weight = if cfg.allow_mine { 2.5 } else { 1.2 };
    let start_h = heuristic(start, goal);
    let (mut best_pos, mut best_h) = (start, start_h);
    let mut nodes: HashMap<BlockPos, Node> = HashMap::new();
    let mut open = BinaryHeap::new();
    nodes.insert(
        start,
        Node {
            g: 0.0,
            parent: None,
            kind: MoveKind::Walk,
        },
    );
    open.push(HeapItem {
        f: start_h * h_weight,
        g: 0.0,
        pos: start,
    });
    let mut expanded = 0usize;
    let mut edges: Vec<(BlockPos, f64, MoveKind)> = Vec::with_capacity(24);

    while let Some(cur) = open.pop() {
        if nodes.get(&cur.pos).is_some_and(|n| cur.g > n.g + 1e-9) {
            continue;
        }
        let h_cur = heuristic(cur.pos, goal);
        if h_cur < best_h {
            best_h = h_cur;
            best_pos = cur.pos;
        }
        if (cur.pos.x - goal.x).abs() <= cfg.goal_radius
            && (cur.pos.z - goal.z).abs() <= cfg.goal_radius
            && (cur.pos.y - goal.y).abs() <= 1
        {
            return Ok(rebuild(&nodes, cur.pos, expanded));
        }
        expanded += 1;
        if expanded > cfg.max_nodes {
            if best_pos != start && best_h + 0.5 < start_h {
                return Ok(rebuild(&nodes, best_pos, expanded));
            }
            return Err(PathError::BudgetExceeded);
        }
        let prev_dir = nodes
            .get(&cur.pos)
            .and_then(|n| n.parent)
            .map(|p| ((cur.pos.x - p.x).signum(), (cur.pos.z - p.z).signum()));
        edges.clear();
        let in_water = w.name_at(cur.pos).contains("water");
        for &(dx, dz) in &D4 {
            let flat = cur.pos.offset(dx, 0, dz);
            if standable(w, flat) {
                edges.push((flat, 1.0, MoveKind::Walk));
            } else if w.name_at(flat).contains("water")
                && clear(w, flat.offset(0, 1, 0))
                && !w.is_hazard_at(flat)
            {
                edges.push((flat, 2.4, MoveKind::Walk));
            } else if clear(w, cur.pos.offset(0, 2, 0)) && standable(w, cur.pos.offset(dx, 1, dz)) {
                edges.push((cur.pos.offset(dx, 1, dz), 1.8, MoveKind::StepUp));
            } else if in_water
                && w.name_at(cur.pos.offset(dx, 1, dz)).contains("water")
                && clear(w, cur.pos.offset(dx, 2, dz))
            {
                edges.push((cur.pos.offset(dx, 1, dz), 2.6, MoveKind::StepUp));
            } else if clear(w, flat) && clear(w, flat.offset(0, 1, 0)) {
                let mut fell = false;
                for d in 1..=cfg.max_fall {
                    let down = cur.pos.offset(dx, -d, dz);
                    if !clear(w, down) {
                        break;
                    }
                    if standable(w, down) {
                        edges.push((down, 1.0 + 0.4 * (d as f64), MoveKind::Fall));
                        fell = true;
                        break;
                    }
                }
                if !fell && cfg.allow_bridge && !w.is_hazard_at(flat) {
                    edges.push((flat, 6.5, MoveKind::Bridge));
                }
            } else if cfg.allow_mine {
                for dy in [0, 1, -1] {
                    let dst = cur.pos.offset(dx, dy, dz);
                    let floor = dst.offset(0, -1, 0);
                    if w.height_at(floor) >= 0.5
                        && !w.is_hazard_at(floor)
                        && mineable(w, dst, cfg.max_pick_tier)
                        && mineable(w, dst.offset(0, 1, 0), cfg.max_pick_tier)
                        && (dy <= 0 || mineable(w, cur.pos.offset(0, 2, 0), cfg.max_pick_tier))
                        && (dy >= 0 || mineable(w, dst.offset(0, 2, 0), cfg.max_pick_tier))
                    {
                        let b0 = w.name_at(dst);
                        let b1 = w.name_at(dst.offset(0, 1, 0));
                        let is_leaf = |s: &str| is_air_like(s) || s.ends_with("_leaves");
                        let is_soft_nether = |s: &str| {
                            is_air_like(s)
                                || matches!(
                                    s,
                                    "netherrack"
                                        | "crimson_nylium"
                                        | "warped_nylium"
                                        | "soul_sand"
                                        | "soul_soil"
                                        | "nether_wart_block"
                                        | "warped_wart_block"
                                )
                        };
                        let extra = if is_air_like(b0) && is_air_like(b1) {
                            0.0
                        } else if is_soft_nether(b0) && is_soft_nether(b1) {
                            0.8
                        } else if is_leaf(b0) && is_leaf(b1) {
                            1.2
                        } else {
                            4.5
                        };
                        edges.push((dst, 1.2 + extra, MoveKind::Mine));
                    }
                }
                if mineable(w, flat, cfg.max_pick_tier)
                    && mineable(w, flat.offset(0, 1, 0), cfg.max_pick_tier)
                {
                    for d in 1..=cfg.max_fall {
                        let down = cur.pos.offset(dx, -d, dz);
                        if !clear(w, down) {
                            break;
                        }
                        if standable(w, down) {
                            edges.push((down, 2.2 + 0.4 * (d as f64), MoveKind::Mine));
                            break;
                        }
                    }
                }
            }
        }
        for &(dx, dz) in &D8 {
            let diag = cur.pos.offset(dx, 0, dz);
            if standable(w, diag)
                && clear(w, cur.pos.offset(dx, 0, 0))
                && clear(w, cur.pos.offset(0, 0, dz))
                && clear(w, cur.pos.offset(dx, 1, 0))
                && clear(w, cur.pos.offset(0, 1, dz))
            {
                edges.push((diag, std::f64::consts::SQRT_2, MoveKind::Diagonal));
            }
        }
        if in_water
            && (w.name_at(cur.pos.offset(0, 1, 0)).contains("water")
                || clear(w, cur.pos.offset(0, 1, 0)))
            && clear(w, cur.pos.offset(0, 2, 0))
        {
            edges.push((cur.pos.offset(0, 1, 0), 2.2, MoveKind::StepUp));
        }
        if cfg.allow_mine
            && mineable(w, cur.pos.offset(0, -1, 0), cfg.max_pick_tier)
            && w.height_at(cur.pos.offset(0, -2, 0)) >= 0.5
            && !w.is_hazard_at(cur.pos.offset(0, -2, 0))
        {
            edges.push((cur.pos.offset(0, -1, 0), 3.4, MoveKind::Mine));
        }
        if cfg.allow_pillar
            && mineable(w, cur.pos.offset(0, 2, 0), cfg.max_pick_tier)
            && !w.is_hazard_at(cur.pos.offset(0, 1, 0))
        {
            edges.push((cur.pos.offset(0, 1, 0), 3.6, MoveKind::Pillar));
        }

        for &(to, base_cost, kind) in &edges {
            let turn_pen = match prev_dir {
                Some((pdx, pdz))
                    if (to.x - cur.pos.x).signum() != pdx || (to.z - cur.pos.z).signum() != pdz =>
                {
                    0.08
                }
                _ => 0.0,
            };
            let g = cur.g + base_cost + turn_pen;
            if nodes.get(&to).is_none_or(|n| g + 1e-9 < n.g) {
                nodes.insert(
                    to,
                    Node {
                        g,
                        parent: Some(cur.pos),
                        kind,
                    },
                );
                open.push(HeapItem {
                    f: g + heuristic(to, goal) * h_weight,
                    g,
                    pos: to,
                });
            }
        }
    }
    if best_pos != start && best_h + 0.5 < start_h {
        return Ok(rebuild(&nodes, best_pos, expanded));
    }
    Err(PathError::NoPath)
}

fn rebuild(nodes: &HashMap<BlockPos, Node>, end: BlockPos, expanded: usize) -> Path {
    let cost = nodes.get(&end).map_or(0.0, |n| n.g);
    let mut steps = Vec::new();
    let mut cur = end;
    while let Some(n) = nodes.get(&cur) {
        let Some(p) = n.parent else { break };
        steps.push(PathStep {
            pos: cur,
            kind: n.kind,
        });
        cur = p;
    }
    steps.reverse();
    Path {
        steps,
        cost,
        expanded,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pathfinder_walks_slabs_and_avoids_pressure_plates() {
        let mut w = WorldCache::new();
        for x in 0..=4 {
            for z in -1..=1 {
                w.set_block(BlockPos::new(x, 63, z), "minecraft:stone_slab");
            }
        }
        w.set_block(BlockPos::new(2, 64, 0), "minecraft:stone_pressure_plate");
        let cfg = MoveConfig {
            allow_mine: false,
            goal_radius: 0,
            ..Default::default()
        };
        let path = find_path(&w, BlockPos::new(0, 64, 0), BlockPos::new(4, 64, 0), &cfg)
            .expect("path over slabs around pressure plate");
        assert!(!path.steps.iter().any(|s| s.pos == BlockPos::new(2, 64, 0)));
    }
}
