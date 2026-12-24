//! Per-tick player kinematics: gravity, drag, friction, jumping, sprinting, stepping.
//!
//! Constants are the publicly documented Minecraft: Java Edition player values.

use crate::aabb::{Aabb, collide_axis, collides};
use crate::world_grid::World;

/// Gravity applied each tick (blocks/tick^2).
pub const GRAVITY: f64 = 0.08;
/// Vertical air drag factor per tick.
pub const AIR_DRAG_Y: f64 = 0.98;
/// Horizontal air friction factor per tick.
pub const AIR_FRICTION: f64 = 0.91;
/// Default block slipperiness.
pub const BLOCK_SLIPPERINESS: f64 = 0.6;
/// Initial upward velocity of a jump.
pub const JUMP_VELOCITY: f64 = 0.42;
/// Extra horizontal speed added when jumping while sprinting.
pub const SPRINT_JUMP_BOOST: f64 = 0.2;
/// Base walking speed attribute.
pub const WALK_SPEED: f64 = 0.1;
/// Sprinting speed attribute (walk speed times 1.3).
pub const SPRINT_SPEED: f64 = 0.13;
/// Air acceleration while walking.
pub const AIR_ACCEL: f64 = 0.02;
/// Air acceleration while sprinting.
pub const AIR_ACCEL_SPRINT: f64 = 0.026;
/// Maximum height the player steps up without jumping.
pub const STEP_HEIGHT: f64 = 0.6;
/// Input scaling applied to movement keys.
const INPUT_SCALE: f64 = 0.98;

/// Movement keys for one tick.
#[derive(Debug, Clone, Copy, Default)]
pub struct Input {
    /// Forward (+1) / backward (-1).
    pub forward: f64,
    /// Left (+1) / right (-1).
    pub strafe: f64,
    pub jump: bool,
    pub sprint: bool,
}

impl Input {
    /// Hold forward (optionally sprinting).
    pub fn forward(sprint: bool) -> Self {
        Self {
            forward: 1.0,
            sprint,
            ..Self::default()
        }
    }
}

/// Simulated player state.
#[derive(Debug, Clone)]
pub struct PlayerSim {
    pub pos: [f64; 3],
    pub vel: [f64; 3],
    /// Yaw in degrees; 0 faces +Z, 90 faces -X (Minecraft convention).
    pub yaw_deg: f64,
    pub on_ground: bool,
    pub collided_horizontally: bool,
}

impl PlayerSim {
    pub fn new(pos: [f64; 3]) -> Self {
        Self {
            pos,
            vel: [0.0; 3],
            yaw_deg: 0.0,
            on_ground: false,
            collided_horizontally: false,
        }
    }

    /// Horizontal speed in blocks/tick.
    pub fn horizontal_speed(&self) -> f64 {
        self.vel[0].hypot(self.vel[2])
    }

    /// Advance the simulation by one tick.
    pub fn tick(&mut self, world: &dyn World, input: &Input) {
        let yaw = self.yaw_deg.to_radians();
        let (sin, cos) = (yaw.sin(), yaw.cos());
        let sprinting = input.sprint && input.forward > 0.0;

        if input.jump && self.on_ground {
            self.vel[1] = JUMP_VELOCITY;
            if sprinting {
                self.vel[0] -= sin * SPRINT_JUMP_BOOST;
                self.vel[2] += cos * SPRINT_JUMP_BOOST;
            }
        }

        let friction = if self.on_ground {
            BLOCK_SLIPPERINESS * AIR_FRICTION
        } else {
            AIR_FRICTION
        };
        let accel = if self.on_ground {
            let speed = if sprinting { SPRINT_SPEED } else { WALK_SPEED };
            speed * (0.216_000_02 / (friction * friction * friction))
        } else if sprinting {
            AIR_ACCEL_SPRINT
        } else {
            AIR_ACCEL
        };
        let (f, s) = (input.forward * INPUT_SCALE, input.strafe * INPUT_SCALE);
        let len2 = f * f + s * s;
        if len2 >= 1e-7 {
            let scale = accel / len2.sqrt().max(1.0);
            self.vel[0] += (s * cos - f * sin) * scale;
            self.vel[2] += (f * cos + s * sin) * scale;
        }

        self.step_move(world);

        self.vel[1] = (self.vel[1] - GRAVITY) * AIR_DRAG_Y;
        self.vel[0] *= friction;
        self.vel[2] *= friction;
    }

    /// Move by the current velocity with collision and step-up.
    fn step_move(&mut self, world: &dyn World) {
        let start = Aabb::player(self.pos);
        let [dx, dy, dz] = self.vel;
        let was_ground = self.on_ground;

        let mut cy = collide_axis(world, &start, 1, dy);
        let (mut bb, mut cx, mut cz) = (start, dx, dz);
        bb = bb.offset([0.0, cy, 0.0]);
        let x_first = dx.abs() >= dz.abs();
        for pass in 0..2 {
            if (pass == 0) == x_first {
                cx = collide_axis(world, &bb, 0, dx);
                bb = bb.offset([cx, 0.0, 0.0]);
            } else {
                cz = collide_axis(world, &bb, 2, dz);
                bb = bb.offset([0.0, 0.0, cz]);
            }
        }

        let hit_h = (cx - dx).abs() > 1e-9 || (cz - dz).abs() > 1e-9;
        let grounded_move = was_ground || (dy < 0.0 && (cy - dy).abs() > 1e-9);
        if hit_h && grounded_move {
            // Try stepping up: raise, move horizontally, then settle back down.
            let up = collide_axis(world, &start, 1, STEP_HEIGHT);
            let mut sb = start.offset([0.0, up, 0.0]);
            let sx = collide_axis(world, &sb, 0, dx);
            sb = sb.offset([sx, 0.0, 0.0]);
            let sz = collide_axis(world, &sb, 2, dz);
            sb = sb.offset([0.0, 0.0, sz]);
            let down = collide_axis(world, &sb, 1, -up);
            sb = sb.offset([0.0, down, 0.0]);
            let gained = sx * sx + sz * sz > cx * cx + cz * cz + 1e-12;
            if gained && !collides(world, &sb) {
                bb = sb;
                cx = sx;
                cz = sz;
                cy = up + down;
            }
        }

        self.collided_horizontally = (cx - dx).abs() > 1e-9 || (cz - dz).abs() > 1e-9;
        self.on_ground = dy < 0.0 && (cy - dy).abs() > 1e-9;
        if (cy - dy).abs() > 1e-9 {
            self.vel[1] = 0.0;
        }
        if (cx - dx).abs() > 1e-9 {
            self.vel[0] = 0.0;
        }
        if (cz - dz).abs() > 1e-9 {
            self.vel[2] = 0.0;
        }
        self.pos = [
            (bb.min[0] + bb.max[0]) / 2.0,
            bb.min[1],
            (bb.min[2] + bb.max[2]) / 2.0,
        ];
    }
}
