//! Live Horizon event stream tracker (`events --since SEQ`) with automatic world-cache
//! invalidation on hazard damage (`lava`, `hot_floor`, `in_wall`, `suffocate`, `explosion`) and
//! dimension/world transitions.

use mb_protocol::client::HorizonClient;
use mb_protocol::types::{BlockPos, HorizonEvent};
use mb_world::cache::WorldCache;
use std::time::Instant;

const MAX_ITEM_DELTAS: usize = 64;

#[derive(Debug, Default)]
pub struct EventTracker {
    pub last_seq: Option<u64>,
    pub recent_hurt_cause: Option<(String, Instant)>,
    pub item_deltas: Vec<(String, i32, u64)>,
    pub unexpected_screen: bool,
    pub last_event_summary: String,
}

fn is_terrain_hurt_cause(cause: &str) -> bool {
    let lower = cause.to_ascii_lowercase();
    lower.contains("lava")
        || lower.contains("hot_floor")
        || lower.contains("in_wall")
        || lower.contains("inwall")
        || lower.contains("suffocate")
        || lower.contains("explosion")
}

impl EventTracker {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn recent_hurt(&self, max_age_secs: u64) -> Option<&str> {
        self.recent_hurt_cause
            .as_ref()
            .filter(|(_, t)| t.elapsed().as_secs() < max_age_secs)
            .map(|(c, _)| c.as_str())
    }

    pub fn item_delta_since(&self, accepted: &[&str], start_idx: usize) -> i32 {
        self.item_deltas
            .get(start_idx..)
            .unwrap_or(&[])
            .iter()
            .filter(|(it, _, _)| accepted.contains(&it.as_str()))
            .map(|(_, d, _)| *d)
            .sum()
    }

    /// Poll `ctl.events(self.last_seq)` and immediately invalidate/re-sync `world` on
    /// terrain-altering hurt causes or dimension/world transitions.
    pub fn poll(
        &mut self,
        ctl: &dyn HorizonClient,
        world: &mut WorldCache,
        player_pos: BlockPos,
        allow_world_sync: bool,
    ) {
        let Ok(batch) = ctl.events(self.last_seq) else {
            return;
        };
        if batch.last > 0 {
            self.last_seq = Some(batch.last.max(self.last_seq.unwrap_or(0)));
        }
        let mut sync_hurt_at: Option<BlockPos> = None;
        let mut flush_world = false;

        for ev in &batch.events {
            match ev {
                HorizonEvent::Hurt {
                    amount,
                    cause,
                    position,
                    ..
                } => {
                    let cname = cause.as_deref().unwrap_or("unknown");
                    self.recent_hurt_cause = Some((cname.to_string(), Instant::now()));
                    self.last_event_summary = format!("hurt:{cname}:{amount:.1}");
                    if is_terrain_hurt_cause(cname) {
                        let cpos = position
                            .map(|(x, y, z)| BlockPos::from_f64(x, y, z))
                            .unwrap_or(player_pos);
                        sync_hurt_at = Some(cpos);
                    }
                }
                HorizonEvent::Item {
                    item, delta, tick, ..
                } => {
                    self.item_deltas.push((item.clone(), *delta, *tick));
                    if self.item_deltas.len() > MAX_ITEM_DELTAS {
                        let excess = self.item_deltas.len() - MAX_ITEM_DELTAS;
                        self.item_deltas.drain(0..excess);
                    }
                    self.last_event_summary = format!("item:{item}:{delta:+}");
                }
                HorizonEvent::Screen { to, .. } => {
                    self.unexpected_screen = !to.is_empty() && to != "playing";
                    self.last_event_summary = format!("screen:{to}");
                }
                HorizonEvent::Death { cause, .. } => {
                    self.last_event_summary =
                        format!("death:{}", cause.as_deref().unwrap_or("unknown"));
                }
                HorizonEvent::Respawn { .. } => {
                    self.unexpected_screen = false;
                    self.last_event_summary = "respawn".into();
                }
                HorizonEvent::Dimension { to, .. } => {
                    self.last_event_summary = format!("dim:{to}");
                    flush_world = true;
                }
                HorizonEvent::World { name, state, .. } => {
                    self.last_event_summary = format!("world:{name}:{state}");
                    flush_world = true;
                }
                HorizonEvent::Chat { text, .. } => {
                    let short: String = text.chars().take(40).collect();
                    self.last_event_summary = format!("chat:{short}");
                }
                HorizonEvent::UserInput { input, .. } => {
                    self.last_event_summary = format!("user:{input}");
                }
                HorizonEvent::Heal { amount, .. } => {
                    self.last_event_summary = format!("heal:{amount:.1}");
                }
                HorizonEvent::Food { food, delta, .. } => {
                    self.last_event_summary = format!("food:{food}({delta:+})");
                }
                HorizonEvent::Other { kind, .. } => {
                    self.last_event_summary = format!("ev:{kind}");
                }
            }
        }

        if flush_world {
            world.clear();
            if allow_world_sync {
                let _ = world.sync_box(ctl, player_pos, 6, 4);
            }
        } else if let Some(center) = sync_hurt_at {
            world.invalidate_box(center.offset(-6, -4, -6), center.offset(6, 4, 6));
            if allow_world_sync {
                let _ = world.sync_box(ctl, center, 6, 4);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mb_protocol::MockClient;
    use serde_json::json;

    #[test]
    fn hurt_lava_invalidates_and_resyncs_local_world_cache() {
        let mock = MockClient::default();
        mock.set_response(
            "events",
            json!({
                "last": 42,
                "skipped": 0,
                "events": [
                    {"seq": 41, "tick": 100, "event": "hurt", "amount": 4.0, "cause": "minecraft:hot_floor", "health": 16.0, "position": [10.5, 64.0, -5.5]},
                    {"seq": 42, "tick": 101, "event": "item", "item": "minecraft:cobblestone", "delta": 3}
                ]
            }),
        );
        mock.set_response(
            "blocks",
            json!({ "blocks": [[10, 63, -6, "minecraft:magma_block"]] }),
        );
        let mut tracker = EventTracker::new();
        let mut world = WorldCache::new();
        let stale_pos = BlockPos::new(10, 63, -6);
        world.set_block(stale_pos, "minecraft:netherrack");
        tracker.poll(&mock, &mut world, BlockPos::new(10, 64, -6), true);

        assert_eq!(tracker.last_seq, Some(42));
        assert_eq!(tracker.recent_hurt(10), Some("minecraft:hot_floor"));
        assert_eq!(tracker.item_delta_since(&["cobblestone"], 0), 3);
        assert_eq!(world.name_at(stale_pos), "magma_block");
        assert!(
            mock.recorded_commands()
                .iter()
                .any(|c| c.starts_with("blocks 4 60 -12 16 68 0"))
        );
    }
}
