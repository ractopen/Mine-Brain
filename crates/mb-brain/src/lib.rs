//! Layer 3 (`mb-brain`): Non-blocking 10-20 Hz tick loop, unified `Blackboard`, Priority Reflex
//! Layer (`Reflex > Combat > Goal`), interruptible `Action` state machine, fixed-pin inventory
//! + sealed trash burial pit, and unified Stage 00-09 Reactive FSM (100% Horizon-Native).

pub mod action;
pub mod action_break;
pub mod advisor;
pub mod blackboard;
pub mod blackboard_state;
pub mod blaze_combat;
pub mod combat;
pub mod craft;
pub mod craft_recipe;
pub mod engine;
#[cfg(test)]
mod engine_tests;
pub mod events;
pub mod inventory;
pub mod inventory_prune;
pub mod loot;
pub mod loot_chest;
pub mod nav;
pub mod nav_vertical;
pub mod nav_walk;
pub mod params;
pub mod portal;
pub mod portal_build;
pub mod portal_ignite;
pub mod portal_mine;
pub mod portal_ruined;
#[cfg(test)]
mod portal_tests;
pub mod reflex;
pub mod reflex_env;
#[cfg(test)]
mod reflex_tests;
pub mod smelt;
pub mod stages_early;
pub mod stages_early_steps;
pub mod stages_end;
pub mod stages_nether;
pub mod stages_nether_fort;
pub mod trace;
pub mod utility;
pub mod verify;

pub use blackboard::{Blackboard, Stage};
pub use engine::{BrainConfig, BrainEngine};
