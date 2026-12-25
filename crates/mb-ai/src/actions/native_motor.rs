//! Native pure-Rust motor backend (`--backend native`): plans routes with `mb-pathfinder`
//! and drives low-level tick inputs over `mb-transport` without Baritone or UnionClef.

use crate::ai::ballistics::yaw_to;
use crate::ctl::{CtlClient, CtlError, CtlResult};
use crate::types::BlockPos;
use mb_pathfinder::{MoveKind, Path, PathError, PathGrid, Pos, SearchConfig, Terrain, find_path};
use mb_physics::{Input, PlayerSim};
use serde_json::Value;
use std::time::{Duration, Instant};

/// Outcome of executing a planned path against the clean-room `mb-physics` tick simulator.
#[derive(Debug, Clone)]
pub struct SimRunReport {
    pub ticks: usize,
    pub waypoints: usize,
    pub final_pos: [f64; 3],
    pub reached: bool,
}

/// Pure-Rust path-following controller using `mb-pathfinder` and `mb-physics`.
#[derive(Debug, Clone)]
pub struct NativePhysicsController {
    pub search: SearchConfig,
    /// Horizontal distance threshold (blocks) at which a waypoint is considered reached.
    pub waypoint_tol: f64,
}

impl Default for NativePhysicsController {
    fn default() -> Self {
        Self {
            search: SearchConfig::default(),
            waypoint_tol: 0.42,
        }
    }
}

impl NativePhysicsController {
    /// Plan a 3D path over `terrain`.
    pub fn plan(&self, terrain: &dyn Terrain, start: Pos, goal: Pos) -> Result<Path, PathError> {
        find_path(terrain, start, goal, &self.search)
    }

    /// Compute one tick of movement input toward `step_pos` given current simulation state.
    pub fn steer_tick(
        sim: &PlayerSim,
        step_pos: Pos,
        kind: MoveKind,
        sprint: bool,
    ) -> (f64, Input) {
        let tx = f64::from(step_pos.0) + 0.5;
        let ty = f64::from(step_pos.1);
        let tz = f64::from(step_pos.2) + 0.5;
        let dx = tx - sim.pos[0];
        let dz = tz - sim.pos[2];
        let dist_h = dx.hypot(dz);
        let yaw = yaw_to(dx, dz);
        let need_jump = match kind {
            MoveKind::StepUp | MoveKind::Pillar => {
                sim.on_ground && (ty > sim.pos[1] + 0.1 || sim.collided_horizontally)
            }
            MoveKind::Jump => sim.on_ground && (dist_h > 1.35 || sim.collided_horizontally),
            _ => sim.on_ground && sim.collided_horizontally && ty >= sim.pos[1] - 0.1,
        };
        let use_sprint = sprint && dist_h > 1.2 && !matches!(kind, MoveKind::StepUp);
        let input = Input {
            forward: if dist_h > 0.08 { 1.0 } else { 0.0 },
            strafe: 0.0,
            jump: need_jump,
            sprint: use_sprint,
        };
        (yaw, input)
    }

    /// Simulate tick-by-tick movement from `start` to `goal` through `world`.
    pub fn simulate_to(
        &self,
        world: &PathGrid,
        start: [f64; 3],
        goal: Pos,
        max_ticks: usize,
    ) -> Result<SimRunReport, PathError> {
        let start_cell = (
            start[0].floor() as i32,
            start[1].floor() as i32,
            start[2].floor() as i32,
        );
        let path = self.plan(world, start_cell, goal)?;
        let mut sim = PlayerSim::new(start);
        // Settle onto ground for 2 ticks.
        for _ in 0..2 {
            sim.tick(world, &Input::default());
        }
        let mut wp_idx = 0usize;
        let mut ticks = 0usize;
        while ticks < max_ticks && wp_idx < path.steps.len() {
            let step = path.steps[wp_idx];
            let tx = f64::from(step.pos.0) + 0.5;
            let ty = f64::from(step.pos.1);
            let tz = f64::from(step.pos.2) + 0.5;
            let dh = (tx - sim.pos[0]).hypot(tz - sim.pos[2]);
            let dy = (ty - sim.pos[1]).abs();
            if dh <= self.waypoint_tol && dy <= 0.6 {
                wp_idx += 1;
                continue;
            }
            let (yaw, input) = Self::steer_tick(&sim, step.pos, step.kind, true);
            sim.yaw_deg = yaw;
            sim.tick(world, &input);
            ticks += 1;
        }
        let gx = f64::from(goal.0) + 0.5;
        let gy = f64::from(goal.1);
        let gz = f64::from(goal.2) + 0.5;
        let reached =
            (gx - sim.pos[0]).hypot(gz - sim.pos[2]) <= 0.85 && (gy - sim.pos[1]).abs() <= 0.75;
        Ok(SimRunReport {
            ticks,
            waypoints: path.steps.len(),
            final_pos: sim.pos,
            reached,
        })
    }

    /// Snapshot a local bounding box of blocks from `ctl` into a `PathGrid`.
    fn scan_local_grid(ctl: &dyn CtlClient, a: BlockPos, b: BlockPos, pad: i32) -> PathGrid {
        let mut grid = PathGrid::new();
        let x0 = a.x.min(b.x) - pad;
        let x1 = a.x.max(b.x) + pad;
        let y0 = (a.y.min(b.y) - 2).max(-64);
        let y1 = a.y.max(b.y) + 3;
        let z0 = a.z.min(b.z) - pad;
        let z1 = a.z.max(b.z) + pad;
        for x in x0..=x1 {
            for y in y0..=y1 {
                for z in z0..=z1 {
                    let name = ctl.block(BlockPos { x, y, z }).unwrap_or_default();
                    let clean = name.trim_start_matches("minecraft:");
                    if matches!(
                        clean,
                        "lava" | "fire" | "soul_fire" | "magma_block" | "cactus"
                    ) {
                        grid.set_hazard((x, y, z));
                    } else if !matches!(
                        clean,
                        "" | "air"
                            | "cave_air"
                            | "void_air"
                            | "water"
                            | "short_grass"
                            | "tall_grass"
                            | "fern"
                            | "torch"
                            | "wall_torch"
                            | "snow"
                    ) {
                        grid.set_named((x, y, z), clean);
                    }
                }
            }
        }
        grid
    }

    /// Execute `goto` over a live `CtlClient` using low-level look + key ticks.
    pub fn execute_on_ctl(
        &self,
        ctl: &dyn CtlClient,
        goal: BlockPos,
        near: f64,
        sprint: bool,
        timeout_s: u32,
    ) -> CtlResult<()> {
        let st = ctl.state()?;
        let start = (st.block_pos.x, st.block_pos.y, st.block_pos.z);
        let target = (goal.x, goal.y, goal.z);
        let span = (start.0 - target.0).abs().max((start.2 - target.2).abs());
        if span > 24 {
            return Err(CtlError(format!(
                "native motor scan range exceeded ({span} > 24 blocks); break into shorter legs"
            )));
        }
        let grid = Self::scan_local_grid(ctl, st.block_pos, goal, 2);
        let path = self
            .plan(&grid, start, target)
            .map_err(|e| CtlError(format!("native pathfinder: {e:?}")))?;

        let deadline = Instant::now() + Duration::from_secs(u64::from(timeout_s.max(3)));
        for step in &path.steps {
            let wp = BlockPos {
                x: step.pos.0,
                y: step.pos.1,
                z: step.pos.2,
            };
            if step.kind == MoveKind::Mine {
                let _ = ctl.break_block(wp);
                let _ = ctl.break_block(BlockPos { y: wp.y + 1, ..wp });
            } else if matches!(step.kind, MoveKind::Bridge | MoveKind::Pillar) {
                let _ = ctl.place(BlockPos { y: wp.y - 1, ..wp }, None, true);
            }
            loop {
                if Instant::now() >= deadline {
                    let _ = ctl.run_raw(&["key", "w", "up"]);
                    return Err(CtlError("native motor goto timed out".into()));
                }
                let cur = ctl.state()?;
                let gx = f64::from(goal.x) + 0.5;
                let gz = f64::from(goal.z) + 0.5;
                if (gx - cur.pos.0).hypot(gz - cur.pos.2) <= near.max(0.6)
                    && (f64::from(goal.y) - cur.pos.1).abs() <= 1.0
                {
                    let _ = ctl.run_raw(&["key", "w", "up"]);
                    return Ok(());
                }
                let wx = f64::from(wp.x) + 0.5;
                let wy = f64::from(wp.y) + 1.0;
                let wz = f64::from(wp.z) + 0.5;
                if (wx - cur.pos.0).hypot(wz - cur.pos.2) <= self.waypoint_tol
                    && (f64::from(wp.y) - cur.pos.1).abs() <= 0.8
                {
                    break;
                }
                let _ = ctl.look_at(wx, wy, wz);
                let _ = ctl.run_raw(&["key", "w", "down"]);
                if sprint {
                    let _ = ctl.run_raw(&["key", "ctrl", "down"]);
                }
                if matches!(
                    step.kind,
                    MoveKind::StepUp | MoveKind::Jump | MoveKind::Pillar
                ) {
                    let _ = ctl.run_raw(&["key", "space", "down"]);
                    crate::tick::wait(Duration::from_millis(100));
                    let _ = ctl.run_raw(&["key", "space", "up"]);
                } else {
                    crate::tick::wait(Duration::from_millis(50));
                }
            }
        }
        let _ = ctl.run_raw(&["key", "w", "up"]);
        let _ = ctl.run_raw(&["key", "ctrl", "up"]);
        Ok(())
    }
}

/// `CtlClient` wrapper that overrides `goto` with `NativePhysicsController` (`--backend native`).
pub struct NativeMotorCtl {
    inner: Box<dyn CtlClient>,
    controller: NativePhysicsController,
}

impl NativeMotorCtl {
    pub fn new(inner: Box<dyn CtlClient>) -> Self {
        Self {
            inner,
            controller: NativePhysicsController::default(),
        }
    }
}

impl CtlClient for NativeMotorCtl {
    fn run_raw(&self, args: &[&str]) -> CtlResult<Value> {
        self.inner.run_raw(args)
    }

    fn goto(&self, pos: BlockPos, near: f64, sprint: bool, timeout_s: u32) -> CtlResult<()> {
        self.controller
            .execute_on_ctl(self.inner.as_ref(), pos, near, sprint, timeout_s)
    }
}
