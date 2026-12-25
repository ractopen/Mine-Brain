//! Mine-Brain AI: Layer-1 reflex, Layer-2 utility, Layer-3 GOAP/HTN, and action modules.
//!
//! Depends on `mb-core` (types, memory), `mb-rules` (Layer-0 rules), and `mb-transport` (control).

pub mod actions;
pub mod ai;
pub mod ctl;
pub mod runlog;
pub mod tick;

pub use actions::{baritone, craft, dragon_run, inventory, native_motor, storage, tasks, tools};
pub use ai::{aim_windmouse, ballistics, brain, combat, goap, mlg, task_engine};
pub use mb_core::{memory, types};

#[cfg(test)]
mod tests;
