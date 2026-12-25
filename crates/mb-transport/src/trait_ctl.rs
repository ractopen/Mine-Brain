//! `CtlClient` trait: every high-level command is a default method built on `run_raw`.

use mb_core::types::{BlockPos, InventorySlot, PlayerState};
use serde_json::Value;
use std::collections::HashMap;

/// Structured error returned by `horizon-ctl` or process invocation.
#[derive(Debug, Clone)]
pub struct CtlError(pub String);

impl std::fmt::Display for CtlError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl std::error::Error for CtlError {}

pub type CtlResult<T> = Result<T, CtlError>;

/// Inventory slots, armor slots `(slot, item)`, and offhand item.
pub type InventoryView = (
    Vec<InventorySlot>,
    Vec<(i32, Option<String>)>,
    Option<String>,
);

/// Trait abstracting Horizon control commands so tasks are modular and unit-testable.
///
/// Transports implement only [`CtlClient::run_raw`]; all other methods have protocol defaults
/// (see `protocol.rs`) that tests and alternate backends may override.
pub trait CtlClient {
    /// Execute a raw `horizon-ctl` style command and return its JSON payload.
    fn run_raw(&self, args: &[&str]) -> CtlResult<Value>;

    fn state(&self) -> CtlResult<PlayerState> {
        crate::protocol::state(self)
    }

    fn inventory(&self) -> CtlResult<InventoryView> {
        crate::protocol::inventory(self)
    }

    fn block(&self, pos: BlockPos) -> CtlResult<String> {
        crate::protocol::block(self, pos)
    }

    fn blocks_box(&self, min: BlockPos, max: BlockPos) -> CtlResult<HashMap<BlockPos, String>> {
        crate::protocol::blocks_box(self, min, max)
    }

    fn sky_light(&self, pos: BlockPos) -> CtlResult<u8> {
        crate::protocol::sky_light(self, pos)
    }

    fn find_block(&self, name: &str, radius: i32) -> CtlResult<Vec<BlockPos>> {
        crate::protocol::find_block(self, name, radius)
    }

    fn goto(&self, pos: BlockPos, near: f64, sprint: bool, timeout_s: u32) -> CtlResult<()> {
        crate::protocol::goto(self, pos, near, sprint, timeout_s)
    }

    fn break_block(&self, pos: BlockPos) -> CtlResult<Value> {
        crate::protocol::break_block(self, pos)
    }

    fn place(&self, pos: BlockPos, item: Option<&str>, sneak: bool) -> CtlResult<()> {
        crate::protocol::place(self, pos, item, sneak)
    }

    fn select(&self, item_or_slot: &str) -> CtlResult<()> {
        crate::protocol::select(self, item_or_slot)
    }

    fn collect(&self, radius: i32) -> CtlResult<Value> {
        crate::protocol::collect(self, radius)
    }

    fn open_inventory(&self) -> CtlResult<()> {
        crate::protocol::open_inventory(self)
    }

    fn click_slot(&self, slot: i32, right: bool, shift: bool) -> CtlResult<()> {
        crate::protocol::click_slot(self, slot, right, shift)
    }

    fn close_screen(&self) -> CtlResult<()> {
        crate::protocol::close_screen(self)
    }

    fn look_at(&self, x: f64, y: f64, z: f64) -> CtlResult<()> {
        crate::protocol::look_at(self, x, y, z)
    }

    fn looking_at(&self) -> CtlResult<Option<(BlockPos, String)>> {
        crate::protocol::looking_at(self)
    }

    fn stop(&self) -> CtlResult<()> {
        crate::protocol::stop(self)
    }

    fn chat(&self, message: &str) -> CtlResult<()> {
        crate::protocol::chat(self, message)
    }

    fn command(&self, cmd: &str) -> CtlResult<Value> {
        crate::protocol::command(self, cmd)
    }

    fn messages(&self) -> CtlResult<Vec<String>> {
        crate::protocol::messages(self)
    }

    fn entities(&self, radius: i32) -> CtlResult<Value> {
        crate::protocol::entities(self, radius)
    }

    fn hunt(&self, id_or_mob: &str, timeout_s: u32) -> CtlResult<Value> {
        crate::protocol::hunt(self, id_or_mob, timeout_s)
    }

    fn use_item(&self) -> CtlResult<()> {
        crate::protocol::use_item(self)
    }

    fn interact(&self, pos: BlockPos) -> CtlResult<()> {
        crate::protocol::interact(self, pos)
    }

    fn screen(&self) -> CtlResult<String> {
        crate::protocol::screen(self)
    }

    fn attack(&self, entity_id: Option<&str>) -> CtlResult<()> {
        crate::protocol::attack(self, entity_id)
    }

    fn respawn(&self) -> CtlResult<()> {
        crate::protocol::respawn(self)
    }
}
