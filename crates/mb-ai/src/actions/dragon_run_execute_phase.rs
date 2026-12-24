//! dragon_run (continued): items split to keep files small.

use super::dragon_run::*;
use crate::ctl::{CtlClient, CtlResult};
use crate::inventory::{auto_equip_gear, organize_inventory};
use crate::tools::FOODS;
use crate::types::BlockPos;

impl DragonRunTask {
    pub(super) fn execute_phase(
        &self,
        ctl: &dyn CtlClient,
        phase: DragonPhase,
    ) -> CtlResult<String> {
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
            _ => self.execute_late_phase(ctl, phase),
        }
    }
}
