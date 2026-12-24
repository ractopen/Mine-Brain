//! Run-log glue: re-exports `mb_core::runlog` and adapts `CtlClient` to `TelemetrySource`.

use crate::ctl::CtlClient;
use mb_core::telemetry::TelemetrySource;
use mb_core::types::{InventorySlot, PlayerState};
use serde_json::Value;
use std::path::Path;

pub use mb_core::runlog::{MobSnapshot, RunEvent, default_log_path, tail_formatted};

struct CtlTelemetry<'a>(&'a dyn CtlClient);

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

/// Capture a live snapshot of player state, nearby mobs, and key items, then append to JSONL.
pub fn record_event(ctl: &dyn CtlClient, event: &str, detail: impl Into<String>) {
    mb_core::runlog::record_event(&CtlTelemetry(ctl), event, detail);
}

pub fn record_event_to(
    path: &Path,
    ctl: &dyn CtlClient,
    event: &str,
    detail: String,
) -> std::io::Result<()> {
    mb_core::runlog::record_event_to(path, &CtlTelemetry(ctl), event, detail)
}
