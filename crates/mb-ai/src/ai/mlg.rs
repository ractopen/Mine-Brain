//! Fall-clutch timing for water-bucket and ender-pearl saves.

use super::ballistics::{Projectile, flight_ticks, solve_pitch};

/// Falls up to this many blocks deal no damage.
pub const SAFE_FALL: f64 = 3.0;

/// Ticks until a falling player at height `y` with vertical velocity `vy` reaches `ground_y`
/// (feet height of the landing surface). Vertical velocity follows `v = (v - 0.08) * 0.98`.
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

/// Clutch settings.
#[derive(Debug, Clone, Copy)]
pub struct ClutchConfig {
    /// Maximum distance at which a block can be targeted.
    pub reach: f64,
    /// Ticks between sending the action and the world reflecting it (ping and processing).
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

/// When to place water.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WaterClutch {
    /// Ticks from now until the bucket should be used (0 = immediately).
    pub place_in_ticks: u32,
    /// Ticks from now until ground contact.
    pub impact_in_ticks: u32,
    pub fall_distance: f64,
}

/// Plan a water-bucket clutch. Returns `None` if the fall is harmless or impact cannot be computed.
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
    // First tick at which the landing block is within reach (feet height above ground).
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

fn height_after(y: f64, vy: f64, ticks: u32) -> f64 {
    let (mut y, mut vy) = (y, vy);
    for _ in 0..ticks {
        y += vy;
        vy = (vy - 0.08) * 0.98;
    }
    y
}

/// When to throw an ender pearl so the teleport happens before impact.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PearlClutch {
    pub throw_in_ticks: u32,
    pub pitch_deg: f64,
    pub flight_ticks: f64,
}

/// Plan a pearl clutch toward a landing spot `dist` blocks away horizontally and `dy` blocks above
/// the thrower. `None` if the pearl cannot reach the spot or would land after the player does.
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
