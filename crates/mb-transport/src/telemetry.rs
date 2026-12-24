//! Adapter exposing any [`CtlClient`] as an `mb-core` [`TelemetrySource`].

use crate::trait_ctl::CtlClient;
use mb_core::telemetry::TelemetrySource;
use mb_core::types::{InventorySlot, PlayerState};
use serde_json::Value;

/// Borrowed adapter feeding the run log from a live control client.
pub struct CtlTelemetry<'a>(pub &'a dyn CtlClient);

impl TelemetrySource for CtlTelemetry<'_> {
    fn state(&self) -> Option<PlayerState> {
        self.0.state().ok()
    }
    fn entities(&self, radius: i32) -> Option<Value> {
        self.0.entities(radius).ok()
    }
    fn inventory_slots(&self) -> Option<Vec<InventorySlot>> {
        self.0.inventory().ok().map(|(slots, _, _)| slots)
    }
}
