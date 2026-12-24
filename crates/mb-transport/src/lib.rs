//! Transports for driving a Minecraft client: `CtlClient` trait, persistent NDJSON socket,
//! and `horizon-ctl` subprocess fallback.

mod horizon_cli;
mod horizon_socket;
mod protocol;
mod telemetry;
mod trait_ctl;

pub use horizon_cli::{HorizonCtlCli, find_horizon_ctl};
pub use horizon_socket::{AnyCtl, Endpoint, FallbackCtl, HorizonSocket, SOCKET_ENV};
pub use telemetry::CtlTelemetry;
pub use trait_ctl::{CtlClient, CtlError, CtlResult, InventoryView};
