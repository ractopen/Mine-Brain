//! 2-tier pathfinder: coarse chunk waypoint stepper + local slab/stair-aware A*.

use crate::blocks::{is_air_like, is_hazard, is_unbreakable};
use crate::cache::WorldCache;
use mb_protocol::types::BlockPos;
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
    pub y_tol: i32,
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
            y_tol: 1,
            max_pick_tier: 4,
        }
    }
}

/// Coarse chunk-graph waypoint stepper for long-range travel (> 16m).
pub fn coarse_next_waypoint(
    cur: BlockPos,
    goal: BlockPos,
    visited: &HashSet<(i32, i32)>,
) -> BlockPos {
    let (dx, dz) = ((goal.x - cur.x) as f64, (goal.z - cur.z) as f64);
    let hdist = dx.hypot(dz);
    let dy = (goal.y - cur.y).clamp(-6, 6);
    if hdist <= 14.0 {
        return BlockPos::new(goal.x, cur.y + dy, goal.z);
    }
    let base_ang = dz.atan2(dx);
    for off in [0.0_f64, 0.45, -0.45, 0.9, -0.9] {
        let ang = base_ang + off;
        let (wx, wz) = (
            cur.x + (ang.cos() * 14.0).round() as i32,
            cur.z + (ang.sin() * 14.0).round() as i32,
        );
        if !visited.contains(&(wx.div_euclid(8), wz.div_euclid(8))) {
            return BlockPos::new(wx, cur.y + dy, wz);
        }
    }
    let s = 14.0 / hdist;
    BlockPos::new(
        cur.x + (dx * s).round() as i32,
        cur.y + dy,
        cur.z + (dz * s).round() as i32,
    )
}

fn clear(w: &WorldCache, p: BlockPos) -> bool {
    w.height_at(p) <= 0.15 && !w.is_hazard_at(p)
}

pub fn has_headroom(w: &WorldCache, base: BlockPos, height_blocks: i32) -> bool {
    (0..height_blocks).all(|dy| clear(w, base.offset(0, dy, 0)))
}

pub fn standable(w: &WorldCache, p: BlockPos) -> bool {
    p.y > -63
        && has_headroom(w, p, 2)
        && w.height_at(p.offset(0, -1, 0)) >= 0.5
        && !w.is_hazard_at(p.offset(0, -1, 0))
}

fn mineable(w: &WorldCache, p: BlockPos, tier: u8) -> bool {
    let raw = w.name_at(p);
    !is_unbreakable(raw)
        && !is_hazard(raw)
        && crate::rules::required_pickaxe_tier(raw) <= tier
        && w.is_safe_break(p)
}

fn mine_extra(b0: &str, b1: &str) -> f64 {
    const SOFT: &str = "netherrack crimson_nylium warped_nylium soul_sand soul_soil nether_wart_block warped_wart_block";
    let is_soft = |s: &str| is_air_like(s) || SOFT.split_whitespace().any(|w| w == s);
    let is_leaf = |s: &str| is_air_like(s) || s.ends_with("_leaves");
    if is_air_like(b0) && is_air_like(b1) {
        0.0
    } else if is_soft(b0) && is_soft(b1) {
        3.2
    } else if is_leaf(b0) && is_leaf(b1) {
        1.2
    } else {
        4.5
    }
}

#[derive(Clone, Copy, Eq, PartialEq, Ord, PartialOrd)]
struct HeapItem(i64, i64, i32, i32, i32);

type Node = (f64, Option<BlockPos>, MoveKind);

fn heuristic(a: BlockPos, b: BlockPos, y_weight: f64) -> f64 {
    let (dx, dz) = ((a.x - b.x).abs() as f64, (a.z - b.z).abs() as f64);
    let (lo, hi) = if dx < dz { (dx, dz) } else { (dz, dx) };
    hi + (std::f64::consts::SQRT_2 - 1.0) * lo + ((b.y - a.y).abs() as f64) * y_weight
}

fn first_fall(
    w: &WorldCache,
    p: BlockPos,
    dx: i32,
    dz: i32,
    max_fall: i32,
) -> Option<(BlockPos, i32)> {
    for d in 1..=max_fall {
        let down = p.offset(dx, -d, dz);
        if !clear(w, down) {
            return None;
        }
        if standable(w, down) {
            return Some((down, d));
        }
    }
    None
}

fn collect_edges(
    w: &WorldCache,
    p: BlockPos,
    kind: Option<MoveKind>,
    cfg: &MoveConfig,
    out: &mut Vec<(BlockPos, f64, MoveKind)>,
) {
    out.clear();
    let o = |dx, dy, dz| p.offset(dx, dy, dz);
    let water = |q| w.name_at(q).contains("water");
    let mine = |q| mineable(w, q, cfg.max_pick_tier);
    let in_water = water(p);
    let support = w.height_at(o(0, -1, 0)) >= 0.5;
    for &(dx, dz) in &[(1, 0), (-1, 0), (0, 1), (0, -1)] {
        let flat = o(dx, 0, dz);
        if standable(w, flat) {
            out.push((flat, 1.0, MoveKind::Walk));
        } else if water(flat) && clear(w, flat.offset(0, 1, 0)) && !w.is_hazard_at(flat) {
            out.push((flat, 2.4, MoveKind::Walk));
        } else if has_headroom(w, o(0, 2, 0), 2) && standable(w, o(dx, 1, dz)) {
            out.push((o(dx, 1, dz), 1.8, MoveKind::StepUp));
        } else if in_water && water(o(dx, 1, dz)) && clear(w, o(dx, 2, dz)) {
            out.push((o(dx, 1, dz), 2.6, MoveKind::StepUp));
        } else if has_headroom(w, flat, 2) {
            if let Some((down, d)) = first_fall(w, p, dx, dz, cfg.max_fall) {
                out.push((down, 1.0 + 0.4 * (d as f64), MoveKind::Fall));
            } else if cfg.allow_bridge
                && (support || kind == Some(MoveKind::Bridge))
                && !w.is_hazard_at(flat)
                && !w.is_hazard_at(flat.offset(0, -1, 0))
            {
                out.push((flat, 6.5, MoveKind::Bridge));
            }
        } else if cfg.allow_mine {
            for dy in [0, 1, -1] {
                let dst = o(dx, dy, dz);
                let flr = dst.offset(0, -1, 0);
                if w.height_at(flr) >= 0.5
                    && !w.is_hazard_at(flr)
                    && mine(dst)
                    && mine(dst.offset(0, 1, 0))
                    && (dy <= 0 || mine(o(0, 2, 0)))
                    && (dy >= 0 || mine(dst.offset(0, 2, 0)))
                {
                    out.push((
                        dst,
                        1.2 + mine_extra(w.name_at(dst), w.name_at(dst.offset(0, 1, 0))),
                        MoveKind::Mine,
                    ));
                }
            }
            if mine(flat) && mine(flat.offset(0, 1, 0)) {
                if let Some((down, d)) = first_fall(w, p, dx, dz, cfg.max_fall) {
                    out.push((down, 2.2 + 0.4 * (d as f64), MoveKind::Mine));
                }
            }
        }
    }
    for &(dx, dz) in &[(1, 1), (1, -1), (-1, 1), (-1, -1)] {
        let diag = o(dx, 0, dz);
        if standable(w, diag) && has_headroom(w, o(dx, 0, 0), 2) && has_headroom(w, o(0, 0, dz), 2)
        {
            out.push((diag, std::f64::consts::SQRT_2, MoveKind::Diagonal));
        }
    }
    if in_water && (water(o(0, 1, 0)) || clear(w, o(0, 1, 0))) && clear(w, o(0, 2, 0)) {
        out.push((o(0, 1, 0), 2.2, MoveKind::StepUp));
    }
    if cfg.allow_mine
        && mine(o(0, -1, 0))
        && w.height_at(o(0, -2, 0)) >= 0.5
        && !w.is_hazard_at(o(0, -2, 0))
    {
        out.push((o(0, -1, 0), 3.4, MoveKind::Mine));
    }
    if cfg.allow_pillar
        && p.y < 120
        && (support || kind == Some(MoveKind::Pillar))
        && has_headroom(w, p, 4)
    {
        out.push((o(0, 1, 0), 3.6, MoveKind::Pillar));
    }
}

/// Fast local 3D A* (`<= 5,000` nodes) directly over shared `WorldCache`.
pub fn find_path(
    w: &WorldCache,
    start: BlockPos,
    goal: BlockPos,
    cfg: &MoveConfig,
) -> Result<Path, PathError> {
    let h_weight = if cfg.allow_mine { 2.5 } else { 1.2 };
    let y_weight = if cfg.y_tol > 2 { 0.25 } else { 1.1 };
    let start_h = heuristic(start, goal, y_weight);
    let (mut best_pos, mut best_h) = (start, start_h);
    let mut nodes: HashMap<BlockPos, Node> = HashMap::from([(start, (0.0, None, MoveKind::Walk))]);
    let mut open = BinaryHeap::from([HeapItem(
        -((start_h * h_weight * 1e4) as i64),
        0,
        start.x,
        start.y,
        start.z,
    )]);
    let (mut expanded, mut edges, mut err) = (0usize, Vec::with_capacity(24), PathError::NoPath);
    while let Some(HeapItem(_, gi, x, y, z)) = open.pop() {
        let pos = BlockPos::new(x, y, z);
        if nodes
            .get(&pos)
            .is_some_and(|n| (gi as f64) / 1e4 > n.0 + 1e-9)
        {
            continue;
        }
        let h_cur = heuristic(pos, goal, y_weight);
        if h_cur < best_h {
            (best_h, best_pos) = (h_cur, pos);
        }
        if (pos.x - goal.x).abs() <= cfg.goal_radius
            && (pos.z - goal.z).abs() <= cfg.goal_radius
            && (pos.y - goal.y).abs() <= cfg.y_tol
        {
            return Ok(rebuild(&nodes, pos, expanded));
        }
        expanded += 1;
        if expanded > cfg.max_nodes {
            err = PathError::BudgetExceeded;
            break;
        }
        let &(cur_g, parent, cur_kind) = nodes.get(&pos).unwrap_or(&(0.0, None, MoveKind::Walk));
        let prev_dir = parent.map(|p| ((pos.x - p.x).signum(), (pos.z - p.z).signum()));
        collect_edges(w, pos, Some(cur_kind), cfg, &mut edges);
        for &(to, base_cost, kind) in &edges {
            let turn = if prev_dir.is_some_and(|(px, pz)| {
                (to.x - pos.x).signum() != px || (to.z - pos.z).signum() != pz
            }) {
                0.08
            } else {
                0.0
            };
            let g = cur_g + base_cost + turn;
            if nodes.get(&to).is_none_or(|n| g + 1e-9 < n.0) {
                nodes.insert(to, (g, Some(pos), kind));
                let f = (g + heuristic(to, goal, y_weight) * h_weight) * 1e4;
                open.push(HeapItem(-(f as i64), (g * 1e4) as i64, to.x, to.y, to.z));
            }
        }
    }
    if best_pos != start && best_pos.dist(start) >= 1.5 && best_h + 1.2 < start_h {
        Ok(rebuild(&nodes, best_pos, expanded))
    } else {
        Err(err)
    }
}

fn rebuild(nodes: &HashMap<BlockPos, Node>, end: BlockPos, expanded: usize) -> Path {
    let cost = nodes.get(&end).map_or(0.0, |n| n.0);
    let mut steps = Vec::new();
    let mut cur = end;
    while let Some(&(_, Some(p), kind)) = nodes.get(&cur) {
        steps.push(PathStep { pos: cur, kind });
        cur = p;
    }
    steps.reverse();
    Path {
        steps,
        cost,
        expanded,
    }
}
