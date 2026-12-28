//! Layer 3 (`mb-brain`): Non-blocking 10-20 Hz tick loop, unified `Blackboard`, Priority Reflex
//! Layer (`Reflex > Combat > Goal`), interruptible `Action` state machine, fixed-pin inventory
//! + sealed trash burial pit, and unified Stage 00-09 Reactive FSM (100% Horizon-Native).

pub mod action;
pub mod advisor;
pub mod blackboard;
pub mod craft;
pub mod engine;
pub mod inventory;
pub mod loot;
pub mod nav;
pub mod params;
pub mod portal;
pub mod portal_build;
pub mod reflex;
pub mod smelt;
pub mod stages_early;
pub mod stages_end;
pub mod stages_nether;
pub mod trace;
pub mod utility;

pub use blackboard::{Blackboard, Stage};
pub use engine::{BrainConfig, BrainEngine};
