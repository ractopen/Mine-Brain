//! WindMouse-style smooth camera aiming (original implementation).
//!
//! The camera angle error is treated as a 2D point pulled toward zero by a "gravity" force while a
//! slowly varying random "wind" perturbs the motion. Speed is capped, and a final guard keeps the
//! remaining error non-increasing so the aim converges monotonically without overshoot.

/// Small deterministic PRNG (xorshift64*), so aim paths are reproducible in tests.
#[derive(Debug, Clone)]
pub struct AimRng(u64);

impl AimRng {
    pub fn new(seed: u64) -> Self {
        Self(seed.max(1))
    }

    /// Uniform value in `[-1, 1)`.
    pub fn signed(&mut self) -> f64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        let v = x.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 11;
        (v as f64 / (1u64 << 53) as f64) * 2.0 - 1.0
    }
}

/// Tunables (degrees and degrees per tick).
#[derive(Debug, Clone, Copy)]
pub struct AimConfig {
    /// Pull toward the target.
    pub gravity: f64,
    /// Maximum random wind strength.
    pub wind: f64,
    /// Maximum angular speed per tick.
    pub max_step: f64,
    /// Distance under which the aim snaps onto the target.
    pub tolerance: f64,
}

impl Default for AimConfig {
    fn default() -> Self {
        Self {
            gravity: 2.5,
            wind: 1.2,
            max_step: 14.0,
            tolerance: 0.15,
        }
    }
}

/// Shortest signed difference `target - current` for yaw (wraps at 360 degrees).
pub fn yaw_delta(current: f64, target: f64) -> f64 {
    let d = (target - current).rem_euclid(360.0);
    if d > 180.0 { d - 360.0 } else { d }
}

/// Stateful per-tick aim controller.
#[derive(Debug, Clone)]
pub struct AimController {
    cfg: AimConfig,
    rng: AimRng,
    vel: (f64, f64),
    wind: (f64, f64),
}

impl AimController {
    pub fn new(cfg: AimConfig, seed: u64) -> Self {
        Self {
            cfg,
            rng: AimRng::new(seed),
            vel: (0.0, 0.0),
            wind: (0.0, 0.0),
        }
    }

    /// Advance one tick from `(yaw, pitch)` toward `target`; returns the new angles.
    pub fn step(&mut self, current: (f64, f64), target: (f64, f64)) -> (f64, f64) {
        let err = (yaw_delta(current.0, target.0), target.1 - current.1);
        let dist = err.0.hypot(err.1);
        if dist <= self.cfg.tolerance {
            self.vel = (0.0, 0.0);
            return target;
        }
        let unit = (err.0 / dist, err.1 / dist);
        // Wind decays and is re-excited only while far from the target.
        let w = self.cfg.wind.min(dist);
        let decay = 1.0 / 3f64.sqrt();
        let excite = if dist > 8.0 { w / 5f64.sqrt() } else { 0.0 };
        self.wind.0 = self.wind.0 * decay + self.rng.signed() * excite;
        self.wind.1 = self.wind.1 * decay + self.rng.signed() * excite;

        // Gravity weakens near the target so speed tapers off smoothly.
        let pull = self.cfg.gravity * (dist / 12.0).min(1.0);
        self.vel.0 += self.wind.0 + pull * unit.0;
        self.vel.1 += self.wind.1 + pull * unit.1;

        let cap = self.cfg.max_step.min(dist);
        let speed = self.vel.0.hypot(self.vel.1);
        if speed > cap {
            let scale = cap / speed;
            self.vel.0 *= scale;
            self.vel.1 *= scale;
        }
        // Never move away from the target along the line of sight.
        let radial = self.vel.0 * unit.0 + self.vel.1 * unit.1;
        if radial < 0.0 {
            self.vel.0 -= radial * unit.0;
            self.vel.1 -= radial * unit.1;
        }
        // Keep the remaining error non-increasing (guards against sideways drift).
        let mut next = (err.0 - self.vel.0, err.1 - self.vel.1);
        if next.0.hypot(next.1) > dist {
            let r = (self.vel.0 * unit.0 + self.vel.1 * unit.1).max(0.0);
            self.vel = (unit.0 * r, unit.1 * r);
            next = (err.0 - self.vel.0, err.1 - self.vel.1);
        }
        let _ = next;
        (
            (current.0 + self.vel.0).rem_euclid(360.0),
            (current.1 + self.vel.1).clamp(-90.0, 90.0),
        )
    }
}

/// Full per-tick path from `from` to `to`, ending exactly on the target.
pub fn aim_path(from: (f64, f64), to: (f64, f64), cfg: AimConfig, seed: u64) -> Vec<(f64, f64)> {
    let mut ctl = AimController::new(cfg, seed);
    let mut cur = from;
    let mut out = Vec::new();
    for _ in 0..600 {
        cur = ctl.step(cur, to);
        out.push(cur);
        if yaw_delta(cur.0, to.0).hypot(to.1 - cur.1) <= 1e-9 {
            break;
        }
    }
    out
}
