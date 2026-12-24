//! CLI command handlers.

use crate::ctx::Ctx;
use mb_ai::craft::smelt_items;
use mb_ai::ctl::CtlClient;
use mb_ai::dragon_run::{DragonRunConfig, DragonRunTask};
use mb_ai::goap::GoapPlanner;
use mb_ai::runlog::{default_log_path, tail_formatted};
use mb_ai::task_engine::{TaskEngine, find_tasks_dir, list_json_tasks, load_task_spec};

#[allow(unused_variables)]
pub fn cmd_smelt(cx: &mut Ctx) -> i32 {
    let args = &cx.args;
    let ctl = &cx.ctl;
    let memory = &mut cx.memory;
    let mem_path = &cx.mem_path;
    let presets = &cx.presets;
    {
        let Some(item) = args.get(2) else {
            eprintln!("Usage: horizon-mine-rs smelt <item> [wait_seconds]");
            std::process::exit(2);
        };
        let wait_s = args
            .get(3)
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(12);
        match smelt_items(ctl, item, wait_s) {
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
}

#[allow(unused_variables)]
pub fn cmd_tasks(cx: &mut Ctx) -> i32 {
    let args = &cx.args;
    let ctl = &cx.ctl;
    let memory = &mut cx.memory;
    let mem_path = &cx.mem_path;
    let presets = &cx.presets;
    {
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
}

#[allow(unused_variables)]
pub fn cmd_run_task(cx: &mut Ctx) -> i32 {
    let args = &cx.args;
    let ctl = &cx.ctl;
    let memory = &mut cx.memory;
    let mem_path = &cx.mem_path;
    let presets = &cx.presets;
    {
        let Some(query) = args.get(2) else {
            eprintln!("Usage: horizon-mine-rs run-task <id> [--no-cheat]");
            std::process::exit(2);
        };
        let mut engine = TaskEngine::default();
        if args.iter().any(|a| a == "--no-cheat") {
            engine.allow_cheat_locate = false;
        }
        let dir = find_tasks_dir();
        match load_task_spec(&dir, query).and_then(|spec| engine.run_task(ctl, &spec)) {
            Ok(_) => 0,
            Err(e) => {
                eprintln!("run-task error: {e}");
                1
            }
        }
    }
}

#[allow(unused_variables)]
pub fn cmd_run_chain(cx: &mut Ctx) -> i32 {
    let args = &cx.args;
    let ctl = &cx.ctl;
    let memory = &mut cx.memory;
    let mem_path = &cx.mem_path;
    let presets = &cx.presets;
    {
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
        match engine.run_chain(ctl, &dir, start) {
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
}

#[allow(unused_variables)]
pub fn cmd_task(cx: &mut Ctx) -> i32 {
    let args = &cx.args;
    let ctl = &cx.ctl;
    let memory = &mut cx.memory;
    let mem_path = &cx.mem_path;
    let presets = &cx.presets;
    {
        let Some(query) = args.get(2) else {
            eprintln!("Usage: horizon-mine-rs task <name> (run `horizon-mine-rs tasks` to list)");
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
}

#[allow(unused_variables)]
pub fn cmd_goap(cx: &mut Ctx) -> i32 {
    let args = &cx.args;
    let ctl = &cx.ctl;
    let memory = &mut cx.memory;
    let mem_path = &cx.mem_path;
    let presets = &cx.presets;
    {
        let Some(goal) = args.get(2) else {
            eprintln!(
                "Usage: horizon-mine-rs goap <goal_item> [count] (e.g. iron_armor, diamond_pickaxe, obsidian, dragon_defeated)"
            );
            std::process::exit(2);
        };
        let count: i32 = args.get(3).and_then(|s| s.parse().ok()).unwrap_or(1);
        match mb_ai::goap::GoapLibrary::load_default() {
            Ok(lib) => {
                let state = match ctl.inventory() {
                    Ok((slots, armor, offhand)) => mb_ai::goap::GoapLibrary::state_from_inventory(
                        &slots,
                        &armor,
                        offhand.as_deref(),
                    ),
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
}

#[allow(unused_variables)]
pub fn cmd_log(cx: &mut Ctx) -> i32 {
    let args = &cx.args;
    let ctl = &cx.ctl;
    let memory = &mut cx.memory;
    let mem_path = &cx.mem_path;
    let presets = &cx.presets;
    {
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
}

#[allow(unused_variables)]
pub fn cmd_dragon_plan(cx: &mut Ctx) -> i32 {
    let args = &cx.args;
    let ctl = &cx.ctl;
    let memory = &mut cx.memory;
    let mem_path = &cx.mem_path;
    let presets = &cx.presets;
    {
        let task = DragonRunTask::new(DragonRunConfig {
            dry_run: true,
            ..DragonRunConfig::default()
        });
        match task.summarize_plan(ctl) {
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
}
