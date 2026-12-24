//! CLI command handlers.

use crate::ctx::Ctx;
use mb_ai::baritone::{BaritoneClient, BaritonePrefix};
use mb_ai::craft::craft_3x3;
use mb_ai::ctl::CtlClient;
use mb_ai::inventory::organize_inventory;
use mb_ai::runlog::record_event;
use mb_ai::tasks::GoalRunner;
use mb_ai::types::BlockPos;

#[allow(unused_variables)]
pub fn cmd_status(cx: &mut Ctx) -> i32 {
    let args = &cx.args;
    let ctl = &cx.ctl;
    let memory = &mut cx.memory;
    let mem_path = &cx.mem_path;
    let presets = &cx.presets;
    match ctl.state() {
        Ok(st) => {
            println!(
                "Pos: ({}, {}, {}) | HP: {:.1}/20 | Food: {}/20 | Dim: {} | Held: {}",
                st.block_pos.x,
                st.block_pos.y,
                st.block_pos.z,
                st.health,
                st.food,
                st.dimension,
                st.held.as_deref().unwrap_or("hand")
            );
            0
        }
        Err(e) => {
            eprintln!("Status error: {e}");
            1
        }
    }
}

#[allow(unused_variables)]
pub fn cmd_organize(cx: &mut Ctx) -> i32 {
    let args = &cx.args;
    let ctl = &cx.ctl;
    let memory = &mut cx.memory;
    let mem_path = &cx.mem_path;
    let presets = &cx.presets;
    match organize_inventory(ctl) {
        Ok(moves) => {
            println!("Organized inventory ({moves} move(s))");
            0
        }
        Err(e) => {
            eprintln!("Organize error: {e}");
            1
        }
    }
}

#[allow(unused_variables)]
pub fn cmd_watch(cx: &mut Ctx) -> i32 {
    let args = &cx.args;
    let ctl = &cx.ctl;
    let memory = &mut cx.memory;
    let mem_path = &cx.mem_path;
    let presets = &cx.presets;
    {
        let interval = args.get(2).and_then(|s| s.parse::<u64>().ok()).unwrap_or(5);
        let runner = GoalRunner {
            check_interval_s: interval.max(1),
            min_hp: 10.0,
        };
        let mut last_pos: Option<BlockPos> = None;
        let mut stuck: u32 = 0;
        loop {
            match runner.check_once(ctl, &mut last_pos, &mut stuck) {
                Ok(line) => println!("{line}"),
                Err(e) => {
                    eprintln!("{e}");
                    break 1;
                }
            }
            std::thread::sleep(std::time::Duration::from_secs(runner.check_interval_s));
        }
    }
}

#[allow(unused_variables)]
pub fn cmd_baritone(cx: &mut Ctx) -> i32 {
    let args = &cx.args;
    let ctl = &cx.ctl;
    let memory = &mut cx.memory;
    let mem_path = &cx.mem_path;
    let presets = &cx.presets;
    {
        let mut prefix = BaritonePrefix::SlashB;
        let mut rest_idx = 2;
        if args.get(2).map(String::as_str) == Some("--prefix")
            && let Some(p) = args.get(3)
        {
            prefix = BaritonePrefix::parse(p);
            rest_idx = 4;
        }
        if args.len() <= rest_idx {
            eprintln!("Usage: horizon-mine-rs baritone [--prefix /b|#] <command...>");
            2
        } else {
            let body = args[rest_idx..].join(" ");
            let b = BaritoneClient::new(prefix);
            match b.exec(ctl, &body) {
                Ok(sent) => {
                    println!("Sent to Baritone: {sent}");
                    0
                }
                Err(e) => {
                    eprintln!("Baritone error: {e}");
                    1
                }
            }
        }
    }
}

#[allow(unused_variables)]
pub fn cmd_bmine(cx: &mut Ctx) -> i32 {
    let args = &cx.args;
    let ctl = &cx.ctl;
    let memory = &mut cx.memory;
    let mem_path = &cx.mem_path;
    let presets = &cx.presets;
    {
        if args.len() < 5 {
            eprintln!(
                "Usage: horizon-mine-rs bmine <target_count> <inv_item1,item2,...> <block1> [block2...]"
            );
            2
        } else {
            let target: i32 = args[2].parse().unwrap_or(16);
            let inv_items: Vec<String> = args[3].split(',').map(|s| s.trim().to_string()).collect();
            let blocks: Vec<&str> = args[4..].iter().map(String::as_str).collect();
            let soft_only = blocks.iter().all(|blk| {
                blk.ends_with("_log")
                    || blk.ends_with("_leaves")
                    || matches!(*blk, "dirt" | "grass_block" | "sand" | "gravel" | "clay")
            });
            let b = BaritoneClient::default();
            let _ = organize_inventory(ctl);
            // Enforce hardline Minecraft harvest-tier rules from rules/minecraft_26_3.json!
            if let Ok(rules) = mb_ai::brain::GameRules::load_default()
                && let Ok((slots, _, _)) = ctl.inventory()
            {
                for blk in &blocks {
                    if let Err(reason) = rules.check_can_harvest(blk, &slots) {
                        eprintln!("{reason}");
                        std::process::exit(1);
                    }
                }
            }
            if soft_only {
                let _ = b.exec(ctl, "set allowBreak true");
                let _ = b.exec(ctl, "set allowPlace true");
                std::thread::sleep(std::time::Duration::from_millis(200));
            } else {
                if !mb_ai::baritone::has_any_pickaxe(ctl) {
                    eprintln!(
                        "Refusing to mine {:?} bare-handed! Craft a wooden_pickaxe first.",
                        blocks
                    );
                    std::process::exit(1);
                }
                let _ = b.exec(ctl, "set allowBreak true");
                let _ = b.exec(ctl, "set autoTool true");
                std::thread::sleep(std::time::Duration::from_millis(200));
            }
            match b.mine(ctl, Some(target + 4), &blocks) {
                Ok(sent) => {
                    println!("Started combat-protected Baritone: {sent}");
                    record_event(
                        ctl,
                        "bmine_start",
                        format!("{sent} (target {inv_items:?} >= {target})"),
                    );
                    let res = b.wait_while(ctl, 480, 1000, 8.0, |c| {
                        let (slots, _, _) = c.inventory()?;
                        let count: i32 = slots
                            .iter()
                            .filter(|s| inv_items.iter().any(|it| it == &s.item))
                            .map(|s| s.count)
                            .sum();
                        Ok(count >= target)
                    });
                    let _ = ctl.collect(8);
                    let _ = organize_inventory(ctl);
                    match res {
                        Ok(()) => {
                            println!("Target reached: {:?} >= {target}", inv_items);
                            0
                        }
                        Err(e) => {
                            eprintln!("bmine stopped: {e}");
                            1
                        }
                    }
                }
                Err(e) => {
                    eprintln!("bmine error: {e}");
                    1
                }
            }
        }
    }
}

#[allow(unused_variables)]
pub fn cmd_bgoto(cx: &mut Ctx) -> i32 {
    let args = &cx.args;
    let ctl = &cx.ctl;
    let memory = &mut cx.memory;
    let mem_path = &cx.mem_path;
    let presets = &cx.presets;
    {
        if args.len() < 5 {
            eprintln!("Usage: horizon-mine-rs bgoto <x> <y> <z>");
            2
        } else {
            let x: i32 = args[2].parse().unwrap_or(0);
            let y: i32 = args[3].parse().unwrap_or(64);
            let z: i32 = args[4].parse().unwrap_or(0);
            let pos = BlockPos { x, y, z };
            let b = BaritoneClient::default();
            match b.goto_xyz(ctl, pos) {
                Ok(sent) => {
                    println!("Started combat-protected Baritone: {sent}");
                    match b.wait_while(ctl, 480, 1000, 8.0, |c| {
                        let s = c.state()?;
                        Ok(s.block_pos.manhattan(pos) <= 4)
                    }) {
                        Ok(()) => {
                            let _ = organize_inventory(ctl);
                            println!("Arrived near ({x}, {y}, {z})");
                            0
                        }
                        Err(e) => {
                            eprintln!("bgoto stopped: {e}");
                            1
                        }
                    }
                }
                Err(e) => {
                    eprintln!("bgoto error: {e}");
                    1
                }
            }
        }
    }
}

#[allow(unused_variables)]
pub fn cmd_craft(cx: &mut Ctx) -> i32 {
    let args = &cx.args;
    let ctl = &cx.ctl;
    let memory = &mut cx.memory;
    let mem_path = &cx.mem_path;
    let presets = &cx.presets;
    {
        let Some(recipe) = args.get(2) else {
            eprintln!("Usage: horizon-mine-rs craft <recipe>");
            std::process::exit(2);
        };
        match craft_3x3(ctl, recipe) {
            Ok(msg) => {
                record_event(ctl, "craft", &msg);
                let _ = organize_inventory(ctl);
                println!("{msg}");
                0
            }
            Err(e) => {
                record_event(ctl, "craft_err", format!("{recipe}: {e}"));
                eprintln!("Craft error: {e}");
                1
            }
        }
    }
}
