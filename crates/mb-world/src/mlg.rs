//! Fall-clutch timing for water-bucket and ender-pearl saves.

use crate::ballistics::{Projectile, flight_ticks, solve_pitch};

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
