//! Unit tests for WindMouse aim smoothing, ballistic pitch solving, and fall-clutch timing.

use mb_ai::aim_windmouse::{AimConfig, aim_path, yaw_delta};
use mb_ai::ballistics::{Projectile, aim_at, solve_pitch, trajectory};
use mb_ai::mlg::{ClutchConfig, plan_pearl_clutch, plan_water_clutch, ticks_to_impact};

/// Minimum Euclidean distance from `target` to any tick-to-tick flight segment (mirrors Minecraft raycast).
fn min_ray_error(origin: [f64; 3], pts: &[[f64; 3]], target: [f64; 3]) -> f64 {
    let mut prev = origin;
    let mut best = f64::INFINITY;
    for &cur in pts {
        let ab = [cur[0] - prev[0], cur[1] - prev[1], cur[2] - prev[2]];
        let ap = [
            target[0] - prev[0],
            target[1] - prev[1],
            target[2] - prev[2],
        ];
        let ab2 = ab[0] * ab[0] + ab[1] * ab[1] + ab[2] * ab[2];
        let t = if ab2 > 1e-12 {
            ((ap[0] * ab[0] + ap[1] * ab[1] + ap[2] * ab[2]) / ab2).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let closest = [
            prev[0] + ab[0] * t,
            prev[1] + ab[1] * t,
            prev[2] + ab[2] * t,
        ];
        let d = ((closest[0] - target[0]).powi(2)
            + (closest[1] - target[1]).powi(2)
            + (closest[2] - target[2]).powi(2))
        .sqrt();
        best = best.min(d);
        prev = cur;
    }
    best
}

#[test]
fn windmouse_aim_converges_smoothly_and_monotonically() {
    let start = (350.0, 20.0);
    let target = (25.0, -15.0);
    let cfg = AimConfig::default();
    let path = aim_path(start, target, cfg, 42);
    assert!(!path.is_empty());
    assert!(path.len() < 120, "took too many ticks: {}", path.len());

    let mut prev_dist = yaw_delta(start.0, target.0).hypot(target.1 - start.1);
    let mut prev = start;
    for &pt in &path {
        let step_dist = yaw_delta(prev.0, pt.0).hypot(pt.1 - prev.1);
        assert!(
            step_dist <= cfg.max_step + 1e-6,
            "step exceeded max_step: {step_dist}"
        );
        let dist = yaw_delta(pt.0, target.0).hypot(target.1 - pt.1);
        assert!(
            dist <= prev_dist + 1e-6,
            "distance increased: {prev_dist} -> {dist}"
        );
        prev_dist = dist;
        prev = pt;
    }
    assert!(prev_dist < 1e-6, "did not converge: {prev_dist}");
}

#[test]
fn bow_ballistic_solver_hits_within_half_block() {
    let eye = [0.0, 65.62, 0.0];
    let targets = [[15.0, 65.0, 0.0], [20.0, 72.0, -18.0], [-30.0, 60.0, 25.0]];
    for target in targets {
        let (yaw, pitch) = aim_at(&Projectile::ARROW, eye, target).expect("solvable target");
        let pts = trajectory(&Projectile::ARROW, eye, yaw, pitch, 200);
        let min_err = min_ray_error(eye, &pts, target);
        assert!(
            min_err < 0.5,
            "arrow missed {target:?} by {min_err:.3} blocks (yaw={yaw:.1}, pitch={pitch:.1})"
        );
    }
}

#[test]
fn ender_pearl_solver_hits_within_half_block() {
    let eye = [0.0, 70.0, 0.0];
    let target = [18.0, 64.0, 12.0];
    let (yaw, pitch) = aim_at(&Projectile::PEARL, eye, target).expect("pearl solvable");
    let pts = trajectory(&Projectile::PEARL, eye, yaw, pitch, 200);
    let min_err = min_ray_error(eye, &pts, target);
    assert!(min_err < 0.5, "pearl missed by {min_err:.3} blocks");
    assert!(solve_pitch(&Projectile::PEARL, 500.0, 50.0).is_none());
}

#[test]
fn water_and_pearl_clutch_timing_are_before_impact() {
    let cfg = ClutchConfig::default();
    assert!(plan_water_clutch(66.0, 0.0, 64.0, &cfg).is_none());

    let w = plan_water_clutch(94.0, 0.0, 64.0, &cfg).expect("water clutch");
    assert!(w.impact_in_ticks > 10);
    assert!(w.place_in_ticks < w.impact_in_ticks);
    assert_eq!(ticks_to_impact(64.0, -0.5, 64.0), Some(0));

    let p = plan_pearl_clutch(110.0, 0.0, 64.0, 10.0, -46.0, &cfg).expect("pearl clutch");
    assert!(p.flight_ticks > 0.0);
    assert!(p.throw_in_ticks < ticks_to_impact(110.0, 0.0, 64.0).unwrap_or(0));
}
