//! Core protocol domain types, coordinate math, and batched tick snapshots.

use serde::{Deserialize, Serialize};
use std::fmt;

#[derive(Debug, Clone)]
pub struct CtlError(pub String);

impl fmt::Display for CtlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for CtlError {}

pub type CtlResult<T> = Result<T, CtlError>;

/// Strip optional `minecraft:` prefix from block, item, or entity IDs.
pub fn strip_mc_prefix(name: &str) -> &str {
    name.strip_prefix("minecraft:").unwrap_or(name)
}

/// Strip optional `[prop=val,...]` blockstate suffix AND `minecraft:` prefix.
pub fn clean_block_name(raw: &str) -> &str {
    let no_ns = strip_mc_prefix(raw);
    no_ns.split('[').next().unwrap_or(no_ns)
}

/// Integer block coordinates in Minecraft world space.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct BlockPos {
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

impl BlockPos {
    pub const fn new(x: i32, y: i32, z: i32) -> Self {
        Self { x, y, z }
    }

    pub fn from_f64(x: f64, y: f64, z: f64) -> Self {
        Self {
            x: x.floor() as i32,
            y: y.floor() as i32,
            z: z.floor() as i32,
        }
    }

    pub fn offset(self, dx: i32, dy: i32, dz: i32) -> Self {
        Self {
            x: self.x + dx,
            y: self.y + dy,
            z: self.z + dz,
        }
    }

    pub fn dist2(self, other: Self) -> f64 {
        let dx = (self.x - other.x) as f64;
        let dy = (self.y - other.y) as f64;
        let dz = (self.z - other.z) as f64;
        dx * dx + dy * dy + dz * dz
    }

    pub fn dist(self, other: Self) -> f64 {
        self.dist2(other).sqrt()
    }

    pub fn hdist(self, other: Self) -> f64 {
        let dx = (self.x - other.x) as f64;
        let dz = (self.z - other.z) as f64;
        dx.hypot(dz)
    }

    pub fn as_array(self) -> [i32; 3] {
        [self.x, self.y, self.z]
    }

    pub fn from_array(a: [i32; 3]) -> Self {
        Self {
            x: a[0],
            y: a[1],
            z: a[2],
        }
    }
}

/// Live player status snapshot from Horizon `state`.
#[derive(Debug, Clone, Default)]
pub struct PlayerState {
    pub health: f64,
    pub food: i32,
    pub air: i32,
    pub pos: (f64, f64, f64),
    pub vel: (f64, f64, f64),
    pub block_pos: BlockPos,
    pub yaw: f64,
    pub pitch: f64,
    pub on_ground: bool,
    pub dimension: String,
    pub world_name: String,
    pub screen: String,
    pub held: Option<String>,
    pub selected: i32,
    pub busy: Option<String>,
    pub mining: bool,
    pub using_slot: Option<i32>,
    pub using_ticks: u32,
    pub shield_cooldown: u32,
    pub has_night_vision: bool,
    pub time_of_day: i64,
    pub user_takeover_active: bool,
    pub ticks: u64,
    pub hurt_time: u32,
    pub sneaking: bool,
    pub sprinting: bool,
    pub looking_at_block: Option<(BlockPos, String, f64)>,
    pub looking_at_entity: Option<(String, f64)>,
    pub last_input_origin: String,
    pub last_user_age_s: Option<f64>,
    pub user_since_agent: u64,
}

impl PlayerState {
    pub fn is_dead(&self) -> bool {
        self.health <= 0.0 || self.screen.contains("dead") || self.screen.contains("death")
    }

    pub fn is_overworld(&self) -> bool {
        self.dimension.contains("overworld")
    }

    pub fn is_nether(&self) -> bool {
        self.dimension.contains("nether")
    }

    pub fn is_end(&self) -> bool {
        self.dimension.contains("the_end") || self.dimension.ends_with(":end")
    }

    pub fn is_daytime(&self) -> bool {
        let t = self.time_of_day.rem_euclid(24_000);
        !(12_500..=23_500).contains(&t)
    }
}

/// Normalized inventory slot (`0..=8` hotbar, `9..=35` main, `560..=563` armor, `564` offhand).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct InventorySlot {
    pub slot: i32,
    pub item: String,
    pub count: i32,
    pub damage: i32,
}

/// Parsed inventory tuple `(slots, armor_slots, offhand)`.
pub type InventoryData = (
    Vec<InventorySlot>,
    Vec<(i32, Option<String>)>,
    Option<String>,
);

/// Normalized entity snapshot from Horizon `entities --radius N`.
#[derive(Debug, Clone, Default)]
pub struct EntityInfo {
    pub id: String,
    pub kind: String,
    pub mob_type: String,
    pub pos: (f64, f64, f64),
    pub distance: f64,
    pub health: f64,
}

/// Live event entry from Horizon `events [--since SEQ]`.
#[derive(Debug, Clone, PartialEq)]
pub enum HorizonEvent {
    Screen {
        seq: u64,
        tick: u64,
        from: String,
        to: String,
    },
    Item {
        seq: u64,
        tick: u64,
        item: String,
        delta: i32,
    },
    Hurt {
        seq: u64,
        tick: u64,
        amount: f64,
        cause: Option<String>,
        health: f64,
        position: Option<(f64, f64, f64)>,
    },
    Heal {
        seq: u64,
        tick: u64,
        amount: f64,
        health: f64,
    },
    Food {
        seq: u64,
        tick: u64,
        food: i32,
        delta: i32,
    },
    Death {
        seq: u64,
        tick: u64,
        cause: Option<String>,
        position: Option<(f64, f64, f64)>,
    },
    Respawn {
        seq: u64,
        tick: u64,
    },
    Dimension {
        seq: u64,
        tick: u64,
        from: String,
        to: String,
    },
    World {
        seq: u64,
        tick: u64,
        name: String,
        state: String,
    },
    Chat {
        seq: u64,
        tick: u64,
        text: String,
    },
    UserInput {
        seq: u64,
        tick: u64,
        input: String,
    },
    Other {
        seq: u64,
        tick: u64,
        kind: String,
    },
}

/// Batch returned by Horizon `events [--since SEQ]`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct EventBatch {
    pub events: Vec<HorizonEvent>,
    pub last: u64,
    pub skipped: u64,
}

/// Authoritative active projectile from Horizon `simulation`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ProjectileInfo {
    pub kind: String,
    pub pos: (f64, f64, f64),
    pub vel: (f64, f64, f64),
}

/// Batched single-tick perception snapshot fetched once per tick by `mb-brain`.
#[derive(Debug, Clone, Default)]
pub struct TickSnapshot {
    pub state: PlayerState,
    pub slots: Vec<InventorySlot>,
    pub armor: Vec<(i32, Option<String>)>,
    pub offhand: Option<String>,
    pub entities: Vec<EntityInfo>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn block_pos_negative_floor_and_clean_names() {
        let p = BlockPos::from_f64(-0.2, 64.9, -12.1);
        assert_eq!(p, BlockPos::new(-1, 64, -13));
        assert_eq!(clean_block_name("minecraft:water[level=0]"), "water");
        assert_eq!(clean_block_name("minecraft:obsidian"), "obsidian");
    }
}
