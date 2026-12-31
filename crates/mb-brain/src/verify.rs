//! Post-condition verification and world-cache safety guards for block placement,
//! exposed Nether/deep-cave lava checks, and cursor cleanup before GUI clicks.

use crate::blackboard::Blackboard;
use crate::inventory::select_or_swap_mut;
use mb_protocol::client::HorizonClient;
use mb_protocol::parse::parse_menu_slots;
use mb_protocol::types::{BlockPos, CtlError, CtlResult, strip_mc_prefix};
use mb_world::blocks::{is_air_like, is_fluid_source, is_liquid, is_passable};

fn n6(p: BlockPos) -> [BlockPos; 6] {
    [
        (1, 0, 0),
        (-1, 0, 0),
        (0, 1, 0),
        (0, -1, 0),
        (0, 0, 1),
        (0, 0, -1),
    ]
    .map(|(dx, dy, dz)| p.offset(dx, dy, dz))
}

fn is_solid_blk(b: &str) -> bool {
    !is_air_like(b) && !is_passable(b) && !is_liquid(b)
}

/// Map non-1:1 placed items (`flint_and_steel`, buckets, crops, etc.) to expected world blocks.
pub fn expected_block_for_item(item: &str) -> Vec<&str> {
    let clean = strip_mc_prefix(item);
    match clean {
        "flint_and_steel" | "fire_charge" => vec!["fire", "nether_portal"],
        "water_bucket" => vec!["water"],
        "lava_bucket" => vec!["lava"],
        "redstone" => vec!["redstone_wire"],
        "string" => vec!["tripwire"],
        "wheat_seeds" => vec!["wheat"],
        "carrot" => vec!["carrots"],
        "potato" => vec!["potatoes"],
        _ => vec![clean],
    }
}

fn is_non_solid_placement(item: &str) -> bool {
    matches!(
        strip_mc_prefix(item),
        "flint_and_steel" | "fire_charge" | "water_bucket" | "lava_bucket"
    )
}

fn is_replaceable_obstruction(name: &str) -> bool {
    !is_air_like(name)
        && !is_liquid(name)
        && (matches!(
            name,
            "torch" | "wall_torch" | "soul_torch" | "soul_wall_torch" | "snow" | "vine"
        ) || (is_passable(name) && !matches!(name, "nether_portal" | "end_portal" | "fire")))
}

/// Verify geometry, player AABB clearance, and adjacent support, place `item` at `pos`,
/// and confirm `ctl.block(pos)` matches `expected_block` before updating `WorldCache`.
/// On failure, invalidates and re-syncs the `3x3x3` box around `pos`.
pub fn verify_place(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
    pos: BlockPos,
    item: &str,
    expected_block: Option<&[&str]>,
    sneak: bool,
    allow_underfoot_jump: bool,
) -> CtlResult<bool> {
    let item_clean = strip_mc_prefix(item);

    // 1. Clear replaceable obstructions (`torch`/`snow`/`vine`/passable) if present.
    let cur_blk = ctl
        .block(pos)
        .ok()
        .filter(|b| !is_air_like(b))
        .unwrap_or_else(|| bb.world.name_at(pos).to_string());
    if is_replaceable_obstruction(&cur_blk) {
        let _ = ctl.break_block(pos, 2);
        bb.world.clear_block(pos);
    } else if !is_air_like(&cur_blk) && !is_liquid(&cur_blk) && !is_non_solid_placement(item_clean)
    {
        return Ok(false);
    }

    // 2. Query LIVE player state for AABB `[x+-0.3, y..y+1.8, z+-0.3]` overlap (with 1e-6 edge eps).
    let live = ctl.state()?;
    if !is_non_solid_placement(item_clean) {
        const EPS: f64 = 1e-6;
        let (px, py, pz) = live.pos;
        let overlap_x = px + 0.3 - EPS > pos.x as f64 && px - 0.3 + EPS < pos.x as f64 + 1.0;
        let overlap_y = py + 1.8 - EPS > pos.y as f64 && py + EPS < pos.y as f64 + 1.0;
        let overlap_z = pz + 0.3 - EPS > pos.z as f64 && pz - 0.3 + EPS < pos.z as f64 + 1.0;
        let underfoot_ok = allow_underfoot_jump && py + EPS >= pos.y as f64 + 1.0;
        if overlap_x && overlap_z && overlap_y && !underfoot_ok {
            return Ok(false);
        }
    }

    // 3. Verify at least 1 solid adjacent support face (check all 6 cached neighbors first).
    let has_support = n6(pos)
        .into_iter()
        .any(|nb| is_solid_blk(bb.world.name_at(nb)))
        || n6(pos).into_iter().any(|nb| {
            !bb.world.is_synced(nb)
                && bb.world.raw_at(nb).is_none()
                && ctl.block(nb).is_ok_and(|b| is_solid_blk(&b))
        });
    if !has_support {
        return Ok(false);
    }

    // 4. Select item and place.
    if bb.snap.state.held.as_deref() != Some(item_clean)
        && !select_or_swap_mut(ctl, bb, item_clean)?
    {
        return Ok(false);
    }
    let place_ok = ctl.place(pos, Some(item_clean), sneak).is_ok_and(|v| {
        v.get("ok").and_then(|x| x.as_bool()) != Some(false)
            && v.get("placed").and_then(|x| x.as_bool()) != Some(false)
    });

    let fallback_exp = expected_block_for_item(item_clean);
    let expected = expected_block.unwrap_or(&fallback_exp);
    if place_ok {
        if let Ok(actual) = ctl.block(pos) {
            if expected.contains(&actual.as_str()) {
                bb.world.set_block(pos, format!("minecraft:{actual}"));
                return Ok(true);
            }
        }
    }

    // 5. Failed placement: never poison `WorldCache`; invalidate & sync 3x3x3 around `pos`.
    bb.world
        .invalidate_box(pos.offset(-1, -1, -1), pos.offset(1, 1, 1));
    let _ = bb.world.sync_box(ctl, pos, 1, 1);
    Ok(false)
}

/// Sync `2x2x2` around `broken_pos` (in Nether or `y < 20`), return `true` if any face is lava,
/// and plug adjacent flowing lava if a throwaway block is available.
pub fn check_exposed_lava(
    ctl: &dyn HorizonClient,
    bb: &mut Blackboard,
    broken_pos: BlockPos,
) -> bool {
    if !bb.snap.state.is_nether() && broken_pos.y >= 20 {
        return false;
    }
    let _ = bb.world.sync_box(ctl, broken_pos, 2, 2);
    let mut exposed = false;
    let mut flowing_target: Option<BlockPos> = None;

    for nb in n6(broken_pos) {
        if let Some(raw) = bb.world.raw_at(nb).filter(|r| r.contains("lava")) {
            if !is_fluid_source(raw) && flowing_target.is_none() {
                flowing_target = Some(nb);
            }
            exposed = true;
        } else if bb.world.raw_at(nb).is_none() && ctl.block(nb).is_ok_and(|b| b.contains("lava")) {
            exposed = true;
        }
    }

    if exposed {
        if let Some(plug) = bb.throwaway_block() {
            let plug_pos = flowing_target.unwrap_or(broken_pos);
            if plug_pos != bb.snap.state.block_pos
                && plug_pos != bb.snap.state.block_pos.offset(0, 1, 0)
                && select_or_swap_mut(ctl, bb, &plug).unwrap_or(false)
                && ctl.place(plug_pos, Some(&plug), false).is_ok()
                && ctl.block(plug_pos).is_ok_and(|b| b == plug)
            {
                bb.world.set_block(plug_pos, format!("minecraft:{plug}"));
            }
        }
    }
    exposed
}

/// Return any item currently held on the cursor (`menu.carried`) to an open `0..=35` slot
/// before clicking crafting grid or furnace slots.
pub fn clear_cursor_if_needed(ctl: &dyn HorizonClient, bb: &mut Blackboard) -> CtlResult<()> {
    let Some((item, _count)) = ctl.menu_carried()? else {
        return Ok(());
    };
    let has_p =
        |sl: &[mb_protocol::types::InventorySlot]| sl.iter().any(|s| (0..=35).contains(&s.slot));
    let mut player_slots = ctl.ui_slots().unwrap_or_default();
    if !has_p(&player_slots) {
        player_slots = ctl
            .run_raw(&["menu"])
            .ok()
            .map(|v| parse_menu_slots(&v))
            .filter(|m| has_p(m))
            .unwrap_or_else(|| bb.snap.slots.clone());
    }
    for dst in (9..=35).chain(0..=8) {
        if player_slots.iter().any(|s| s.slot == dst && s.count > 0) {
            continue;
        }
        ctl.click_slot(dst, false, false)?;
        if ctl.menu_carried()?.is_none() {
            let _ = bb.refresh(ctl);
            return Ok(());
        }
    }
    Err(CtlError(format!(
        "Inventory full while cursor holds '{item}'"
    )))
}

#[cfg(test)]
mod tests {
    use super::*;
    use mb_protocol::MockClient;
    use mb_protocol::types::InventorySlot;
    use serde_json::json;

    fn mk(slot: i32, item: &str, count: i32) -> InventorySlot {
        InventorySlot {
            slot,
            item: item.into(),
            count,
            damage: 0,
        }
    }
    fn q(m: &MockClient, p: BlockPos, b: &str) {
        m.queue_response(
            &format!("getblock {} {} {}", p.x, p.y, p.z),
            json!({"block": b}),
        );
    }
    fn vp(m: &MockClient, bb: &mut Blackboard, p: BlockPos, it: &str) -> bool {
        verify_place(m, bb, p, it, None, false, false).expect("verify_place")
    }

    #[test]
    fn verify_place_rejects_failed_placement_and_syncs_cache() {
        let (m, tgt) = (MockClient::default(), BlockPos::new(2, 64, 0));
        m.set_response("state", json!({"player": {"pos": [0.5, 64.0, 0.5]}}));
        m.set_response("getblock 2 64 0", json!({"block": "minecraft:air"}));
        let mut bb = Blackboard::new(true, 8.0);
        bb.snap.slots.push(mk(5, "cobblestone", 16));
        bb.world.set_block(tgt.offset(0, -1, 0), "minecraft:stone");
        assert!(!vp(&m, &mut bb, tgt, "cobblestone"));
        assert_eq!(bb.world.name_at(tgt), "air");
        assert!(
            m.recorded_commands()
                .iter()
                .any(|c| c == "blocks 1 63 -1 3 65 1")
        );
    }

    #[test]
    fn verify_place_supports_flint_and_steel_and_water_bucket() {
        assert_eq!(
            expected_block_for_item("flint_and_steel"),
            vec!["fire", "nether_portal"]
        );
        assert_eq!(expected_block_for_item("water_bucket"), vec!["water"]);
        assert_eq!(expected_block_for_item("lava_bucket"), vec!["lava"]);
        assert_eq!(expected_block_for_item("white_bed"), vec!["white_bed"]);

        let (m, fp, wp) = (
            MockClient::default(),
            BlockPos::new(3, 64, 0),
            BlockPos::new(0, 64, 0),
        );
        m.set_response("state", json!({"player": {"pos": [0.5, 64.0, 0.5]}}));
        q(&m, fp, "minecraft:air");
        q(&m, fp, "minecraft:nether_portal");
        q(&m, wp, "minecraft:air");
        q(&m, wp, "minecraft:water[level=0]");
        let mut bb = Blackboard::new(true, 8.0);
        bb.snap
            .slots
            .extend([mk(4, "flint_and_steel", 1), mk(7, "water_bucket", 1)]);
        bb.world
            .set_block(fp.offset(0, -1, 0), "minecraft:obsidian");
        bb.world.set_block(wp.offset(0, -1, 0), "minecraft:stone");
        assert!(vp(&m, &mut bb, fp, "flint_and_steel"));
        assert_eq!(bb.world.name_at(fp), "nether_portal");
        assert!(vp(&m, &mut bb, wp, "water_bucket"));
        assert_eq!(bb.world.name_at(wp), "water");
    }

    #[test]
    fn consecutive_verify_place_from_main_inv_does_not_swap_back_out() {
        let (m, p1, p2) = (
            MockClient::default(),
            BlockPos::new(2, 64, 0),
            BlockPos::new(3, 64, 0),
        );
        m.set_response("state", json!({"player": {"pos": [0.5, 64.0, 0.5]}}));
        q(&m, p1, "minecraft:air");
        q(&m, p1, "minecraft:cobblestone");
        q(&m, p2, "minecraft:air");
        q(&m, p2, "minecraft:cobblestone");
        let mut bb = Blackboard::new(true, 8.0);
        bb.snap
            .slots
            .extend([mk(12, "cobblestone", 16), mk(6, "torch", 4)]);
        bb.world.set_block(p1.offset(0, -1, 0), "minecraft:stone");
        bb.world.set_block(p2.offset(0, -1, 0), "minecraft:stone");
        assert!(vp(&m, &mut bb, p1, "cobblestone") && vp(&m, &mut bb, p2, "cobblestone"));
        assert_eq!(
            m.recorded_commands()
                .iter()
                .filter(|c| *c == "open-inventory")
                .count(),
            1
        );
    }

    #[test]
    fn clear_cursor_falls_back_to_bb_slots_when_ui_omits_player_slots() {
        let m = MockClient::default();
        m.queue_response(
            "menu",
            json!({"carried": {"item": "minecraft:cobblestone", "count": 2}}),
        );
        m.set_response("ui", json!({"widgets": [{"id": "slot-200", "stack": {"item": "minecraft:stick", "count": 4}}]}));
        m.queue_response("menu", json!({"carried": null}));
        let mut bb = Blackboard::new(true, 8.0);
        bb.snap.slots.extend((9..=11).map(|s| mk(s, "dirt", 1)));
        clear_cursor_if_needed(&m, &mut bb).expect("clears to slot 12");
        assert!(m.recorded_commands().iter().any(|c| c == "click-slot 12"));
    }

    #[test]
    fn verify_place_flush_aabb_edge_allowed() {
        let (m, pos) = (MockClient::default(), BlockPos::new(1, 64, 0));
        m.set_response("state", json!({"player": {"pos": [2.3, 64.0, 0.5]}}));
        q(&m, pos, "minecraft:air");
        q(&m, pos, "minecraft:cobblestone");
        let mut bb = Blackboard::new(true, 8.0);
        bb.snap.slots.push(mk(5, "cobblestone", 8));
        bb.world.set_block(pos.offset(0, -1, 0), "minecraft:stone");
        assert!(vp(&m, &mut bb, pos, "cobblestone"));
    }
}
