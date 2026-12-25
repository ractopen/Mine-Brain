//! Horizon-Native 4x5 Nether Portal builder, igniter, and dimension-entry executor.

use super::horizon_native::{ToolCache, count_items_in_inv, is_air_like, is_safe_voxel_break};
use super::horizon_path::{is_passable_non_solid, native_navigate_to};
use crate::ctl::{CtlClient, CtlError, CtlResult};
use crate::types::BlockPos;
use std::collections::HashMap;
use std::time::{Duration, Instant};

pub(super) fn box_around(
    ctl: &dyn CtlClient,
    c: BlockPos,
    rx: i32,
    ry: i32,
) -> CtlResult<HashMap<BlockPos, String>> {
    let bp = |x, y, z| BlockPos { x, y, z };
    ctl.blocks_box(
        bp(c.x - rx, (c.y - ry).max(-63), c.z - rx),
        bp(c.x + rx, (c.y + ry).min(319), c.z + rx),
    )
}

pub(super) fn is_safe_obsidian(world: &HashMap<BlockPos, String>, p: BlockPos) -> bool {
    const N6: [(i32, i32, i32); 6] = [
        (1, 0, 0),
        (-1, 0, 0),
        (0, 1, 0),
        (0, -1, 0),
        (0, 0, 1),
        (0, 0, -1),
    ];
    world.get(&p).map(String::as_str) == Some("obsidian")
        && !N6.iter().any(|&(dx, dy, dz)| {
            let nb = BlockPos {
                x: p.x + dx,
                y: p.y + dy,
                z: p.z + dz,
            };
            world.get(&nb).is_some_and(|u| u.contains("lava"))
        })
}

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

/// Detect an already-built 4x5 obsidian frame within 10 blocks so restarts ignite & enter it
/// instead of re-mining the finished frame when inventory `obsidian` dropped < 10.
pub(super) fn find_existing_unlit_frame(ctl: &dyn CtlClient) -> Option<(BlockPos, BlockPos)> {
    let cur = ctl.state().ok()?.block_pos;
    let world = box_around(ctl, cur, 10, 6).ok()?;
    let is_obs = |x, y, z| {
        world
            .get(&BlockPos { x, y, z })
            .is_some_and(|b| b == "obsidian")
    };
    for (&p, blk) in &world {
        if blk != "obsidian" {
            continue;
        }
        let (x, y, z) = (p.x, p.y, p.z);
        const REL: [(i32, i32); 9] = [
            (1, 0),
            (-1, 1),
            (-1, 2),
            (-1, 3),
            (2, 1),
            (2, 2),
            (2, 3),
            (0, 4),
            (1, 4),
        ];
        if REL.iter().all(|&(dx, dy)| is_obs(x + dx, y + dy, z)) {
            return Some((BlockPos { x, y: y + 1, z }, BlockPos { x, y, z: z - 1 }));
        }
    }
    None
}

fn ignite_and_enter_portal(
    ctl: &dyn CtlClient,
    interior: BlockPos,
    stand: BlockPos,
    min_hp: f64,
) -> CtlResult<Option<String>> {
    let _ = native_navigate_to(ctl, stand, 1, 15, min_hp);
    let _ = ctl.goto(stand, 0.45, false, 4);
    let _ = select_item(ctl, "flint_and_steel");
    // Click exact TOP ("up") face of bottom obsidian blocks to light INSIDE the 2x3 frame!
    for dx in [0, 1] {
        let bot = BlockPos {
            x: interior.x + dx,
            y: interior.y - 1,
            z: interior.z,
        };
        let (xs, ys, zs) = (bot.x.to_string(), bot.y.to_string(), bot.z.to_string());
        let _ = ctl.run_raw(&["interact", &xs, &ys, &zs, "up"]);
        std::thread::sleep(Duration::from_millis(300));
        if !ctl
            .find_block("nether_portal", 10)
            .unwrap_or_default()
            .is_empty()
        {
            break;
        }
        let _ = ctl.place(
            BlockPos {
                x: interior.x + dx,
                ..interior
            },
            Some("flint_and_steel"),
            false,
        );
        std::thread::sleep(Duration::from_millis(300));
    }
    let _ = ctl.goto(interior, 0.35, false, 8);
    if wait_for_nether(ctl, 8) {
        return Ok(Some(format!(
            "Lit and entered Nether Portal at ({},{},{})",
            interior.x, interior.y, interior.z
        )));
    }
    Ok(None)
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
    if let Some((interior, stand)) = find_existing_unlit_frame(ctl) {
        println!(
            "[Native] Found existing unlit 4x5 portal frame at ({},{},{}); igniting...",
            interior.x, interior.y, interior.z
        );
        if let Some(msg) = ignite_and_enter_portal(ctl, interior, stand, min_hp)? {
            return Ok(msg);
        }
    }
    if count_one(ctl, "obsidian") < 10 || count_one(ctl, "flint_and_steel") < 1 {
        return Err(CtlError(
            "Need >= 10 obsidian and flint_and_steel to build/light Nether Portal".into(),
        ));
    }
    let bp = |x, y, z| BlockPos { x, y, z };
    let st = ctl.state()?;
    // Orient portal plane perpendicular to player along z = oz (x in ox..=ox+3, y in oy..=oy+4)
    // so player stands in front at z = oz - 2 with unobstructed 2.0-3.5m reach to ALL 10 blocks!
    let (ox, oy, oz) = (st.block_pos.x - 1, st.block_pos.y, st.block_pos.z + 2);
    let mut tools = ToolCache::sync(ctl);
    let mut world = ctl.blocks_box(bp(ox - 1, oy - 1, oz - 3), bp(ox + 4, oy + 5, oz + 1))?;
    // Ensure solid dry floor under both portal plane and front standing gallery.
    for x in ox..=(ox + 3) {
        for z in (oz - 2)..=oz {
            let floor = bp(x, oy - 1, z);
            if world
                .get(&floor)
                .map(|b| is_air_like(b) || b.contains("lava") || b.contains("water"))
                .unwrap_or(true)
            {
                let _ = place_verified(ctl, floor, "cobblestone");
            }
        }
    }
    // Clear the 4x5x3 workspace (front gallery z=oz-2..oz-1 + portal plane z=oz).
    for z in (oz - 2)..=oz {
        for x in ox..=(ox + 3) {
            for y in oy..=(oy + 4) {
                let p = bp(x, y, z);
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
    let stand_for = |pos: BlockPos| bp(pos.x.clamp(ox + 1, ox + 2), oy, oz - 1);
    let place_front = |pos: BlockPos, item: &str| -> bool {
        let _ = ctl.goto(stand_for(pos), 0.4, false, 4);
        place_verified(ctl, pos, item)
    };
    // 10-obsidian corner-scaffolded 4x5 frame (bottom 2, left 3, right 3, top 2; corners are cobble).
    let frame = [
        bp(ox + 1, oy, oz),
        bp(ox + 2, oy, oz),
        bp(ox, oy + 1, oz),
        bp(ox, oy + 2, oz),
        bp(ox, oy + 3, oz),
        bp(ox + 3, oy + 1, oz),
        bp(ox + 3, oy + 2, oz),
        bp(ox + 3, oy + 3, oz),
        bp(ox + 1, oy + 4, oz),
        bp(ox + 2, oy + 4, oz),
    ];
    for _pass in 0..2 {
        let _ = place_front(bp(ox, oy, oz), "cobblestone");
        let _ = place_front(bp(ox + 3, oy, oz), "cobblestone");
        for &pos in &frame[..8] {
            let _ = place_front(pos, "obsidian");
        }
        // Build a 3-step cobble stair in front so eyes (oy+4.62) see top faces of pillars cleanly.
        if !frame[8..]
            .iter()
            .all(|&p| ctl.block(p).ok().as_deref() == Some("obsidian"))
        {
            for step in 0..3 {
                for h in 0..=step {
                    let _ = place_verified(ctl, bp(ox + step, oy + h, oz - 2), "cobblestone");
                }
                let _ = ctl.goto(bp(ox + step, oy + step + 1, oz - 2), 0.45, false, 4);
            }
            for &pos in &[bp(ox, oy + 4, oz), bp(ox + 3, oy + 4, oz)] {
                let _ = place_verified(ctl, pos, "cobblestone");
            }
            for &pos in &frame[8..] {
                let _ = place_verified(ctl, pos, "obsidian");
            }
        }
        if frame
            .iter()
            .all(|&p| ctl.block(p).ok().as_deref() == Some("obsidian"))
        {
            break;
        }
    }
    let placed = frame
        .iter()
        .filter(|&&p| ctl.block(p).ok().as_deref() == Some("obsidian"))
        .count();
    if placed < 10 {
        return Err(CtlError(format!(
            "Portal frame incomplete ({placed}/10 obsidian verified at ({ox},{oy},{oz}))"
        )));
    }
    // Ensure 2x3 portal interior is completely clear before igniting.
    for x in (ox + 1)..=(ox + 2) {
        for y in (oy + 1)..=(oy + 3) {
            let p = bp(x, y, oz);
            if let Ok(blk) = ctl.block(p)
                && !is_air_like(&blk)
                && blk != "nether_portal"
            {
                let _ = tools.break_block_fast(ctl, p, &blk);
            }
        }
    }
    let interior = bp(ox + 1, oy + 1, oz);
    if let Some(msg) = ignite_and_enter_portal(ctl, interior, stand_for(interior), min_hp)? {
        return Ok(msg);
    }
    Err(CtlError(format!(
        "Built Nether Portal at ({ox},{oy},{oz}) but did not enter Nether yet"
    )))
}
