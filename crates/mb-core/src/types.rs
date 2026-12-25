//! Core domain types for `horizon-mine-rs`.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Integer block coordinates in Minecraft world space.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct BlockPos {
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

impl BlockPos {
    /// Convert floating-point player coordinates using `floor()` (handles negative X/Z).
    pub fn from_f64(x: f64, y: f64, z: f64) -> Self {
        Self {
            x: x.floor() as i32,
            y: y.floor() as i32,
            z: z.floor() as i32,
        }
    }

    /// Manhattan distance to another block position.
    pub fn manhattan(self, other: Self) -> i32 {
        (self.x - other.x).abs() + (self.y - other.y).abs() + (self.z - other.z).abs()
    }

    /// Squared Euclidean distance to another block position.
    pub fn dist2(self, other: Self) -> f64 {
        let dx = (self.x - other.x) as f64;
        let dy = (self.y - other.y) as f64;
        let dz = (self.z - other.z) as f64;
        dx * dx + dy * dy + dz * dz
    }
}

/// Strip optional `minecraft:` namespace prefix.
pub fn strip_mc_prefix(name: &str) -> &str {
    name.strip_prefix("minecraft:").unwrap_or(name)
}

/// Player status snapshot parsed from `horizon-ctl state`.
#[derive(Debug, Clone)]
pub struct PlayerState {
    pub health: f64,
    pub food: i32,
    /// Remaining underwater breath in ticks (`300` = full, `<= 0` = drowning damage).
    pub air: i32,
    pub pos: (f64, f64, f64),
    pub block_pos: BlockPos,
    pub yaw: f64,
    pub pitch: f64,
    pub dimension: String,
    pub screen: String,
    pub held: Option<String>,
    pub busy: Option<String>,
    /// True when the player is actively breaking a block (`state.mining != null`).
    pub mining: bool,
    pub time_of_day: i64,
}

/// Normalized inventory slot with durability and enchantment calculation.
#[derive(Debug, Clone)]
pub struct InventorySlot {
    pub slot: i32,
    pub item: String,
    pub count: i32,
    pub damage: i32,
    pub remaining_durability: Option<i32>,
    pub enchantments: Vec<(String, i32)>,
}

/// Maximum durability by MC 26.3 material tier.
pub fn max_durability_for(item_name: &str) -> Option<i32> {
    let clean = strip_mc_prefix(item_name);
    let prefix = clean.split('_').next()?;
    match prefix {
        "wooden" => Some(59),
        "stone" => Some(131),
        "copper" => Some(190),
        "iron" => Some(250),
        "golden" => Some(32),
        "diamond" => Some(1561),
        "netherite" => Some(2031),
        _ => None,
    }
}

/// Compute remaining durability if `damage` is present on a tiered item.
pub fn remaining_durability(item_name: &str, damage: Option<i32>) -> Option<i32> {
    let max = max_durability_for(item_name)?;
    let dmg = damage.unwrap_or(0);
    Some((max - dmg).max(0))
}

/// Compute effective remaining uses factoring in `unbreaking` enchantment (`(1 + level) * raw_remaining`).
pub fn effective_durability(slot: &InventorySlot) -> Option<i32> {
    let raw = slot.remaining_durability?;
    let unbreaking = slot
        .enchantments
        .iter()
        .find(|(name, _)| strip_mc_prefix(name) == "unbreaking")
        .map(|(_, lvl)| *lvl)
        .unwrap_or(0);
    Some(raw * (1 + unbreaking.max(0)))
}

/// Mining / automation preset configuration.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Preset {
    pub blocks: Vec<String>,
    pub mode: String,
    pub radius: i32,
    pub y_min: i32,
    pub y_max: i32,
    pub max_blocks: i32,
    pub tool_type: String,
    pub auto_sprint: bool,
    pub auto_craft_tools: bool,
    pub auto_inventory: bool,
    pub auto_equip_armor: bool,
    pub avoid_lava: bool,
}

impl Preset {
    /// Built-in presets matching `horizon-mine`.
    pub fn builtins() -> HashMap<String, Self> {
        let mut m = HashMap::new();
        m.insert(
            "iron-exposed".into(),
            Self {
                blocks: vec!["iron_ore".into(), "deepslate_iron_ore".into()],
                mode: "exposed_only".into(),
                radius: 48,
                y_min: -64,
                y_max: 128,
                max_blocks: 64,
                tool_type: "pickaxe".into(),
                auto_sprint: true,
                auto_craft_tools: true,
                auto_inventory: true,
                auto_equip_armor: true,
                avoid_lava: true,
            },
        );
        m.insert(
            "iron-xray".into(),
            Self {
                blocks: vec!["iron_ore".into(), "deepslate_iron_ore".into()],
                mode: "xray_tunnel".into(),
                radius: 48,
                y_min: -64,
                y_max: 64,
                max_blocks: 32,
                tool_type: "pickaxe".into(),
                auto_sprint: true,
                auto_craft_tools: true,
                auto_inventory: true,
                auto_equip_armor: true,
                avoid_lava: true,
            },
        );
        m.insert(
            "coal-exposed".into(),
            Self {
                blocks: vec!["coal_ore".into(), "deepslate_coal_ore".into()],
                mode: "exposed_only".into(),
                radius: 48,
                y_min: 0,
                y_max: 192,
                max_blocks: 64,
                tool_type: "pickaxe".into(),
                auto_sprint: true,
                auto_craft_tools: true,
                auto_inventory: true,
                auto_equip_armor: true,
                avoid_lava: true,
            },
        );
        m.insert(
            "diamond-xray".into(),
            Self {
                blocks: vec!["diamond_ore".into(), "deepslate_diamond_ore".into()],
                mode: "xray_tunnel".into(),
                radius: 48,
                y_min: -64,
                y_max: -48,
                max_blocks: 16,
                tool_type: "pickaxe".into(),
                auto_sprint: true,
                auto_craft_tools: true,
                auto_inventory: true,
                auto_equip_armor: true,
                avoid_lava: true,
            },
        );
        m
    }
}
