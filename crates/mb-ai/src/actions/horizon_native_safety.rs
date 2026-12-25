//! Horizon-Native real-time survival reflexes: death check, lava/fire water-bucket escape,
//! drowning escape, auto-eat, and hostile sprint-away (creepers + unshielded zombies/mobs).

use crate::baritone::find_nearby_hostile;
use crate::combat::{best_hotbar_weapon, has_shield_equipped, try_block_off};
use crate::ctl::{CtlClient, CtlError, CtlResult};
use crate::runlog::record_event;
use crate::tools::FOODS;
use crate::types::BlockPos;
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// Throttles safety scans so back-to-back block breaks never pause for `entities()` RPCs.
pub struct SafetyClock {
    last: Instant,
    interval: Duration,
}

impl SafetyClock {
    pub fn new(ms: u64) -> Self {
        Self {
            last: Instant::now() - Duration::from_secs(10),
            interval: Duration::from_millis(ms),
        }
    }

    pub fn tick(&mut self, ctl: &dyn CtlClient, min_hp: f64, force: bool) -> CtlResult<()> {
        if force || self.last.elapsed() >= self.interval {
            self.last = Instant::now();
            check_native_safety(ctl, min_hp)?;
        }
        Ok(())
    }
}

/// Survival reflex between Horizon-Native hops & before crafting: death, lava/fire water-bucket
/// escape, drowning escape, auto-eat, and hostile sprint-away (creeper + unshielded zombie/mob).
pub(crate) fn check_native_safety(ctl: &dyn CtlClient, min_hp: f64) -> CtlResult<()> {
    let st = ctl.state()?;
    if st.health <= 0.0 || st.screen.contains("dead") || st.screen.contains("death") {
        record_event(
            ctl,
            "player_death",
            "Player died during Horizon-Native step",
        );
        return Err(CtlError("Player died during Horizon-Native step".into()));
    }
    // Lava / fire emergency reflex: pour water_bucket at feet + jump/back out immediately!
    let foot = ctl.block(st.block_pos).unwrap_or_default();
    let below = ctl
        .block(BlockPos {
            y: st.block_pos.y - 1,
            ..st.block_pos
        })
        .unwrap_or_default();
    if foot.contains("lava") || foot == "fire" || below.contains("lava") {
        record_event(
            ctl,
            "lava_escape",
            format!("Lava/fire ({foot}/{below}) at {:?}", st.block_pos),
        );
        if ctl.select("water_bucket").is_ok() {
            let _ = ctl.run_raw(&["look", "0", "85"]);
            let _ = ctl.use_item();
            let _ = ctl.run_raw(&["mouse", "right", "click"]);
        }
        let _ = ctl.run_raw(&["key", "space", "down"]);
        let _ = ctl.run_raw(&["move", "back", "0.9"]);
        let _ = ctl.run_raw(&["key", "space", "up"]);
    }
    if st.air <= 90 {
        record_event(
            ctl,
            "drowning_escape",
            format!("Native low air={} at {:?}", st.air, st.block_pos),
        );
        let _ = ctl.run_raw(&["key", "space", "down"]);
        for _ in 0..6 {
            crate::tick::wait(Duration::from_millis(500));
            if ctl.state().map(|s| s.air >= 240).unwrap_or(false) {
                break;
            }
        }
        let _ = ctl.run_raw(&["key", "space", "up"]);
    }
    if (st.food <= 14 || (st.health < 18.0 && st.food < 18))
        && let Ok((slots, _, _)) = ctl.inventory()
        && let Some(food) = slots.iter().find(|s| FOODS.contains(&s.item.as_str()))
    {
        let _ = ctl.select(&food.item);
        let _ = ctl.run_raw(&["mouse", "right", "down"]);
        crate::tick::wait(Duration::from_millis(1850));
        let _ = ctl.run_raw(&["mouse", "right", "up"]);
    }
    let skip = HashMap::new();
    if let Some((_, mob, dist, mpos)) = find_nearby_hostile(ctl, st.pos.1, 7.5, &skip) {
        let shielded = has_shield_equipped(ctl);
        if mob != "creeper"
            && dist <= 4.5
            && st.health >= 10.0
            && shielded
            && let Ok((slots, _, _)) = ctl.inventory()
            && let Some(weapon) = best_hotbar_weapon(&slots)
        {
            if st.screen != "playing" && !st.screen.contains("dead") {
                let _ = ctl.close_screen();
            }
            let _ = ctl.select(&weapon);
            let _ = ctl.hunt(&mob, 8);
        } else if (mob == "creeper" && !shielded && dist <= 6.5)
            || (!shielded && dist <= 7.0)
            || st.health < 12.0
        {
            if st.screen != "playing" && !st.screen.contains("dead") {
                let _ = ctl.close_screen();
            }
            if mob == "creeper"
                && !shielded
                && let Ok((slots, _, _)) = ctl.inventory()
            {
                let _ = try_block_off(ctl, st.block_pos, mpos, &slots);
            }
            let away_x = 2.0 * st.pos.0 - mpos.0;
            let away_z = 2.0 * st.pos.2 - mpos.2;
            let _ = ctl.look_at(away_x, st.pos.1 + 1.0, away_z);
            let _ = ctl.run_raw(&["key", "ctrl", "down"]);
            let _ = ctl.run_raw(&["move", "forward", "1.8"]);
            let _ = ctl.run_raw(&["key", "ctrl", "up"]);
        } else if st.health <= min_hp {
            return Err(CtlError(format!(
                "Native safety stop: HP {:.1} <= {:.1} near '{mob}' ({dist:.1}m)",
                st.health, min_hp
            )));
        }
    }
    Ok(())
}
