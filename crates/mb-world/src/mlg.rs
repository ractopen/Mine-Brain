//! Fall-clutch timing for water-bucket and ender-pearl saves.

use crate::ballistics::{Projectile, flight_ticks, solve_pitch};
use crate::blocks::{is_air_like, is_hazard, is_liquid};
use crate::cache::WorldCache;
use mb_protocol::types::BlockPos;

pub const SAFE_FALL: f64 = 3.0;

pub fn ticks_to_impact(y: f64, vy: f64, ground_y: f64) -> Option<u32> {
    if y <= ground_y {
        return Some(0);
    }
    let (mut y, mut vy) = (y, vy);
    for tick in 1..=2000u32 {
        y += vy;
        vy = (vy - 0.08) * 0.98;
        if y <= ground_y {
            return Some(tick);
        }
    }
    None
}

#[derive(Debug, Clone, Copy)]
pub struct ClutchConfig {
    pub reach: f64,
    pub latency_ticks: u32,
}

impl Default for ClutchConfig {
    fn default() -> Self {
        Self {
            reach: 4.5,
            latency_ticks: 2,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WaterClutch {
    pub place_in_ticks: u32,
    pub impact_in_ticks: u32,
    pub fall_distance: f64,
}

fn height_after(y: f64, vy: f64, ticks: u32) -> f64 {
    let (mut y, mut vy) = (y, vy);
    for _ in 0..ticks {
        y += vy;
        vy = (vy - 0.08) * 0.98;
    }
    y
}

pub fn plan_water_clutch(
    y: f64,
    vy: f64,
    ground_y: f64,
    cfg: &ClutchConfig,
) -> Option<WaterClutch> {
    let fall_distance = y - ground_y;
    if fall_distance <= SAFE_FALL {
        return None;
    }
    let impact = ticks_to_impact(y, vy, ground_y)?;
    let in_reach = (0..=impact)
        .find(|&t| height_after(y, vy, t) - ground_y <= cfg.reach)
        .unwrap_or(impact);
    let latest = impact.saturating_sub(cfg.latency_ticks + 1);
    Some(WaterClutch {
        place_in_ticks: latest.max(in_reach).min(impact.saturating_sub(1)),
        impact_in_ticks: impact,
        fall_distance,
    })
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PearlClutch {
    pub throw_in_ticks: u32,
    pub pitch_deg: f64,
    pub flight_ticks: f64,
}

pub fn plan_pearl_clutch(
    y: f64,
    vy: f64,
    ground_y: f64,
    dist: f64,
    dy: f64,
    cfg: &ClutchConfig,
) -> Option<PearlClutch> {
    let impact = ticks_to_impact(y, vy, ground_y)?;
    let pitch = solve_pitch(&Projectile::PEARL, dist, dy)?;
    let flight = flight_ticks(&Projectile::PEARL, pitch, dist, dy)?;
    let needed = flight.ceil() as u32 + cfg.latency_ticks + 1;
    if needed > impact {
        return None;
    }
    Some(PearlClutch {
        throw_in_ticks: impact - needed,
        pitch_deg: pitch,
        flight_ticks: flight,
    })
}

/// Sample 8 escape bearings (allowing +1 step-up, preferring dry land, water fallback) so fleeing
/// never gets pinned against riverbanks, hillsides, or 2-block walls.
pub fn safe_escape_bearing(
    world: &WorldCache,
    pos: (f64, f64, f64),
    bp: BlockPos,
    threat: (f64, f64, f64),
) -> (f64, f64) {
    let base = (pos.2 - threat.2).atan2(pos.0 - threat.0);
    for allow_water in [false, true] {
        for off in [
            0.0_f64,
            0.65,
            -0.65,
            1.3,
            -1.3,
            2.0,
            -2.0,
            std::f64::consts::PI,
        ] {
            let ang = base + off;
            let (dx, dz) = (ang.cos(), ang.sin());
            let mut y = bp.y;
            let mut ok = true;
            for step in 1..=3 {
                let tx = (pos.0 + dx * (step as f64)).floor() as i32;
                let tz = (pos.2 + dz * (step as f64)).floor() as i32;
                let clear_at = |cy: i32| {
                    let f = world.name_at(BlockPos::new(tx, cy, tz));
                    let h = world.name_at(BlockPos::new(tx, cy + 1, tz));
                    let ok_f = is_air_like(f) || (allow_water && f.contains("water"));
                    let ok_h = is_air_like(h) || (allow_water && h.contains("water"));
                    ok_f && ok_h && !is_hazard(f) && !f.contains("lava")
                };
                if clear_at(y) {
                } else if clear_at(y + 1) {
                    y += 1;
                } else {
                    ok = false;
                    break;
                }
                let solid_below = (1..=3).any(|d| {
                    let b = world.name_at(BlockPos::new(tx, y - d, tz));
                    (!is_air_like(b) && !is_liquid(b)) || (allow_water && b.contains("water"))
                });
                if !solid_below {
                    ok = false;
                    break;
                }
            }
            if ok {
                return (pos.0 + dx * 16.0, pos.2 + dz * 16.0);
            }
        }
    }
    (2.0 * pos.0 - threat.0, 2.0 * pos.2 - threat.2)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plans_water_clutch_for_tall_fall() {
        let plan = plan_water_clutch(84.0, 0.0, 64.0, &ClutchConfig::default());
        assert!(plan.is_some());
        assert!(plan.unwrap().place_in_ticks < plan.unwrap().impact_in_ticks);
    }
}
