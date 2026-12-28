//! Layer 1 (`mb-protocol`): Persistent Horizon socket client, core domain types,
//! batched tick snapshots, and world-keyed persistent `run_state.json`.

pub mod client;
pub mod input;
pub mod parse;
pub mod run_state;
pub mod socket;
pub mod types;

pub use client::{HorizonClient, MockClient};
pub use input::{InputController, InputState, steer_toward};
pub use run_state::{ChestRecord, RunState};
pub use socket::{Endpoint, HorizonSocket};
pub use types::{
    BlockPos, CtlError, CtlResult, EntityInfo, InventorySlot, PlayerState, TickSnapshot,
    strip_mc_prefix,
};
