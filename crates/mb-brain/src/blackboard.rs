//! Unified `Blackboard` struct + pre-cached TSP `TargetQueue` + fixed hotbar pins.

use crate::params::Params;
use mb_protocol::client::HorizonClient;
use mb_protocol::run_state::RunState;
use mb_protocol::types::{BlockPos, CtlResult, EntityInfo, TickSnapshot, strip_mc_prefix};
use mb_world::cache::WorldCache;
use mb_world::rules::{ALL_LOGS, ALL_PLANKS, COOKED_FOODS, RAW_MEATS, THROWAWAY_BLOCKS};
use std::collections::{HashSet, VecDeque};
use std::path::PathBuf;
use std::time::{Duration, Instant};

pub const PIN_WEAPON: i32 = 0;
pub const PIN_PICKAXE: i32 = 1;
pub const PIN_AXE: i32 = 2;
pub const PIN_SHOVEL: i32 = 3;
pub const PIN_UTILITY: i32 = 4;
pub const PIN_BLOCKS: i32 = 5;
pub const PIN_TORCH: i32 = 6;
pub const PIN_WATER: i32 = 7;
pub const PIN_FOOD: i32 = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    RecoverLoot,
    WoodBootstrap,
    StoneAndLoot,
    FoodAndCoal,
    FastIronKit,
    DiamondsAndObsidian,
    NetherPortal,
    NetherFortress,
    PearlsAndEyes,
    Stronghold,
    EnderDragon,
    Victory,
}

impl Stage {
    pub fn label(self) -> &'static str {
        match self {
            Self::RecoverLoot => "recover_loot",
            Self::WoodBootstrap => "00_get_wood",
            Self::StoneAndLoot => "01_stone_bootstrap",
            Self::FoodAndCoal => "02_food_coal_bed",
            Self::FastIronKit => "03_iron_age",
            Self::DiamondsAndObsidian => "04_diamonds_and_obsidian",
            Self::NetherPortal => "05_nether_portal",
            Self::NetherFortress => "06_nether_fortress_and_blazes",
            Self::PearlsAndEyes => "07_ender_pearls_and_eyes",
            Self::Stronghold => "08_stronghold_and_end_portal",
            Self::EnderDragon => "09_end_crystals_and_dragon",
            Self::Victory => "victory",
        }
    }
}

/// Pre-cached nearest-neighbor TSP route queue so consecutive targets execute with zero re-scan pause.
pub struct TargetQueue {
    queue: VecDeque<BlockPos>,
    cached_at: Instant,
    ttl: Duration,
}

impl TargetQueue {
    pub fn new(ttl_secs: u64) -> Self {
        Self {
            queue: VecDeque::new(),
            cached_at: Instant::now() - Duration::from_secs(ttl_secs + 1),
            ttl: Duration::from_secs(ttl_secs),
        }
    }

    pub fn is_stale(&self) -> bool {
        self.queue.is_empty() || self.cached_at.elapsed() >= self.ttl
    }

    pub fn clear(&mut self) {
        self.queue.clear();
    }

    pub fn refill(&mut self, origin: BlockPos, mut cands: Vec<BlockPos>, max_len: usize) {
        self.queue.clear();
        self.cached_at = Instant::now();
        let mut cursor = origin;
        while !cands.is_empty() && self.queue.len() < max_len {
            let best_i = cands
                .iter()
                .enumerate()
                .min_by(|(_, a), (_, b)| {
                    travel_secs(cursor, **a).total_cmp(&travel_secs(cursor, **b))
                })
                .map(|(i, _)| i)
                .unwrap_or(0);
            let next = cands.swap_remove(best_i);
            cursor = next;
            self.queue.push_back(next);
        }
    }

    pub fn pop_valid(&mut self, bad: &HashSet<BlockPos>) -> Option<BlockPos> {
        while let Some(p) = self.queue.pop_front() {
            if !bad.contains(&p) {
                return Some(p);
            }
        }
        None
    }
}

pub fn travel_secs(from: BlockPos, to: BlockPos) -> f64 {
    from.hdist(to) / 4.3 + ((to.y - from.y).abs() as f64) * 0.55
}

/// Central shared world + perception + run-state blackboard updated once per tick.
pub struct Blackboard {
    pub snap: TickSnapshot,
    pub world: WorldCache,
    pub run_state: RunState,
    pub run_state_path: PathBuf,
    pub trash_zones: Vec<(BlockPos, Instant)>,
    pub visited_cells: HashSet<(i32, i32)>,
    pub bad_targets: HashSet<BlockPos>,
    pub target_queue: TargetQueue,
    pub cheat_locate: bool,
    pub min_hp: f64,
    pub params: Params,
    pub tick: u64,
    pub last_hp: f64,
    pub damage_taken: Option<(f64, f64)>,
    pub last_dim: String,
    pub drowning_swimming: bool,
    pub shield_held: bool,
    pub had_gear: bool,
    pub recover_attempts: u8,
    pub furnace_active_at: Option<(Vec<BlockPos>, Instant)>,
    pub current_stage: &'static str,
    pub last_decision: String,
    pub fortress_patrol_idx: usize,
}

impl Blackboard {
    pub fn new(cheat_locate: bool, min_hp: f64) -> Self {
        let run_state_path = RunState::default_path();
        let run_state = RunState::load(&run_state_path);
        Self {
            snap: TickSnapshot::default(),
            world: WorldCache::new(),
            run_state,
            run_state_path,
            trash_zones: Vec::new(),
            visited_cells: HashSet::new(),
            bad_targets: HashSet::new(),
            target_queue: TargetQueue::new(25),
            cheat_locate,
            min_hp,
            params: Params {
                cheat_locate,
                min_hp,
                ..Params::default()
            },
            tick: 0,
            last_hp: 20.0,
            damage_taken: None,
            last_dim: String::new(),
            drowning_swimming: false,
            shield_held: false,
            had_gear: false,
            recover_attempts: 0,
            furnace_active_at: None,
            current_stage: "init",
            last_decision: String::new(),
            fortress_patrol_idx: 0,
        }
    }

    pub fn world_id(&self) -> &str {
        if self.snap.state.world_name.is_empty() {
            "default"
        } else {
            &self.snap.state.world_name
        }
    }

    pub fn save_run_state(&self) {
        self.run_state.save(&self.run_state_path);
    }

    /// Refresh snapshot + incrementally sync `WorldCache` (only when moved >= 6m or > 6s old).
    pub fn refresh(&mut self, ctl: &dyn HorizonClient) -> CtlResult<()> {
        let prev_hp = self.snap.state.health;
        self.snap = ctl.snapshot(22)?;
        self.tick += 1;
        if !self.snap.state.is_dead() {
            self.had_gear = self.snap.armor.iter().any(|(_, a)| a.is_some())
                || self.snap.slots.iter().any(|s| {
                    s.item.contains("diamond")
                        || s.item.contains("iron")
                        || matches!(
                            s.item.as_str(),
                            "obsidian"
                                | "blaze_rod"
                                | "ender_pearl"
                                | "ender_eye"
                                | "shield"
                                | "water_bucket"
                        )
                });
        }
        if self.tick > 1 {
            self.last_hp = prev_hp;
            if self.snap.state.health + 0.25 < prev_hp {
                let from = self.damage_taken.map_or(prev_hp, |(f, _)| f);
                self.damage_taken = Some((from, self.snap.state.health));
            }
        } else {
            self.last_hp = self.snap.state.health;
        }
        if self.last_dim != self.snap.state.dimension {
            // Dimension changed: flush voxel cache and record portal arrival coordinates!
            let was_overworld = self.last_dim.contains("overworld");
            self.last_dim = self.snap.state.dimension.clone();
            self.world.clear();
            self.visited_cells.clear();
            self.bad_targets.clear();
            self.target_queue.clear();
            if was_overworld && self.snap.state.is_nether() {
                let wid = self.world_id().to_string();
                self.run_state
                    .set_nether_portal(&wid, self.snap.state.block_pos);
                self.save_run_state();
            }
        }
        let _ = self
            .world
            .ensure_synced(ctl, self.snap.state.block_pos, 14, 10, 6, 6);
        let bp = self.snap.state.block_pos;
        self.visited_cells
            .insert((bp.x.div_euclid(8), bp.z.div_euclid(8)));
        Ok(())
    }

    /// Hold or release the offhand shield, syncing against live `using_slot` to prevent desync.
    pub fn set_shield(&mut self, ctl: &dyn HorizonClient, hold: bool) {
        let live_shield = self.snap.state.using_slot == Some(40);
        if hold && (!self.shield_held || !live_shield) {
            let _ = ctl.run_raw(&["mouse", "right", "down"]);
            self.shield_held = true;
        } else if !hold && (self.shield_held || live_shield) {
            let _ = ctl.run_raw(&["mouse", "right", "up"]);
            self.shield_held = false;
        }
    }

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

    /// True if `item` is currently worn in any armor slot (`500..=503`) or offhand (`504`).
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
}
