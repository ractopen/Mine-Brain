//! From-scratch Minecraft Survival -> Ender Dragon orchestrator powered by Baritone + `horizon-ctl`.

use crate::baritone::{BaritoneClient, locate_structure};
use crate::ctl::{CtlClient, CtlError, CtlResult};
use crate::inventory::{auto_equip_gear, organize_inventory};
use crate::memory::WorldMemory;
use crate::tasks::Task;
use crate::tools::FOODS;
use crate::types::{BlockPos, InventorySlot, PlayerState};
use std::collections::HashMap;
use std::time::Duration;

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

fn count_any(counts: &HashMap<String, i32>, names: &[&str]) -> i32 {
    names
        .iter()
        .map(|n| counts.get(*n).copied().unwrap_or(0))
        .sum()
}

fn has_armor_piece(armor: &[(i32, Option<String>)], slot: i32, keywords: &[&str]) -> bool {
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

    fn execute_phase(&self, ctl: &dyn CtlClient, phase: DragonPhase) -> CtlResult<String> {
        let b = self.config.baritone;
        let _ = auto_equip_gear(ctl);
        let _ = organize_inventory(ctl);

        match phase {
            DragonPhase::G0WoodAndStone => {
                b.configure_survival(ctl, false)?;
                let (slots, _, _) = ctl.inventory()?;
                let counts = count_items(&slots);
                let logs = count_any(
                    &counts,
                    &[
                        "oak_log",
                        "birch_log",
                        "spruce_log",
                        "dark_oak_log",
                        "acacia_log",
                        "jungle_log",
                    ],
                );
                if logs < 8 {
                    let need = 8 - logs;
                    let _ = b.exec(ctl, "set allowBreak true");
                    b.mine(ctl, Some(need), &["oak_log", "birch_log", "spruce_log"])?;
                    b.wait_while(ctl, 180, 1000, self.config.min_hp, |c| {
                        let (s, _, _) = c.inventory()?;
                        let cm = count_items(&s);
                        Ok(
                            count_any(&cm, &["oak_log", "birch_log", "spruce_log", "dark_oak_log"])
                                >= 8,
                        )
                    })?;
                    b.configure_survival(ctl, false)?;
                }
                let (slots, _, _) = ctl.inventory()?;
                let cobble = count_any(&count_items(&slots), &["cobblestone", "cobbled_deepslate"]);
                if cobble < 20 {
                    b.mine(ctl, Some(20 - cobble), &["stone", "cobblestone"])?;
                    b.wait_while(ctl, 180, 1000, self.config.min_hp, |c| {
                        let (s, _, _) = c.inventory()?;
                        Ok(
                            count_any(&count_items(&s), &["cobblestone", "cobbled_deepslate"])
                                >= 20,
                        )
                    })?;
                }
                Ok("G0 resources gathered (8+ logs, 20+ cobble); craft stone pickaxe/axe/sword + furnace".into())
            }
            DragonPhase::G1FoodAndBed => {
                b.configure_survival(ctl, false)?;
                for mob in ["cow", "pig", "sheep", "chicken"] {
                    let _ = ctl.hunt(mob, 25);
                    let (slots, _, _) = ctl.inventory()?;
                    let meat_and_food = count_any(&count_items(&slots), FOODS)
                        + count_any(
                            &count_items(&slots),
                            &["beef", "porkchop", "mutton", "chicken"],
                        );
                    if meat_and_food >= 16 {
                        break;
                    }
                }
                b.mine(ctl, Some(12), &["coal_ore", "deepslate_coal_ore"])?;
                b.wait_while(ctl, 240, 1000, self.config.min_hp, |c| {
                    let (s, _, _) = c.inventory()?;
                    Ok(count_any(&count_items(&s), &["coal"]) >= 12)
                })?;
                Ok("G1 food & coal gathered; smelt food and craft bed if 3+ wool".into())
            }
            DragonPhase::G2IronAge => {
                b.configure_survival(ctl, false)?;
                b.mine(ctl, Some(28), &["iron_ore", "deepslate_iron_ore"])?;
                b.wait_while(ctl, 420, 1500, self.config.min_hp, |c| {
                    let (s, _, _) = c.inventory()?;
                    let cm = count_items(&s);
                    Ok(count_any(&cm, &["raw_iron", "iron_ingot"]) >= 28)
                })?;
                Ok("G2 iron mined (28+); smelt and craft full iron armor + shield + water bucket + flint & steel".into())
            }
            DragonPhase::G3DiamondAndObsidian => {
                b.configure_survival(ctl, false)?;
                let (slots, _, _) = ctl.inventory()?;
                let counts = count_items(&slots);
                let has_dia_pick =
                    count_any(&counts, &["diamond_pickaxe", "netherite_pickaxe"]) > 0;
                if !has_dia_pick && count_any(&counts, &["diamond"]) < 5 {
                    b.mine(ctl, Some(5), &["diamond_ore", "deepslate_diamond_ore"])?;
                    b.wait_while(ctl, 600, 1500, self.config.min_hp, |c| {
                        let (s, _, _) = c.inventory()?;
                        Ok(count_any(&count_items(&s), &["diamond"]) >= 5)
                    })?;
                    return Ok(
                        "G3 diamonds gathered (5+); craft diamond_pickaxe then mine obsidian"
                            .into(),
                    );
                }
                b.mine(ctl, Some(10), &["obsidian"])?;
                b.wait_while(ctl, 480, 1500, self.config.min_hp, |c| {
                    let (s, _, _) = c.inventory()?;
                    Ok(count_any(&count_items(&s), &["obsidian"]) >= 10)
                })?;
                Ok("G3 obsidian gathered (10+); ready to build Nether Portal".into())
            }
            DragonPhase::G4BuildNetherPortal => {
                let st = ctl.state()?;
                // Build a 4x5 portal (10 obsidian + air interior) 3 blocks ahead on flat ground.
                let ox = st.block_pos.x + 3;
                let oy = st.block_pos.y;
                let oz = st.block_pos.z;
                let frame = [
                    // Bottom row (2)
                    BlockPos {
                        x: ox,
                        y: oy,
                        z: oz,
                    },
                    BlockPos {
                        x: ox + 1,
                        y: oy,
                        z: oz,
                    },
                    // Left pillar (3)
                    BlockPos {
                        x: ox - 1,
                        y: oy + 1,
                        z: oz,
                    },
                    BlockPos {
                        x: ox - 1,
                        y: oy + 2,
                        z: oz,
                    },
                    BlockPos {
                        x: ox - 1,
                        y: oy + 3,
                        z: oz,
                    },
                    // Right pillar (3)
                    BlockPos {
                        x: ox + 2,
                        y: oy + 1,
                        z: oz,
                    },
                    BlockPos {
                        x: ox + 2,
                        y: oy + 2,
                        z: oz,
                    },
                    BlockPos {
                        x: ox + 2,
                        y: oy + 3,
                        z: oz,
                    },
                    // Top row (2)
                    BlockPos {
                        x: ox,
                        y: oy + 4,
                        z: oz,
                    },
                    BlockPos {
                        x: ox + 1,
                        y: oy + 4,
                        z: oz,
                    },
                ];
                for pos in frame {
                    let _ = ctl.place(pos, Some("obsidian"), false);
                }
                let _ = ctl.select("flint_and_steel");
                let _ = ctl.interact(BlockPos {
                    x: ox,
                    y: oy,
                    z: oz,
                });
                let _ = b.goto_xyz(
                    ctl,
                    BlockPos {
                        x: ox,
                        y: oy + 1,
                        z: oz,
                    },
                );
                Ok(format!(
                    "G4 Nether Portal framed at ({ox}, {oy}, {oz}) and lit"
                ))
            }
            DragonPhase::G5FindNetherFortress => {
                b.configure_nether(ctl)?;
                if self.config.allow_cheat_locate
                    && let Some((fx, _, fz)) = locate_structure(ctl, "minecraft:fortress")?
                {
                    b.goto_xz(ctl, fx, fz)?;
                    b.wait_while(ctl, 600, 1500, self.config.min_hp, |c| {
                        let s = c.state()?;
                        let dx = (s.block_pos.x - fx).abs();
                        let dz = (s.block_pos.z - fz).abs();
                        Ok(dx <= 24 && dz <= 24)
                    })?;
                    return Ok(format!("G5 arrived at Nether Fortress ({fx}, {fz})"));
                }
                b.explore(ctl)?;
                b.wait_while(ctl, 600, 2000, self.config.min_hp, |c| {
                    Ok(!c.find_block("nether_bricks", 48)?.is_empty())
                })?;
                Ok("G5 located Nether Fortress via exploration".into())
            }
            DragonPhase::G6FarmBlazeRods => {
                b.configure_nether(ctl)?;
                if let Ok(spawners) = ctl.find_block("spawner", 64)
                    && let Some(&sp) = spawners.first()
                {
                    let _ = b.goto_xyz(ctl, sp);
                    let _ = b.wait_while(ctl, 180, 1000, self.config.min_hp, |c| {
                        let s = c.state()?;
                        Ok(s.block_pos.manhattan(sp) <= 8)
                    });
                }
                for _ in 0..20 {
                    let (slots, _, _) = ctl.inventory()?;
                    if count_any(&count_items(&slots), &["blaze_rod"]) >= 7 {
                        return Ok("G6 Blaze Rod quota met (7+)".into());
                    }
                    let _ = ctl.hunt("blaze", 30);
                    let _ = ctl.collect(12);
                    std::thread::sleep(Duration::from_secs(2));
                }
                Err(CtlError(
                    "G6 did not reach 7 blaze_rod within loop budget".into(),
                ))
            }
            DragonPhase::G7GatherEnderPearls => {
                for _ in 0..25 {
                    let (slots, _, _) = ctl.inventory()?;
                    if count_any(&count_items(&slots), &["ender_pearl"]) >= 14 {
                        return Ok("G7 Ender Pearl quota met (14+)".into());
                    }
                    let _ = ctl.hunt("enderman", 30);
                    let _ = ctl.collect(12);
                    std::thread::sleep(Duration::from_secs(2));
                }
                Err(CtlError(
                    "G7 did not reach 14 ender_pearl within loop budget".into(),
                ))
            }
            DragonPhase::G8CraftEyesOfEnder => {
                let st = ctl.state()?;
                if st.dimension.contains("nether") {
                    b.goto_block(ctl, "nether_portal")?;
                    b.wait_while(ctl, 300, 1500, self.config.min_hp, |c| {
                        Ok(c.state()?.dimension.contains("overworld"))
                    })?;
                }
                Ok("G8 back in Overworld; craft 14+ blaze_powder and 14+ eye_of_ender".into())
            }
            DragonPhase::G9FindAndOpenEndPortal => {
                b.configure_survival(ctl, false)?;
                if self.config.allow_cheat_locate
                    && let Some((sx, _, sz)) = locate_structure(ctl, "minecraft:stronghold")?
                {
                    b.goto_xz(ctl, sx, sz)?;
                    b.wait_while(ctl, 900, 1500, self.config.min_hp, |c| {
                        let s = c.state()?;
                        let dx = (s.block_pos.x - sx).abs();
                        let dz = (s.block_pos.z - sz).abs();
                        Ok(dx <= 24 && dz <= 24)
                    })?;
                }
                b.goto_block(ctl, "end_portal_frame")?;
                b.wait_while(ctl, 300, 1500, self.config.min_hp, |c| {
                    Ok(!c.find_block("end_portal_frame", 10)?.is_empty())
                })?;
                for sp in ctl.find_block("spawner", 12).unwrap_or_default() {
                    let _ = ctl.break_block(sp);
                }
                let _ = ctl.select("ender_eye");
                for frame in ctl.find_block("end_portal_frame", 12).unwrap_or_default() {
                    let _ = ctl.interact(frame);
                }
                let _ = b.goto_block(ctl, "end_portal");
                Ok("G9 Stronghold portal activated; stepping into The End".into())
            }
            DragonPhase::G10DestroyEndCrystals => {
                b.configure_survival(ctl, false)?;
                let ents = ctl.entities(128)?;
                let mut crystals = 0;
                if let Some(arr) = ents.get("entities").and_then(|x| x.as_array()) {
                    for e in arr {
                        let kind = e
                            .get("type")
                            .or_else(|| e.get("kind"))
                            .and_then(|x| x.as_str())
                            .unwrap_or("");
                        if kind.contains("end_crystal") {
                            crystals += 1;
                            if let Some(pos) = e.get("pos").and_then(|x| x.as_array())
                                && pos.len() >= 3
                            {
                                let cx = pos[0].as_f64().unwrap_or(0.0);
                                let cy = pos[1].as_f64().unwrap_or(80.0);
                                let cz = pos[2].as_f64().unwrap_or(0.0);
                                let _ = ctl.select("bow");
                                let _ = ctl.look_at(cx, cy + 0.5, cz);
                                let _ = ctl.use_item();
                            }
                        }
                    }
                }
                if crystals == 0 {
                    return self.execute_phase(ctl, DragonPhase::G11KillEnderDragon);
                }
                Ok(format!("G10 engaged {crystals} End Crystal(s)"))
            }
            DragonPhase::G11KillEnderDragon => {
                // Camp fountain (0, y, 0), dodge dragon breath, strike dragon on perch.
                let _ = b.goto_xz(ctl, 0, 0);
                for _ in 0..40 {
                    let ents = ctl.entities(96)?;
                    let dragon = ents
                        .get("entities")
                        .and_then(|x| x.as_array())
                        .and_then(|arr| {
                            arr.iter().find(|e| {
                                e.get("type")
                                    .or_else(|| e.get("kind"))
                                    .and_then(|x| x.as_str())
                                    .unwrap_or("")
                                    .contains("ender_dragon")
                            })
                        });
                    let Some(d) = dragon else {
                        let _ = b.goto_block(ctl, "end_portal");
                        return Ok("G11 Ender Dragon defeated! Moving to Exit Portal.".into());
                    };
                    let id_str = d.get("id").and_then(|x| {
                        x.as_i64()
                            .map(|n| n.to_string())
                            .or_else(|| x.as_str().map(str::to_string))
                    });
                    if let Some(id) = id_str.as_deref() {
                        let _ = ctl.attack(Some(id));
                    } else {
                        let _ = ctl.hunt("ender_dragon", 15);
                    }
                    std::thread::sleep(Duration::from_millis(500));
                }
                Ok("G11 Dragon fight round completed; continuing".into())
            }
        }
    }
}

impl Task for DragonRunTask {
    fn name(&self) -> &str {
        "dragon-run"
    }

    fn run(&mut self, ctl: &dyn CtlClient, _memory: &mut WorldMemory) -> CtlResult<String> {
        if self.config.dry_run {
            return self.summarize_plan(ctl);
        }
        let mut logs = Vec::new();
        for _ in 0..self.max_steps {
            let st = ctl.state()?;
            let (slots, armor, offhand) = ctl.inventory()?;
            let phase = detect_phase(&st, &slots, &armor, offhand.as_deref());
            println!("[DragonRun] Executing {} - {}", phase.code(), phase.title());
            let msg = self.execute_phase(ctl, phase)?;
            println!("[DragonRun] {msg}");
            logs.push(msg);
            if phase == DragonPhase::G11KillEnderDragon {
                break;
            }
        }
        Ok(logs.join("\n"))
    }
}
