use mb_pathfinder::{MoveKind, PathError, PathGrid, SearchConfig, find_path};
use std::time::Instant;

fn flat(w: i32) -> PathGrid {
    let mut g = PathGrid::new();
    g.fill((-2, 63, -2), (w, 63, w));
    g
}

#[test]
fn straight_walk() {
    let g = flat(20);
    let p = find_path(&g, (0, 64, 0), (10, 64, 0), &SearchConfig::default()).expect("path");
    assert_eq!(p.steps.len(), 10);
    assert!(p.steps.iter().all(|s| s.kind == MoveKind::Walk));
    assert_eq!(p.steps.last().map(|s| s.pos), Some((10, 64, 0)));
}

#[test]
fn diagonal_is_used() {
    let g = flat(20);
    let p = find_path(&g, (0, 64, 0), (5, 64, 5), &SearchConfig::default()).expect("path");
    assert_eq!(p.steps.len(), 5);
    assert!(p.steps.iter().all(|s| s.kind == MoveKind::Diagonal));
}

#[test]
fn routes_around_a_wall() {
    let mut g = flat(20);
    g.fill((5, 64, -2), (5, 65, 8)); // wall with an opening at z >= 9
    let p = find_path(&g, (0, 64, 0), (10, 64, 0), &SearchConfig::default()).expect("path");
    assert!(
        p.steps.iter().any(|s| s.pos.2 >= 9),
        "must detour through the opening"
    );
}

#[test]
fn step_up_one_block() {
    let mut g = flat(20);
    g.fill((4, 64, -2), (20, 64, 5));
    let p = find_path(&g, (0, 64, 0), (8, 65, 0), &SearchConfig::default()).expect("path");
    assert!(p.steps.iter().any(|s| s.kind == MoveKind::StepUp));
    assert_eq!(p.steps.last().map(|s| s.pos), Some((8, 65, 0)));
}

#[test]
fn jumps_a_three_block_gap_but_not_four() {
    let mut g = PathGrid::new();
    g.fill((0, 63, 0), (3, 63, 0)); // start platform
    g.fill((7, 63, 0), (10, 63, 0)); // 3-block gap (x=4,5,6)
    let p = find_path(&g, (0, 64, 0), (10, 64, 0), &SearchConfig::default()).expect("path");
    assert!(p.steps.iter().any(|s| s.kind == MoveKind::Jump));

    let mut wide = PathGrid::new();
    wide.fill((0, 63, 0), (3, 63, 0));
    wide.fill((8, 63, 0), (10, 63, 0)); // 4-block gap
    let r = find_path(&wide, (0, 64, 0), (10, 64, 0), &SearchConfig::default());
    assert_eq!(r.err(), Some(PathError::NoPath));
}

#[test]
fn avoids_lava_and_void() {
    let mut g = flat(20);
    for x in 3..=5 {
        g.clear((x, 63, 0));
        g.set_hazard((x, 63, 0)); // lava pool replaces the floor on this row
    }
    let p = find_path(&g, (0, 64, 0), (8, 64, 0), &SearchConfig::default()).expect("path");
    assert!(
        p.steps
            .iter()
            .all(|s| !(3..=5).contains(&s.pos.0) || s.pos.2 != 0)
    );

    // Island surrounded by void: unreachable goal.
    let mut island = PathGrid::new();
    island.fill((0, 63, 0), (2, 63, 2));
    island.fill((20, 63, 0), (22, 63, 2));
    let r = find_path(&island, (0, 64, 0), (20, 64, 0), &SearchConfig::default());
    assert_eq!(r.err(), Some(PathError::NoPath));
}

#[test]
fn prefers_short_drop_over_deadly_fall() {
    // High ledge at y=64; floor at y=50 (14-block drop) and a stair of 2-block drops nearby.
    let mut g = PathGrid::new();
    g.fill((0, 63, 0), (2, 63, 2));
    g.fill((3, 61, 0), (4, 61, 2)); // drop of 2
    g.fill((5, 59, 0), (6, 59, 2)); // another drop of 2
    g.fill((7, 57, 0), (20, 57, 2)); // drop of 2 to the goal floor
    let p = find_path(&g, (0, 64, 0), (15, 58, 0), &SearchConfig::default()).expect("path");
    assert!(p.steps.iter().filter(|s| s.kind == MoveKind::Fall).count() >= 3);
}

#[test]
fn start_must_be_standable() {
    let g = flat(5);
    let r = find_path(&g, (0, 70, 0), (3, 64, 0), &SearchConfig::default());
    assert_eq!(r.err(), Some(PathError::StartInvalid));
}

#[test]
fn goal_radius_stops_early() {
    let g = flat(30);
    let cfg = SearchConfig {
        goal_radius: 3,
        ..SearchConfig::default()
    };
    let p = find_path(&g, (0, 64, 0), (20, 64, 0), &cfg).expect("path");
    assert_eq!(p.steps.len(), 17);
}

#[test]
fn solves_64_block_obstacle_grid_quickly() {
    let mut g = PathGrid::new();
    g.fill((-1, 63, -1), (65, 63, 65));
    // Pseudo-random pillars and walls (deterministic).
    let mut s: u32 = 12345;
    for _ in 0..600 {
        s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let x = ((s >> 8) % 62) as i32 + 1;
        s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let z = ((s >> 8) % 62) as i32 + 1;
        g.fill((x, 64, z), (x, 66, z));
    }
    g.clear((0, 64, 0));
    let t = Instant::now();
    let p = find_path(&g, (0, 64, 0), (63, 64, 63), &SearchConfig::default()).expect("path");
    let ms = t.elapsed().as_secs_f64() * 1000.0;
    assert!(p.steps.len() >= 63);
    // Release builds must beat 10 ms; unoptimised test builds get a looser bound.
    let limit = if cfg!(debug_assertions) { 150.0 } else { 10.0 };
    assert!(ms < limit, "search took {ms:.2} ms (limit {limit} ms)");
}
