//! CLI entrypoint for `horizon-mine-rs`.

use horizon_mine_rs::baritone::{BaritoneClient, BaritonePrefix};
use horizon_mine_rs::craft::{craft_3x3, smelt_items};
use horizon_mine_rs::ctl::{CtlClient, HorizonCtlCli};
use horizon_mine_rs::dragon_run::{DragonRunConfig, DragonRunTask};
use horizon_mine_rs::goap::GoapPlanner;
use horizon_mine_rs::inventory::organize_inventory;
use horizon_mine_rs::memory::WorldMemory;
use horizon_mine_rs::runlog::{default_log_path, record_event, tail_formatted};
use horizon_mine_rs::task_engine::{TaskEngine, find_tasks_dir, list_json_tasks, load_task_spec};
use horizon_mine_rs::tasks::{GoalRunner, MineTask, Task};
use horizon_mine_rs::types::{BlockPos, Preset};

fn print_usage() {
    eprintln!(
        "minebrain (horizon-mine-rs): 4-Layer Autonomous Minecraft Game-AI (MC 26.3)\n\
         Usage (global flag: --mc-version 26.3|1.21.11):\n\
         \tminebrain status\n\
         \tminebrain organize\n\
         \tminebrain watch [seconds]\n\
         \tminebrain dry-run <preset>\n\
         \tminebrain mine <preset> [max_blocks]\n\
         \tminebrain baritone [--prefix /b|#] <baritone args...>\n\
         \tminebrain bmine <target_count> <inv_item1,item2,...> <block1> [block2...]\n\
         \tminebrain bgoto <x> <y> <z>\n\
         \tminebrain craft <recipe>\n\
         \tminebrain smelt <item> [wait_seconds]\n\
         \tminebrain stash [medium|high|extreme] [label]\n\
         \tminebrain withdraw <item> [count]\n\
         \tminebrain chests\n\
         \tminebrain tasks\n\
         \tminebrain task <name>\n\
         \tminebrain run-task <id> [--no-cheat]\n\
         \tminebrain run-chain [start_id] [--no-cheat]\n\
         \tminebrain goap <goal> [count]\n\
         \tminebrain log [count]\n\
         \tminebrain dragon-plan\n\
         \tminebrain dragon-run [--prefix /b|#] [--no-cheat] [--dry-run]\n\
         Presets: iron-exposed, iron-xray, coal-exposed, diamond-xray"
    );
}

fn main() {
    let mut args: Vec<String> = std::env::args().collect();
    if let Some(i) = args.iter().position(|a| a == "--mc-version") {
        let Some(raw) = args.get(i + 1).cloned() else {
            eprintln!("Error: --mc-version requires a value (26.3 | 1.21.11)");
            std::process::exit(2);
        };
        if let Err(e) = mb_rules::set_active_version(&raw) {
            eprintln!("Error: {e}");
            std::process::exit(2);
        }
        args.drain(i..=i + 1);
    }
    if args.len() < 2 {
        print_usage();
        std::process::exit(2);
    }

    let ctl = match HorizonCtlCli::new() {
        Ok(c) => c,
        Err(e) => {
            eprintln!("Error: {e}");
            std::process::exit(1);
        }
    };

    let mem_path = WorldMemory::default_path();
    let mut memory = WorldMemory::load(&mem_path);
    let presets = Preset::builtins();

    let exit_code = match args[1].as_str() {
        "status" => match ctl.state() {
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
        },
        "organize" => match organize_inventory(&ctl) {
            Ok(moves) => {
                println!("Organized inventory ({moves} move(s))");
                0
            }
            Err(e) => {
                eprintln!("Organize error: {e}");
                1
            }
        },
        "watch" => {
            let interval = args.get(2).and_then(|s| s.parse::<u64>().ok()).unwrap_or(5);
            let runner = GoalRunner {
                check_interval_s: interval.max(1),
                min_hp: 10.0,
            };
            let mut last_pos: Option<BlockPos> = None;
            let mut stuck: u32 = 0;
            loop {
                match runner.check_once(&ctl, &mut last_pos, &mut stuck) {
                    Ok(line) => println!("{line}"),
                    Err(e) => {
                        eprintln!("{e}");
                        break 1;
                    }
                }
                std::thread::sleep(std::time::Duration::from_secs(runner.check_interval_s));
            }
        }
        "baritone" => {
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
                match b.exec(&ctl, &body) {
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
        "bmine" => {
            if args.len() < 5 {
                eprintln!(
                    "Usage: horizon-mine-rs bmine <target_count> <inv_item1,item2,...> <block1> [block2...]"
                );
                2
            } else {
                let target: i32 = args[2].parse().unwrap_or(16);
                let inv_items: Vec<String> =
                    args[3].split(',').map(|s| s.trim().to_string()).collect();
                let blocks: Vec<&str> = args[4..].iter().map(String::as_str).collect();
                let soft_only = blocks.iter().all(|blk| {
                    blk.ends_with("_log")
                        || blk.ends_with("_leaves")
                        || matches!(*blk, "dirt" | "grass_block" | "sand" | "gravel" | "clay")
                });
                let b = BaritoneClient::default();
                let _ = organize_inventory(&ctl);
                // Enforce hardline Minecraft harvest-tier rules from rules/minecraft_26_3.json!
                if let Ok(rules) = horizon_mine_rs::brain::GameRules::load_default()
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
                    let _ = b.exec(&ctl, "set allowBreak true");
                    let _ = b.exec(&ctl, "set allowPlace true");
                    std::thread::sleep(std::time::Duration::from_millis(200));
                } else {
                    if !horizon_mine_rs::baritone::has_any_pickaxe(&ctl) {
                        eprintln!(
                            "Refusing to mine {:?} bare-handed! Craft a wooden_pickaxe first.",
                            blocks
                        );
                        std::process::exit(1);
                    }
                    let _ = b.exec(&ctl, "set allowBreak true");
                    let _ = b.exec(&ctl, "set autoTool true");
                    std::thread::sleep(std::time::Duration::from_millis(200));
                }
                match b.mine(&ctl, Some(target + 4), &blocks) {
                    Ok(sent) => {
                        println!("Started combat-protected Baritone: {sent}");
                        record_event(
                            &ctl,
                            "bmine_start",
                            format!("{sent} (target {inv_items:?} >= {target})"),
                        );
                        let res = b.wait_while(&ctl, 480, 1000, 8.0, |c| {
                            let (slots, _, _) = c.inventory()?;
                            let count: i32 = slots
                                .iter()
                                .filter(|s| inv_items.iter().any(|it| it == &s.item))
                                .map(|s| s.count)
                                .sum();
                            Ok(count >= target)
                        });
                        let _ = ctl.collect(8);
                        let _ = organize_inventory(&ctl);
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
        "bgoto" => {
            if args.len() < 5 {
                eprintln!("Usage: horizon-mine-rs bgoto <x> <y> <z>");
                2
            } else {
                let x: i32 = args[2].parse().unwrap_or(0);
                let y: i32 = args[3].parse().unwrap_or(64);
                let z: i32 = args[4].parse().unwrap_or(0);
                let pos = BlockPos { x, y, z };
                let b = BaritoneClient::default();
                match b.goto_xyz(&ctl, pos) {
                    Ok(sent) => {
                        println!("Started combat-protected Baritone: {sent}");
                        match b.wait_while(&ctl, 480, 1000, 8.0, |c| {
                            let s = c.state()?;
                            Ok(s.block_pos.manhattan(pos) <= 4)
                        }) {
                            Ok(()) => {
                                let _ = organize_inventory(&ctl);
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
        "craft" => {
            let Some(recipe) = args.get(2) else {
                eprintln!("Usage: horizon-mine-rs craft <recipe>");
                std::process::exit(2);
            };
            match craft_3x3(&ctl, recipe) {
                Ok(msg) => {
                    record_event(&ctl, "craft", &msg);
                    let _ = organize_inventory(&ctl);
                    println!("{msg}");
                    0
                }
                Err(e) => {
                    record_event(&ctl, "craft_err", format!("{recipe}: {e}"));
                    eprintln!("Craft error: {e}");
                    1
                }
            }
        }
        "smelt" => {
            let Some(item) = args.get(2) else {
                eprintln!("Usage: horizon-mine-rs smelt <item> [wait_seconds]");
                std::process::exit(2);
            };
            let wait_s = args
                .get(3)
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(12);
            match smelt_items(&ctl, item, wait_s) {
                Ok(msg) => {
                    println!("{msg}");
                    0
                }
                Err(e) => {
                    eprintln!("Smelt error: {e}");
                    1
                }
            }
        }
        "tasks" => {
            let tasks_dir = find_tasks_dir();
            let specs = list_json_tasks(&tasks_dir);
            println!("Executable JSON tasks in {}:", tasks_dir.display());
            for s in &specs {
                println!(
                    "  - {:<32} | {} (next: {})",
                    s.id,
                    s.name,
                    s.next.as_deref().unwrap_or("END")
                );
            }
            0
        }
        "run-task" => {
            let Some(query) = args.get(2) else {
                eprintln!("Usage: horizon-mine-rs run-task <id> [--no-cheat]");
                std::process::exit(2);
            };
            let mut engine = TaskEngine::default();
            if args.iter().any(|a| a == "--no-cheat") {
                engine.allow_cheat_locate = false;
            }
            let dir = find_tasks_dir();
            match load_task_spec(&dir, query).and_then(|spec| engine.run_task(&ctl, &spec)) {
                Ok(_) => 0,
                Err(e) => {
                    eprintln!("run-task error: {e}");
                    1
                }
            }
        }
        "run-chain" => {
            let start = args
                .get(2)
                .filter(|a| !a.starts_with("--"))
                .map(String::as_str)
                .unwrap_or("00_get_wood");
            let mut engine = TaskEngine::default();
            if args.iter().any(|a| a == "--no-cheat") {
                engine.allow_cheat_locate = false;
            }
            let dir = find_tasks_dir();
            match engine.run_chain(&ctl, &dir, start) {
                Ok(done) => {
                    println!("Chain finished: {}", done.join(" -> "));
                    0
                }
                Err(e) => {
                    eprintln!("run-chain error: {e}");
                    1
                }
            }
        }
        "task" => {
            let Some(query) = args.get(2) else {
                eprintln!(
                    "Usage: horizon-mine-rs task <name> (run `horizon-mine-rs tasks` to list)"
                );
                std::process::exit(2);
            };
            let tasks_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tasks");
            let clean = query.trim_end_matches(".md");
            let exact = tasks_dir.join(format!("{clean}.md"));
            let target_path = if exact.is_file() {
                Some(exact)
            } else {
                std::fs::read_dir(&tasks_dir).ok().and_then(|rd| {
                    rd.filter_map(|e| e.ok()).map(|e| e.path()).find(|p| {
                        p.file_stem()
                            .and_then(|s| s.to_str())
                            .map(|s| s.starts_with(clean) || s.contains(clean))
                            .unwrap_or(false)
                    })
                })
            };
            match target_path.and_then(|p| std::fs::read_to_string(&p).ok()) {
                Some(content) => {
                    print!("{content}");
                    0
                }
                None => {
                    eprintln!("Task '{query}' not found in {}", tasks_dir.display());
                    1
                }
            }
        }
        "goap" => {
            let Some(goal) = args.get(2) else {
                eprintln!(
                    "Usage: horizon-mine-rs goap <goal_item> [count] (e.g. iron_armor, diamond_pickaxe, obsidian, dragon_defeated)"
                );
                std::process::exit(2);
            };
            let count: i32 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(1);
            match horizon_mine_rs::goap::GoapLibrary::load_default() {
                Ok(lib) => {
                    let state = match ctl.inventory() {
                        Ok((slots, armor, offhand)) => {
                            horizon_mine_rs::goap::GoapLibrary::state_from_inventory(
                                &slots,
                                &armor,
                                offhand.as_deref(),
                            )
                        }
                        Err(_) => std::collections::BTreeMap::new(),
                    };
                    match lib.plan(&state, goal, count) {
                        Ok(plan) => {
                            println!(
                                "GOAP Plan for '{}' (est ~{}s, {} step(s)):",
                                plan.goal,
                                plan.total_cost_s,
                                plan.steps.len()
                            );
                            for (idx, step) in plan.steps.iter().enumerate() {
                                println!(
                                    "  {:>2}. {:<24} x{:<2} (~{}s)",
                                    idx + 1,
                                    step.action_id,
                                    step.repeat,
                                    step.total_cost_s
                                );
                            }
                            0
                        }
                        Err(e) => {
                            eprintln!("GOAP error: {e}");
                            1
                        }
                    }
                }
                Err(e) => {
                    eprintln!("GOAP load error: {e}");
                    1
                }
            }
        }
        "log" => {
            let n: usize = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(20);
            let path = default_log_path();
            let lines = tail_formatted(&path, n);
            if lines.is_empty() {
                println!("No run events logged yet at {}", path.display());
            } else {
                println!("Last {} run event(s) from {}:", lines.len(), path.display());
                for line in lines {
                    println!("{line}");
                }
            }
            0
        }
        "dragon-plan" => {
            let task = DragonRunTask::new(DragonRunConfig {
                dry_run: true,
                ..DragonRunConfig::default()
            });
            match task.summarize_plan(&ctl) {
                Ok(out) => {
                    println!("{out}");
                    0
                }
                Err(e) => {
                    eprintln!("Dragon plan error: {e}");
                    1
                }
            }
        }
        "stash" => {
            let risk_raw = args.get(2).map(String::as_str).unwrap_or("high");
            let label = args.get(3).map(String::as_str).unwrap_or("base");
            let risk = horizon_mine_rs::storage::RiskLevel::parse(risk_raw);
            let world = ctl
                .run_raw(&["state"])
                .ok()
                .and_then(|v| v.get("world").and_then(|x| x.as_str()).map(str::to_string))
                .unwrap_or_else(|| "DragonRun".into());
            match horizon_mine_rs::storage::stash_valuables_for_risk(&ctl, &world, risk, label) {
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
        "withdraw" => {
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
            match horizon_mine_rs::storage::withdraw_item_from_chests(&ctl, &world, item, count) {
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
        "chests" => {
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
        "dragon-run" => {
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
            match task.run(&ctl, &mut memory) {
                Ok(msg) => {
                    println!("{msg}");
                    let _ = memory.save(&mem_path);
                    0
                }
                Err(e) => {
                    eprintln!("Dragon run error: {e}");
                    1
                }
            }
        }
        "dry-run" | "mine" => {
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
            match task.run(&ctl, &mut memory) {
                Ok(msg) => {
                    println!("{msg}");
                    let _ = memory.save(&mem_path);
                    0
                }
                Err(e) => {
                    eprintln!("Task error: {e}");
                    1
                }
            }
        }
        _ => {
            print_usage();
            2
        }
    };

    std::process::exit(exit_code);
}
