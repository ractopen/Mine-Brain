//! From-scratch Minecraft Survival -> Ender Dragon orchestrator powered by Baritone + `horizon-ctl`.

use crate::baritone::BaritoneClient;
use crate::ctl::{CtlClient, CtlResult};
use crate::tools::FOODS;
use crate::types::{InventorySlot, PlayerState};
use std::collections::HashMap;

/// Ordered progression phases from Day 1 empty hands (`G0`) to killing the Ender Dragon (`G11`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum DragonPhase {
    G0WoodAndStone,
    G1FoodAndBed,
    G2IronAge,
    G3DiamondAndObsidian,
    G4BuildNetherPortal,
    G5FindNetherFortress,
    G6FarmBlazeRods,
    G7GatherEnderPearls,
    G8CraftEyesOfEnder,
    G9FindAndOpenEndPortal,
    G10DestroyEndCrystals,
    G11KillEnderDragon,
}

impl DragonPhase {
    pub const ALL: &'static [DragonPhase] = &[
        Self::G0WoodAndStone,
        Self::G1FoodAndBed,
        Self::G2IronAge,
        Self::G3DiamondAndObsidian,
        Self::G4BuildNetherPortal,
        Self::G5FindNetherFortress,
        Self::G6FarmBlazeRods,
        Self::G7GatherEnderPearls,
        Self::G8CraftEyesOfEnder,
        Self::G9FindAndOpenEndPortal,
        Self::G10DestroyEndCrystals,
        Self::G11KillEnderDragon,
    ];

    pub fn code(self) -> &'static str {
        match self {
            Self::G0WoodAndStone => "G0",
            Self::G1FoodAndBed => "G1",
            Self::G2IronAge => "G2",
            Self::G3DiamondAndObsidian => "G3",
            Self::G4BuildNetherPortal => "G4",
            Self::G5FindNetherFortress => "G5",
            Self::G6FarmBlazeRods => "G6",
            Self::G7GatherEnderPearls => "G7",
            Self::G8CraftEyesOfEnder => "G8",
            Self::G9FindAndOpenEndPortal => "G9",
            Self::G10DestroyEndCrystals => "G10",
            Self::G11KillEnderDragon => "G11",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::G0WoodAndStone => "Spawn Bootstrap: Wood (8+ logs) -> Stone Tools + Furnace",
            Self::G1FoodAndBed => "Surface Prep: Food (16+) + Coal (12+) + Bed (3 wool)",
            Self::G2IronAge => {
                "Iron Age: Full Iron Armor + Shield + Iron Tools + Water Bucket + Flint & Steel"
            }
            Self::G3DiamondAndObsidian => {
                "Diamond & Portal Prep: Diamond Pickaxe + 10+ Obsidian + Bow/Arrows + Blocks"
            }
            Self::G4BuildNetherPortal => "Build & Light 4x5 Nether Portal and Enter Nether",
            Self::G5FindNetherFortress => "Locate & Travel to Nether Fortress",
            Self::G6FarmBlazeRods => "Farm Blaze Rods (7+ rods, target 8)",
            Self::G7GatherEnderPearls => {
                "Gather Ender Pearls (14+ pearls via Warped Forest / Barter / Overworld)"
            }
            Self::G8CraftEyesOfEnder => "Return to Overworld & Craft 14+ Eyes of Ender",
            Self::G9FindAndOpenEndPortal => {
                "Locate Stronghold, Clear Silverfish, Fill End Portal & Enter End"
            }
            Self::G10DestroyEndCrystals => "Enter End Island & Destroy All 10 End Crystals",
            Self::G11KillEnderDragon => "Defeat Ender Dragon & Enter Exit Portal",
        }
    }
}

/// Count items across inventory slots by exact item name.
pub fn count_items(slots: &[InventorySlot]) -> HashMap<String, i32> {
    let mut map = HashMap::new();
    for s in slots {
        *map.entry(s.item.clone()).or_insert(0) += s.count;
    }
    map
}

pub(super) fn count_any(counts: &HashMap<String, i32>, names: &[&str]) -> i32 {
    names
        .iter()
        .map(|n| counts.get(*n).copied().unwrap_or(0))
        .sum()
}

pub(super) fn has_armor_piece(
    armor: &[(i32, Option<String>)],
    slot: i32,
    keywords: &[&str],
) -> bool {
    armor
        .iter()
        .find(|(s, _)| *s == slot)
        .and_then(|(_, it)| it.as_deref())
        .map(|it| keywords.iter().any(|k| it.contains(k)))
        .unwrap_or(false)
}

/// Determine the current Dragon Run phase purely from live player state, inventory, armor, and offhand.
pub fn detect_phase(
    state: &PlayerState,
    slots: &[InventorySlot],
    armor: &[(i32, Option<String>)],
    offhand: Option<&str>,
) -> DragonPhase {
    let counts = count_items(slots);
    let dim = state.dimension.as_str();

    if dim.contains("end") {
        // In the End: G10 until crystals are cleared, then G11.
        return DragonPhase::G10DestroyEndCrystals;
    }

    let eyes = count_any(&counts, &["ender_eye", "eye_of_ender"]);
    let rods = count_any(&counts, &["blaze_rod"]);
    let powder = count_any(&counts, &["blaze_powder"]);
    let pearls = count_any(&counts, &["ender_pearl"]);
    let effective_rods = rods + (powder / 2);

    if eyes >= 12 {
        return DragonPhase::G9FindAndOpenEndPortal;
    }

    if dim.contains("nether") {
        if effective_rods < 7 {
            return DragonPhase::G6FarmBlazeRods;
        }
        if pearls < 14 {
            return DragonPhase::G7GatherEnderPearls;
        }
        return DragonPhase::G8CraftEyesOfEnder;
    }

    if effective_rods >= 7 && pearls >= 14 {
        return DragonPhase::G8CraftEyesOfEnder;
    }

    let has_stone_or_better_pick = count_any(
        &counts,
        &[
            "stone_pickaxe",
            "copper_pickaxe",
            "iron_pickaxe",
            "diamond_pickaxe",
            "netherite_pickaxe",
        ],
    ) > 0;
    if !has_stone_or_better_pick {
        return DragonPhase::G0WoodAndStone;
    }

    let food_total = count_any(&counts, FOODS);
    if food_total < 8 {
        return DragonPhase::G1FoodAndBed;
    }

    let armor_ok = has_armor_piece(armor, 500, &["iron", "diamond", "netherite"])
        && has_armor_piece(armor, 501, &["iron", "diamond", "netherite"])
        && has_armor_piece(armor, 502, &["iron", "diamond", "netherite"])
        && has_armor_piece(armor, 503, &["iron", "diamond", "netherite"]);
    let has_shield = offhand == Some("shield") || count_any(&counts, &["shield"]) > 0;
    let has_iron_pick = count_any(
        &counts,
        &["iron_pickaxe", "diamond_pickaxe", "netherite_pickaxe"],
    ) > 0;
    let has_bucket = count_any(&counts, &["water_bucket", "bucket"]) > 0;
    let has_flint_steel = count_any(&counts, &["flint_and_steel"]) > 0;

    if !(armor_ok && has_shield && has_iron_pick && has_bucket && has_flint_steel) {
        return DragonPhase::G2IronAge;
    }

    let has_diamond_pick = count_any(&counts, &["diamond_pickaxe", "netherite_pickaxe"]) > 0;
    let obsidian = count_any(&counts, &["obsidian"]);
    if !(has_diamond_pick && obsidian >= 10) {
        return DragonPhase::G3DiamondAndObsidian;
    }

    DragonPhase::G4BuildNetherPortal
}

/// Configuration for the automated Dragon Run orchestrator.
#[derive(Debug, Clone)]
pub struct DragonRunConfig {
    pub baritone: BaritoneClient,
    /// Allow `/locate structure minecraft:fortress` and `/locate structure minecraft:stronghold`.
    pub allow_cheat_locate: bool,
    /// Only print the detected phase and next planned actions without executing.
    pub dry_run: bool,
    /// Minimum HP safety threshold for Baritone runs.
    pub min_hp: f64,
}

impl Default for DragonRunConfig {
    fn default() -> Self {
        Self {
            baritone: BaritoneClient::default(),
            allow_cheat_locate: true,
            dry_run: false,
            min_hp: 8.0,
        }
    }
}

/// Top-level `Task` that advances through `G0..G11` using Baritone for movement/mining and `horizon-ctl` for combat/progression.
pub struct DragonRunTask {
    pub config: DragonRunConfig,
    pub max_steps: usize,
}

impl DragonRunTask {
    pub fn new(config: DragonRunConfig) -> Self {
        Self {
            config,
            max_steps: 24,
        }
    }

    /// Print a full status summary of the run (`G0..G11`) and what is currently missing.
    pub fn summarize_plan(&self, ctl: &dyn CtlClient) -> CtlResult<String> {
        let st = ctl.state()?;
        let (slots, armor, offhand) = ctl.inventory()?;
        let phase = detect_phase(&st, &slots, &armor, offhand.as_deref());
        let counts = count_items(&slots);

        let mut lines = Vec::new();
        lines.push(format!(
            "Dragon Run Status | Dim: {} | Pos: ({},{},{}) | HP: {:.1}/20 | Food: {}/20",
            st.dimension, st.block_pos.x, st.block_pos.y, st.block_pos.z, st.health, st.food
        ));
        lines.push(format!(
            "Current Phase: {} - {}",
            phase.code(),
            phase.title()
        ));
        lines.push(format!(
            "Key Counts: iron_ingot={} raw_iron={} diamond={} obsidian={} blaze_rod={} ender_pearl={} eye_of_ender={} food={}",
            count_any(&counts, &["iron_ingot"]),
            count_any(&counts, &["raw_iron"]),
            count_any(&counts, &["diamond"]),
            count_any(&counts, &["obsidian"]),
            count_any(&counts, &["blaze_rod"]),
            count_any(&counts, &["ender_pearl"]),
            count_any(&counts, &["ender_eye", "eye_of_ender"]),
            count_any(&counts, FOODS),
        ));
        for p in DragonPhase::ALL {
            let tag = if *p < phase {
                "[DONE]"
            } else if *p == phase {
                "[NEXT]"
            } else {
                "[TODO]"
            };
            lines.push(format!("  {tag} {}: {}", p.code(), p.title()));
        }
        Ok(lines.join("\n"))
    }
}
