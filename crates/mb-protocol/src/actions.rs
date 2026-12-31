//! High-level Horizon socket action helpers (`hunt`, `collect`, `respawn`, `sky_light`).

use crate::client::HorizonClient;
use crate::types::{BlockPos, CtlError, CtlResult, EntityInfo, clean_block_name};
use serde_json::Value;
use std::time::Duration;

fn find_entity<C: HorizonClient + ?Sized>(ctl: &C, radius: i32, id: &str) -> Option<EntityInfo> {
    ctl.entities(radius).ok()?.into_iter().find(|e| e.id == id)
}

/// Native socket hunt: locate nearest reachable `mob` with verified line-of-sight & damage.
pub fn hunt<C: HorizonClient + ?Sized>(ctl: &C, mob: &str, radius: i32) -> CtlResult<Value> {
    let my_y = ctl.state().map(|s| s.pos.1).unwrap_or(0.0);
    let mut cands: Vec<_> = ctl
        .entities(radius)?
        .into_iter()
        .filter(|e| e.mob_type == mob)
        .collect();
    cands.sort_by(|a, b| {
        ((a.pos.1 - my_y).abs() > 1.8)
            .cmp(&((b.pos.1 - my_y).abs() > 1.8))
            .then_with(|| a.distance.total_cmp(&b.distance))
    });
    if cands.is_empty() {
        return Err(CtlError(format!("no '{mob}' within {radius}m")));
    }
    let scan_r = radius.max(24);
    for target in cands.into_iter().take(3) {
        let mut last_hp = target.health;
        let goto_ok = ctl
            .goto(
                BlockPos::from_f64(target.pos.0, target.pos.1, target.pos.2),
                2.2,
                true,
                6,
            )
            .is_ok();
        let (mut dealt, mut swung, mut blocked) = (false, false, 0u8);
        for _ in 0..5 {
            let Some(m) = find_entity(ctl, scan_r, &target.id) else {
                if swung {
                    dealt = true;
                }
                break;
            };
            if m.health + 0.1 < last_hp {
                (dealt, last_hp, blocked) = (true, m.health, 0);
            }
            let cur_y = ctl.state().map(|s| s.pos.1).unwrap_or(my_y);
            if m.distance > 3.2 || (m.pos.1 - cur_y).abs() > 1.8 {
                if (!goto_ok && !swung)
                    || ctl
                        .goto(BlockPos::from_f64(m.pos.0, m.pos.1, m.pos.2), 1.8, true, 3)
                        .is_err()
                {
                    break;
                }
                continue;
            }
            let _ = ctl.look_at(m.pos.0, m.pos.1 + 0.75, m.pos.2);
            if ctl.state().ok().is_some_and(|st| {
                st.looking_at_block
                    .is_some_and(|(_, _, bd)| bd + 0.25 < m.distance)
            }) {
                blocked += 1;
                if blocked >= 2 {
                    break;
                }
                let _ = ctl.goto(BlockPos::from_f64(m.pos.0, m.pos.1, m.pos.2), 1.3, true, 3);
                continue;
            }
            if ctl.attack(&target.id).is_ok() {
                swung = true;
                let _ = ctl.run_raw(&["wait", "9"]);
                match find_entity(ctl, scan_r, &target.id) {
                    None => {
                        dealt = true;
                        break;
                    }
                    Some(am) if am.health + 0.1 < last_hp => {
                        (dealt, last_hp, blocked) = (true, am.health, 0);
                    }
                    _ => {
                        blocked += 1;
                        if blocked >= 2 {
                            break;
                        }
                    }
                }
            }
        }
        if dealt {
            return Ok(serde_json::json!({ "ok": true, "mob": mob }));
        }
    }
    Err(CtlError(format!(
        "'{mob}' unreachable, occluded, or took no damage"
    )))
}

/// Native socket drop collector: walks over nearby item entities within `radius`.
pub fn collect<C: HorizonClient + ?Sized>(ctl: &C, radius: i32) -> CtlResult<()> {
    for item in ctl
        .entities(radius)
        .unwrap_or_default()
        .into_iter()
        .filter(|e| e.kind == "item")
        .take(6)
    {
        let _ = ctl.goto(
            BlockPos::from_f64(item.pos.0, item.pos.1, item.pos.2),
            0.6,
            false,
            4,
        );
    }
    Ok(())
}

/// Respawn with ghost-death singleplayer fallback when death occurs during a menu close.
pub fn respawn<C: HorizonClient + ?Sized>(ctl: &C) -> CtlResult<()> {
    if ctl.run_raw(&["respawn"]).is_ok() {
        return Ok(());
    }
    let _ = ctl.run_raw(&["click-button", "Respawn"]);
    if let Ok(st) = ctl.state() {
        if st.is_dead() && st.screen == "playing" && !st.world_name.is_empty() {
            let _ = ctl.run_raw(&["pause"]);
            let _ = ctl.run_raw(&["click", "save-and-quit-to-title"]);
            std::thread::sleep(Duration::from_millis(2500));
            let _ = ctl.run_raw(&["open", &st.world_name]);
            std::thread::sleep(Duration::from_millis(3500));
            let _ = ctl.run_raw(&["respawn"]);
        }
    }
    Ok(())
}

/// Check open sky above `pos` via a 1x48x1 vertical `blocks` column (`15` clear, `0` roofed).
pub fn sky_light<C: HorizonClient + ?Sized>(ctl: &C, pos: BlockPos) -> CtlResult<i32> {
    let col = ctl.blocks_box_raw(
        pos.offset(0, 1, 0),
        BlockPos::new(pos.x, (pos.y + 48).min(200), pos.z),
    )?;
    let roofed = col.values().any(|raw| {
        let b = clean_block_name(raw);
        !matches!(b, "" | "air" | "cave_air" | "void_air")
            && !b.ends_with("_leaves")
            && !b.ends_with("_log")
    });
    Ok(if roofed { 0 } else { 15 })
}
