//! Projectile flight simulation and pitch solving (bow arrows, ender pearls, snowballs).

/// Projectile motion constants (per tick).
#[derive(Debug, Clone, Copy)]
pub struct Projectile {
    /// Launch speed in blocks per tick.
    pub speed: f64,
    /// Gravity subtracted from vertical velocity each tick.
    pub gravity: f64,
    /// Drag multiplier applied to velocity each tick.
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

/// Unit look direction for Minecraft yaw/pitch (degrees; positive pitch looks down).
pub fn direction(yaw_deg: f64, pitch_deg: f64) -> [f64; 3] {
    let (yaw, pitch) = (yaw_deg.to_radians(), pitch_deg.to_radians());
    [
        -yaw.sin() * pitch.cos(),
        -pitch.sin(),
        yaw.cos() * pitch.cos(),
    ]
}

/// Yaw (degrees) facing the horizontal offset `(dx, dz)`.
pub fn yaw_to(dx: f64, dz: f64) -> f64 {
    (-dx.atan2(dz)).to_degrees().rem_euclid(360.0)
}

/// Positions after each tick of flight (starting from `origin`), up to `max_ticks`.
pub fn trajectory(
    p: &Projectile,
    origin: [f64; 3],
    yaw_deg: f64,
    pitch_deg: f64,
    max_ticks: usize,
) -> Vec<[f64; 3]> {
    let d = direction(yaw_deg, pitch_deg);
    let mut vel = [d[0] * p.speed, d[1] * p.speed, d[2] * p.speed];
    let mut pos = origin;
    let mut out = Vec::with_capacity(max_ticks);
    for _ in 0..max_ticks {
        for a in 0..3 {
            pos[a] += vel[a];
        }
        for v in &mut vel {
            *v *= p.drag;
        }
        vel[1] -= p.gravity;
        out.push(pos);
    }
    out
}

/// Height error (arrow height minus target height) when the projectile reaches horizontal
/// distance `dist`, plus the flight time in ticks. `None` if it never gets that far.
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

/// Lowest-arc pitch (degrees, positive looks down) that makes the projectile hit a point `dist`
/// blocks away horizontally and `dy` blocks higher than the launch point.
pub fn solve_pitch(p: &Projectile, dist: f64, dy: f64) -> Option<f64> {
    let mut prev: Option<(f64, f64)> = None;
    let mut pitch = 89.5_f64; // scan from steep downward to upward so low/direct arcs come first
    while pitch >= -89.0 {
        pitch -= 0.5;
        let cur = error_at(p, pitch, dist, dy).map(|(e, _)| (pitch, e));
        if let (Some((p0, e0)), Some((p1, e1))) = (prev, cur)
            && e0.signum() != e1.signum()
        {
            // Pitch decreases as we scan, so the arc rises: error crosses zero between p1 and p0.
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
        prev = cur;
    }
    None
}

/// Flight time in ticks to travel `dist` horizontally at the solved pitch (for timing throws).
pub fn flight_ticks(p: &Projectile, pitch_deg: f64, dist: f64, dy: f64) -> Option<f64> {
    error_at(p, pitch_deg, dist, dy).map(|(_, t)| t)
}

/// Yaw and pitch to hit `target` from `eye` with projectile `p`.
pub fn aim_at(p: &Projectile, eye: [f64; 3], target: [f64; 3]) -> Option<(f64, f64)> {
    let (dx, dy, dz) = (target[0] - eye[0], target[1] - eye[1], target[2] - eye[2]);
    let dist = dx.hypot(dz);
    let pitch = solve_pitch(p, dist, dy)?;
    Some((yaw_to(dx, dz), pitch))
}
