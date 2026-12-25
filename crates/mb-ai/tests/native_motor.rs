//! Integration tests for `NativePhysicsController` (`--backend native`):
//! simulated ticks navigating around 3D walls, step-ups, and gaps without Baritone or UnionClef.

use mb_ai::native_motor::NativePhysicsController;
use mb_pathfinder::PathGrid;

#[test]
fn simulated_ticks_navigate_around_wall_and_step_up_to_target() {
    let mut grid = PathGrid::new();
    // Base floor at y = 63 across x = -2..20, z = -2..14
    grid.fill((-2, 63, -2), (20, 63, 14));
    // Wall blocking direct route at x = 6, z = -2..=6 (opening at z >= 7)
    grid.fill((6, 64, -2), (6, 66, 6));
    // Raised platform at x = 12..=18, y = 64 (requires a 1-block step-up)
    grid.fill((12, 64, -2), (18, 64, 14));

    let ctl = NativePhysicsController::default();
    let report = ctl
        .simulate_to(&grid, [1.5, 64.0, 2.5], (15, 65, 2), 800)
        .expect("path must be found");

    assert!(
        report.reached,
        "did not reach (15,65,2); ended at {:?} after {} ticks ({} waypoints)",
        report.final_pos, report.ticks, report.waypoints
    );
    assert!(
        report.final_pos[1] >= 64.9,
        "expected y >= 65, got {}",
        report.final_pos[1]
    );
    assert!(report.ticks > 10 && report.ticks < 800);
}

#[test]
fn simulated_ticks_avoid_lava_pit_to_reach_goal() {
    let mut grid = PathGrid::new();
    grid.fill((-2, 63, -4), (16, 63, 6));
    for x in 4..=7 {
        for z in -1..=2 {
            grid.clear((x, 63, z));
            grid.set_hazard((x, 63, z));
        }
    }

    let ctl = NativePhysicsController::default();
    let report = ctl
        .simulate_to(&grid, [0.5, 64.0, 0.5], (12, 64, 0), 600)
        .expect("detour around lava");
    assert!(
        report.reached,
        "failed to reach goal around lava; final={:?}",
        report.final_pos
    );
}
