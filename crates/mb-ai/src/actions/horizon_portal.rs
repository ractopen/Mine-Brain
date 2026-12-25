//! Horizon-Native obsidian casting (water bucket on lava) and 4x5 Nether Portal builder.

use super::horizon_native::{SafetyClock, ToolCache, is_air_like};
use super::horizon_path::native_navigate_to;
pub use super::horizon_portal_build::native_build_and_enter_nether_portal;
use super::horizon_portal_build::{count_one, reclaim_nearby_water, select_item};
use crate::ctl::{CtlClient, CtlError, CtlResult};
use crate::types::BlockPos;
use std::collections::HashSet;
use std::time::{Duration, Instant};

/// Scan a single `31x25x31` raw `blocks` box (<= 24,025 blocks in 1 RPC) for exact `[level=0]`
/// fluid source blocks so `find-block`'s top-16 truncation never hides upstream sources behind
/// flowing `level=1..7` water/lava.
pub(super) fn find_fluid_sources(
    ctl: &dyn CtlClient,
    center: BlockPos,
    fluid: &str,
) -> Vec<BlockPos> {
    let want = format!("minecraft:{fluid}[level=0]");
    let scan = |c: BlockPos, rx: i32, ry: i32| -> Vec<BlockPos> {
        let args = [
            "blocks".to_string(),
            (c.x - rx).to_string(),
            (c.y - ry).max(-63).to_string(),
            (c.z - rx).to_string(),
            (c.x + rx).to_string(),
            (c.y + ry).min(319).to_string(),
            (c.z + rx).to_string(),
        ];
        let refs: Vec<&str> = args.iter().map(String::as_str).collect();
        let Ok(v) = ctl.run_raw(&refs) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        if let Some(arr) = v.get("blocks").and_then(|x| x.as_array()) {
            for row in arr {
                let Some(a) = row.as_array() else { continue };
                if a.len() >= 4
                    && a[3].as_str() == Some(want.as_str())
                    && let (Some(x), Some(y), Some(z)) =
                        (a[0].as_i64(), a[1].as_i64(), a[2].as_i64())
                {
                    out.push(BlockPos {
                        x: x as i32,
                        y: y as i32,
                        z: z as i32,
                    });
                }
            }
        }
        out.sort_by_key(|p| (center.dist2(*p) * 10.0) as i64);
        out
    };
    let mut hits = scan(center, 15, 12);
    if hits.is_empty()
        && let Ok(far) = ctl.find_block(fluid, 48)
        && let Some(&first) = far.first()
    {
        hits = scan(first, 12, 10);
    }
    hits
}

fn ensure_water_bucket(ctl: &dyn CtlClient, min_hp: f64) -> CtlResult<bool> {
    if count_one(ctl, "water_bucket") >= 1 {
        return Ok(true);
    }
    if count_one(ctl, "bucket") < 1 {
        return Ok(false);
    }
    let cur = ctl.state()?.block_pos;
    let sources = find_fluid_sources(ctl, cur, "water");
    for w in sources.into_iter().take(6) {
        println!(
            "[Native] Fetching water_bucket from source ({},{},{})",
            w.x, w.y, w.z
        );
        if !native_navigate_to(ctl, w, 2, 30, min_hp)? {
            continue;
        }
        // Peel any single solid wall block directly between player and water source.
        if let Ok(st) = ctl.state() {
            let mid = BlockPos {
                x: (st.block_pos.x + w.x) / 2,
                y: st.block_pos.y,
                z: (st.block_pos.z + w.z) / 2,
            };
            if mid != w
                && mid != st.block_pos
                && let Ok(blk) = ctl.block(mid)
                && !is_air_like(&blk)
                && blk != "water"
                && blk != "lava"
            {
                let mut tools = ToolCache::sync(ctl);
                let _ = tools.break_block_fast(ctl, mid, &blk);
            }
        }
        if !select_item(ctl, "bucket")? {
            return Ok(false);
        }
        let _ = ctl.look_at(w.x as f64 + 0.5, w.y as f64 + 0.5, w.z as f64 + 0.5);
        for attempt in 0..3 {
            match attempt {
                0 => {
                    let _ = ctl.use_item();
                }
                1 => {
                    let _ = ctl.run_raw(&["mouse", "right", "click"]);
                }
                _ => {
                    let _ = ctl.interact(w);
                }
            }
            std::thread::sleep(Duration::from_millis(180));
            if count_one(ctl, "water_bucket") >= 1 {
                return Ok(true);
            }
        }
    }
    Ok(count_one(ctl, "water_bucket") >= 1)
}

fn mine_nearby_obsidian(
    ctl: &dyn CtlClient,
    target_count: i32,
    min_hp: f64,
) -> CtlResult<(bool, i32)> {
    // Keep >= 6 free inventory slots (throws excess cobble/junk cleanly) before mining obsidian!
    let _ = super::inventory_prune::prune_inventory_clutter(ctl, 6);
    // Re-scoop our poured water source first so water stops pushing/slowing us while mining.
    reclaim_nearby_water(ctl);
    let st = ctl.state()?;
    let min_b = BlockPos {
        x: st.block_pos.x - 5,
        y: st.block_pos.y - 3,
        z: st.block_pos.z - 5,
    };
    let max_b = BlockPos {
        x: st.block_pos.x + 5,
        y: st.block_pos.y + 3,
        z: st.block_pos.z + 5,
    };
    let world = ctl.blocks_box(min_b, max_b)?;
    // Check ALL 6 neighbors for lava so breaking edge obsidian never floods lava onto the player.
    let mut obs: Vec<(f64, BlockPos)> = world
        .iter()
        .filter(|(p, b)| {
            b.as_str() == "obsidian"
                && p.y <= st.block_pos.y
                && ![
                    (1, 0, 0),
                    (-1, 0, 0),
                    (0, 1, 0),
                    (0, -1, 0),
                    (0, 0, 1),
                    (0, 0, -1),
                ]
                .iter()
                .any(|&(dx, dy, dz)| {
                    let nb = BlockPos {
                        x: p.x + dx,
                        y: p.y + dy,
                        z: p.z + dz,
                    };
                    world.get(&nb).map(|u| u.contains("lava")).unwrap_or(false)
                })
        })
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
        if cur.dist2(pos) > 12.0 && ctl.goto(pos, 1.8, false, 5).is_err() {
            continue;
        }
        let _ = ctl.select("diamond_pickaxe");
        let (xs, ys, zs) = (pos.x.to_string(), pos.y.to_string(), pos.z.to_string());
        if ctl
            .run_raw(&["break", &xs, &ys, &zs, "--timeout", "18"])
            .is_ok()
        {
            mined += 1;
            // Walk directly over the broken obsidian block instead of `collect(6)` so we never re-pick thrown junk!
            let _ = ctl.goto(pos, 0.5, false, 4);
        }
    }
    Ok((count_one(ctl, "obsidian") >= target_count, mined))
}

fn find_lava_pour_spot(
    ctl: &dyn CtlClient,
    bad: &HashSet<BlockPos>,
) -> CtlResult<Option<(BlockPos, BlockPos)>> {
    let bp = |x, y, z| BlockPos { x, y, z };
    let cur = ctl.state()?.block_pos;
    let mut lavas = find_fluid_sources(ctl, cur, "lava");
    lavas.retain(|p| !bad.contains(p));
    let box_w = ctl.blocks_box(
        bp(cur.x - 16, (cur.y - 13).max(-63), cur.z - 16),
        bp(cur.x + 16, (cur.y + 13).min(319), cur.z + 16),
    )?;
    let is_fluid = |p: BlockPos| {
        box_w
            .get(&p)
            .map(|b| b.contains("lava") || b.contains("water"))
            .unwrap_or(false)
    };
    for require_air_above in [true, false] {
        for &lpos in lavas.iter().take(200) {
            let above = bp(lpos.x, lpos.y + 1, lpos.z);
            let above_ok = if require_air_above {
                box_w.get(&above).map(|b| is_air_like(b)).unwrap_or(true)
            } else {
                !is_fluid(above)
            };
            if !above_ok {
                continue;
            }
            for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                let edge = bp(lpos.x + dx, lpos.y, lpos.z + dz);
                let stand = bp(edge.x, edge.y + 1, edge.z);
                let head = bp(edge.x, edge.y + 2, edge.z);
                let edge_solid = box_w
                    .get(&edge)
                    .map(|b| !is_air_like(b) && !b.contains("lava") && !b.contains("water"))
                    .unwrap_or(false);
                if edge_solid && !is_fluid(stand) && !is_fluid(head) {
                    return Ok(Some((lpos, stand)));
                }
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
    if !ctl
        .find_block("nether_portal", 24)
        .unwrap_or_default()
        .is_empty()
        || super::horizon_portal_build::find_existing_unlit_frame(ctl).is_some()
    {
        println!("[Native] Existing 4x5 portal frame found nearby; skipping obsidian mining.");
        return Ok(true);
    }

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
            std::thread::sleep(Duration::from_millis(250));
            if count_one(ctl, "water_bucket") >= 1 {
                let _ = ctl.run_raw(&["mouse", "right", "click"]);
            }
            std::thread::sleep(Duration::from_millis(900));
        }
        // Re-scoop water BEFORE mining obsidian so water stops pushing us & we mine dry at full speed.
        reclaim_nearby_water(ctl);
        let (met3, mined3) = mine_nearby_obsidian(ctl, target_count, min_hp)?;
        if met3 {
            return Ok(true);
        }
        if mined3 == 0 {
            bad_lava.insert(lpos);
        }
    }
    Ok(count_one(ctl, "obsidian") >= target_count)
}
