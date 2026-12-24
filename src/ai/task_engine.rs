//! Declarative, cross-platform JSON task engine (`tasks/*.json`) with `if`/`else` branching,
//! `skip_if` guards, Baritone + `horizon-ctl` execution, and full telemetry logging.

use crate::baritone::{BaritoneClient, locate_structure};
use crate::craft::{craft_3x3, smelt_items};
use crate::ctl::{CtlClient, CtlError, CtlResult};
use crate::inventory::organize_inventory;
use crate::runlog::record_event;
use crate::types::{BlockPos, strip_mc_prefix};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskSpec {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub next: Option<String>,
    #[serde(default)]
    pub skip_if: Option<Condition>,
    pub steps: Vec<Step>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Condition {
    ItemSumGte { items: Vec<String>, count: i32 },
    ItemSumLt { items: Vec<String>, count: i32 },
    DimensionIs(String),
    HasOffhand(String),
    HasFullArmorTier(String),
    BlockNearby { block: String, radius: i32 },
    CheatLocateEnabled(bool),
    IsDaytime,
    IsNighttime,
    All(Vec<Condition>),
    Any(Vec<Condition>),
    Not(Box<Condition>),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Step {
    Branch {
        #[serde(rename = "if")]
        cond: Condition,
        then: Vec<Step>,
        #[serde(default, rename = "else")]
        otherwise: Vec<Step>,
    },
    Action(ActionStep),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum ActionStep {
    CloseScreen,
    Organize,
    ClearDeathWp,
    ConfigureSurvival {
        #[serde(default)]
        legit_mine: bool,
    },
    ConfigureNether,
    Baritone {
        cmd: String,
    },
    Surface {
        #[serde(default = "default_surface_y")]
        min_y: i32,
        #[serde(default = "default_timeout")]
        timeout_s: u64,
    },
    Bmine {
        target_count: i32,
        count_items: Vec<String>,
        blocks: Vec<String>,
        #[serde(default = "default_timeout")]
        timeout_s: u64,
    },
    Bgoto {
        x: i32,
        y: i32,
        z: i32,
        #[serde(default = "default_timeout")]
        timeout_s: u64,
    },
    Craft {
        recipe: String,
        #[serde(default = "default_one")]
        repeat: usize,
    },
    Smelt {
        item: String,
        #[serde(default = "default_smelt_wait")]
        wait_s: u64,
    },
    HuntUntil {
        mobs: Vec<String>,
        count_items: Vec<String>,
        target_count: i32,
        #[serde(default = "default_attempts")]
        max_attempts: usize,
    },
    LocateAndGoto {
        kind: String,
        target: String,
        #[serde(default = "default_timeout")]
        timeout_s: u64,
    },
    Collect {
        #[serde(default = "default_collect_radius")]
        radius: i32,
    },
    UseItem {
        item: String,
    },
    StashValuables {
        #[serde(default = "default_risk")]
        risk: String,
        #[serde(default = "default_chest_label")]
        label: String,
    },
    WithdrawItem {
        item: String,
        #[serde(default = "default_one_i32")]
        count: i32,
    },
    LogNote {
        message: String,
    },
}

fn default_timeout() -> u64 {
    360
}
fn default_surface_y() -> i32 {
    63
}
fn default_one() -> usize {
    1
}
fn default_one_i32() -> i32 {
    1
}
fn default_risk() -> String {
    "high".into()
}
fn default_chest_label() -> String {
    "base".into()
}
fn default_smelt_wait() -> u64 {
    45
}
fn default_attempts() -> usize {
    15
}
fn default_collect_radius() -> i32 {
    10
}

/// Discover the `tasks/` directory (relative to current dir, exe dir, or build-time manifest dir).
pub fn find_tasks_dir() -> PathBuf {
    let candidates = [
        PathBuf::from("tasks"),
        std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.join("tasks")))
            .unwrap_or_default(),
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tasks"),
    ];
    for c in candidates {
        if c.is_dir() {
            return c;
        }
    }
    PathBuf::from("tasks")
}

/// List all `.json` task specs sorted by filename.
pub fn list_json_tasks(dir: &Path) -> Vec<TaskSpec> {
    let Ok(rd) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut paths: Vec<PathBuf> = rd
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("json"))
        .collect();
    paths.sort();
    paths
        .into_iter()
        .filter_map(|p| fs::read_to_string(p).ok())
        .filter_map(|raw| serde_json::from_str::<TaskSpec>(&raw).ok())
        .collect()
}

/// Load a task JSON by exact id, filename, or prefix (e.g. `"00"`, `"00_get_wood"`, `"get_wood"`).
pub fn load_task_spec(dir: &Path, query: &str) -> CtlResult<TaskSpec> {
    let clean = query.trim_end_matches(".json");
    let tasks = list_json_tasks(dir);
    tasks
        .iter()
        .find(|t| t.id == clean)
        .or_else(|| {
            tasks
                .iter()
                .find(|t| t.id.starts_with(clean) || t.id.contains(clean))
        })
        .cloned()
        .ok_or_else(|| {
            CtlError(format!(
                "JSON task '{query}' not found in {}",
                dir.display()
            ))
        })
}

pub struct TaskEngine {
    pub baritone: BaritoneClient,
    pub allow_cheat_locate: bool,
    pub min_hp: f64,
}

impl Default for TaskEngine {
    fn default() -> Self {
        Self {
            baritone: BaritoneClient::default(),
            allow_cheat_locate: true,
            min_hp: 8.0,
        }
    }
}

impl TaskEngine {
    pub fn eval_condition(&self, ctl: &dyn CtlClient, cond: &Condition) -> CtlResult<bool> {
        match cond {
            Condition::CheatLocateEnabled(want) => Ok(self.allow_cheat_locate == *want),
            Condition::IsDaytime => {
                let tod = ctl.state()?.time_of_day;
                Ok(!(12500..=23500).contains(&tod))
            }
            Condition::IsNighttime => {
                let tod = ctl.state()?.time_of_day;
                Ok((12500..=23500).contains(&tod))
            }
            Condition::DimensionIs(dim) => {
                let st = ctl.state()?;
                Ok(st.dimension.contains(dim.as_str()))
            }
            Condition::ItemSumGte { items, count } => {
                let (slots, _, _) = ctl.inventory()?;
                let sum: i32 = slots
                    .iter()
                    .filter(|s| items.iter().any(|it| strip_mc_prefix(it) == s.item))
                    .map(|s| s.count)
                    .sum();
                Ok(sum >= *count)
            }
            Condition::ItemSumLt { items, count } => {
                let (slots, _, _) = ctl.inventory()?;
                let sum: i32 = slots
                    .iter()
                    .filter(|s| items.iter().any(|it| strip_mc_prefix(it) == s.item))
                    .map(|s| s.count)
                    .sum();
                Ok(sum < *count)
            }
            Condition::HasOffhand(item) => {
                let (_, _, offhand) = ctl.inventory()?;
                Ok(offhand.as_deref() == Some(strip_mc_prefix(item)))
            }
            Condition::HasFullArmorTier(tier) => {
                let (_, armor, _) = ctl.inventory()?;
                let tiers: &[&str] = match tier.as_str() {
                    "diamond" => &["diamond", "netherite"],
                    _ => &["iron", "diamond", "netherite"],
                };
                let ok = [500, 501, 502, 503].iter().all(|slot| {
                    armor
                        .iter()
                        .find(|(s, _)| s == slot)
                        .and_then(|(_, it)| it.as_deref())
                        .map(|it| tiers.iter().any(|t| it.contains(t)))
                        .unwrap_or(false)
                });
                Ok(ok)
            }
            Condition::BlockNearby { block, radius } => {
                Ok(!ctl.find_block(block, *radius)?.is_empty())
            }
            Condition::All(list) => {
                for c in list {
                    if !self.eval_condition(ctl, c)? {
                        return Ok(false);
                    }
                }
                Ok(true)
            }
            Condition::Any(list) => {
                for c in list {
                    if self.eval_condition(ctl, c)? {
                        return Ok(true);
                    }
                }
                Ok(false)
            }
            Condition::Not(inner) => Ok(!self.eval_condition(ctl, inner)?),
        }
    }

    pub fn run_step(&self, ctl: &dyn CtlClient, step: &Step) -> CtlResult<()> {
        match step {
            Step::Branch {
                cond,
                then,
                otherwise,
            } => {
                let branch = if self.eval_condition(ctl, cond)? {
                    then
                } else {
                    otherwise
                };
                for s in branch {
                    self.run_step(ctl, s)?;
                }
                Ok(())
            }
            Step::Action(act) => self.run_action(ctl, act),
        }
    }

    fn run_action(&self, ctl: &dyn CtlClient, act: &ActionStep) -> CtlResult<()> {
        match act {
            ActionStep::CloseScreen => {
                let _ = ctl.close_screen();
                Ok(())
            }
            ActionStep::Organize => {
                let moves = organize_inventory(ctl)?;
                println!("[TaskEngine] Organized inventory ({moves} move(s))");
                Ok(())
            }
            ActionStep::ClearDeathWp => {
                self.baritone.clear_death_waypoints(ctl);
                Ok(())
            }
            ActionStep::ConfigureSurvival { legit_mine } => {
                self.baritone.configure_survival(ctl, *legit_mine)
            }
            ActionStep::ConfigureNether => self.baritone.configure_nether(ctl),
            ActionStep::Baritone { cmd } => {
                let sent = self.baritone.exec(ctl, cmd)?;
                println!("[TaskEngine] Baritone: {sent}");
                record_event(ctl, "baritone_cmd", sent);
                Ok(())
            }
            ActionStep::Surface { min_y, timeout_s } => {
                if ctl.state()?.block_pos.y >= *min_y {
                    return Ok(());
                }
                let sent = self.baritone.surface(ctl)?;
                println!("[TaskEngine] Surfacing (y >= {min_y}): {sent}");
                record_event(ctl, "surface_start", format!("min_y={min_y}"));
                self.baritone
                    .wait_while(ctl, *timeout_s, 1000, self.min_hp, |c| {
                        Ok(c.state()?.block_pos.y >= *min_y)
                    })
            }
            ActionStep::Bmine {
                target_count,
                count_items,
                blocks,
                timeout_s,
            } => {
                let soft_only = blocks.iter().all(|blk| {
                    blk.ends_with("_log")
                        || blk.ends_with("_leaves")
                        || matches!(
                            blk.as_str(),
                            "dirt" | "grass_block" | "sand" | "gravel" | "clay"
                        )
                });
                let _ = organize_inventory(ctl);
                // Enforce hardline Minecraft harvest-tier rules from rules/minecraft_26_3.json BEFORE starting Baritone!
                if let Ok(rules) = crate::brain::GameRules::load_default()
                    && let Ok((slots, _, _)) = ctl.inventory()
                {
                    for blk in blocks {
                        if let Err(reason) = rules.check_can_harvest(blk, &slots) {
                            return Err(CtlError(reason));
                        }
                    }
                }
                if soft_only {
                    let _ = self.baritone.exec(ctl, "set allowBreak true");
                    let _ = self.baritone.exec(ctl, "set allowPlace true");
                    std::thread::sleep(Duration::from_millis(200));
                } else {
                    if !crate::baritone::has_any_pickaxe(ctl) {
                        return Err(CtlError(format!(
                            "Refusing to mine {:?} bare-handed! Craft a wooden_pickaxe first.",
                            blocks
                        )));
                    }
                    let _ = self.baritone.exec(ctl, "set allowBreak true");
                    let _ = self.baritone.exec(ctl, "set autoTool true");
                    std::thread::sleep(Duration::from_millis(200));
                }
                let blk_refs: Vec<&str> = blocks.iter().map(String::as_str).collect();
                // For probabilistic drops (e.g., flint from gravel), don't cap Baritone's block count at target+4;
                // let wait_while stop Baritone the instant inventory reaches target_count.
                let probabilistic = count_items.iter().any(|it| it == "flint");
                let baritone_qty = if probabilistic {
                    None
                } else {
                    Some(*target_count + 4)
                };
                let sent = self.baritone.mine(ctl, baritone_qty, &blk_refs)?;
                println!(
                    "[TaskEngine] {sent} (target {:?} >= {target_count})",
                    count_items
                );
                record_event(
                    ctl,
                    "bmine_start",
                    format!("{sent} (target {count_items:?} >= {target_count})"),
                );
                let res = self
                    .baritone
                    .wait_while(ctl, *timeout_s, 1000, self.min_hp, |c| {
                        let (slots, _, _) = c.inventory()?;
                        let sum: i32 = slots
                            .iter()
                            .filter(|s| count_items.iter().any(|it| strip_mc_prefix(it) == s.item))
                            .map(|s| s.count)
                            .sum();
                        Ok(sum >= *target_count)
                    });
                let _ = ctl.collect(8);
                let _ = organize_inventory(ctl);
                res
            }
            ActionStep::Bgoto { x, y, z, timeout_s } => {
                let pos = BlockPos {
                    x: *x,
                    y: *y,
                    z: *z,
                };
                let sent = self.baritone.goto_xyz(ctl, pos)?;
                println!("[TaskEngine] {sent}");
                self.baritone
                    .wait_while(ctl, *timeout_s, 1000, self.min_hp, |c| {
                        Ok(c.state()?.block_pos.manhattan(pos) <= 4)
                    })
            }
            ActionStep::Craft { recipe, repeat } => {
                for _ in 0..(*repeat) {
                    let msg = craft_3x3(ctl, recipe)?;
                    println!("[TaskEngine] {msg}");
                    record_event(ctl, "craft", msg);
                }
                Ok(())
            }
            ActionStep::Smelt { item, wait_s } => {
                let msg = smelt_items(ctl, item, *wait_s)?;
                println!("[TaskEngine] {msg}");
                record_event(ctl, "smelt", msg);
                Ok(())
            }
            ActionStep::HuntUntil {
                mobs,
                count_items,
                target_count,
                max_attempts,
            } => {
                for _ in 0..(*max_attempts) {
                    let (slots, _, _) = ctl.inventory()?;
                    let sum: i32 = slots
                        .iter()
                        .filter(|s| count_items.iter().any(|it| strip_mc_prefix(it) == s.item))
                        .map(|s| s.count)
                        .sum();
                    if sum >= *target_count {
                        println!("[TaskEngine] Hunt target met: {:?} = {sum}", count_items);
                        return Ok(());
                    }
                    if let Some(weapon) = crate::combat::best_hotbar_weapon(&slots) {
                        let _ = ctl.select(&weapon);
                    }
                    let mut hunted = false;
                    for m in mobs {
                        if ctl.hunt(m, 25).is_ok() {
                            hunted = true;
                            let _ = ctl.collect(10);
                            break;
                        }
                    }
                    if !hunted {
                        std::thread::sleep(Duration::from_secs(2));
                    }
                }
                Ok(())
            }
            ActionStep::LocateAndGoto {
                kind,
                target,
                timeout_s,
            } => {
                let coords = if kind == "biome" {
                    let reply = ctl.command(&format!("locate biome {target}"))?;
                    crate::baritone::parse_locate_coords(&reply.to_string())
                } else {
                    locate_structure(ctl, target)?
                };
                if let Some((x, _, z)) = coords {
                    println!(
                        "[TaskEngine] Located {target} at ({x}, {z}); routing via Baritone..."
                    );
                    record_event(ctl, "locate_hit", format!("{target} -> ({x}, {z})"));
                    self.baritone.goto_xz(ctl, x, z)?;
                    self.baritone
                        .wait_while(ctl, *timeout_s, 1500, self.min_hp, |c| {
                            let s = c.state()?;
                            Ok((s.block_pos.x - x).abs() <= 24 && (s.block_pos.z - z).abs() <= 24)
                        })?;
                }
                Ok(())
            }
            ActionStep::Collect { radius } => {
                let _ = ctl.collect(*radius);
                let _ = organize_inventory(ctl);
                Ok(())
            }
            ActionStep::UseItem { item } => {
                let _ = ctl.select(item);
                ctl.use_item()
            }
            ActionStep::StashValuables { risk, label } => {
                let r = crate::storage::RiskLevel::parse(risk);
                let msg = crate::storage::stash_valuables_for_risk(ctl, "DragonRun", r, label)?;
                println!("[TaskEngine] {msg}");
                Ok(())
            }
            ActionStep::WithdrawItem { item, count } => {
                let got =
                    crate::storage::withdraw_item_from_chests(ctl, "DragonRun", item, *count)?;
                println!("[TaskEngine] Withdrew {got}x {item} from tracked chest");
                Ok(())
            }
            ActionStep::LogNote { message } => {
                println!("[TaskEngine] {message}");
                record_event(ctl, "note", message.clone());
                Ok(())
            }
        }
    }

    /// Execute a single `TaskSpec` (skipping automatically if `skip_if` is already satisfied).
    pub fn run_task(&self, ctl: &dyn CtlClient, spec: &TaskSpec) -> CtlResult<bool> {
        if let Some(skip) = &spec.skip_if
            && self.eval_condition(ctl, skip)?
        {
            println!(
                "[TaskEngine] Skipping {} ({}) — already satisfied.",
                spec.id, spec.name
            );
            record_event(ctl, "task_skip", format!("{} ({})", spec.id, spec.name));
            return Ok(false);
        }
        println!("[TaskEngine] Running {} — {}", spec.id, spec.name);
        record_event(ctl, "task_start", format!("{} — {}", spec.id, spec.name));
        for step in &spec.steps {
            self.run_step(ctl, step)?;
        }
        let _ = organize_inventory(ctl);
        println!("[TaskEngine] Completed {} — {}", spec.id, spec.name);
        record_event(ctl, "task_done", format!("{} — {}", spec.id, spec.name));
        Ok(true)
    }

    /// Run a chain of JSON tasks starting at `start_id`, following each task's `next` link.
    pub fn run_chain(
        &self,
        ctl: &dyn CtlClient,
        dir: &Path,
        start_id: &str,
    ) -> CtlResult<Vec<String>> {
        let mut completed = Vec::new();
        let mut cur = Some(start_id.to_string());
        let mut guard = 0;
        while let Some(id) = cur {
            guard += 1;
            if guard > 32 {
                return Err(CtlError("Cycle detected in JSON task chain".into()));
            }
            let spec = load_task_spec(dir, &id)?;
            self.run_task(ctl, &spec)?;
            completed.push(spec.id.clone());
            cur = spec.next;
        }
        Ok(completed)
    }
}
