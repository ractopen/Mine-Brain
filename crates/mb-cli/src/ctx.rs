//! Shared command context.

use mb_ai::ctl::AnyCtl;
use mb_ai::memory::WorldMemory;
use mb_ai::types::Preset;
use std::collections::HashMap;
use std::path::PathBuf;

/// Everything a command handler needs.
pub struct Ctx {
    pub args: Vec<String>,
    pub ctl: AnyCtl,
    pub memory: WorldMemory,
    pub mem_path: PathBuf,
    pub presets: HashMap<String, Preset>,
}
