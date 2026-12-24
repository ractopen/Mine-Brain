//! dragon_run (late phases): items split to keep files small.

use super::dragon_run::*;
use crate::baritone::locate_structure;
use crate::ctl::{CtlClient, CtlError, CtlResult};
use std::time::Duration;

impl DragonRunTask {
    /// Phases G5..G11 (Nether fortress through the Ender Dragon).
    pub(super) fn execute_late_phase(
        &self,
        ctl: &dyn CtlClient,
        phase: DragonPhase,
    ) -> CtlResult<String> {
        let b = self.config.baritone;

        match phase {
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
            _ => Err(CtlError(format!("phase {phase:?} is not a late phase"))),
        }
    }
}
