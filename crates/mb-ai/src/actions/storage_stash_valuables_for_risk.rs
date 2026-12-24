//! storage (continued): items split to keep files small.

use super::storage::*;
use crate::baritone::BaritoneClient;
use crate::craft::{craft_3x3, ensure_station};
use crate::ctl::{CtlClient, CtlError, CtlResult};
use crate::inventory::organize_inventory;
use crate::memory::WorldMemory;
use crate::runlog::record_event;
use crate::types::{BlockPos, strip_mc_prefix};
use std::time::Duration;

/// Deposit risk-selected valuables into a nearby safe chest (crafting & placing one on dry ground if needed),
/// then record the chest's exact coordinates and live contents in `WorldMemory`.
pub fn stash_valuables_for_risk(
    ctl: &dyn CtlClient,
    world: &str,
    risk: RiskLevel,
    label: &str,
) -> CtlResult<String> {
    let (slots, _, _) = ctl.inventory()?;
    let to_stash = select_items_to_stash(&slots, risk);
    if to_stash.is_empty() {
        return Ok(format!("Nothing to stash for risk={risk:?}"));
    }

    // Ensure a chest is placed/reachable (craft a chest if we don't have one placed nearby or in inventory).
    let has_nearby_chest = ctl
        .find_block("chest", 16)
        .map(|v| !v.is_empty())
        .unwrap_or(false);
    let has_chest_in_inv = slots.iter().any(|s| s.item == "chest" && s.count > 0);
    if !has_nearby_chest && !has_chest_in_inv {
        let _ = craft_3x3(ctl, "chest")?;
    }
    let (cpos, _) = ensure_station(ctl, "chest")?;
    let dim = ctl.state()?.dimension;

    ctl.interact(cpos)?;
    wait_container_open(ctl)?;
    let mut deposited = Vec::new();
    for (slot, item, count) in &to_stash {
        if ctl.click_slot(*slot, false, true).is_ok() {
            deposited.push(format!("{count}x {item}"));
            std::thread::sleep(Duration::from_millis(80));
        }
    }
    std::thread::sleep(Duration::from_millis(120));
    let contents = summarize_container(&read_open_container_slots(ctl));
    let _ = ctl.close_screen();

    let mem_path = WorldMemory::default_path();
    let mut mem = WorldMemory::load(&mem_path);
    mem.record_chest(world, [cpos.x, cpos.y, cpos.z], &dim, label, contents);
    let _ = mem.save(&mem_path);

    let msg = format!(
        "Stashed [{}] into chest ({},{},{}) [label={label}, risk={risk:?}]",
        deposited.join(", "),
        cpos.x,
        cpos.y,
        cpos.z
    );
    record_event(ctl, "chest_stash", &msg);
    let _ = organize_inventory(ctl);
    Ok(msg)
}

/// Withdraw up to `needed_count` of `item` from tracked base chests in `WorldMemory`,
/// navigating via Baritone and updating the persistent chest ledger afterward.
pub fn withdraw_item_from_chests(
    ctl: &dyn CtlClient,
    world: &str,
    item: &str,
    needed_count: i32,
) -> CtlResult<i32> {
    let want = strip_mc_prefix(item);
    let st = ctl.state()?;
    let mem_path = WorldMemory::default_path();
    let mut mem = WorldMemory::load(&mem_path);
    let candidates: Vec<(BlockPos, String)> = mem
        .find_chests_with_item(world, &st.dimension, want)
        .into_iter()
        .map(|c| {
            (
                BlockPos {
                    x: c.pos[0],
                    y: c.pos[1],
                    z: c.pos[2],
                },
                c.label.clone(),
            )
        })
        .collect();
    if candidates.is_empty() {
        return Err(CtlError(format!(
            "No tracked chest in {} contains '{want}'",
            st.dimension
        )));
    }

    let b = BaritoneClient::default();
    let mut taken_total = 0;
    for (cpos, label) in candidates {
        if taken_total >= needed_count {
            break;
        }
        let cur = ctl.state()?.block_pos;
        if cur.dist2(cpos).sqrt() > 4.2 {
            let _ = b.goto_xyz(ctl, cpos);
            let _ = b.wait_while(ctl, 90, 750, 6.0, |c| {
                let s = c.state()?;
                Ok(s.block_pos.dist2(cpos).sqrt() <= 4.0)
            });
            let _ = b.stop(ctl);
        }
        ctl.interact(cpos)?;
        wait_container_open(ctl)?;
        let container_slots = read_open_container_slots(ctl);
        for (sid, it, cnt) in container_slots {
            if it == want && taken_total < needed_count && ctl.click_slot(sid, false, true).is_ok()
            {
                taken_total += cnt;
                std::thread::sleep(Duration::from_millis(80));
            }
        }
        std::thread::sleep(Duration::from_millis(120));
        let updated = summarize_container(&read_open_container_slots(ctl));
        let _ = ctl.close_screen();
        mem.record_chest(
            world,
            [cpos.x, cpos.y, cpos.z],
            &st.dimension,
            &label,
            updated,
        );
        let _ = mem.save(&mem_path);
    }

    record_event(
        ctl,
        "chest_withdraw",
        format!("Withdrew {taken_total}x {want} from tracked chest(s)"),
    );
    let _ = organize_inventory(ctl);
    Ok(taken_total)
}
