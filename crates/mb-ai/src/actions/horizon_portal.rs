//! Horizon-Native obsidian casting (water bucket on lava) and 4x5 Nether Portal builder.

use super::horizon_native::{SafetyClock, count_items_in_inv, is_air_like};
use super::horizon_path::native_navigate_to;
pub use super::horizon_portal_build::native_build_and_enter_nether_portal;
use crate::ctl::{CtlClient, CtlError, CtlResult};
use crate::types::BlockPos;
use std::collections::HashSet;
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

fn is_fluid_source(ctl: &dyn CtlClient, pos: BlockPos, fluid: &str) -> bool {
    let (xs, ys, zs) = (pos.x.to_string(), pos.y.to_string(), pos.z.to_string());
    let Ok(v) = ctl.run_raw(&["block", &xs, &ys, &zs]) else {
        return false;
    };
    v.get("state")
        .and_then(|s| s.as_str())
        .map(|s| s == format!("minecraft:{fluid}[level=0]"))
        .unwrap_or(false)
}

fn ensure_water_bucket(ctl: &dyn CtlClient, min_hp: f64) -> CtlResult<bool> {
    if count_one(ctl, "water_bucket") >= 1 {
        return Ok(true);
    }
    if count_one(ctl, "bucket") < 1 {
        return Ok(false);
    }
    let cur = ctl.state()?.block_pos;
    let mut waters = ctl.find_block("water", 48).unwrap_or_default();
    waters.sort_by_key(|p| (cur.dist2(*p) * 10.0) as i64);
    let sources: Vec<BlockPos> = waters
        .into_iter()
        .take(64)
        .filter(|&p| is_fluid_source(ctl, p, "water"))
        .take(6)
        .collect();
    for w in sources {
        println!(
            "[Native] Fetching water_bucket from source ({},{},{})",
            w.x, w.y, w.z
        );
        if !native_navigate_to(ctl, w, 2, 30, min_hp)? {
            continue;
        }
        if !select_item(ctl, "bucket")? {
            return Ok(false);
        }
        let _ = ctl.look_at(w.x as f64 + 0.5, w.y as f64 + 0.5, w.z as f64 + 0.5);
        let _ = ctl.use_item();
        std::thread::sleep(Duration::from_millis(200));
        if count_one(ctl, "water_bucket") >= 1 {
            return Ok(true);
        }
        let _ = ctl.interact(w);
        std::thread::sleep(Duration::from_millis(200));
        if count_one(ctl, "water_bucket") >= 1 {
            return Ok(true);
        }
    }
    Ok(count_one(ctl, "water_bucket") >= 1)
}

fn mine_nearby_obsidian(
    ctl: &dyn CtlClient,
    target_count: i32,
    min_hp: f64,
) -> CtlResult<(bool, i32)> {
    let st = ctl.state()?;
    let min_b = BlockPos {
        x: st.block_pos.x - 5,
        y: st.block_pos.y - 2,
        z: st.block_pos.z - 5,
    };
    let max_b = BlockPos {
        x: st.block_pos.x + 5,
        y: st.block_pos.y + 3,
        z: st.block_pos.z + 5,
    };
    let world = ctl.blocks_box(min_b, max_b)?;
    let mut obs: Vec<(f64, BlockPos)> = world
        .iter()
        .filter(|(_, b)| b.as_str() == "obsidian")
        .map(|(p, _)| (st.block_pos.dist2(*p), *p))
        .collect();
    if obs.is_empty() {
        return Ok((count_one(ctl, "obsidian") >= target_count, 0));
    }
    obs.sort_by(|a, b| a.0.total_cmp(&b.0));
    if !select_item(ctl, "diamond_pickaxe")? {
        return Err(CtlError("Need diamond_pickaxe to mine obsidian".into()));
    }
    let mut safety = SafetyClock::new(2000);
    let mut mined = 0i32;
    for (_, pos) in obs {
        if count_one(ctl, "obsidian") >= target_count {
            break;
        }
        safety.tick(ctl, min_hp, false)?;
        let cur = ctl.state()?.block_pos;
        if cur.dist2(pos) > 16.0 && ctl.goto(pos, 2.0, false, 5).is_err() {
            continue;
        }
        let _ = ctl.select("diamond_pickaxe");
        if ctl.break_block(pos).is_ok() {
            mined += 1;
            let _ = ctl.collect(6);
        }
    }
    Ok((count_one(ctl, "obsidian") >= target_count, mined))
}

fn find_lava_pour_spot(
    ctl: &dyn CtlClient,
    bad: &HashSet<BlockPos>,
) -> CtlResult<Option<(BlockPos, BlockPos)>> {
    let cur = ctl.state()?.block_pos;
    let mut lavas = ctl.find_block("lava", 48).unwrap_or_default();
    lavas.retain(|p| !bad.contains(p));
    lavas.sort_by_key(|p| (cur.dist2(*p) * 10.0) as i64);
    for lpos in lavas.into_iter().take(24) {
        if !is_fluid_source(ctl, lpos, "lava") {
            continue;
        }
        let min_b = BlockPos {
            x: lpos.x - 2,
            y: lpos.y - 1,
            z: lpos.z - 2,
        };
        let max_b = BlockPos {
            x: lpos.x + 2,
            y: lpos.y + 3,
            z: lpos.z + 2,
        };
        let Ok(box_w) = ctl.blocks_box(min_b, max_b) else {
            continue;
        };
        let above_lava = box_w
            .get(&BlockPos {
                y: lpos.y + 1,
                ..lpos
            })
            .map(|b| is_air_like(b))
            .unwrap_or(false);
        if !above_lava {
            continue;
        }
        for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            let edge = BlockPos {
                x: lpos.x + dx,
                y: lpos.y,
                z: lpos.z + dz,
            };
            let stand = BlockPos {
                y: lpos.y + 1,
                ..edge
            };
            let head = BlockPos {
                y: lpos.y + 2,
                ..edge
            };
            let edge_solid = box_w
                .get(&edge)
                .map(|b| !is_air_like(b) && b != "lava" && b != "flowing_lava")
                .unwrap_or(false);
            let stand_air = box_w.get(&stand).map(|b| is_air_like(b)).unwrap_or(false);
            let head_air = box_w.get(&head).map(|b| is_air_like(b)).unwrap_or(false);
            if edge_solid && stand_air && head_air {
                return Ok(Some((lpos, stand)));
            }
        }
    }
    Ok(None)
}

/// Horizon-Native obsidian gatherer: mines natural obsidian first, or fetches a `water_bucket`,
/// pours water over the nearest lava pool to cast obsidian safely, and mines with `diamond_pickaxe`.
pub fn native_gather_obsidian(
    ctl: &dyn CtlClient,
    target_count: i32,
    timeout_s: u64,
    min_hp: f64,
) -> CtlResult<bool> {
    let start = Instant::now();
    let deadline = Duration::from_secs(timeout_s.max(60));
    let mut bad_lava: HashSet<BlockPos> = HashSet::new();
    let mut bad_obs: HashSet<BlockPos> = HashSet::new();
    println!("[Native] Horizon-Native obsidian gather (target >= {target_count})");

    while start.elapsed() < deadline {
        if count_one(ctl, "obsidian") >= target_count {
            return Ok(true);
        }
        let (met, _) = mine_nearby_obsidian(ctl, target_count, min_hp)?;
        if met {
            return Ok(true);
        }
        let cur = ctl.state()?.block_pos;
        let mut found_obs = ctl.find_block("obsidian", 48).unwrap_or_default();
        found_obs.retain(|p| !bad_obs.contains(p));
        found_obs.sort_by_key(|p| (cur.dist2(*p) * 10.0) as i64);
        if let Some(&opos) = found_obs.first() {
            println!(
                "[Native] Navigating to obsidian at ({},{},{})",
                opos.x, opos.y, opos.z
            );
            let nav_ok = native_navigate_to(ctl, opos, 2, 28, min_hp)?;
            let (met2, mined2) = mine_nearby_obsidian(ctl, target_count, min_hp)?;
            if met2 {
                return Ok(true);
            }
            if !nav_ok || mined2 == 0 {
                bad_obs.insert(opos);
            }
            continue;
        }
        if !ensure_water_bucket(ctl, min_hp)? {
            return Err(CtlError(
                "No obsidian nearby and could not fill water_bucket".into(),
            ));
        }
        let Some((lpos, stand)) = find_lava_pour_spot(ctl, &bad_lava)? else {
            return Err(CtlError(
                "No accessible lava pool found to cast obsidian".into(),
            ));
        };
        println!(
            "[Native] Casting obsidian with water_bucket at lava ({},{},{})",
            lpos.x, lpos.y, lpos.z
        );
        if !native_navigate_to(ctl, stand, 1, 30, min_hp)? {
            bad_lava.insert(lpos);
            continue;
        }
        let pour_at = BlockPos {
            y: stand.y - 1,
            ..stand
        };
        if select_item(ctl, "water_bucket")? {
            let _ = ctl.look_at(
                pour_at.x as f64 + 0.5,
                pour_at.y as f64 + 1.0,
                pour_at.z as f64 + 0.5,
            );
            let _ = ctl.use_item();
            std::thread::sleep(Duration::from_millis(800));
        }
        let (met3, mined3) = mine_nearby_obsidian(ctl, target_count, min_hp)?;
        // Reclaim water bucket after casting/mining so we keep water_bucket for the Nether/End.
        if count_one(ctl, "bucket") >= 1 && select_item(ctl, "bucket")? {
            let _ = ctl.look_at(
                stand.x as f64 + 0.5,
                stand.y as f64 + 0.5,
                stand.z as f64 + 0.5,
            );
            let _ = ctl.use_item();
        }
        if met3 {
            return Ok(true);
        }
        if mined3 == 0 {
            bad_lava.insert(lpos);
        }
    }
    Ok(count_one(ctl, "obsidian") >= target_count)
}
