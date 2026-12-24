//! Source-agnostic telemetry snapshot interface used by the run log.

use crate::types::{InventorySlot, PlayerState};
use serde_json::Value;

/// Read-only game snapshot provider. Transports implement this to feed `runlog`.
pub trait TelemetrySource {
    /// Current player state, if available.
    fn state(&self) -> Option<PlayerState>;
    /// Raw `entities` JSON (`{"entities": [...]}`) within `radius` blocks, if available.
    fn entities(&self, radius: i32) -> Option<Value>;
    /// Current inventory slots, if available.
    fn inventory_slots(&self) -> Option<Vec<InventorySlot>>;
}
