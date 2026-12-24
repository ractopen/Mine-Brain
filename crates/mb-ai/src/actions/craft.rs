//! Verified Horizon crafting (2x2 inventory `100..103` + 3x3 table `100..108` -> `200`) and furnace smelting (`300`/`301`/`302`).

use crate::ctl::{CtlClient, CtlError, CtlResult};
use crate::types::BlockPos;
use std::time::Duration;

const PLANKS: &[&str] = &[
    "oak_planks",
    "birch_planks",
    "spruce_planks",
    "jungle_planks",
    "acacia_planks",
    "dark_oak_planks",
    "cherry_planks",
    "mangrove_planks",
    "pale_oak_planks",
    "poplar_planks",
];

const LOGS: &[&str] = &[
    "oak_log",
    "birch_log",
    "spruce_log",
    "jungle_log",
    "acacia_log",
    "dark_oak_log",
    "cherry_log",
    "mangrove_log",
    "pale_oak_log",
    "poplar_log",
];

const STONE_MATS: &[&str] = &["cobblestone", "cobbled_deepslate", "blackstone"];
const WOOLS: &[&str] = &[
    "white_wool",
    "light_gray_wool",
    "gray_wool",
    "black_wool",
    "brown_wool",
    "pink_wool",
];
const FUELS: &[&str] = &[
    "coal",
    "charcoal",
    "oak_planks",
    "birch_planks",
    "spruce_planks",
    "stick",
];

fn wait_for_screen_open(ctl: &dyn CtlClient) -> CtlResult<()> {
    for _ in 0..20 {
        let sc = ctl.screen().unwrap_or_else(|_| "playing".into());
        if sc != "playing" {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(75));
    }
    Err(CtlError(
        "Timed out waiting for container/crafting screen to open".into(),
    ))
}

fn find_slot_matching(
    ctl: &dyn CtlClient,
    candidates: &[&str],
    min_count: i32,
) -> CtlResult<Option<i32>> {
    let (slots, _, _) = ctl.inventory()?;
    for cand in candidates {
        if let Some(hit) = slots
            .iter()
            .find(|s| (0..=35).contains(&s.slot) && s.item == *cand && s.count >= min_count)
        {
            return Ok(Some(hit.slot));
        }
    }
    Ok(None)
}

/// Count total items across inventory (`0..35`) matching any candidate name.
fn total_matching(ctl: &dyn CtlClient, candidates: &[&str]) -> CtlResult<i32> {
    let (slots, _, _) = ctl.inventory()?;
    Ok(slots
        .iter()
        .filter(|s| (0..=35).contains(&s.slot) && candidates.iter().any(|c| *c == s.item))
        .map(|s| s.count)
        .sum())
}

/// Place one item from inventory into each specified grid slot using `click_slot` right-click placement.
/// Supports mixed stacks (e.g. `4 birch_planks + 2 oak_planks` for a 6-plank `shield`).
fn fill_grid(ctl: &dyn CtlClient, recipe: &[(i32, &[&str])], shift_take: bool) -> CtlResult<()> {
    // Group grid slots by ingredient slice pointer/first item so we only pick up each stack once when possible.
    let mut groups: Vec<(&[&str], Vec<i32>)> = Vec::new();
    for &(gslot, cands) in recipe {
        if let Some(existing) = groups.iter_mut().find(|(c, _)| *c == cands) {
            existing.1.push(gslot);
        } else {
            groups.push((cands, vec![gslot]));
        }
    }

    // Pre-check total count across all matching slots before touching the grid.
    for (cands, gslots) in &groups {
        if total_matching(ctl, cands)? < gslots.len() as i32 {
            let _ = ctl.close_screen();
            return Err(CtlError(format!(
                "Need >= {} of {:?} to craft",
                gslots.len(),
                cands
            )));
        }
    }

    for (cands, gslots) in groups {
        if let Some(src) = find_slot_matching(ctl, cands, gslots.len() as i32)? {
            ctl.click_slot(src, false, false)?;
            for g in gslots {
                ctl.click_slot(g, true, false)?;
            }
            ctl.click_slot(src, false, false)?;
        } else {
            // Pull across multiple matching stacks (e.g. mixed plank types).
            for g in gslots {
                let Some(src) = find_slot_matching(ctl, cands, 1)? else {
                    let _ = ctl.close_screen();
                    return Err(CtlError(format!("Missing ingredient from {:?}", cands)));
                };
                ctl.click_slot(src, false, false)?;
                ctl.click_slot(g, true, false)?;
                ctl.click_slot(src, false, false)?;
            }
        }
    }

    std::thread::sleep(Duration::from_millis(120));
    ctl.click_slot(200, false, shift_take)?;
    std::thread::sleep(Duration::from_millis(120));
    Ok(())
}

fn ensure_playing(ctl: &dyn CtlClient) {
    if let Ok(sc) = ctl.screen()
        && sc != "playing"
    {
        let _ = ctl.close_screen();
        std::thread::sleep(Duration::from_millis(120));
    }
}

/// Craft a 2x2 inventory recipe (`planks`, `sticks`, `crafting_table`, `torch`, `flint_and_steel`, `blaze_powder`, `ender_eye`).
pub fn craft_2x2(ctl: &dyn CtlClient, recipe_name: &str) -> CtlResult<String> {
    let recipe: Vec<(i32, &[&str])> = match recipe_name {
        "planks" => vec![(100, LOGS)],
        "sticks" | "stick" => vec![(100, PLANKS), (102, PLANKS)],
        "crafting_table" => vec![(100, PLANKS), (101, PLANKS), (102, PLANKS), (103, PLANKS)],
        "torch" => vec![(100, &["coal", "charcoal"]), (102, &["stick"])],
        "flint_and_steel" => vec![(100, &["iron_ingot"]), (103, &["flint"])],
        "blaze_powder" => vec![(100, &["blaze_rod"])],
        "ender_eye" | "eye_of_ender" => vec![(100, &["ender_pearl"]), (101, &["blaze_powder"])],
        _ => return Err(CtlError(format!("Unknown 2x2 recipe '{recipe_name}'"))),
    };

    // Auto-convert logs -> planks in 2x2 if recipe needs planks and we have raw logs in inventory!
    let needs_planks = recipe.iter().filter(|(_, c)| *c == PLANKS).count() as i32;
    if needs_planks > 0
        && total_matching(ctl, PLANKS)? < needs_planks
        && total_matching(ctl, LOGS)? > 0
    {
        while total_matching(ctl, PLANKS)? < needs_planks && total_matching(ctl, LOGS)? > 0 {
            let _ = craft_2x2(ctl, "planks");
        }
    }

    ensure_playing(ctl);
    ctl.open_inventory()?;
    std::thread::sleep(Duration::from_millis(120));
    let res = fill_grid(ctl, &recipe, true);
    let _ = ctl.close_screen();
    res?;
    Ok(format!("Crafted {recipe_name} (2x2)"))
}

/// Move `item` from main inventory (`9..35`) into hotbar slot `8` if it is not already on the hotbar (`0..8`).
fn ensure_in_hotbar(ctl: &dyn CtlClient, item: &str) -> CtlResult<()> {
    let (slots, _, _) = ctl.inventory()?;
    if slots
        .iter()
        .any(|s| (0..=8).contains(&s.slot) && s.item == item)
    {
        return Ok(());
    }
    let Some(hit) = slots
        .iter()
        .find(|s| (9..=35).contains(&s.slot) && s.item == item)
    else {
        return Err(CtlError(format!("No {item} in inventory")));
    };
    let src = hit.slot;
    let dst = (0..=8)
        .find(|&h| !slots.iter().any(|s| s.slot == h))
        .unwrap_or(8);
    let dst_occupied = slots.iter().any(|s| s.slot == dst);
    ensure_playing(ctl);
    ctl.open_inventory()?;
    std::thread::sleep(Duration::from_millis(120));
    ctl.click_slot(src, false, false)?;
    ctl.click_slot(dst, false, false)?;
    if dst_occupied {
        ctl.click_slot(src, false, false)?;
    }
    std::thread::sleep(Duration::from_millis(120));
    let _ = ctl.close_screen();
    Ok(())
}

/// Count total plank-equivalents in inventory (`logs * 4 + planks`).
pub fn wood_plank_equivalents(ctl: &dyn CtlClient) -> i32 {
    let Ok((slots, _, _)) = ctl.inventory() else {
        return 0;
    };
    let mut total = 0;
    for s in &slots {
        if LOGS.contains(&s.item.as_str()) {
            total += s.count * 4;
        } else if PLANKS.contains(&s.item.as_str()) {
            total += s.count;
        }
    }
    total
}

/// Break and collect a temporary `crafting_table` or `furnace` after use when supplies are low.
pub fn pickup_station(ctl: &dyn CtlClient, pos: BlockPos, station: &str) {
    let tool_type = if station == "furnace" {
        "pickaxe"
    } else {
        "axe"
    };
    if let Ok((slots, _, _)) = ctl.inventory()
        && let Some(tool) = crate::tools::pick_best_tool_in_hotbar(&slots, tool_type)
    {
        let _ = ctl.select(tool);
    }
    if ctl.break_block(pos).is_ok() {
        let _ = ctl.collect(6);
    }
}

/// Check whether a station block position has water directly on top or at player standing level.
fn is_station_dry(ctl: &dyn CtlClient, pos: BlockPos) -> bool {
    let above = ctl
        .block(BlockPos {
            x: pos.x,
            y: pos.y + 1,
            z: pos.z,
        })
        .unwrap_or_default();
    if above == "water" || above == "flowing_water" {
        return false;
    }
    // Check if at least one adjacent horizontal standing spot is dry.
    [(1, 0, 0), (-1, 0, 0), (0, 0, 1), (0, 0, -1)]
        .iter()
        .any(|(dx, dy, dz)| {
            let b = ctl
                .block(BlockPos {
                    x: pos.x + dx,
                    y: pos.y + dy,
                    z: pos.z + dz,
                })
                .unwrap_or_default();
            b != "water" && b != "flowing_water"
        })
}

/// Cost-benefit max distance (blocks) to walk to an existing placed station instead of crafting/placing one here.
/// Compares travel time (~d / 4.3 s) against crafting/placing cost (~1.5 s) weighted by resource scarcity.
pub fn max_station_reuse_distance(
    station: &str,
    has_station_in_inv: bool,
    wood_planks: i32,
    stone_count: i32,
) -> f64 {
    if has_station_in_inv {
        // Placing a station we already hold takes ~0.5s; only walk if one is right next to us.
        return 6.0;
    }
    match station {
        "crafting_table" => {
            if wood_planks >= 16 {
                10.0 // Abundant wood: crafting right here (~1.5s) beats a >10m detour.
            } else if wood_planks >= 4 {
                16.0 // Moderate wood: worth a short walk to avoid burning 4 planks.
            } else {
                28.0 // Low/zero wood: saves chopping a tree.
            }
        }
        "furnace" => {
            if stone_count >= 24 {
                12.0 // Abundant cobble: craft locally if farther than 12m.
            } else {
                28.0 // Conserve cobble.
            }
        }
        _ => 12.0,
    }
}

/// Ensure a `crafting_table` or `furnace` is within reach using cost-benefit distance budgeting:
/// 1. Compute `max_dist` from current inventory abundance (if we have abundant wood/stone or already hold
///    the station, don't waste time walking far — craft/place right here instead!).
/// 2. Scan within `max_dist` for an existing DRY station and walk/pathfind to it only if faster.
/// 3. Otherwise craft & place a new station on dry ground.
///
/// Returns `(pos, placed_new)`.
pub fn ensure_station(ctl: &dyn CtlClient, station: &str) -> CtlResult<(BlockPos, bool)> {
    let cur_pos = ctl
        .state()
        .map(|s| s.block_pos)
        .unwrap_or(BlockPos { x: 0, y: 64, z: 0 });
    let has_in_inv = ctl
        .inventory()
        .map(|(slots, _, _)| slots.iter().any(|s| s.item == station && s.count > 0))
        .unwrap_or(false);
    let wood_planks = wood_plank_equivalents(ctl);
    let stone_count = total_matching(ctl, STONE_MATS).unwrap_or(0);
    let max_dist = max_station_reuse_distance(station, has_in_inv, wood_planks, stone_count);
    let scan_radius = (max_dist.ceil() as i32).clamp(6, 28);

    if let Ok(mut found) = ctl.find_block(station, scan_radius) {
        // Keep only dry stations within our cost-benefit distance budget.
        found.retain(|p| cur_pos.dist2(*p).sqrt() <= max_dist && is_station_dry(ctl, *p));
        if !found.is_empty() {
            found.sort_by_key(|p| (cur_pos.dist2(*p) * 10.0) as i64);
            for &pos in found.iter().take(2) {
                let dist = cur_pos.dist2(pos).sqrt();
                let _ = ctl.goto(pos, 2.5, false, 10);
                if let Ok(st) = ctl.state()
                    && st.block_pos.dist2(pos).sqrt() <= 4.2
                {
                    return Ok((pos, false));
                }
                // Terrain/ledge blocked straight-line goto: use Baritone pathfinding only if still within budget.
                if dist <= max_dist {
                    let b = crate::baritone::BaritoneClient::default();
                    let _ = b.goto_xyz(ctl, pos);
                    let wait_res = b.wait_while(ctl, 15, 500, 6.0, |c| {
                        let st = c.state()?;
                        Ok(st.block_pos.dist2(pos).sqrt() <= 4.0)
                    });
                    let _ = b.stop(ctl);
                    if wait_res.is_ok() {
                        return Ok((pos, false));
                    }
                    if let Ok(st) = ctl.state()
                        && st.block_pos.dist2(pos).sqrt() <= 4.2
                    {
                        return Ok((pos, false));
                    }
                }
            }
        }
    }
    if ensure_in_hotbar(ctl, station).is_err() {
        if station == "crafting_table" {
            if find_slot_matching(ctl, PLANKS, 4)?.is_none()
                && find_slot_matching(ctl, LOGS, 1)?.is_some()
            {
                let _ = craft_2x2(ctl, "planks");
            }
            let _ = craft_2x2(ctl, "crafting_table");
            let _ = ensure_in_hotbar(ctl, station);
        } else if station == "furnace" && total_matching(ctl, STONE_MATS)? >= 8 {
            let _ = craft_3x3(ctl, "furnace");
            let _ = ensure_in_hotbar(ctl, station);
        }
    }
    let st = ctl.state()?;
    let mut candidates = Vec::new();
    for dy in [0_i32, 1, -1] {
        for dx in -2_i32..=2 {
            for dz in -2_i32..=2 {
                if dx == 0 && dz == 0 && (dy == 0 || dy == 1) {
                    continue;
                }
                if dx.abs() + dz.abs() > 3 {
                    continue;
                }
                candidates.push(BlockPos {
                    x: st.block_pos.x + dx,
                    y: st.block_pos.y + dy,
                    z: st.block_pos.z + dz,
                });
            }
        }
    }
    // Prefer dry, well-supported air spots (never place a station submerged or with water above our head).
    for pos in &candidates {
        let blk = ctl.block(*pos).unwrap_or_default();
        let above = ctl
            .block(BlockPos {
                x: pos.x,
                y: pos.y + 1,
                z: pos.z,
            })
            .unwrap_or_default();
        if above == "water" || above == "flowing_water" {
            continue;
        }
        if matches!(
            blk.as_str(),
            "air"
                | "cave_air"
                | "short_grass"
                | "tall_grass"
                | "fern"
                | "leaf_litter"
                | "snow"
                | "dead_bush"
        ) && ctl.place(*pos, Some(station), false).is_ok()
        {
            std::thread::sleep(Duration::from_millis(150));
            return Ok((*pos, true));
        }
    }
    // Fallback: clear one adjacent dry block (never break into water — mining underwater is 5x-25x slower and floods the pocket!).
    let slots = ctl.inventory().ok().map(|(s, _, _)| s).unwrap_or_default();
    let pick_opt = crate::tools::pick_best_tool_in_hotbar(&slots, "pickaxe").map(str::to_string);
    let foot_blk = ctl.block(st.block_pos).unwrap_or_default();
    let head_blk = ctl
        .block(BlockPos {
            x: st.block_pos.x,
            y: st.block_pos.y + 1,
            z: st.block_pos.z,
        })
        .unwrap_or_default();
    let submerged = foot_blk == "water"
        || foot_blk == "flowing_water"
        || head_blk == "water"
        || head_blk == "flowing_water";
    for (dx, dy, dz) in [(1, 0, 0), (-1, 0, 0), (0, 0, 1), (0, 0, -1)] {
        if submerged {
            break;
        }
        let pos = BlockPos {
            x: st.block_pos.x + dx,
            y: st.block_pos.y + dy,
            z: st.block_pos.z + dz,
        };
        let blk = ctl.block(pos).unwrap_or_default();
        let adj_water = [(1, 0, 0), (-1, 0, 0), (0, 1, 0), (0, 0, 1), (0, 0, -1)]
            .iter()
            .any(|(nx, ny, nz)| {
                let nb = ctl
                    .block(BlockPos {
                        x: pos.x + nx,
                        y: pos.y + ny,
                        z: pos.z + nz,
                    })
                    .unwrap_or_default();
                nb == "water" || nb == "flowing_water"
            });
        if adj_water {
            continue;
        }
        let is_soft = blk.ends_with("_leaves")
            || matches!(
                blk.as_str(),
                "dirt" | "grass_block" | "sand" | "gravel" | "netherrack"
            );
        let is_stone = matches!(
            blk.as_str(),
            "stone" | "deepslate" | "andesite" | "diorite" | "granite" | "tuff" | "cobblestone"
        );
        if is_soft || (is_stone && pick_opt.is_some()) {
            if is_stone && let Some(ref p) = pick_opt {
                let _ = ctl.select(p);
            }
            if ctl.break_block(pos).is_ok() {
                let _ = ensure_in_hotbar(ctl, station);
                if ctl.place(pos, Some(station), false).is_ok() {
                    std::thread::sleep(Duration::from_millis(150));
                    return Ok((pos, true));
                }
            }
        }
    }
    Err(CtlError(format!("Could not find or place {station}")))
}

/// Craft a 3x3 `crafting_table` recipe.
pub fn craft_3x3(ctl: &dyn CtlClient, recipe_name: &str) -> CtlResult<String> {
    let recipe: Vec<(i32, &[&str])> = match recipe_name {
        "wooden_pickaxe" => vec![
            (100, PLANKS),
            (101, PLANKS),
            (102, PLANKS),
            (104, &["stick"]),
            (107, &["stick"]),
        ],
        "stone_pickaxe" => vec![
            (100, STONE_MATS),
            (101, STONE_MATS),
            (102, STONE_MATS),
            (104, &["stick"]),
            (107, &["stick"]),
        ],
        "stone_axe" => vec![
            (100, STONE_MATS),
            (101, STONE_MATS),
            (103, STONE_MATS),
            (104, &["stick"]),
            (107, &["stick"]),
        ],
        "stone_sword" => vec![(101, STONE_MATS), (104, STONE_MATS), (107, &["stick"])],
        "furnace" => vec![
            (100, STONE_MATS),
            (101, STONE_MATS),
            (102, STONE_MATS),
            (103, STONE_MATS),
            (105, STONE_MATS),
            (106, STONE_MATS),
            (107, STONE_MATS),
            (108, STONE_MATS),
        ],
        "chest" => vec![
            (100, PLANKS),
            (101, PLANKS),
            (102, PLANKS),
            (103, PLANKS),
            (105, PLANKS),
            (106, PLANKS),
            (107, PLANKS),
            (108, PLANKS),
        ],
        "bed" | "white_bed" => vec![
            (103, WOOLS),
            (104, WOOLS),
            (105, WOOLS),
            (106, PLANKS),
            (107, PLANKS),
            (108, PLANKS),
        ],
        "iron_pickaxe" => vec![
            (100, &["iron_ingot"]),
            (101, &["iron_ingot"]),
            (102, &["iron_ingot"]),
            (104, &["stick"]),
            (107, &["stick"]),
        ],
        "iron_axe" => vec![
            (100, &["iron_ingot"]),
            (101, &["iron_ingot"]),
            (103, &["iron_ingot"]),
            (104, &["stick"]),
            (107, &["stick"]),
        ],
        "iron_sword" => vec![
            (101, &["iron_ingot"]),
            (104, &["iron_ingot"]),
            (107, &["stick"]),
        ],
        "shield" => vec![
            (100, PLANKS),
            (101, &["iron_ingot"]),
            (102, PLANKS),
            (103, PLANKS),
            (104, PLANKS),
            (105, PLANKS),
            (107, PLANKS),
        ],
        "bucket" => vec![
            (103, &["iron_ingot"]),
            (105, &["iron_ingot"]),
            (107, &["iron_ingot"]),
        ],
        "iron_helmet" => vec![
            (100, &["iron_ingot"]),
            (101, &["iron_ingot"]),
            (102, &["iron_ingot"]),
            (103, &["iron_ingot"]),
            (105, &["iron_ingot"]),
        ],
        "iron_chestplate" => vec![
            (100, &["iron_ingot"]),
            (102, &["iron_ingot"]),
            (103, &["iron_ingot"]),
            (104, &["iron_ingot"]),
            (105, &["iron_ingot"]),
            (106, &["iron_ingot"]),
            (107, &["iron_ingot"]),
            (108, &["iron_ingot"]),
        ],
        "iron_leggings" => vec![
            (100, &["iron_ingot"]),
            (101, &["iron_ingot"]),
            (102, &["iron_ingot"]),
            (103, &["iron_ingot"]),
            (105, &["iron_ingot"]),
            (106, &["iron_ingot"]),
            (108, &["iron_ingot"]),
        ],
        "iron_boots" => vec![
            (103, &["iron_ingot"]),
            (105, &["iron_ingot"]),
            (106, &["iron_ingot"]),
            (108, &["iron_ingot"]),
        ],
        "golden_boots" => vec![
            (103, &["gold_ingot"]),
            (105, &["gold_ingot"]),
            (106, &["gold_ingot"]),
            (108, &["gold_ingot"]),
        ],
        "diamond_pickaxe" => vec![
            (100, &["diamond"]),
            (101, &["diamond"]),
            (102, &["diamond"]),
            (104, &["stick"]),
            (107, &["stick"]),
        ],
        "diamond_sword" => vec![(101, &["diamond"]), (104, &["diamond"]), (107, &["stick"])],
        "diamond_helmet" => vec![
            (100, &["diamond"]),
            (101, &["diamond"]),
            (102, &["diamond"]),
            (103, &["diamond"]),
            (105, &["diamond"]),
        ],
        "diamond_chestplate" => vec![
            (100, &["diamond"]),
            (102, &["diamond"]),
            (103, &["diamond"]),
            (104, &["diamond"]),
            (105, &["diamond"]),
            (106, &["diamond"]),
            (107, &["diamond"]),
            (108, &["diamond"]),
        ],
        "diamond_leggings" => vec![
            (100, &["diamond"]),
            (101, &["diamond"]),
            (102, &["diamond"]),
            (103, &["diamond"]),
            (105, &["diamond"]),
            (106, &["diamond"]),
            (108, &["diamond"]),
        ],
        "diamond_boots" => vec![
            (103, &["diamond"]),
            (105, &["diamond"]),
            (106, &["diamond"]),
            (108, &["diamond"]),
        ],
        "bow" => vec![
            (101, &["stick"]),
            (102, &["string"]),
            (103, &["stick"]),
            (105, &["string"]),
            (107, &["stick"]),
            (108, &["string"]),
        ],
        _ => return craft_2x2(ctl, recipe_name),
    };

    // Auto-convert logs -> planks in 2x2 if recipe needs planks and we have raw logs in inventory!
    let needs_planks = recipe.iter().filter(|(_, c)| *c == PLANKS).count() as i32;
    if needs_planks > 0
        && total_matching(ctl, PLANKS)? < needs_planks
        && total_matching(ctl, LOGS)? > 0
    {
        while total_matching(ctl, PLANKS)? < needs_planks && total_matching(ctl, LOGS)? > 0 {
            let _ = craft_2x2(ctl, "planks");
        }
    }

    ensure_playing(ctl);
    let (table, placed_new) = ensure_station(ctl, "crafting_table")?;
    ctl.interact(table)?;
    wait_for_screen_open(ctl)?;
    let res = fill_grid(ctl, &recipe, true);
    let _ = ctl.close_screen();
    if placed_new && wood_plank_equivalents(ctl) < 16 {
        // NEVER waste time breaking a crafting_table if a hostile mob is within 10m — leave it and fight/move!
        let hostile_near = ctl
            .state()
            .ok()
            .and_then(|st| {
                crate::baritone::find_nearby_hostile(
                    ctl,
                    st.pos.1,
                    10.0,
                    &std::collections::HashMap::new(),
                )
            })
            .is_some();
        if !hostile_near {
            pickup_station(ctl, table, "crafting_table");
        }
    }
    res?;
    Ok(format!(
        "Crafted {recipe_name} at crafting_table ({},{},{})",
        table.x, table.y, table.z
    ))
}

/// Load `input_item` into furnace slot `300`, fuel into `301`, wait `wait_s` seconds, and shift-collect output `302`.
pub fn smelt_items(ctl: &dyn CtlClient, input_item: &str, wait_s: u64) -> CtlResult<String> {
    let (fpos, _) = ensure_station(ctl, "furnace")?;
    let Some(in_slot) = find_slot_matching(ctl, &[input_item], 1)? else {
        return Err(CtlError(format!("No {input_item} in inventory to smelt")));
    };
    let Some(fuel_slot) = find_slot_matching(ctl, FUELS, 1)? else {
        return Err(CtlError(
            "No coal/charcoal/planks in inventory for furnace fuel".into(),
        ));
    };

    ctl.interact(fpos)?;
    wait_for_screen_open(ctl)?;
    ctl.click_slot(in_slot, false, false)?;
    ctl.click_slot(300, false, false)?;
    ctl.click_slot(fuel_slot, false, false)?;
    ctl.click_slot(301, false, false)?;
    std::thread::sleep(Duration::from_millis(120));
    let _ = ctl.close_screen();

    if wait_s > 0 {
        std::thread::sleep(Duration::from_secs(wait_s));
        ctl.interact(fpos)?;
        wait_for_screen_open(ctl)?;
        ctl.click_slot(302, false, true)?;
        std::thread::sleep(Duration::from_millis(120));
        let _ = ctl.close_screen();
    }
    Ok(format!(
        "Smelted {input_item} in furnace ({},{},{})",
        fpos.x, fpos.y, fpos.z
    ))
}
