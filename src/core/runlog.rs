//! Run-log glue: re-exports `mb_core::runlog` and adapts `CtlClient` to `TelemetrySource`.

use crate::ctl::CtlClient;
use mb_transport::CtlTelemetry;
use std::path::Path;

pub use mb_core::runlog::{MobSnapshot, RunEvent, default_log_path, tail_formatted};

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
