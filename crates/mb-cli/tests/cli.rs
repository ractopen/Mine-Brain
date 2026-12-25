use std::process::{Command, Output};

fn run(args: &[&str]) -> Output {
    let home = std::env::temp_dir().join(format!("mb_cli_home_{}", std::process::id()));
    let _ = std::fs::create_dir_all(&home);
    Command::new(env!("CARGO_BIN_EXE_minebrain"))
        .args(args)
        .env("HOME", &home)
        .env_remove("HORIZON_CTL_SOCKET")
        .env_remove("MINEBRAIN_MCP_TOKEN")
        .output()
        .expect("spawn minebrain")
}

fn code(o: &Output) -> i32 {
    o.status.code().unwrap_or(-1)
}

#[test]
fn no_arguments_prints_usage_and_exits_2() {
    let o = run(&[]);
    assert_eq!(code(&o), 2);
    assert!(String::from_utf8_lossy(&o.stderr).contains("--backend"));
}

#[test]
fn unknown_backend_is_rejected() {
    let o = run(&["--backend", "bogus", "status"]);
    assert_eq!(code(&o), 1);
    assert!(String::from_utf8_lossy(&o.stderr).contains("unknown backend"));
}

#[test]
fn unsupported_mc_version_is_rejected() {
    let o = run(&["--mc-version", "1.8.9", "log"]);
    assert_eq!(code(&o), 2);
}

#[test]
fn deaths_works_without_a_game_backend() {
    let o = run(&["--backend", "mcp", "deaths"]);
    assert_eq!(code(&o), 0);
    assert!(String::from_utf8_lossy(&o.stdout).contains("Recorded deaths: 0"));
}

#[test]
fn mcp_requires_a_token() {
    let o = run(&["mcp", "status"]);
    assert_eq!(code(&o), 1);
    assert!(String::from_utf8_lossy(&o.stderr).contains("token"));
}

#[test]
fn no_hacks_flag_is_accepted_globally() {
    let o = run(&["--no-hacks", "deaths"]);
    assert_eq!(code(&o), 0);
    assert!(String::from_utf8_lossy(&o.stdout).contains("Recorded deaths:"));
}
