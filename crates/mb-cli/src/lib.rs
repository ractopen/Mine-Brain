//! `minebrain` command-line front end.

mod backend;
mod cmd_extra;
mod cmd_smelt;
mod cmd_stash;
mod cmd_status;
mod ctx;
mod usage;

use ctx::Ctx;
use mb_ai::ctl::CtlClient;
use mb_ai::memory::WorldMemory;
use mb_ai::types::Preset;

/// Remove a boolean flag (e.g. `--no-hacks`) from `args`, returning whether it was present.
fn take_bool_flag(args: &mut Vec<String>, flag: &str) -> bool {
    if let Some(i) = args.iter().position(|a| a == flag) {
        args.remove(i);
        true
    } else {
        false
    }
}

/// Remove `--flag value` from `args`, returning the value.
fn take_flag(args: &mut Vec<String>, flag: &str) -> Result<Option<String>, String> {
    let Some(i) = args.iter().position(|a| a == flag) else {
        return Ok(None);
    };
    let Some(v) = args.get(i + 1).cloned() else {
        return Err(format!("{flag} requires a value"));
    };
    args.drain(i..=i + 1);
    Ok(Some(v))
}

fn dispatch(cx: &mut Ctx) -> i32 {
    match cx.args[1].clone().as_str() {
        "status" => cmd_status::cmd_status(cx),
        "organize" => cmd_status::cmd_organize(cx),
        "watch" => cmd_status::cmd_watch(cx),
        "baritone" => cmd_status::cmd_baritone(cx),
        "bmine" => cmd_status::cmd_bmine(cx),
        "bgoto" => cmd_status::cmd_bgoto(cx),
        "craft" => cmd_status::cmd_craft(cx),
        "smelt" => cmd_smelt::cmd_smelt(cx),
        "tasks" => cmd_smelt::cmd_tasks(cx),
        "run-task" => cmd_smelt::cmd_run_task(cx),
        "run-chain" => cmd_smelt::cmd_run_chain(cx),
        "task" => cmd_smelt::cmd_task(cx),
        "goap" => cmd_smelt::cmd_goap(cx),
        "log" => cmd_smelt::cmd_log(cx),
        "dragon-plan" => cmd_smelt::cmd_dragon_plan(cx),
        "stash" => cmd_stash::cmd_stash(cx),
        "withdraw" => cmd_stash::cmd_withdraw(cx),
        "chests" => cmd_stash::cmd_chests(cx),
        "dragon-run" => cmd_stash::cmd_dragon_run(cx),
        "dry-run" | "mine" => cmd_stash::cmd_dry_run(cx),
        "bench" => cmd_extra::cmd_bench(cx),
        "deaths" => cmd_extra::cmd_deaths(cx),
        "mcp" => cmd_extra::cmd_mcp(cx),
        _ => {
            usage::print_usage();
            2
        }
    }
}

/// Run the CLI with process arguments and return the exit code.
pub fn run() -> i32 {
    let mut args: Vec<String> = std::env::args().collect();
    match take_flag(&mut args, "--mc-version") {
        Ok(Some(v)) => {
            if let Err(e) = mb_rules::set_active_version(&v) {
                eprintln!("Error: {e}");
                return 2;
            }
        }
        Ok(None) => {}
        Err(e) => {
            eprintln!("Error: {e} (26.3 | 1.21.11)");
            return 2;
        }
    }
    let no_hacks = take_bool_flag(&mut args, "--no-hacks")
        || std::env::var("MINEBRAIN_NO_HACKS")
            .map(|v| matches!(v.trim(), "1" | "true" | "TRUE" | "yes"))
            .unwrap_or(false);
    let backend = match take_flag(&mut args, "--backend") {
        Ok(b) => b,
        Err(e) => {
            eprintln!("Error: {e} (socket | cli | mcp | native)");
            return 2;
        }
    };
    if args.len() < 2 {
        usage::print_usage();
        return 2;
    }
    // These commands work without a live game backend.
    let offline_ok = matches!(
        args[1].as_str(),
        "mcp" | "deaths" | "log" | "tasks" | "dragon-plan"
    );
    let ctl = match backend::build(backend.as_deref(), offline_ok) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("Error: {e}");
            return 1;
        }
    };
    if no_hacks && !offline_ok {
        // Ensure clean Mors profile with all default-on hack/utility modules turned off, then load it.
        // Avoids `.panic`, which can trigger a client shutdown in some Mors builds.
        if let Ok(home) = std::env::var("HOME") {
            let dir = std::path::PathBuf::from(home)
                .join(".local/share/horizon/horizon-mods/.horizon-mod-data/mors/profiles");
            if dir.is_dir() {
                let profile = "# mors profile 1\n\
                    off auto_reconnect\n\
                    off inventory_move\n\
                    off seed_cracker\n\
                    off anti_exploit\n\
                    off anti_vanish\n\
                    off waypoints\n\
                    off staff_alert\n\
                    off macros\n";
                let _ = std::fs::write(dir.join("NoHacks.mors"), profile);
            }
        }
        let _ = ctl.chat(".profile load NoHacks");
    }
    let mem_path = WorldMemory::default_path();
    let memory = WorldMemory::load(&mem_path);
    let mut cx = Ctx {
        args,
        ctl,
        memory,
        mem_path,
        presets: Preset::builtins(),
    };
    dispatch(&mut cx)
}
