//! Horizon control-socket client trait and CLI implementation (`horizon-ctl`).

use crate::types::{BlockPos, InventorySlot, PlayerState, remaining_durability, strip_mc_prefix};
use serde_json::Value;
use std::path::PathBuf;
use std::process::Command;

/// Structured error returned by `horizon-ctl` or process invocation.
#[derive(Debug, Clone)]
pub struct CtlError(pub String);

impl std::fmt::Display for CtlError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl std::error::Error for CtlError {}

pub type CtlResult<T> = Result<T, CtlError>;

/// Trait abstracting Horizon control commands so tasks are modular and unit-testable.
pub trait CtlClient {
    fn run_raw(&self, args: &[&str]) -> CtlResult<Value>;
    fn state(&self) -> CtlResult<PlayerState>;
    #[allow(clippy::type_complexity)]
    fn inventory(
        &self,
    ) -> CtlResult<(
        Vec<InventorySlot>,
        Vec<(i32, Option<String>)>,
        Option<String>,
    )>;
    fn block(&self, pos: BlockPos) -> CtlResult<String>;
    fn find_block(&self, name: &str, radius: i32) -> CtlResult<Vec<BlockPos>>;
    fn goto(&self, pos: BlockPos, near: f64, sprint: bool, timeout_s: u32) -> CtlResult<()>;
    fn break_block(&self, pos: BlockPos) -> CtlResult<Value>;
    fn place(&self, pos: BlockPos, item: Option<&str>, sneak: bool) -> CtlResult<()>;
    fn select(&self, item_or_slot: &str) -> CtlResult<()>;
    fn collect(&self, radius: i32) -> CtlResult<Value>;
    fn open_inventory(&self) -> CtlResult<()>;
    fn click_slot(&self, slot: i32, right: bool, shift: bool) -> CtlResult<()>;
    fn close_screen(&self) -> CtlResult<()>;
    fn look_at(&self, x: f64, y: f64, z: f64) -> CtlResult<()>;
    fn looking_at(&self) -> CtlResult<Option<(BlockPos, String)>>;
    fn stop(&self) -> CtlResult<()>;
    fn chat(&self, message: &str) -> CtlResult<()>;
    fn command(&self, cmd: &str) -> CtlResult<Value>;
    fn messages(&self) -> CtlResult<Vec<String>>;
    fn entities(&self, radius: i32) -> CtlResult<Value>;
    fn hunt(&self, mob: &str, timeout_s: u32) -> CtlResult<Value>;
    fn use_item(&self) -> CtlResult<()>;
    fn interact(&self, pos: BlockPos) -> CtlResult<()>;
    fn screen(&self) -> CtlResult<String>;
    fn attack(&self, entity_id: Option<&str>) -> CtlResult<()>;
    fn respawn(&self) -> CtlResult<()>;
}

/// Discover `horizon-ctl` / `horizon-ctl.exe` on Linux, macOS, and Windows.
/// Prefers `native-*` (Baritone/Mors) builds when installed, otherwise falls back to the newest version or `PATH`.
pub fn find_horizon_ctl() -> CtlResult<PathBuf> {
    if let Ok(path) = std::env::var("HORIZON_CTL") {
        let p = PathBuf::from(path);
        if p.is_file() {
            return Ok(p);
        }
    }
    let exe_name = if cfg!(windows) {
        "horizon-ctl.exe"
    } else {
        "horizon-ctl"
    };
    let mut version_roots: Vec<PathBuf> = Vec::new();
    if let Ok(local_app) = std::env::var("LOCALAPPDATA") {
        version_roots.push(
            PathBuf::from(local_app)
                .join("horizon-launcher")
                .join("versions"),
        );
    }
    if let Ok(app_data) = std::env::var("APPDATA") {
        version_roots.push(
            PathBuf::from(app_data)
                .join("horizon-launcher")
                .join("versions"),
        );
    }
    if let Ok(home) = std::env::var("HOME").or_else(|_| std::env::var("USERPROFILE")) {
        version_roots.push(PathBuf::from(&home).join(".local/share/horizon-launcher/versions"));
        version_roots.push(
            PathBuf::from(&home).join("Library/Application Support/horizon-launcher/versions"),
        );
    }

    let mut candidates: Vec<(bool, String, PathBuf)> = Vec::new();
    for versions in version_roots {
        if let Ok(entries) = std::fs::read_dir(versions) {
            for e in entries.filter_map(|e| e.ok()) {
                let name = e.file_name().to_string_lossy().to_string();
                let p = e.path().join(exe_name);
                if p.is_file() {
                    candidates.push((name.starts_with("native-"), name, p));
                }
            }
        }
    }
    candidates.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    if let Some((_, _, best)) = candidates.pop() {
        return Ok(best);
    }
    Ok(PathBuf::from(exe_name))
}

/// Real CLI client wrapping `horizon-ctl`.
#[derive(Debug, Clone)]
pub struct HorizonCtlCli {
    pub ctl_bin: PathBuf,
}

impl HorizonCtlCli {
    pub fn new() -> CtlResult<Self> {
        Ok(Self {
            ctl_bin: find_horizon_ctl()?,
        })
    }
}

impl CtlClient for HorizonCtlCli {
    fn run_raw(&self, args: &[&str]) -> CtlResult<Value> {
        let output = Command::new(&self.ctl_bin)
            .args(args)
            .output()
            .map_err(|e| CtlError(format!("failed to spawn horizon-ctl: {e}")))?;

        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        let payload: Value = stdout
            .lines()
            .last()
            .and_then(|line| serde_json::from_str(line).ok())
            .unwrap_or(Value::Null);

        if !output.status.success() || payload.get("error").is_some() {
            let msg = payload
                .get("error")
                .and_then(|v| v.as_str())
                .map(str::to_string)
                .or({
                    if !stderr.is_empty() {
                        Some(stderr)
                    } else {
                        None
                    }
                })
                .or({
                    if !stdout.is_empty() {
                        Some(stdout)
                    } else {
                        None
                    }
                })
                .unwrap_or_else(|| format!("exit {:?}", output.status.code()));
            return Err(CtlError(msg));
        }
        Ok(payload)
    }

    fn state(&self) -> CtlResult<PlayerState> {
        let v = self.run_raw(&["state"])?;
        let p = v.get("player").unwrap_or(&v);
        let pos_arr = p.get("position").and_then(|x| x.as_array());
        let (px, py, pz) = match pos_arr {
            Some(a) if a.len() >= 3 => (
                a[0].as_f64().unwrap_or(0.0),
                a[1].as_f64().unwrap_or(64.0),
                a[2].as_f64().unwrap_or(0.0),
            ),
            _ => (0.0, 64.0, 0.0),
        };
        Ok(PlayerState {
            health: p.get("health").and_then(|x| x.as_f64()).unwrap_or(20.0),
            food: p.get("food").and_then(|x| x.as_i64()).unwrap_or(20) as i32,
            pos: (px, py, pz),
            block_pos: BlockPos::from_f64(px, py, pz),
            yaw: p.get("yaw").and_then(|x| x.as_f64()).unwrap_or(0.0),
            pitch: p.get("pitch").and_then(|x| x.as_f64()).unwrap_or(0.0),
            dimension: v
                .get("dimension")
                .and_then(|x| x.as_str())
                .unwrap_or("overworld")
                .to_string(),
            screen: v
                .get("screen")
                .and_then(|x| x.as_str())
                .unwrap_or("playing")
                .to_string(),
            held: v
                .get("held")
                .and_then(|h| h.get("item"))
                .and_then(|x| x.as_str())
                .map(|s| strip_mc_prefix(s).to_string()),
            busy: v.get("busy").and_then(|x| x.as_str()).map(str::to_string),
            time_of_day: v
                .get("time")
                .and_then(|t| t.get("time_of_day"))
                .and_then(|x| x.as_i64())
                .unwrap_or(6000),
        })
    }

    fn inventory(
        &self,
    ) -> CtlResult<(
        Vec<InventorySlot>,
        Vec<(i32, Option<String>)>,
        Option<String>,
    )> {
        let v = self.run_raw(&["inventory"])?;
        let mut slots = Vec::new();
        for key in ["hotbar", "main"] {
            if let Some(arr) = v.get(key).and_then(|x| x.as_array()) {
                for entry in arr {
                    let Some(item_raw) = entry.get("item").and_then(|x| x.as_str()) else {
                        continue;
                    };
                    let count = entry.get("count").and_then(|x| x.as_i64()).unwrap_or(1) as i32;
                    let slot = entry.get("slot").and_then(|x| x.as_i64()).unwrap_or(0) as i32;
                    let dmg = entry
                        .get("damage")
                        .and_then(|x| x.as_i64())
                        .map(|d| d as i32);
                    let clean = strip_mc_prefix(item_raw).to_string();
                    let mut enchants = Vec::new();
                    if let Some(earr) = entry.get("enchantments").and_then(|x| x.as_array()) {
                        for e in earr {
                            if let Some(id) = e
                                .get("id")
                                .or_else(|| e.get("name"))
                                .and_then(|x| x.as_str())
                            {
                                let lvl = e
                                    .get("level")
                                    .or_else(|| e.get("lvl"))
                                    .and_then(|x| x.as_i64())
                                    .unwrap_or(1) as i32;
                                enchants.push((strip_mc_prefix(id).to_string(), lvl));
                            }
                        }
                    }
                    slots.push(InventorySlot {
                        slot,
                        remaining_durability: remaining_durability(&clean, dmg),
                        item: clean,
                        count,
                        damage: dmg.unwrap_or(0),
                        enchantments: enchants,
                    });
                }
            }
        }
        let mut armor = Vec::new();
        if let Some(arr) = v.get("armor").and_then(|x| x.as_array()) {
            for entry in arr {
                let slot = entry.get("slot").and_then(|x| x.as_i64()).unwrap_or(500) as i32;
                let item = entry
                    .get("item")
                    .and_then(|x| x.as_str())
                    .map(|s| strip_mc_prefix(s).to_string());
                armor.push((slot, item));
            }
        }
        let offhand = v
            .get("offhand")
            .and_then(|o| o.get("item"))
            .and_then(|x| x.as_str())
            .map(|s| strip_mc_prefix(s).to_string());
        Ok((slots, armor, offhand))
    }

    fn block(&self, pos: BlockPos) -> CtlResult<String> {
        let xs = pos.x.to_string();
        let ys = pos.y.to_string();
        let zs = pos.z.to_string();
        let v = self.run_raw(&["block", &xs, &ys, &zs])?;
        let raw = v.get("block").and_then(|x| x.as_str()).unwrap_or("air");
        Ok(strip_mc_prefix(raw).to_string())
    }

    fn find_block(&self, name: &str, radius: i32) -> CtlResult<Vec<BlockPos>> {
        let r = radius.clamp(1, 64).to_string();
        let v = self.run_raw(&["find-block", strip_mc_prefix(name), &r])?;
        let mut out = Vec::new();
        if let Some(arr) = v.get("nearest").and_then(|x| x.as_array()) {
            for item in arr {
                if let Some(p) = item.get("pos").and_then(|x| x.as_array())
                    && p.len() >= 3
                {
                    out.push(BlockPos {
                        x: p[0].as_i64().unwrap_or(0) as i32,
                        y: p[1].as_i64().unwrap_or(0) as i32,
                        z: p[2].as_i64().unwrap_or(0) as i32,
                    });
                }
            }
        }
        Ok(out)
    }

    fn goto(&self, pos: BlockPos, near: f64, sprint: bool, timeout_s: u32) -> CtlResult<()> {
        let xs = pos.x.to_string();
        let ys = pos.y.to_string();
        let zs = pos.z.to_string();
        let ns = format!("{near:.2}");
        let ts = timeout_s.to_string();
        let mut args = vec!["goto", &xs, &ys, &zs, "--near", &ns, "--timeout", &ts];
        if sprint {
            args.push("--sprint");
        }
        self.run_raw(&args).map(|_| ())
    }

    fn break_block(&self, pos: BlockPos) -> CtlResult<Value> {
        let xs = pos.x.to_string();
        let ys = pos.y.to_string();
        let zs = pos.z.to_string();
        self.run_raw(&["break", &xs, &ys, &zs])
    }

    fn place(&self, pos: BlockPos, item: Option<&str>, sneak: bool) -> CtlResult<()> {
        let xs = pos.x.to_string();
        let ys = pos.y.to_string();
        let zs = pos.z.to_string();
        let mut args = vec!["place", &xs, &ys, &zs];
        if let Some(it) = item {
            args.extend(["--item", strip_mc_prefix(it)]);
        }
        if sneak {
            args.push("--sneak");
        }
        self.run_raw(&args).map(|_| ())
    }

    fn select(&self, item_or_slot: &str) -> CtlResult<()> {
        self.run_raw(&["select", strip_mc_prefix(item_or_slot)])
            .map(|_| ())
    }

    fn collect(&self, radius: i32) -> CtlResult<Value> {
        let rs = radius.to_string();
        self.run_raw(&["collect", &rs])
    }

    fn open_inventory(&self) -> CtlResult<()> {
        self.run_raw(&["open-inventory"]).map(|_| ())
    }

    fn click_slot(&self, slot: i32, right: bool, shift: bool) -> CtlResult<()> {
        let ss = slot.to_string();
        let mut args = vec!["click-slot", &ss];
        if right {
            args.push("right");
        }
        if shift {
            args.push("shift");
        }
        self.run_raw(&args).map(|_| ())
    }

    fn close_screen(&self) -> CtlResult<()> {
        self.run_raw(&["close"]).map(|_| ())
    }

    fn look_at(&self, x: f64, y: f64, z: f64) -> CtlResult<()> {
        let xs = format!("{x:.3}");
        let ys = format!("{y:.3}");
        let zs = format!("{z:.3}");
        self.run_raw(&["look-at", &xs, &ys, &zs]).map(|_| ())
    }

    fn looking_at(&self) -> CtlResult<Option<(BlockPos, String)>> {
        let v = self.run_raw(&["looking-at"])?;
        if v.get("kind").and_then(|x| x.as_str()) != Some("block") {
            return Ok(None);
        }
        let b = v.get("block").unwrap_or(&v);
        let pos = b.get("pos").and_then(|x| x.as_array());
        let name = b
            .get("block")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .split('[')
            .next()
            .unwrap_or("");
        if let Some(p) = pos
            && p.len() >= 3
        {
            return Ok(Some((
                BlockPos {
                    x: p[0].as_i64().unwrap_or(0) as i32,
                    y: p[1].as_i64().unwrap_or(0) as i32,
                    z: p[2].as_i64().unwrap_or(0) as i32,
                },
                strip_mc_prefix(name).to_string(),
            )));
        }
        Ok(None)
    }

    fn stop(&self) -> CtlResult<()> {
        self.run_raw(&["stop"]).map(|_| ())
    }

    fn chat(&self, message: &str) -> CtlResult<()> {
        self.run_raw(&["chat", message]).map(|_| ())
    }

    fn command(&self, cmd: &str) -> CtlResult<Value> {
        let clean = cmd.strip_prefix('/').unwrap_or(cmd);
        self.run_raw(&["command", clean])
    }

    fn messages(&self) -> CtlResult<Vec<String>> {
        let v = self.run_raw(&["messages"])?;
        let mut out = Vec::new();
        for key in ["messages", "chat", "system", "styled"] {
            if let Some(arr) = v.get(key).and_then(|x| x.as_array()) {
                for item in arr {
                    if let Some(s) = item.as_str() {
                        out.push(s.to_string());
                    } else if let Some(s) = item
                        .get("text")
                        .or_else(|| item.get("message"))
                        .and_then(|x| x.as_str())
                    {
                        out.push(s.to_string());
                    }
                }
            }
        }
        Ok(out)
    }

    fn entities(&self, radius: i32) -> CtlResult<Value> {
        let rs = radius.clamp(1, 128).to_string();
        self.run_raw(&["entities", "--radius", &rs])
            .or_else(|_| self.run_raw(&["entities"]))
    }

    fn hunt(&self, id_or_mob: &str, timeout_s: u32) -> CtlResult<Value> {
        let target_id = if id_or_mob.chars().all(|c| c.is_ascii_digit()) && !id_or_mob.is_empty() {
            id_or_mob.to_string()
        } else {
            let want = strip_mc_prefix(id_or_mob);
            let ents = self.entities(48)?;
            let found = ents
                .get("entities")
                .and_then(|x| x.as_array())
                .and_then(|arr| {
                    arr.iter().find(|e| {
                        let t = e.get("type").and_then(|x| x.as_str()).unwrap_or("");
                        strip_mc_prefix(t) == want
                    })
                })
                .and_then(|e| {
                    e.get("id").and_then(|x| {
                        x.as_i64()
                            .map(|n| n.to_string())
                            .or_else(|| x.as_str().map(str::to_string))
                    })
                });
            let Some(id) = found else {
                return Err(CtlError(format!("No nearby '{want}' entity found to hunt")));
            };
            id
        };
        let ts = timeout_s.to_string();
        self.run_raw(&["hunt", &target_id, "--timeout", &ts])
    }

    fn use_item(&self) -> CtlResult<()> {
        self.run_raw(&["use-item"]).map(|_| ())
    }

    fn interact(&self, pos: BlockPos) -> CtlResult<()> {
        let xs = pos.x.to_string();
        let ys = pos.y.to_string();
        let zs = pos.z.to_string();
        self.run_raw(&["interact", &xs, &ys, &zs]).map(|_| ())
    }

    fn screen(&self) -> CtlResult<String> {
        let v = self.run_raw(&["screen"])?;
        Ok(v.get("screen")
            .or_else(|| v.get("kind"))
            .and_then(|x| x.as_str())
            .unwrap_or("playing")
            .to_string())
    }

    fn attack(&self, entity_id: Option<&str>) -> CtlResult<()> {
        match entity_id {
            Some(id) => self.run_raw(&["attack", id]).map(|_| ()),
            None => self.run_raw(&["attack"]).map(|_| ()),
        }
    }

    fn respawn(&self) -> CtlResult<()> {
        self.run_raw(&["respawn"]).map(|_| ())
    }
}
