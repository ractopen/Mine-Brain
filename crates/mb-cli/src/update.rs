//! Self-update & background auto-update for `minebrain` (`minebrain update [--check]`).
//!
//! Prefers pulling directly from the local GitHub clone (`git pull --ff-only` + rebuild)
//! so branch updates apply immediately without waiting for `v*` release tags; falls back
//! to GitHub Releases (`gh release download`) when not running from a git clone.

use std::path::{Path, PathBuf};
use std::process::Command;

const REPO: &str = "ractopen/Mine-Brain";
const CURRENT_VER: &str = env!("CARGO_PKG_VERSION");

fn bin_path() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if exe
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n == "minebrain")
        {
            return exe;
        }
    }
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
    PathBuf::from(home).join(".local/bin/minebrain")
}

fn find_git_repo() -> Option<PathBuf> {
    let compile_root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent);
    if let Some(r) = compile_root {
        if r.join(".git").exists() {
            return Some(r.to_path_buf());
        }
    }
    let home = std::env::var("HOME").ok()?;
    let fallback = PathBuf::from(home).join("Personal/Mine-Brain");
    fallback.join(".git").exists().then_some(fallback)
}

fn git_has_upstream_updates(repo: &Path) -> Option<String> {
    let fetch = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["fetch", "--quiet", "origin"])
        .status()
        .ok()?;
    if !fetch.success() {
        return None;
    }
    let local = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["rev-parse", "HEAD"])
        .output()
        .ok()?;
    let remote = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["rev-parse", "@{u}"])
        .output()
        .ok()?;
    if !local.status.success() || !remote.status.success() {
        return None;
    }
    let l = String::from_utf8_lossy(&local.stdout).trim().to_string();
    let r = String::from_utf8_lossy(&remote.stdout).trim().to_string();
    if l != r && !r.is_empty() {
        Some(r[..r.len().min(7)].to_string())
    } else {
        None
    }
}

fn git_pull_and_swap(repo: &Path) -> Result<String, String> {
    let pull = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["pull", "--ff-only"])
        .status()
        .map_err(|e| format!("git pull failed: {e}"))?;
    if !pull.success() {
        return Err("git pull --ff-only failed (local changes?)".into());
    }
    let build = Command::new("cargo")
        .current_dir(repo)
        .args(["build", "-p", "mb-cli"])
        .status()
        .map_err(|e| format!("cargo build failed: {e}"))?;
    if !build.success() {
        return Err("cargo build -p mb-cli failed".into());
    }
    let built = repo.join("target/debug/minebrain");
    let dst = bin_path();
    if let Some(parent) = dst.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let stage = dst.with_extension("new");
    std::fs::copy(&built, &stage).map_err(|e| format!("copy failed: {e}"))?;
    let _ = Command::new("chmod").arg("+x").arg(&stage).status();
    std::fs::rename(&stage, &dst).map_err(|e| format!("swap failed: {e}"))?;
    let sha_out = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["rev-parse", "--short", "HEAD"])
        .output()
        .map_err(|e| e.to_string())?;
    Ok(String::from_utf8_lossy(&sha_out.stdout).trim().to_string())
}

fn parse_ver(tag: &str) -> (u64, u64, u64) {
    let clean = tag.trim().trim_start_matches('v');
    let mut parts = clean.split('.').map(|p| p.parse::<u64>().unwrap_or(0));
    (
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
    )
}

fn latest_release_tag() -> Option<String> {
    let out = Command::new("gh")
        .args([
            "release", "view", "--repo", REPO, "--json", "tagName", "-q", ".tagName",
        ])
        .output()
        .ok()?;
    if out.status.success() {
        let tag = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if !tag.is_empty() {
            return Some(tag);
        }
    }
    None
}

fn download_and_swap(tag: &str) -> Result<PathBuf, String> {
    let tmp = std::env::temp_dir().join(format!("mb_update_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).map_err(|e| format!("mkdir failed: {e}"))?;

    let dl = Command::new("gh")
        .args([
            "release",
            "download",
            tag,
            "--repo",
            REPO,
            "--pattern",
            "*x86_64-unknown-linux-gnu.tar.gz",
            "-D",
        ])
        .arg(&tmp)
        .status()
        .map_err(|e| format!("gh release download failed: {e}"))?;
    if !dl.success() {
        let _ = std::fs::remove_dir_all(&tmp);
        return Err(format!("Failed to download release {tag}"));
    }

    let archive = std::fs::read_dir(&tmp)
        .map_err(|e| e.to_string())?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .find(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.ends_with(".tar.gz"))
        })
        .ok_or_else(|| "Release archive not found".to_string())?;

    let untar = Command::new("tar")
        .arg("-xzf")
        .arg(&archive)
        .arg("-C")
        .arg(&tmp)
        .status()
        .map_err(|e| format!("tar failed: {e}"))?;
    if !untar.success() {
        let _ = std::fs::remove_dir_all(&tmp);
        return Err("tar extraction failed".into());
    }

    let extracted_bin = std::fs::read_dir(&tmp)
        .map_err(|e| e.to_string())?
        .filter_map(Result::ok)
        .map(|e| e.path().join("minebrain"))
        .find(|p| p.is_file())
        .ok_or_else(|| "Extracted minebrain binary not found".to_string())?;

    let dst = bin_path();
    if let Some(parent) = dst.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let stage = dst.with_extension("new");
    std::fs::copy(&extracted_bin, &stage).map_err(|e| format!("copy failed: {e}"))?;
    let _ = Command::new("chmod").arg("+x").arg(&stage).status();
    std::fs::rename(&stage, &dst).map_err(|e| format!("atomic swap failed: {e}"))?;
    let _ = std::fs::remove_dir_all(&tmp);
    Ok(dst)
}

/// Check for updates (git upstream first, then GitHub Releases); if `check_only` is false, apply it.
pub fn run_update(check_only: bool) -> Result<Option<String>, String> {
    if let Some(repo) = find_git_repo() {
        if let Some(sha) = git_has_upstream_updates(&repo) {
            if check_only {
                return Ok(Some(sha));
            }
            let new_sha = git_pull_and_swap(&repo)?;
            println!("[Update] Pulled & rebuilt minebrain ({new_sha})");
            return Ok(Some(new_sha));
        }
        return Ok(None);
    }

    let Some(tag) = latest_release_tag() else {
        return Ok(None);
    };
    if parse_ver(&tag) <= parse_ver(CURRENT_VER) {
        return Ok(None);
    }
    if check_only {
        return Ok(Some(tag));
    }
    let dst = download_and_swap(&tag)?;
    println!("[Update] Updated {} -> {tag}", dst.display());
    Ok(Some(tag))
}

/// Non-blocking background auto-updater spawned on `run` / `tui` startup.
pub fn spawn_background_auto_update() {
    if std::env::var("MINEBRAIN_NO_AUTO_UPDATE").is_ok_and(|v| v == "1") {
        return;
    }
    std::thread::spawn(|| {
        if let Ok(Some(ver)) = run_update(false) {
            eprintln!("[Auto-Update] Staged {ver} for next launch.");
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_semver_tags_for_update_comparison() {
        assert!(parse_ver("v0.5.1") > parse_ver("0.5.0"));
        assert_eq!(parse_ver("v0.5.0"), parse_ver("0.5.0"));
    }
}
