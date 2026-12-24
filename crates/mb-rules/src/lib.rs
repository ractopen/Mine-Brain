//! Versioned Layer-0 rule packs (`rules/mc-<version>/`) with validation on load.

mod game_rules;
mod goap_data;

pub use game_rules::{GameRules, HarvestRule, MobProfile, ReflexThresholds};
pub use goap_data::{GoapAction, GoapLibrary};

use std::fs;
use std::path::PathBuf;
use std::sync::OnceLock;

/// Minecraft versions that ship a rule pack.
pub const SUPPORTED_VERSIONS: &[&str] = &["26.3", "1.21.11"];
/// Version used when none is selected.
pub const DEFAULT_VERSION: &str = "26.3";
/// Environment variable that selects the rule pack version.
pub const VERSION_ENV: &str = "MINEBRAIN_MC_VERSION";

static ACTIVE: OnceLock<String> = OnceLock::new();

/// Validate and normalize a version string such as `26.3` or `mc-1.21.11`.
pub fn parse_version(raw: &str) -> Result<String, String> {
    let v = raw.trim().trim_start_matches("mc-");
    if SUPPORTED_VERSIONS.contains(&v) {
        Ok(v.to_string())
    } else {
        Err(format!(
            "unsupported Minecraft version '{raw}' (supported: {})",
            SUPPORTED_VERSIONS.join(", ")
        ))
    }
}

/// Select the rule pack version for this process. Only the first call takes effect.
pub fn set_active_version(raw: &str) -> Result<(), String> {
    let v = parse_version(raw)?;
    let _ = ACTIVE.set(v);
    Ok(())
}

/// Active version: explicit selection, then `MINEBRAIN_MC_VERSION`, then the default.
pub fn active_version() -> String {
    if let Some(v) = ACTIVE.get() {
        return v.clone();
    }
    std::env::var(VERSION_ENV)
        .ok()
        .and_then(|raw| parse_version(&raw).ok())
        .unwrap_or_else(|| DEFAULT_VERSION.to_string())
}

fn candidate_paths(rel: &str) -> Vec<PathBuf> {
    let mut paths = vec![PathBuf::from(rel)];
    if let Some(dir) = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(PathBuf::from))
    {
        paths.push(dir.join(rel));
    }
    // `crates/mb-rules` -> repository root.
    paths.push(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(rel),
    );
    paths
}

fn read_pack(version: &str, file: &str) -> Result<String, String> {
    let v = parse_version(version)?;
    let rel = format!("rules/mc-{v}/{file}");
    for p in candidate_paths(&rel) {
        if p.is_file() {
            return fs::read_to_string(&p).map_err(|e| format!("read {}: {e}", p.display()));
        }
    }
    Err(format!("{rel} not found"))
}

/// Parse and validate a `rules.json` document.
pub fn parse_rules(raw: &str) -> Result<GameRules, String> {
    let rules: GameRules = serde_json::from_str(raw).map_err(|e| format!("parse rules: {e}"))?;
    rules.validate()?;
    Ok(rules)
}

/// Parse and validate a `goap_actions.json` document.
pub fn parse_goap(raw: &str) -> Result<GoapLibrary, String> {
    let lib: GoapLibrary = serde_json::from_str(raw).map_err(|e| format!("parse goap: {e}"))?;
    lib.validate()?;
    Ok(lib)
}

/// Load `rules/mc-<version>/rules.json`.
pub fn load_rules(version: &str) -> Result<GameRules, String> {
    let rules = parse_rules(&read_pack(version, "rules.json")?)?;
    check_declared_version(version, &rules.mc_version)?;
    Ok(rules)
}

/// Load `rules/mc-<version>/goap_actions.json`.
pub fn load_goap(version: &str) -> Result<GoapLibrary, String> {
    let lib = parse_goap(&read_pack(version, "goap_actions.json")?)?;
    check_declared_version(version, &lib.mc_version)?;
    Ok(lib)
}

fn check_declared_version(requested: &str, declared: &str) -> Result<(), String> {
    let want = parse_version(requested)?;
    if want == declared {
        Ok(())
    } else {
        Err(format!(
            "pack declares mc_version '{declared}' but '{want}' was requested"
        ))
    }
}
