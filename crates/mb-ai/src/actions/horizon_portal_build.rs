//! Horizon-Native 4x5 Nether Portal builder, igniter, and dimension-entry executor.

use super::horizon_native::{ToolCache, count_items_in_inv, is_air_like, is_safe_voxel_break};
use super::horizon_path::{is_passable_non_solid, native_navigate_to};
use crate::ctl::{CtlClient, CtlError, CtlResult};
use crate::types::BlockPos;
use std::time::{Duration, Instant};

pub(super) fn count_one(ctl: &dyn CtlClient, item: &str) -> i32 {
    count_items_in_inv(ctl, &[item.to_string()]).unwrap_or(0)
}

pub(super) fn select_item(ctl: &dyn CtlClient, item: &str) -> CtlResult<bool> {
    let (slots, _, _) = ctl.inventory()?;
    if slots
        .iter()
        .any(|s| (0..=8).contains(&s.slot) && s.item == item && s.count > 0)
    {
        let _ = ctl.select(item);
        return Ok(true);
    }
    if let Some(hit) = slots
        .iter()
        .find(|s| (9..=35).contains(&s.slot) && s.item == item && s.count > 0)
    {
        ctl.open_inventory()?;
        std::thread::sleep(Duration::from_millis(120));
        let _ = ctl.click_slot(hit.slot, false, false);
        let _ = ctl.click_slot(8, false, false);
        let _ = ctl.click_slot(hit.slot, false, false);
        let _ = ctl.close_screen();
        std::thread::sleep(Duration::from_millis(100));
        let _ = ctl.select(item);
        return Ok(true);
    }
    Ok(false)
}

pub(super) fn reclaim_nearby_water(ctl: &dyn CtlClient) {
    if count_one(ctl, "bucket") < 1 {
        return;
    }
    let Ok(cur) = ctl.state().map(|s| s.block_pos) else {
        return;
    };
    let sources = super::horizon_portal::find_fluid_sources(ctl, cur, "water");
    let Some(&w) = sources.iter().find(|&&p| cur.dist2(p) <= 36.0) else {
        return;
    };
    let _ = ctl.goto(w, 2.2, false, 6);
    if select_item(ctl, "bucket").unwrap_or(false) {
        let _ = ctl.look_at(w.x as f64 + 0.5, w.y as f64 + 0.5, w.z as f64 + 0.5);
        let _ = ctl.use_item();
        std::thread::sleep(Duration::from_millis(180));
        if count_one(ctl, "water_bucket") < 1 {
            let _ = ctl.run_raw(&["mouse", "right", "click"]);
        }
        std::thread::sleep(Duration::from_millis(700));
    }
}

fn wait_for_nether(ctl: &dyn CtlClient, secs: u64) -> bool {
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_secs(secs) {
        if ctl
            .state()
            .map(|s| s.dimension.contains("nether"))
            .unwrap_or(false)
        {
            return true;
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    false
}

fn place_verified(ctl: &dyn CtlClient, pos: BlockPos, item: &str) -> bool {
    if ctl.block(pos).ok().as_deref() == Some(item) {
        return true;
    }
    for _ in 0..3 {
        let _ = select_item(ctl, item);
        let _ = ctl.place(pos, Some(item), false);
        std::thread::sleep(Duration::from_millis(120));
        if ctl.block(pos).ok().as_deref() == Some(item) {
            return true;
        }
    }
    false
}

/// Horizon-Native 4x5 Nether Portal builder + igniter + entry (zero Baritone).
pub fn native_build_and_enter_nether_portal(ctl: &dyn CtlClient, min_hp: f64) -> CtlResult<String> {
    if ctl.state()?.dimension.contains("nether") {
        return Ok("Already in Nether".into());
    }
    if let Ok(portals) = ctl.find_block("nether_portal", 24)
        && let Some(&p) = portals.first()
    {
        println!(
            "[Native] Entering existing nether_portal at ({},{},{})",
            p.x, p.y, p.z
        );
        let _ = native_navigate_to(ctl, p, 1, 25, min_hp);
        let _ = ctl.goto(p, 0.35, false, 6);
        if wait_for_nether(ctl, 8) {
            return Ok("Entered existing Nether Portal".into());
        }
    }
    if count_one(ctl, "obsidian") < 10 {
        return Err(CtlError(
            "Need >= 10 obsidian to build Nether Portal".into(),
        ));
    }
    if count_one(ctl, "flint_and_steel") < 1 {
        return Err(CtlError(
            "Need flint_and_steel to light Nether Portal".into(),
        ));
    }
    let st = ctl.state()?;
    let ox = st.block_pos.x + 2;
    let oy = st.block_pos.y;
    let oz = st.block_pos.z;
    let mut tools = ToolCache::sync(ctl);
    let mut world = ctl.blocks_box(
        BlockPos {
            x: ox - 1,
            y: oy - 1,
            z: oz - 2,
        },
        BlockPos {
            x: ox + 4,
            y: oy + 5,
            z: oz + 2,
        },
    )?;
    for x in ox..=(ox + 3) {
        for y in oy..=(oy + 4) {
            for z in (oz - 1)..=(oz + 1) {
                let p = BlockPos { x, y, z };
                if let Some(blk) = world.get(&p).cloned()
                    && !is_air_like(&blk)
                    && !is_passable_non_solid(&blk)
                    && blk != "obsidian"
                    && is_safe_voxel_break(&world, p)
                    && tools.break_block_fast(ctl, p, &blk)
                {
                    world.remove(&p);
                }
            }
        }
    }
    for x in ox..=(ox + 3) {
        let floor = BlockPos {
            x,
            y: oy - 1,
            z: oz,
        };
        if ctl.block(floor).map(|b| is_air_like(&b)).unwrap_or(true) {
            let _ = place_verified(ctl, floor, "cobblestone");
        }
    }
    // 10-obsidian corner-scaffolded 4x5 frame (bottom-up so every block has direct face support).
    let _ = place_verified(
        ctl,
        BlockPos {
            x: ox,
            y: oy,
            z: oz,
        },
        "cobblestone",
    );
    let _ = place_verified(
        ctl,
        BlockPos {
            x: ox + 3,
            y: oy,
            z: oz,
        },
        "cobblestone",
    );
    let frame = [
        BlockPos {
            x: ox + 1,
            y: oy,
            z: oz,
        },
        BlockPos {
            x: ox + 2,
            y: oy,
            z: oz,
        },
        BlockPos {
            x: ox,
            y: oy + 1,
            z: oz,
        },
        BlockPos {
            x: ox,
            y: oy + 2,
            z: oz,
        },
        BlockPos {
            x: ox,
            y: oy + 3,
            z: oz,
        },
        BlockPos {
            x: ox + 3,
            y: oy + 1,
            z: oz,
        },
        BlockPos {
            x: ox + 3,
            y: oy + 2,
            z: oz,
        },
        BlockPos {
            x: ox + 3,
            y: oy + 3,
            z: oz,
        },
    ];
    let mut placed = 0usize;
    for pos in frame {
        if place_verified(ctl, pos, "obsidian") {
            placed += 1;
        }
    }
    let _ = place_verified(
        ctl,
        BlockPos {
            x: ox,
            y: oy + 4,
            z: oz,
        },
        "cobblestone",
    );
    for pos in [
        BlockPos {
            x: ox + 1,
            y: oy + 4,
            z: oz,
        },
        BlockPos {
            x: ox + 2,
            y: oy + 4,
            z: oz,
        },
    ] {
        if place_verified(ctl, pos, "obsidian") {
            placed += 1;
        }
    }
    if placed < 10 {
        return Err(CtlError(format!(
            "Portal frame incomplete ({placed}/10 obsidian verified at ({ox},{oy},{oz}))"
        )));
    }
    let ignite_base = BlockPos {
        x: ox + 1,
        y: oy,
        z: oz,
    };
    let _ = select_item(ctl, "flint_and_steel");
    let _ = ctl.look_at(
        ignite_base.x as f64 + 0.5,
        ignite_base.y as f64 + 1.0,
        ignite_base.z as f64 + 0.5,
    );
    let _ = ctl.interact(ignite_base);
    std::thread::sleep(Duration::from_millis(400));
    if ctl
        .find_block("nether_portal", 10)
        .unwrap_or_default()
        .is_empty()
    {
        let _ = ctl.use_item();
        std::thread::sleep(Duration::from_millis(400));
    }
    let enter = BlockPos {
        x: ox + 1,
        y: oy + 1,
        z: oz,
    };
    let _ = ctl.goto(enter, 0.35, false, 8);
    if wait_for_nether(ctl, 8) {
        return Ok(format!(
            "Built, lit, and entered Nether Portal at ({ox},{oy},{oz})"
        ));
    }
    Err(CtlError(format!(
        "Built Nether Portal at ({ox},{oy},{oz}) but did not enter Nether yet"
    )))
}
