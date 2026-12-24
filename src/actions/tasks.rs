//! Extensible task framework (`Task` trait) and core mining/navigation executors.

use crate::ctl::{CtlClient, CtlError, CtlResult};
use crate::inventory::organize_inventory;
use crate::memory::WorldMemory;
use crate::tools::{
    estimate_task_seconds, format_eta, has_food_in_inventory, pick_best_tool_in_hotbar,
    should_sprint, tool_type_for_block, tool_will_break_soon,
};
use crate::types::{BlockPos, Preset, strip_mc_prefix};
use std::collections::{HashSet, VecDeque};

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

impl Task for MineTask {
    fn name(&self) -> &str {
        &self.name
    }

    fn run(&mut self, ctl: &dyn CtlClient, memory: &mut WorldMemory) -> CtlResult<String> {
        let _st = ctl.state()?;
        if self.dry_run {
            let mut count = 0;
            for b in &self.preset.blocks {
                let found = ctl.find_block(b, self.preset.radius)?;
                for pos in found {
                    if pos.y >= self.preset.y_min
                        && pos.y <= self.preset.y_max
                        && (self.preset.mode != "exposed_only" || Self::is_exposed(ctl, pos))
                    {
                        count += 1;
                    }
                }
            }
            return Ok(format!("Dry-run found {count} matching block(s)"));
        }

        let _ = organize_inventory(ctl);
        if self.preset.max_blocks > 0 {
            let tool_name = ctl.inventory().ok().and_then(|(s, _, _)| {
                pick_best_tool_in_hotbar(&s, &self.preset.tool_type).map(str::to_string)
            });
            let eta = estimate_task_seconds(
                self.preset.max_blocks,
                8.0,
                &self.preset.mode,
                tool_name.as_deref(),
                self.preset.auto_sprint,
            );
            println!(
                "Estimated task duration: {} ({} block(s), mode={})",
                format_eta(eta),
                self.preset.max_blocks,
                self.preset.mode
            );
        }
        let mut mined = 0;
        let mut failed: HashSet<BlockPos> = HashSet::new();
        let mut vein_queue: VecDeque<(BlockPos, String)> = VecDeque::new();

        loop {
            if self.preset.max_blocks > 0 && mined >= self.preset.max_blocks {
                break;
            }
            if self.preset.tool_type != "any"
                && let Ok((slots, _, _)) = ctl.inventory()
            {
                if pick_best_tool_in_hotbar(&slots, &self.preset.tool_type).is_none() {
                    return Err(CtlError(format!(
                        "No {} left in hotbar (stopped before bare-hand mining)",
                        self.preset.tool_type
                    )));
                }
                if tool_will_break_soon(&slots, &self.preset.tool_type, 8) {
                    eprintln!(
                        "Warning: {} durability <= 8; prepare replacement!",
                        self.preset.tool_type
                    );
                }
            }
            let cur_st = ctl.state()?;
            let (target, bname) = if let Some(next) = vein_queue.pop_front() {
                next
            } else {
                let mut candidates: Vec<(f64, BlockPos, String)> = Vec::new();
                for b in &self.preset.blocks {
                    for pos in ctl.find_block(b, self.preset.radius)? {
                        if failed.contains(&pos)
                            || pos.y < self.preset.y_min
                            || pos.y > self.preset.y_max
                        {
                            continue;
                        }
                        candidates.push((
                            pos.dist2(cur_st.block_pos),
                            pos,
                            strip_mc_prefix(b).to_string(),
                        ));
                    }
                }
                candidates
                    .sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
                let picked = candidates.into_iter().find(|(_, p, _)| {
                    self.preset.mode != "exposed_only" || Self::is_exposed(ctl, *p)
                });
                let Some((_, pos, name)) = picked else {
                    break;
                };
                (pos, name)
            };

            if failed.contains(&target) {
                continue;
            }

            let has_food = ctl
                .inventory()
                .map(|(s, _, _)| has_food_in_inventory(&s))
                .unwrap_or(false);
            let dist = target.dist2(cur_st.block_pos).sqrt();
            let sprint = should_sprint(
                cur_st.food,
                cur_st.health,
                has_food,
                dist,
                self.preset.auto_sprint,
            );
            let reached = ctl.goto(target, 2.2, sprint, 15).is_ok()
                || (self.preset.mode == "xray_tunnel" && self.step_tunnel_toward(ctl, target));
            if !reached {
                failed.insert(target);
                continue;
            }

            if !Self::is_safe_to_break(ctl, target, cur_st.block_pos, self.preset.avoid_lava) {
                failed.insert(target);
                continue;
            }

            if let Ok((slots, _, _)) = ctl.inventory() {
                let ttype = tool_type_for_block(&bname, &self.preset.tool_type);
                if let Some(tool) = pick_best_tool_in_hotbar(&slots, ttype) {
                    let _ = ctl.select(tool);
                }
            }

            let mut broke = ctl.break_block(target);
            if broke.is_err() && self.preset.mode == "xray_tunnel" {
                // Clear solid stone occluding the buried ore via looking_at()
                for _ in 0..3 {
                    let _ = ctl.look_at(
                        target.x as f64 + 0.5,
                        target.y as f64 + 0.5,
                        target.z as f64 + 0.5,
                    );
                    let Ok(Some((hpos, hblk))) = ctl.looking_at() else {
                        break;
                    };
                    if hpos == target || HAZARDS.contains(&hblk.as_str()) || hblk == "bedrock" {
                        break;
                    }
                    if !Self::is_safe_to_break(ctl, hpos, cur_st.block_pos, self.preset.avoid_lava)
                    {
                        break;
                    }
                    if let Ok((slots, _, _)) = ctl.inventory() {
                        let ttype = tool_type_for_block(&hblk, &self.preset.tool_type);
                        if let Some(tool) = pick_best_tool_in_hotbar(&slots, ttype) {
                            let _ = ctl.select(tool);
                        }
                    }
                    if ctl.break_block(hpos).is_err() {
                        break;
                    }
                    broke = ctl.break_block(target);
                    if broke.is_ok() {
                        break;
                    }
                }
            }

            match broke {
                Ok(res) => {
                    let ticks = res.get("ticks").and_then(|v| v.as_f64()).unwrap_or(0.0);
                    let got_drop = res.get("picked_up").is_some() || res.get("drops").is_some();
                    let tool_used = cur_st.held.as_deref().unwrap_or("fist");
                    memory.record_break(&self.world_key, &bname, tool_used, ticks, got_drop);
                    let _ = ctl.collect(12);
                    mined += 1;

                    for (dx, dy, dz) in [
                        (1, 0, 0),
                        (-1, 0, 0),
                        (0, 1, 0),
                        (0, -1, 0),
                        (0, 0, 1),
                        (0, 0, -1),
                    ] {
                        let nb = BlockPos {
                            x: target.x + dx,
                            y: target.y + dy,
                            z: target.z + dz,
                        };
                        if !failed.contains(&nb)
                            && let Ok(kind) = ctl.block(nb)
                            && self
                                .preset
                                .blocks
                                .iter()
                                .any(|b| strip_mc_prefix(b) == kind)
                        {
                            vein_queue.push_back((nb, kind));
                        }
                    }
                }
                Err(CtlError(_)) => {
                    failed.insert(target);
                }
            }
        }
        Ok(format!("Mined {mined} block(s)"))
    }
}

/// Runs a sequence of `Task` goals with a periodic (default 5s) health/progress monitor.
pub struct GoalRunner {
    pub check_interval_s: u64,
    pub min_hp: f64,
}

impl Default for GoalRunner {
    fn default() -> Self {
        Self {
            check_interval_s: 5,
            min_hp: 10.0,
        }
    }
}

impl GoalRunner {
    /// Execute `tasks` sequentially, advancing to the next goal automatically.
    pub fn run_all(
        &self,
        tasks: &mut [Box<dyn Task>],
        ctl: &dyn CtlClient,
        memory: &mut WorldMemory,
    ) -> CtlResult<Vec<String>> {
        let mut results = Vec::new();
        for task in tasks.iter_mut() {
            let st = ctl.state()?;
            if st.health <= self.min_hp {
                let _ = ctl.stop();
                return Err(CtlError(format!(
                    "Aborted before '{}': low HP ({:.1} <= {:.1})",
                    task.name(),
                    st.health,
                    self.min_hp
                )));
            }
            let msg = task.run(ctl, memory)?;
            results.push(format!("{}: {}", task.name(), msg));
        }
        Ok(results)
    }

    /// Poll Horizon every `check_interval_s` (5s) for HP, hunger, and stuck-goto detection.
    pub fn check_once(
        &self,
        ctl: &dyn CtlClient,
        last_pos: &mut Option<BlockPos>,
        stuck_ticks: &mut u32,
    ) -> CtlResult<String> {
        let st = ctl.state()?;
        if st.health <= self.min_hp {
            let _ = ctl.stop();
            return Err(CtlError(format!(
                "Low HP ({:.1} <= {:.1}); stopped.",
                st.health, self.min_hp
            )));
        }
        if st.busy.as_deref() == Some("goto") && *last_pos == Some(st.block_pos) {
            *stuck_ticks += 1;
            if *stuck_ticks >= 3 {
                let _ = ctl.stop();
                *stuck_ticks = 0;
                return Ok(format!(
                    "[Check] Stuck in goto at ({},{},{}); cancelled to recover",
                    st.block_pos.x, st.block_pos.y, st.block_pos.z
                ));
            }
        } else {
            *stuck_ticks = 0;
        }
        *last_pos = Some(st.block_pos);
        Ok(format!(
            "[Check] Pos=({},{},{}) HP={:.1}/20 Food={}/20 Busy={}",
            st.block_pos.x,
            st.block_pos.y,
            st.block_pos.z,
            st.health,
            st.food,
            st.busy.as_deref().unwrap_or("idle")
        ))
    }
}
