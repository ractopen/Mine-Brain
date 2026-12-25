//! Reactive combat handling inside the Baritone monitor loop (Layer-1 reflex + tactical threat).

use super::baritone::*;
use super::baritone_monitor::{Flow, WaitState};
use crate::combat::{
    BLOCK_OFF_ITEMS, CombatAction, RANGED_OR_BLAST_THREATS, best_hotbar_weapon,
    engage_crit_or_hunt, evaluate_tactical_threat, has_shield_equipped, raise_shield_against,
    try_block_off,
};
use crate::ctl::{CtlClient, CtlResult};
use crate::runlog::record_event;
use crate::types::PlayerState;
use crate::types::strip_mc_prefix;
use std::time::{Duration, Instant};

impl BaritoneClient {
    /// Evaluate nearby hostiles; may fight, block off, evade, or leave. Returns whether to skip this poll.
    pub(super) fn handle_hostile(
        &self,
        ctl: &dyn CtlClient,
        st: &PlayerState,
        ws: &mut WaitState,
    ) -> CtlResult<Flow> {
        // Tactical Threat Engine: Evaluates ALL visible/aggroing mobs within 16m vs player HP/weapon/armor/shield!
        if let Some((mob_id, mob, dist, mpos)) =
            find_nearby_hostile(ctl, st.pos.1, 6.5, &ws.skip_mobs)
        {
            let (slots, armor, _) = ctl.inventory().unwrap_or_default();
            let armor_pieces = armor.iter().filter(|(_, it)| it.is_some()).count();
            let weapon_opt = best_hotbar_weapon(&slots);
            let shielded = has_shield_equipped(ctl);
            let has_blocks = BLOCK_OFF_ITEMS.iter().any(|&b| {
                slots
                    .iter()
                    .any(|s| (0..=8).contains(&s.slot) && s.item == b && s.count >= 2)
            });

            let mut threat_list: Vec<(String, f64)> = Vec::new();
            if let Ok(ents) = ctl.entities(18)
                && let Some(arr) = ents.get("entities").and_then(|x| x.as_array())
            {
                for e in arr {
                    if e.get("kind").and_then(|x| x.as_str()) != Some("mob") {
                        continue;
                    }
                    let y_ok = e
                        .get("pos")
                        .and_then(|p| p.as_array())
                        .and_then(|a| a.get(1))
                        .and_then(|v| v.as_f64())
                        .map(|my| (my - st.pos.1).abs() <= 4.0)
                        .unwrap_or(true);
                    if !y_ok {
                        continue;
                    }
                    let d = e.get("distance").and_then(|x| x.as_f64()).unwrap_or(99.0);
                    if d <= 16.0
                        && let Some(t) = e.get("type").and_then(|x| x.as_str())
                    {
                        threat_list.push((strip_mc_prefix(t).to_string(), d));
                    }
                }
            }
            let refs: Vec<(&str, f64)> =
                threat_list.iter().map(|(m, d)| (m.as_str(), *d)).collect();
            let horde = refs.len();
            let rules_opt = crate::brain::GameRules::load_default().ok();
            let reflex = rules_opt.as_ref().map(|r| {
                crate::brain::arbitrate_combat_reflex(
                    r,
                    &refs,
                    st.health,
                    weapon_opt.as_deref(),
                    armor_pieces,
                    shielded,
                    has_blocks,
                    &std::collections::HashMap::new(),
                )
            });
            // Layer-1 preemption: any non-ContinueGoal decision cuts short goal-level waits.
            match &reflex {
                Some(d) if *d != crate::brain::ReflexDecision::ContinueGoal => {
                    crate::tick::request_preempt()
                }
                _ => crate::tick::clear_preempt(),
            }
            if let Some(crate::brain::ReflexDecision::LeaveImmediately { reason }) = &reflex {
                println!("[Reflex] LEAVE IMMEDIATELY: {reason} -> /b invert (3s) -> restore goal");
                record_event(ctl, "reflex_leave", reason.clone());
                let _ = self.exec(ctl, "invert");
                for _ in 0..6 {
                    std::thread::sleep(Duration::from_millis(500));
                    if let Ok(cur) = ctl.state()
                        && (cur.health <= 0.0
                            || cur.screen.contains("dead")
                            || cur.screen.contains("death"))
                    {
                        break;
                    }
                }
                // Toggle invert a second time so Baritone restores the exact original goal
                // (GoalInverted{Goal} -> Goal) instead of walking away indefinitely.
                let _ = self.exec(ctl, "invert");
                ws.skip_mobs
                    .insert(mob_id, Instant::now() + Duration::from_secs(6));
                ws.stall_since = None;
                return Ok(Flow::Next);
            }
            let decision = evaluate_tactical_threat(
                &refs,
                st.health,
                weapon_opt.as_deref(),
                armor_pieces,
                shielded,
                has_blocks,
            );

            match decision {
                CombatAction::CritFight => {
                    let weapon = weapon_opt.unwrap_or_else(|| "stone_sword".into());
                    println!(
                        "[Combat] CritFight ({weapon}) vs '{mob}' (id={mob_id}, {dist:.1}m, horde={horde})"
                    );
                    record_event(
                        ctl,
                        "auto_fight",
                        format!("CritFight ({weapon}) vs '{mob}' id={mob_id} at {dist:.1}m"),
                    );
                    let _ = self.pause(ctl);
                    match engage_crit_or_hunt(ctl, &mob_id, &mob, mpos, dist, st.block_pos, &weapon)
                    {
                        Ok(()) => {
                            record_event(ctl, "hunt_ok", format!("Defeated '{mob}' id={mob_id}"))
                        }
                        Err(e) => {
                            record_event(
                                ctl,
                                "hunt_err",
                                format!("Hunt '{mob}' id={mob_id} failed: {e}"),
                            );
                            ws.skip_mobs
                                .insert(mob_id, Instant::now() + Duration::from_secs(15));
                        }
                    }
                    let _ = self.resume(ctl);
                    ws.stall_since = None;
                    return Ok(Flow::Next);
                }
                CombatAction::BlockOff => {
                    println!(
                        "[Combat] BlockOff vs '{mob}' (HP={:.1}, horde={horde}); placing barrier & backing off...",
                        st.health
                    );
                    let _ = self.pause(ctl);
                    crate::tick::wait(Duration::from_millis(100));
                    let placed = try_block_off(ctl, st.block_pos, mpos, &slots);
                    let _ = ctl.look_at(mpos.0, mpos.1 + 1.0, mpos.2);
                    let _ = ctl.run_raw(&["move", "back", "1.0"]);
                    record_event(
                        ctl,
                        "block_off",
                        format!("Blocked off '{mob}' (placed={placed}, horde={horde})"),
                    );
                    ws.skip_mobs
                        .insert(mob_id, Instant::now() + Duration::from_secs(6));
                    // Invert goal briefly so Baritone walks AWAY instead of immediately mining through our barrier!
                    let _ = self.resume(ctl);
                    let _ = self.exec(ctl, "invert");
                    crate::tick::wait(Duration::from_millis(2200));
                    let _ = self.exec(ctl, "invert");
                    ws.stall_since = None;
                    return Ok(Flow::Next);
                }
                CombatAction::Avoid => {
                    // Fast directional shield block OR active Creeper blast-block + sprint away!
                    if has_shield_equipped(ctl)
                        && RANGED_OR_BLAST_THREATS.contains(&mob.as_str())
                        && ((mob == "creeper" && dist <= 5.0) || (mob != "creeper" && dist <= 12.0))
                    {
                        let hold = if mob == "creeper" { 1500 } else { 700 };
                        println!("[Combat] Fast Shield Block vs '{mob}' ({dist:.1}m, {hold}ms)!");
                        let _ = self.pause(ctl);
                        raise_shield_against(ctl, &mob, mpos, hold);
                        let _ = self.resume(ctl);
                        ws.skip_mobs
                            .insert(mob_id, Instant::now() + Duration::from_secs(4));
                        return Ok(Flow::Next);
                    }
                    if mob == "creeper" && dist <= 6.5 {
                        println!(
                            "[Combat] Creeper at {dist:.1}m (no shield)! Placing blast block & sprinting away..."
                        );
                        let _ = self.pause(ctl);
                        crate::tick::wait(Duration::from_millis(100));
                        let placed = if dist <= 5.5 {
                            try_block_off(ctl, st.block_pos, mpos, &slots)
                        } else {
                            false
                        };
                        // Turn 180° AWAY from the creeper and sprint forward (~5.6 m/s vs 2.8 m/s backpedal).
                        let away_x = 2.0 * st.pos.0 - mpos.0;
                        let away_z = 2.0 * st.pos.2 - mpos.2;
                        let _ = ctl.look_at(away_x, st.pos.1 + 1.0, away_z);
                        let _ = ctl.run_raw(&["key", "ctrl", "down"]);
                        let _ = ctl.run_raw(&["move", "forward", "1.8"]);
                        let _ = ctl.run_raw(&["key", "ctrl", "up"]);
                        record_event(
                            ctl,
                            "creeper_evade",
                            format!(
                                "Evaded creeper id={mob_id} at {dist:.1}m (blast_block={placed})"
                            ),
                        );
                        // Keep Baritone inverted briefly so it never immediately walks back into the creeper!
                        let _ = self.resume(ctl);
                        let _ = self.exec(ctl, "invert");
                        crate::tick::wait(Duration::from_millis(2500));
                        let _ = self.exec(ctl, "invert");
                        ws.stall_since = None;
                        return Ok(Flow::Next);
                    }
                    if dist <= 5.0 {
                        record_event(
                            ctl,
                            "avoid_mob",
                            format!(
                                "Avoiding '{mob}' id={mob_id} at {dist:.1}m (armed={}, hp={:.1})",
                                weapon_opt.is_some(),
                                st.health
                            ),
                        );
                        ws.skip_mobs
                            .insert(mob_id, Instant::now() + Duration::from_secs(8));
                    }
                }
            }
        }
        Ok(Flow::Proceed)
    }
}
