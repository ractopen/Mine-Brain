//! CLI command handlers.

use crate::ctx::Ctx;
use mb_ai::baritone::{BaritoneClient, BaritonePrefix};
use mb_ai::ctl::CtlClient;
use mb_ai::dragon_run::{DragonRunConfig, DragonRunTask};
use mb_ai::tasks::{MineTask, Task};

#[allow(unused_variables)]
pub fn cmd_stash(cx: &mut Ctx) -> i32 {
    let args = &cx.args;
    let ctl = &cx.ctl;
    let memory = &mut cx.memory;
    let mem_path = &cx.mem_path;
    let presets = &cx.presets;
    {
        let risk_raw = args.get(2).map(String::as_str).unwrap_or("high");
        let label = args.get(3).map(String::as_str).unwrap_or("base");
        let risk = mb_ai::storage::RiskLevel::parse(risk_raw);
        let world = ctl
            .run_raw(&["state"])
            .ok()
            .and_then(|v| v.get("world").and_then(|x| x.as_str()).map(str::to_string))
            .unwrap_or_else(|| "DragonRun".into());
        match mb_ai::storage::stash_valuables_for_risk(ctl, &world, risk, label) {
            Ok(msg) => {
                println!("{msg}");
                0
            }
            Err(e) => {
                eprintln!("Stash error: {e}");
                1
            }
        }
    }
}

#[allow(unused_variables)]
pub fn cmd_withdraw(cx: &mut Ctx) -> i32 {
    let args = &cx.args;
    let ctl = &cx.ctl;
    let memory = &mut cx.memory;
    let mem_path = &cx.mem_path;
    let presets = &cx.presets;
    {
        let Some(item) = args.get(2) else {
            eprintln!("Usage: minebrain withdraw <item> [count]");
            std::process::exit(2);
        };
        let count = args
            .get(3)
            .and_then(|s| s.parse::<i32>().ok())
            .unwrap_or(64);
        let world = ctl
            .run_raw(&["state"])
            .ok()
            .and_then(|v| v.get("world").and_then(|x| x.as_str()).map(str::to_string))
            .unwrap_or_else(|| "DragonRun".into());
        match mb_ai::storage::withdraw_item_from_chests(ctl, &world, item, count) {
            Ok(got) => {
                println!("Withdrew {got}x {item} from tracked chest(s)");
                0
            }
            Err(e) => {
                eprintln!("Withdraw error: {e}");
                1
            }
        }
    }
}

#[allow(unused_variables)]
pub fn cmd_chests(cx: &mut Ctx) -> i32 {
    let args = &cx.args;
    let ctl = &cx.ctl;
    let memory = &mut cx.memory;
    let mem_path = &cx.mem_path;
    let presets = &cx.presets;
    {
        let world = ctl
            .run_raw(&["state"])
            .ok()
            .and_then(|v| v.get("world").and_then(|x| x.as_str()).map(str::to_string))
            .unwrap_or_else(|| "DragonRun".into());
        if let Some(w) = memory.worlds.get(&world) {
            if w.chests.is_empty() {
                println!("No tracked chests recorded for world '{world}' yet.");
            } else {
                println!("Tracked Chests in '{world}' ({}):", w.chests.len());
                for c in &w.chests {
                    let summary: Vec<String> =
                        c.items.iter().map(|(k, v)| format!("{v}x {k}")).collect();
                    println!(
                        "  - [{}] ({},{},{}) [{}]: {}",
                        c.label,
                        c.pos[0],
                        c.pos[1],
                        c.pos[2],
                        c.dimension,
                        if summary.is_empty() {
                            "empty".into()
                        } else {
                            summary.join(", ")
                        }
                    );
                }
            }
        } else {
            println!("No tracked chests recorded for world '{world}' yet.");
        }
        0
    }
}

#[allow(unused_variables)]
pub fn cmd_dragon_run(cx: &mut Ctx) -> i32 {
    let args = &cx.args;
    let ctl = &cx.ctl;
    let memory = &mut cx.memory;
    let mem_path = &cx.mem_path;
    let presets = &cx.presets;
    {
        let mut cfg = DragonRunConfig::default();
        let mut i = 2;
        while i < args.len() {
            match args[i].as_str() {
                "--no-cheat" => cfg.allow_cheat_locate = false,
                "--cheat-locate" => cfg.allow_cheat_locate = true,
                "--dry-run" => cfg.dry_run = true,
                "--prefix" => {
                    if let Some(p) = args.get(i + 1) {
                        cfg.baritone = BaritoneClient::new(BaritonePrefix::parse(p));
                        i += 1;
                    }
                }
                _ => {}
            }
            i += 1;
        }
        let mut task = DragonRunTask::new(cfg);
        match task.run(ctl, memory) {
            Ok(msg) => {
                println!("{msg}");
                let _ = memory.save(mem_path);
                0
            }
            Err(e) => {
                eprintln!("Dragon run error: {e}");
                1
            }
        }
    }
}

#[allow(unused_variables)]
pub fn cmd_dry_run(cx: &mut Ctx) -> i32 {
    let args = &cx.args;
    let ctl = &cx.ctl;
    let memory = &mut cx.memory;
    let mem_path = &cx.mem_path;
    let presets = &cx.presets;
    {
        let pname = args.get(2).map(String::as_str).unwrap_or("iron-exposed");
        let Some(mut preset) = presets.get(pname).cloned() else {
            eprintln!("Unknown preset '{pname}'");
            std::process::exit(2);
        };
        if let Some(mb) = args.get(3).and_then(|s| s.parse::<i32>().ok()) {
            preset.max_blocks = mb;
        }
        let dry = args[1] == "dry-run";
        let mut task = MineTask::new(pname, preset, dry);
        match task.run(ctl, memory) {
            Ok(msg) => {
                println!("{msg}");
                let _ = memory.save(mem_path);
                0
            }
            Err(e) => {
                eprintln!("Task error: {e}");
                1
            }
        }
    }
}
