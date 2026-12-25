//! Projectile flight simulation and pitch solving (bow arrows, ender pearls, snowballs).

#[derive(Debug, Clone, Copy)]
pub struct Projectile {
    pub speed: f64,
    pub gravity: f64,
    pub drag: f64,
}

impl Projectile {
    /// Fully drawn bow arrow.
    pub const ARROW: Projectile = Projectile {
        speed: 3.0,
        gravity: 0.05,
        drag: 0.99,
    };
    /// Thrown ender pearl.
    pub const PEARL: Projectile = Projectile {
        speed: 1.5,
        gravity: 0.03,
        drag: 0.99,
    };
}

pub fn yaw_to(dx: f64, dz: f64) -> f64 {
    (-dx.atan2(dz)).to_degrees().rem_euclid(360.0)
}

fn error_at(p: &Projectile, pitch_deg: f64, dist: f64, dy: f64) -> Option<(f64, f64)> {
    let pitch = pitch_deg.to_radians();
    let (mut h, mut y) = (0.0_f64, 0.0_f64);
    let (mut vh, mut vy) = (p.speed * pitch.cos(), -p.speed * pitch.sin());
    for tick in 0..400 {
        let (nh, ny) = (h + vh, y + vy);
        if nh >= dist {
            let t = if nh > h { (dist - h) / (nh - h) } else { 0.0 };
            return Some((y + (ny - y) * t - dy, f64::from(tick) + t));
        }
        h = nh;
        y = ny;
        vh *= p.drag;
        vy = vy * p.drag - p.gravity;
        if vh < 1e-4 {
            return None;
        }
    }
    None
}

pub fn solve_pitch(p: &Projectile, dist: f64, dy: f64) -> Option<f64> {
    let mut prev: Option<(f64, f64)> = None;
    let mut pitch = 89.5_f64;
    while pitch >= -89.0 {
        pitch -= 0.5;
        let cur = error_at(p, pitch, dist, dy).map(|(e, _)| (pitch, e));
        if let (Some((p0, e0)), Some((p1, e1))) = (prev, cur) {
            if e0.signum() != e1.signum() {
                let (mut lo, mut hi) = (p1, p0);
                for _ in 0..40 {
                    let mid = (lo + hi) / 2.0;
                    match error_at(p, mid, dist, dy) {
                        Some((e, _)) if e.signum() == e1.signum() => lo = mid,
                        _ => hi = mid,
                    }
                }
                return Some((lo + hi) / 2.0);
            }
        }
        prev = cur;
    }
    None
}

pub fn flight_ticks(p: &Projectile, pitch_deg: f64, dist: f64, dy: f64) -> Option<f64> {
    error_at(p, pitch_deg, dist, dy).map(|(_, t)| t)
}

pub fn aim_at(p: &Projectile, eye: [f64; 3], target: [f64; 3]) -> Option<(f64, f64)> {
    let (dx, dy, dz) = (target[0] - eye[0], target[1] - eye[1], target[2] - eye[2]);
    let dist = dx.hypot(dz);
    let pitch = solve_pitch(p, dist, dy)?;
    Some((yaw_to(dx, dz), pitch))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn solves_upward_end_crystal_shot() {
        let res = aim_at(&Projectile::ARROW, [0.0, 65.6, 0.0], [25.0, 95.0, 0.0]);
        assert!(res.is_some());
        let (_, pitch) = res.unwrap();
        assert!(pitch < -30.0 && pitch > -85.0);
    }
}
