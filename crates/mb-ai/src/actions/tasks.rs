//! Extensible task framework (`Task` trait) and core mining/navigation executors.

use crate::ctl::{CtlClient, CtlResult};
use crate::memory::WorldMemory;
use crate::tools::{pick_best_tool_in_hotbar, tool_type_for_block};
use crate::types::{BlockPos, Preset};

pub const NON_SOLID: &[&str] = &[
    "air",
    "cave_air",
    "void_air",
    "water",
    "flowing_water",
    "short_grass",
    "tall_grass",
    "fern",
    "torch",
    "wall_torch",
    "soul_torch",
    "snow",
    "vine",
    "glow_lichen",
    "red_shrub",
];

pub const HAZARDS: &[&str] = &[
    "lava",
    "flowing_lava",
    "fire",
    "soul_fire",
    "magma_block",
    "powder_snow",
    "sweet_berry_bush",
    "cactus",
    "wither_rose",
];

/// Extensible automation task trait: implement this for new MC 26.3 / Ender Dragon goals.
pub trait Task {
    fn name(&self) -> &str;
    fn run(&mut self, ctl: &dyn CtlClient, memory: &mut WorldMemory) -> CtlResult<String>;
}

/// Baritone-inspired mining task supporting `exposed_only` and `xray_tunnel`.
pub struct MineTask {
    pub name: String,
    pub preset: Preset,
    pub world_key: String,
    pub dry_run: bool,
}

impl MineTask {
    pub fn new(name: impl Into<String>, preset: Preset, dry_run: bool) -> Self {
        Self {
            name: name.into(),
            preset,
            world_key: "default".into(),
            dry_run,
        }
    }

    pub fn is_exposed(ctl: &dyn CtlClient, pos: BlockPos) -> bool {
        for (dx, dy, dz) in [
            (1, 0, 0),
            (-1, 0, 0),
            (0, 1, 0),
            (0, -1, 0),
            (0, 0, 1),
            (0, 0, -1),
        ] {
            let nb = ctl
                .block(BlockPos {
                    x: pos.x + dx,
                    y: pos.y + dy,
                    z: pos.z + dz,
                })
                .unwrap_or_default();
            if NON_SOLID.contains(&nb.as_str()) && nb != "water" && nb != "flowing_water" {
                return true;
            }
        }
        false
    }

    pub fn is_safe_to_break(
        ctl: &dyn CtlClient,
        target: BlockPos,
        player: BlockPos,
        avoid_lava: bool,
    ) -> bool {
        if target
            == (BlockPos {
                x: player.x,
                y: player.y - 1,
                z: player.z,
            })
        {
            let below = ctl
                .block(BlockPos {
                    x: target.x,
                    y: target.y - 1,
                    z: target.z,
                })
                .unwrap_or_default();
            if NON_SOLID.contains(&below.as_str()) || HAZARDS.contains(&below.as_str()) {
                return false;
            }
        }
        if avoid_lava {
            let above = ctl
                .block(BlockPos {
                    x: target.x,
                    y: target.y + 1,
                    z: target.z,
                })
                .unwrap_or_default();
            if HAZARDS.contains(&above.as_str()) {
                return false;
            }
        }
        true
    }

    /// Cardinal 1-axis tunneling (`X` or `Z`) with 3-block vertical staircase clearance.
    pub fn step_tunnel_toward(&self, ctl: &dyn CtlClient, target: BlockPos) -> bool {
        let Ok(st) = ctl.state() else { return false };
        let start = st.block_pos;
        let max_steps = (target.manhattan(start) + 12).max(24);

        for _ in 0..max_steps {
            let Ok(st) = ctl.state() else { return false };
            let cur = st.block_pos;
            let dx = target.x - cur.x;
            let dy = target.y - cur.y;
            let dz = target.z - cur.z;
            if dx.abs() <= 1 && dy.abs() <= 1 && dz.abs() <= 1 {
                return true;
            }

            let (sx, sz) = if dx.abs() >= dz.abs() && dx != 0 {
                (cur.x + dx.signum(), cur.z)
            } else if dz != 0 {
                (cur.x, cur.z + dz.signum())
            } else {
                (cur.x, cur.z)
            };
            let sy = cur.y
                + if dy > 1 {
                    1
                } else if dy < -1 {
                    -1
                } else {
                    0
                };

            let y_levels: Vec<i32> = if sy < cur.y {
                vec![cur.y + 1, sy + 1, sy]
            } else if sy > cur.y {
                vec![sy + 1, sy, cur.y + 1, cur.y + 2]
            } else {
                vec![sy + 1, sy]
            };

            for by in y_levels {
                let bpos = BlockPos {
                    x: sx,
                    y: by,
                    z: sz,
                };
                let blk = ctl.block(bpos).unwrap_or_default();
                if self.preset.avoid_lava && HAZARDS.contains(&blk.as_str()) {
                    return false;
                }
                if !NON_SOLID.contains(&blk.as_str()) && blk != "bedrock" {
                    if let Ok((slots, _, _)) = ctl.inventory() {
                        let ttype = tool_type_for_block(&blk, &self.preset.tool_type);
                        if let Some(tool) = pick_best_tool_in_hotbar(&slots, ttype) {
                            let _ = ctl.select(tool);
                        }
                    }
                    if ctl.break_block(bpos).is_err() {
                        return false;
                    }
                }
            }

            if ctl
                .goto(
                    BlockPos {
                        x: sx,
                        y: sy,
                        z: sz,
                    },
                    1.2,
                    self.preset.auto_sprint,
                    15,
                )
                .is_err()
            {
                return false;
            }
        }
        false
    }
}

pub use super::tasks_minetask::*;
