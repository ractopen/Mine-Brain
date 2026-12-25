//! dragon_run (continued): early phases G0..G4 with post-mine pickup and verified portal building.

use super::dragon_run::*;
use crate::ctl::{CtlClient, CtlError, CtlResult};
use crate::inventory::{auto_equip_gear, organize_inventory};
use crate::runlog::record_event;
use crate::tools::FOODS;
use crate::types::BlockPos;

fn verify_and_place_obsidian(ctl: &dyn CtlClient, pos: BlockPos) -> bool {
    if ctl.block(pos).ok().as_deref() == Some("obsidian") {
        return true;
    }
    for _ in 0..2 {
        let _ = ctl.place(pos, Some("obsidian"), false);
        if ctl.block(pos).ok().as_deref() == Some("obsidian") {
            return true;
        }
    }
    false
}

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
                    let _ = ctl.collect(8);
                }
                if !crate::baritone::has_any_pickaxe(ctl) {
                    let _ = crate::craft::craft_3x3(ctl, "wooden_pickaxe");
                }
                b.configure_survival(ctl, false)?;
                let (slots, _, _) = ctl.inventory()?;
                let cobble = count_any(&count_items(&slots), &["cobblestone", "cobbled_deepslate"]);
                if cobble < 20 && crate::baritone::has_any_pickaxe(ctl) {
                    b.mine(ctl, Some(20 - cobble), &["stone", "cobblestone"])?;
                    b.wait_while(ctl, 180, 1000, self.config.min_hp, |c| {
                        let (s, _, _) = c.inventory()?;
                        Ok(
                            count_any(&count_items(&s), &["cobblestone", "cobbled_deepslate"])
                                >= 20,
                        )
                    })?;
                    let _ = ctl.collect(8);
                }
                Ok("G0 resources gathered (8+ logs, 20+ cobble); craft stone pickaxe/axe/sword + furnace".into())
            }
            DragonPhase::G1FoodAndBed => {
                b.configure_survival(ctl, false)?;
                for mob in ["cow", "pig", "sheep", "chicken"] {
                    let _ = ctl.hunt(mob, 25);
                    let _ = ctl.collect(8);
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
                let _ = ctl.collect(8);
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
                let _ = ctl.collect(8);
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
                    let _ = ctl.collect(8);
                    return Ok(
                        "G3 diamonds gathered (5+); craft diamond_pickaxe then mine obsidian"
                            .into(),
                    );
                }
                // Guard: do not re-mine obsidian if a lit nether_portal is already right here.
                if let Ok(portals) = ctl.find_block("nether_portal", 16)
                    && !portals.is_empty()
                {
                    let _ = b.goto_xyz(ctl, portals[0]);
                    return Ok("G3 skipped obsidian mine: lit nether_portal already nearby".into());
                }
                let had_water = count_any(&counts, &["water_bucket"]) > 0;
                b.mine(ctl, Some(10), &["obsidian"])?;
                b.wait_while(ctl, 480, 1500, self.config.min_hp, |c| {
                    let (s, _, _) = c.inventory()?;
                    Ok(count_any(&count_items(&s), &["obsidian"]) >= 10)
                })?;
                let _ = ctl.collect(8);
                if had_water
                    && let Ok((after, _, _)) = ctl.inventory()
                    && count_any(&count_items(&after), &["water_bucket"]) == 0
                {
                    record_event(
                        ctl,
                        "water_bucket_empty",
                        "water_bucket emptied during obsidian/lava interaction; re-evaluate bucket",
                    );
                }
                Ok("G3 obsidian gathered (10+); ready to build Nether Portal".into())
            }
            DragonPhase::G4BuildNetherPortal => {
                // If a lit portal already exists nearby, enter it instead of building a second one.
                if let Ok(portals) = ctl.find_block("nether_portal", 16)
                    && let Some(&portal_pos) = portals.first()
                {
                    let _ = b.goto_xyz(ctl, portal_pos);
                    return Ok(format!(
                        "G4 reusing existing lit nether_portal at ({},{},{})",
                        portal_pos.x, portal_pos.y, portal_pos.z
                    ));
                }
                let st = ctl.state()?;
                let ox = st.block_pos.x + 3;
                let oy = st.block_pos.y;
                let oz = st.block_pos.z;
                let frame = [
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
                let mut placed = 0usize;
                for pos in frame {
                    if verify_and_place_obsidian(ctl, pos) {
                        placed += 1;
                    }
                }
                if placed < frame.len() {
                    let msg = format!(
                        "portal frame incomplete ({placed}/{} obsidian verified at ({ox},{oy},{oz})); aborting so G3 does not re-mine placed frame",
                        frame.len()
                    );
                    record_event(ctl, "portal_failed", msg.clone());
                    return Err(CtlError(msg));
                }
                let _ = ctl.select("flint_and_steel");
                let _ = ctl.interact(BlockPos {
                    x: ox,
                    y: oy,
                    z: oz,
                });
                let lit = ctl
                    .find_block("nether_portal", 8)
                    .map(|v| !v.is_empty())
                    .unwrap_or(false);
                if !lit {
                    let msg = format!(
                        "portal frame placed at ({ox},{oy},{oz}) but ignition did not produce nether_portal"
                    );
                    record_event(ctl, "portal_failed", msg.clone());
                    return Err(CtlError(msg));
                }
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
