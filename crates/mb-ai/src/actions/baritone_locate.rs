//! `/locate structure` parsing and lookup.

use crate::ctl::{CtlClient, CtlResult};
use std::time::Duration;

/// Parse coordinates from Minecraft `/locate structure ...` output such as:
/// `The nearest minecraft:fortress is at [128, ~, -352] (412 blocks away)`
pub fn parse_locate_coords(line: &str) -> Option<(i32, Option<i32>, i32)> {
    let open = line.find('[')?;
    let close = line[open + 1..].find(']')? + open + 1;
    let inner = &line[open + 1..close];
    let parts: Vec<&str> = inner.split(',').map(|s| s.trim()).collect();
    if parts.len() != 3 {
        return None;
    }
    let x = parts[0].parse::<i32>().ok()?;
    let y = if parts[1] == "~" {
        None
    } else {
        Some(parts[1].parse::<i32>().ok()?)
    };
    let z = parts[2].parse::<i32>().ok()?;
    Some((x, y, z))
}

/// Run `/locate structure <id>` (when cheats are enabled) and extract coordinates from chat/command reply.
pub fn locate_structure(
    ctl: &dyn CtlClient,
    structure_id: &str,
) -> CtlResult<Option<(i32, Option<i32>, i32)>> {
    let reply = ctl.command(&format!("locate structure {structure_id}"))?;
    let reply_str = reply.to_string();
    if let Some(coords) = parse_locate_coords(&reply_str) {
        return Ok(Some(coords));
    }
    std::thread::sleep(Duration::from_millis(350));
    if let Ok(msgs) = ctl.messages() {
        for line in msgs.iter().rev() {
            if let Some(coords) = parse_locate_coords(line) {
                return Ok(Some(coords));
            }
        }
    }
    Ok(None)
}
