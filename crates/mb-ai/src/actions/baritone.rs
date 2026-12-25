//! Baritone native-mod bridge over `horizon-ctl` (`Mors` `/b ...` and `luhnox`/`presto` `#...`).

use crate::ctl::{CtlClient, CtlResult};
use crate::tools::PICKAXES;
use crate::types::BlockPos;
use std::time::Duration;

/// Return true if any pickaxe exists in inventory (`0..35`).
pub fn has_any_pickaxe(ctl: &dyn CtlClient) -> bool {
    ctl.inventory()
        .map(|(slots, _, _)| slots.iter().any(|s| PICKAXES.contains(&s.item.as_str())))
        .unwrap_or(false)
}

/// Supported Baritone command invocation styles across Horizon native ports.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BaritonePrefix {
    /// Mors (`fosoaq/baritone-mors`) and `awake-devel/baritone-rs`: `/b <args>` via `horizon-ctl command`.
    SlashB,
    /// `luhnox/horizon-baritone` and `presto`: `#<args>` via `horizon-ctl chat`.
    Hash,
}

impl BaritonePrefix {
    pub fn parse(s: &str) -> Self {
        match s.trim().to_lowercase().as_str() {
            "#" | "hash" | "luhnox" | "presto" => Self::Hash,
            _ => Self::SlashB,
        }
    }

    pub fn format_command(self, body: &str) -> String {
        let trimmed = body.trim();
        match self {
            Self::SlashB => format!("/b {trimmed}"),
            Self::Hash => format!("#{trimmed}"),
        }
    }
}

/// High-level client that drives an in-game Horizon Baritone native mod via `horizon-ctl`.
#[derive(Debug, Clone, Copy)]
pub struct BaritoneClient {
    pub prefix: BaritonePrefix,
}

impl Default for BaritoneClient {
    fn default() -> Self {
        Self {
            prefix: BaritonePrefix::SlashB,
        }
    }
}

impl BaritoneClient {
    pub fn new(prefix: BaritonePrefix) -> Self {
        Self { prefix }
    }

    /// Dispatch a raw Baritone subcommand (e.g. `"mine 16 diamond_ore"` or `"goto 100 64 -200"`).
    pub fn exec(&self, ctl: &dyn CtlClient, body: &str) -> CtlResult<String> {
        let trimmed = body.trim();
        let formatted = self.prefix.format_command(trimmed);
        match self.prefix {
            BaritonePrefix::SlashB => {
                // `horizon-ctl command "b ..."` invokes Horizon's native command hook (`Game::native_command`).
                let cmd = format!("b {trimmed}");
                if ctl.command(&cmd).is_err() {
                    ctl.chat(&formatted)?;
                }
            }
            BaritonePrefix::Hash => {
                ctl.chat(&formatted)?;
            }
        }
        Ok(formatted)
    }

    /// Apply safe, fast survival defaults inside Baritone.
    /// Tunes mining loiter & break penalties for human-speed mining and sleeps 150ms so Baritone commits them.
    pub fn configure_survival(&self, ctl: &dyn CtlClient, legit_mine: bool) -> CtlResult<()> {
        let can_break = has_any_pickaxe(ctl);
        let has_water_bucket = ctl
            .inventory()
            .map(|(slots, _, _)| slots.iter().any(|s| s.item == "water_bucket"))
            .unwrap_or(false);
        let avoid_breaking = if can_break {
            "crafting_table,furnace,chest,trapped_chest"
        } else {
            "crafting_table,furnace,chest,trapped_chest,stone,cobblestone,deepslate,andesite,diorite,granite,tuff"
        };
        let settings = [
            ("allowSprint", "true"),
            ("allowBreak", if can_break { "true" } else { "false" }),
            ("allowPlace", "true"),
            ("allowParkour", "false"),
            ("allowDiagonalAscend", "false"),
            ("allowDiagonalDescend", "true"),
            ("allowDownward", "true"),
            ("breakFromAbove", "true"),
            ("goalBreakFromAbove", "true"),
            (
                "allowWaterBucketFall",
                if has_water_bucket { "true" } else { "false" },
            ),
            ("maxFallHeightNoWater", "3"),
            ("avoidance", "true"),
            // baritone-rs v0.1.0 autoTool can select empty hotbar slots on stone; Mine-Brain selects tools explicitly.
            ("autoTool", "false"),
            ("enterPortal", "false"),
            ("antiCheatCompatibility", "false"),
            (
                "blockBreakAdditionalPenalty",
                if can_break { "0.5" } else { "8.0" },
            ),
            ("blocksToAvoidBreaking", avoid_breaking),
            // Wait long enough for mined item entities to settle & get picked up without sluggish pauses.
            ("mineDropLoiterDurationMSThanksLouca", "350"),
            ("legitMine", if legit_mine { "true" } else { "false" }),
        ];
        for (k, v) in settings {
            let _ = self.exec(ctl, &format!("set {k} {v}"));
        }
        crate::tick::wait(Duration::from_millis(150));
        Ok(())
    }

    /// Apply stricter hazard avoidance for the Nether.
    pub fn configure_nether(&self, ctl: &dyn CtlClient) -> CtlResult<()> {
        let settings = [
            ("avoidance", "true"),
            ("mobAvoidanceCoefficient", "2.5"),
            ("allowWaterBucketFall", "false"),
            ("maxFallHeightNoWater", "3"),
            ("allowParkour", "false"),
        ];
        for (k, v) in settings {
            let _ = self.exec(ctl, &format!("set {k} {v}"));
        }
        Ok(())
    }

    pub fn goto_xyz(&self, ctl: &dyn CtlClient, pos: BlockPos) -> CtlResult<String> {
        self.exec(ctl, &format!("goto {} {} {}", pos.x, pos.y, pos.z))
    }

    pub fn goto_xz(&self, ctl: &dyn CtlClient, x: i32, z: i32) -> CtlResult<String> {
        self.exec(ctl, &format!("goto {x} {z}"))
    }

    pub fn goto_block(&self, ctl: &dyn CtlClient, block: &str) -> CtlResult<String> {
        self.exec(ctl, &format!("goto {block}"))
    }

    pub fn mine(
        &self,
        ctl: &dyn CtlClient,
        count: Option<i32>,
        blocks: &[&str],
    ) -> CtlResult<String> {
        let list = blocks.join(" ");
        match count {
            Some(n) if n > 0 => self.exec(ctl, &format!("mine {n} {list}")),
            _ => self.exec(ctl, &format!("mine {list}")),
        }
    }

    pub fn explore(&self, ctl: &dyn CtlClient) -> CtlResult<String> {
        self.exec(ctl, "explore")
    }

    pub fn surface(&self, ctl: &dyn CtlClient) -> CtlResult<String> {
        self.exec(ctl, "surface")
    }

    pub fn farm(&self, ctl: &dyn CtlClient) -> CtlResult<String> {
        self.exec(ctl, "farm")
    }

    pub fn follow_entity(&self, ctl: &dyn CtlClient, entity: &str) -> CtlResult<String> {
        self.exec(ctl, &format!("follow entity {entity}"))
    }

    pub fn pause(&self, ctl: &dyn CtlClient) -> CtlResult<String> {
        self.exec(ctl, "pause")
    }

    pub fn resume(&self, ctl: &dyn CtlClient) -> CtlResult<String> {
        self.exec(ctl, "resume")
    }

    pub fn stop(&self, ctl: &dyn CtlClient) -> CtlResult<String> {
        self.exec(ctl, "stop")
    }
}

pub use super::baritone_hostile::*;
pub use super::baritone_locate::*;
pub use super::baritone_recovery::*;
