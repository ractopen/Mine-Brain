//! Inventory counts, equipment, food/weapon selectors, telemetry, and risk checkpoints on `Blackboard`.

use crate::blackboard::{Blackboard, Stage};
use crate::trace;
use mb_protocol::checkpoint::{ckpt_dir, saves_dir};
use mb_protocol::client::HorizonClient;
use mb_protocol::types::{BlockPos, EntityInfo, strip_mc_prefix};
use mb_world::rules::{ALL_LOGS, ALL_PLANKS, COOKED_FOODS, RAW_MEATS, THROWAWAY_BLOCKS};
use serde_json::json;
use std::collections::HashSet;
use std::fs::OpenOptions;
use std::io::Write;
use std::process::Command;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

impl Blackboard {
    pub fn count(&self, item: &str) -> i32 {
        let clean = strip_mc_prefix(item);
        self.snap
            .slots
            .iter()
            .filter(|s| s.item == clean)
            .map(|s| s.count)
            .sum()
    }

    pub fn count_any(&self, items: &[&str]) -> i32 {
        self.snap
            .slots
            .iter()
            .filter(|s| items.contains(&s.item.as_str()))
            .map(|s| s.count)
            .sum()
    }

    pub fn wood_plank_equivalents(&self) -> i32 {
        self.count_any(ALL_LOGS) * 4 + self.count_any(ALL_PLANKS)
    }

    pub fn has_shield_equipped(&self) -> bool {
        self.snap.offhand.as_deref() == Some("shield")
    }

    /// True if `item` is currently worn in any armor slot (`560..=563`) or offhand (`564`).
    pub fn has_equipped(&self, item: &str) -> bool {
        let clean = strip_mc_prefix(item);
        self.snap.offhand.as_deref() == Some(clean)
            || self
                .snap
                .armor
                .iter()
                .any(|(_, it)| it.as_deref() == Some(clean))
    }

    pub fn has_item_or_equipped(&self, item: &str) -> bool {
        self.count(item) > 0 || self.has_equipped(item)
    }

    pub fn has_any_bed(&self) -> bool {
        self.snap
            .slots
            .iter()
            .any(|s| s.count > 0 && s.item.ends_with("_bed"))
    }

    pub fn free_slots(&self) -> usize {
        let used = self
            .snap
            .slots
            .iter()
            .filter(|s| (0..=35).contains(&s.slot) && s.count > 0)
            .count();
        36usize.saturating_sub(used)
    }

    pub fn best_weapon(&self) -> Option<String> {
        for w in [
            "netherite_sword",
            "diamond_sword",
            "iron_sword",
            "stone_sword",
            "diamond_axe",
            "iron_axe",
            "stone_axe",
            "wooden_sword",
        ] {
            if self.count(w) > 0 {
                return Some(w.to_string());
            }
        }
        None
    }

    pub fn best_cooked_food(&self) -> Option<String> {
        for &f in COOKED_FOODS {
            if self.count(f) > 0 {
                return Some(f.to_string());
            }
        }
        None
    }

    pub fn best_food(&self) -> Option<String> {
        if let Some(c) = self.best_cooked_food() {
            return Some(c);
        }
        for &f in RAW_MEATS {
            if self.count(f) > 0 {
                return Some(f.to_string());
            }
        }
        None
    }

    pub fn cooked_food_count(&self) -> i32 {
        self.count_any(COOKED_FOODS)
    }

    pub fn any_food_count(&self) -> i32 {
        self.cooked_food_count() + self.count_any(RAW_MEATS)
    }

    pub fn throwaway_block(&self) -> Option<String> {
        for &b in THROWAWAY_BLOCKS {
            if self.count(b) > 0 {
                return Some(b.to_string());
            }
        }
        None
    }

    pub fn nearest_entity<'a>(&'a self, types: &[&str], max_dist: f64) -> Option<&'a EntityInfo> {
        self.snap
            .entities
            .iter()
            .filter(|e| types.contains(&e.mob_type.as_str()) && e.distance <= max_dist)
            .min_by(|a, b| a.distance.total_cmp(&b.distance))
    }

    pub fn record_trash_drop(&mut self, pos: BlockPos) {
        let now = Instant::now();
        self.trash_zones
            .retain(|(_, t)| now.duration_since(*t).as_secs() < 90);
        self.trash_zones.push((pos, now));
    }

    pub fn near_recent_trash(&self, pos: BlockPos, radius: f64) -> bool {
        let r2 = radius * radius;
        let now = Instant::now();
        self.trash_zones
            .iter()
            .any(|(tp, t)| now.duration_since(*t).as_secs() < 90 && tp.dist2(pos) <= r2)
    }

    pub(crate) fn emit_telemetry(&self, event: &str, detail: &str) {
        let Ok(path) = std::env::var("MINEBRAIN_LOG_PATH") else {
            return;
        };
        if path.trim().is_empty() {
            return;
        }
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let st = &self.snap.state;
        let line = json!({
            "ts_unix": ts,
            "event": event,
            "detail": detail,
            "dim": st.dimension,
            "pos": st.block_pos.as_array(),
            "hp": st.health,
            "food": st.food,
            "held": st.held,
            "screen": st.screen,
        })
        .to_string();
        if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(path) {
            let _ = writeln!(f, "{line}");
        }
    }

    pub(crate) fn maybe_save_risk_checkpoint(
        &self,
        ctl: &dyn HorizonClient,
        stage: Stage,
        saved: &mut HashSet<&'static str>,
    ) {
        if !self.params.auto_checkpoint || self.params.checkpoint_world.trim().is_empty() {
            return;
        }
        let st = &self.snap.state;
        if st.health < 15.0
            || self
                .nearest_entity(
                    &[
                        "zombie",
                        "skeleton",
                        "creeper",
                        "spider",
                        "blaze",
                        "wither_skeleton",
                        "ghast",
                        "enderman",
                    ],
                    6.0,
                )
                .is_some()
        {
            return;
        }
        let tag = match stage {
            Stage::DiamondsAndObsidian if self.count("diamond_pickaxe") >= 1 => {
                Some("auto_04_obsidian_lava")
            }
            Stage::NetherPortal if self.count("obsidian") >= 10 => Some("auto_05_nether_portal"),
            Stage::NetherFortress if st.is_nether() && self.count("blaze_rod") >= 3 => {
                Some("auto_06_blazes_3")
            }
            Stage::NetherFortress if st.is_nether() && st.block_pos.y <= 86 => {
                Some("auto_06_fortress_bridge")
            }
            Stage::NetherFortress if st.is_nether() => Some("auto_06_nether_entered"),
            Stage::PearlsAndEyes if self.count("blaze_rod") >= 7 => Some("auto_07_blazes_done"),
            Stage::Stronghold if st.is_overworld() && self.count("ender_eye") >= 12 => {
                Some("auto_08_stronghold_ready")
            }
            Stage::EnderDragon if st.is_end() => Some("auto_09_end_entered"),
            _ => None,
        };
        let Some(tag) = tag else { return };
        if saved.contains(tag) {
            return;
        }
        let src = saves_dir().join(self.params.checkpoint_world.trim());
        if !src.is_dir() {
            return;
        }
        let ckpts = ckpt_dir();
        let _ = std::fs::create_dir_all(&ckpts);
        let dst = ckpts.join(tag);
        if dst.is_dir() {
            saved.insert(tag);
            return;
        }
        let tmp = ckpts.join(format!(".tmp_{tag}"));
        let _ = ctl.run_raw(&["save-all"]);
        let _ = std::fs::remove_dir_all(&tmp);
        let ok = Command::new("cp")
            .arg("-a")
            .arg(&src)
            .arg(&tmp)
            .status()
            .is_ok_and(|s| s.success());
        if ok {
            let hist = ckpts.join("history");
            let _ = std::fs::create_dir_all(&hist);
            let ts = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            let _ = Command::new("cp")
                .arg("-a")
                .arg(&tmp)
                .arg(hist.join(format!("{tag}_{ts}")))
                .status();
            let _ = std::fs::remove_dir_all(&dst);
            if std::fs::rename(&tmp, &dst).is_ok() {
                let _ = std::fs::write(ckpts.join(".latest_auto"), format!("{tag}\n"));
                saved.insert(tag);
                println!("[Checkpoint] Auto-saved pre-risk checkpoint: {tag}");
                trace::action(self, "checkpoint_save", tag);
            }
        }
    }
}
