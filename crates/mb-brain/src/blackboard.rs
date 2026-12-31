//! Unified `Blackboard` struct + pre-cached TSP `TargetQueue` + fixed hotbar pins.

use crate::events::EventTracker;
use crate::params::Params;
use mb_protocol::client::HorizonClient;
use mb_protocol::run_state::RunState;
use mb_protocol::types::{BlockPos, CtlResult, TickSnapshot};
use mb_world::cache::WorldCache;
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
    pub events: EventTracker,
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
    pub active_opportunity: Option<(BlockPos, Instant)>,
    pub in_opportunity: bool,
    pub last_opportunity_poll: Instant,
    pub last_sync_pos: Option<BlockPos>,
}

impl Blackboard {
    pub fn new(cheat_locate: bool, min_hp: f64) -> Self {
        let run_state_path = RunState::default_path();
        let run_state = RunState::load(&run_state_path);
        Self {
            snap: TickSnapshot::default(),
            world: WorldCache::new(),
            events: EventTracker::new(),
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
            active_opportunity: None,
            in_opportunity: false,
            last_opportunity_poll: Instant::now() - Duration::from_secs(5),
            last_sync_pos: None,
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

    /// Refresh snapshot, poll live events, and sync `WorldCache` (`18x10`) when moved >= 4m or >= 1200ms.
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
            let was_overworld = self.last_dim.contains("overworld");
            self.last_dim = self.snap.state.dimension.clone();
            self.world.clear();
            self.visited_cells.clear();
            self.bad_targets.clear();
            self.target_queue.clear();
            self.last_sync_pos = None;
            if was_overworld && self.snap.state.is_nether() {
                let wid = self.world_id().to_string();
                self.run_state
                    .set_nether_portal(&wid, self.snap.state.block_pos);
                self.save_run_state();
            }
        }

        let bp = self.snap.state.block_pos;
        let allow_sync = !self.snap.state.user_takeover_active;
        self.events.poll(ctl, &mut self.world, bp, allow_sync);
        if allow_sync {
            let moved = self.last_sync_pos.is_none_or(|p| p.dist(bp) >= 4.0);
            if moved {
                if self.world.sync_box(ctl, bp, 18, 10).is_ok() {
                    self.last_sync_pos = Some(bp);
                }
            } else if self
                .world
                .sync_box_if_stale(ctl, bp, 18, 10, 1200)
                .unwrap_or(false)
            {
                self.last_sync_pos = Some(bp);
            }
        }
        self.visited_cells
            .insert((bp.x.div_euclid(8), bp.z.div_euclid(8)));
        Ok(())
    }

    /// Hold or release the offhand shield, syncing against live `using_slot` (`40` or `564`).
    pub fn set_shield(&mut self, ctl: &dyn HorizonClient, hold: bool) {
        let live_shield = matches!(self.snap.state.using_slot, Some(40) | Some(564));
        if hold && (!self.shield_held || !live_shield) {
            let _ = ctl.run_raw(&["mouse", "right", "down"]);
            self.shield_held = true;
        } else if !hold && (self.shield_held || live_shield) {
            let _ = ctl.run_raw(&["mouse", "right", "up"]);
            self.shield_held = false;
        }
    }
}
