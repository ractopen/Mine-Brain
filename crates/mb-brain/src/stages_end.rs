//! 100% Horizon-Native Endgame Stages (unified inside `BrainEngine`):
//! - `08_Stronghold`: `/locate structure minecraft:stronghold` -> downward spiral search -> break
//!   Silverfish spawner -> place/set respawn Bed -> fill all `eye=false` `end_portal_frame` -> enter End.
//! - `09_EnderDragon`: bridge off obsidian spawn platform -> wire `mb_world::ballistics` full-draw
//!   bow shots for open End Crystals -> pillar + break iron bars for caged crystals -> dodge Dragon's
//!   Breath -> crit perched Ender Dragon at `(0, y, 0)` -> enter Exit Portal!

use crate::action::{ActiveAction, break_block_cached, navigate_step_blocking};
use crate::blackboard::Blackboard;
use crate::inventory::select_or_swap;
use crate::loot::parse_locate_coords;
use mb_protocol::client::HorizonClient;
use mb_protocol::types::{BlockPos, CtlError, CtlResult};
use mb_world::blocks::is_air_like;

/// Stage 08: Locate Stronghold, spiral-descend to portal room, clear spawner, set Bed, fill Eyes, enter End.
pub fn step_stronghold(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
) -> CtlResult<Option<ActiveAction>> {
    if bb.snap.state.is_end() {
        return Ok(None);
    }
    let mut frames = ctl.find_block("end_portal_frame", 48).unwrap_or_default();
    if frames.is_empty() {
        let reply = ctl.command("locate structure minecraft:stronghold")?;
        let Some((sx, sz)) = parse_locate_coords(&reply.to_string()) else {
            return Err(CtlError("Failed to locate minecraft:stronghold".into()));
        };
        let cur = bb.snap.state.block_pos;
        if ((sx - cur.x) as f64).hypot((sz - cur.z) as f64) > 28.0 {
            println!("[Stronghold] Located at ({sx}, {sz}); sprinting overworld route...");
            let _ = navigate_step_blocking(ctl, bb, BlockPos::new(sx, cur.y.max(63), sz), 16, 240)?;
        }
        // Downward spiral staircase inside Stronghold X/Z until `end_portal_frame` or `stone_bricks` is found.
        for leg_i in 0..16 {
            frames = ctl.find_block("end_portal_frame", 48).unwrap_or_default();
            if !frames.is_empty() {
                break;
            }
            let p = bb.snap.state.block_pos;
            let (dx, dz) = [(6, 0), (0, 6), (-6, 0), (0, -6)][leg_i % 4];
            let next_y = if p.y > 10 { p.y - 6 } else { p.y };
            let _ =
                navigate_step_blocking(ctl, bb, BlockPos::new(p.x + dx, next_y, p.z + dz), 2, 25);
        }
    }
    if frames.is_empty() {
        return Err(CtlError(
            "Stronghold reached but end_portal_frame not found yet".into(),
        ));
    }
    let anchor = frames[0];
    let _ = navigate_step_blocking(ctl, bb, anchor, 3, 45);
    // 1. Break Silverfish spawner in portal room.
    if let Some(&spawner) = ctl.find_block("spawner", 12).unwrap_or_default().first() {
        let _ = navigate_step_blocking(ctl, bb, spawner, 2, 12);
        let _ = break_block_cached(ctl, bb, spawner, 10);
    }
    // 2. Scan a 5x5 area for 2 adjacent air blocks over a flat full-height solid floor before placing Bed.
    for bed in [
        "white_bed",
        "light_gray_bed",
        "gray_bed",
        "black_bed",
        "brown_bed",
    ] {
        if bb.count(bed) > 0 {
            let base = bb.snap.state.block_pos;
            'bed_scan: for dx in -2_i32..=2 {
                for dz in -2_i32..=2 {
                    let p1 = base.offset(dx, 0, dz);
                    if !is_air_like(bb.world.name_at(p1))
                        || bb.world.height_at(p1.offset(0, -1, 0)) < 1.0
                        || bb.world.is_hazard_at(p1.offset(0, -1, 0))
                    {
                        continue;
                    }
                    for (ox, oz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                        let p2 = p1.offset(ox, 0, oz);
                        if is_air_like(bb.world.name_at(p2))
                            && bb.world.height_at(p2.offset(0, -1, 0)) >= 1.0
                            && !bb.world.is_hazard_at(p2.offset(0, -1, 0))
                            && ctl.place(p1, Some(bed), false).is_ok()
                        {
                            let _ = ctl.interact(p1, None);
                            break 'bed_scan;
                        }
                    }
                }
            }
            break;
        }
    }
    // 3. Insert Eyes of Ender into every `eye=false` `end_portal_frame`.
    let _ = bb.world.sync_box(ctl, anchor, 8, 4);
    for fpos in frames {
        let is_empty = bb
            .world
            .raw_at(fpos)
            .is_some_and(|raw| raw.contains("eye=false"));
        if !is_empty {
            continue;
        }
        if bb.count("ender_eye") < 1 {
            break;
        }
        let _ = navigate_step_blocking(ctl, bb, fpos, 2, 12);
        if select_or_swap(ctl, bb, "ender_eye")? {
            let _ = ctl.interact(fpos, Some("up"));
            bb.refresh(ctl)?;
        }
    }
    // 4. Jump into lit `end_portal`!
    if let Some(&portal) = ctl.find_block("end_portal", 14).unwrap_or_default().first() {
        println!(
            "[Stronghold] Jumping into lit End Portal at ({},{},{})!",
            portal.x, portal.y, portal.z
        );
        let _ = navigate_step_blocking(ctl, bb, portal, 1, 20);
        let _ = ctl.goto(portal, 0.35, false, 6);
    }
    Ok(None)
}

/// Stage 09: End Island arrival -> Ballistics Crystal Sniping + Caged Pillaring -> Perch Crits -> Exit Portal.
pub fn step_ender_dragon(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
) -> CtlResult<(Option<ActiveAction>, bool)> {
    let cur = bb.snap.state.block_pos;
    // 1. If spawned on floating obsidian platform far from (0, 64, 0), bridge/dig cleanly to main island.
    if cur.hdist(BlockPos::new(0, cur.y, 0)) > 65.0 {
        println!(
            "[End] Bridging from spawn platform ({},{},{}) to main island...",
            cur.x, cur.y, cur.z
        );
        let _ = navigate_step_blocking(ctl, bb, BlockPos::new(0, cur.y.max(60), 0), 20, 60);
        return Ok((None, false));
    }

    // 2. Check if Exit Portal (`end_portal` near 0,y,0) is ALREADY lit -> Dragon is dead -> enter for Victory!
    if let Some(&exit) = ctl.find_block("end_portal", 32).unwrap_or_default().first() {
        println!(
            "[End] Dragon defeated! Entering Exit Portal at ({},{},{})...",
            exit.x, exit.y, exit.z
        );
        let _ = navigate_step_blocking(ctl, bb, exit, 1, 25);
        let _ = ctl.goto(exit, 0.35, false, 6);
        return Ok((None, true));
    }

    // 3. Destroy all End Crystals (`end_crystal` entities) using wired `ballistics.rs` full bow draw!
    if let Some(crystal) = bb.nearest_entity(&["end_crystal"], 96.0) {
        let (cid, cpos, cdist) = (crystal.id.clone(), crystal.pos, crystal.distance);
        let cblock = BlockPos::from_f64(cpos.0, cpos.1, cpos.2);
        // Sync a 7x7x7 voxel box right around the pillar top so caged `iron_bars` are ALWAYS detected!
        let _ = bb.world.sync_box(ctl, cblock, 3, 3);
        let caged = bb
            .world
            .find_named(&["iron_bars"], cblock, 3.5)
            .first()
            .copied();
        if bb.count("bow") > 0 && bb.count("arrow") > 0 && caged.is_none() && cdist <= 72.0 {
            println!("[End] Sniping End Crystal {cid} ({cdist:.1}m) via ballistics::aim_at...");
            return Ok((
                Some(ActiveAction::DrawBow {
                    target: [cpos.0, cpos.1 + 0.5, cpos.2],
                    started: std::time::Instant::now(),
                    holding: false,
                }),
                false,
            ));
        }
        // Caged crystal (iron bars) or out of arrows: pillar up with cobble, break iron bars, shield feet & pop!
        let base = BlockPos::new(cblock.x + 2, cur.y, cblock.z);
        let _ = navigate_step_blocking(ctl, bb, base, 3, 25);
        if let Some(bar) = caged {
            let _ = navigate_step_blocking(ctl, bb, bar.offset(1, 0, 0), 2, 20);
            let _ = break_block_cached(ctl, bb, bar, 6);
        }
        if bb.snap.state.block_pos.dist(cblock) <= 5.0 {
            // Place blast-shield cobblestone at feet level between player and crystal before detonating!
            let me = bb.snap.state.block_pos;
            let shield_pos = me.offset((cblock.x - me.x).signum(), 0, (cblock.z - me.z).signum());
            if let Some(blk) = bb.throwaway_block() {
                let _ = select_or_swap(ctl, bb, &blk);
                let _ = ctl.place(shield_pos, Some(&blk), false);
            }
            let _ = ctl.attack(&cid);
        }
        return Ok((None, false));
    }

    // 4. All crystals destroyed -> fight Ender Dragon at central fountain `(0, y, 0)` perch!
    let fountain = BlockPos::new(0, cur.y.clamp(58, 72), 0);
    if let Some(dragon) = bb.nearest_entity(&["ender_dragon"], 96.0) {
        let (did, dpos, ddist) = (dragon.id.clone(), dragon.pos, dragon.distance);
        if ddist <= 6.5 {
            if let Some(weapon) = bb.best_weapon() {
                let _ = select_or_swap(ctl, bb, &weapon);
            }
            let _ = ctl.look_at(dpos.0, dpos.1 + 1.5, dpos.2);
            let _ = ctl.run_raw(&["jump"]);
            let _ = ctl.attack(&did);
        } else if dpos.1 <= (cur.y as f64) + 8.0 {
            let _ =
                navigate_step_blocking(ctl, bb, BlockPos::from_f64(dpos.0, dpos.1, dpos.2), 4, 8);
        } else if bb.count("bow") > 0 && bb.count("arrow") > 0 && ddist <= 48.0 {
            return Ok((
                Some(ActiveAction::DrawBow {
                    target: [dpos.0, dpos.1 + 1.5, dpos.2],
                    started: std::time::Instant::now(),
                    holding: false,
                }),
                false,
            ));
        } else if cur.hdist(fountain) > 8.0 {
            let _ = navigate_step_blocking(ctl, bb, fountain, 6, 12);
        }
    } else if cur.hdist(fountain) > 8.0 {
        let _ = navigate_step_blocking(ctl, bb, fountain, 6, 12);
    }
    Ok((None, false))
}
