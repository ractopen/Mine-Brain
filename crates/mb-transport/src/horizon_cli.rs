//! `horizon-ctl` subprocess transport (fallback; spawns one process per call).

use crate::trait_ctl::{CtlClient, CtlError, CtlResult};
use serde_json::Value;
use std::path::PathBuf;
use std::process::Command;

/// Discover `horizon-ctl` / `horizon-ctl.exe` on Linux, macOS, and Windows.
/// Prefers clean vanilla Horizon launcher builds (zero Baritone/Mors needed) over modded installs.
pub fn find_horizon_ctl() -> CtlResult<PathBuf> {
    if let Ok(path) = std::env::var("HORIZON_CTL") {
        let p = PathBuf::from(path);
        if p.is_file() {
            return Ok(p);
        }
    }
    let exe_name = if cfg!(windows) {
        "horizon-ctl.exe"
    } else {
        "horizon-ctl"
    };
    let mut version_roots: Vec<PathBuf> = Vec::new();
    if let Ok(local_app) = std::env::var("LOCALAPPDATA") {
        version_roots.push(
            PathBuf::from(local_app)
                .join("horizon-launcher")
                .join("versions"),
        );
    }
    if let Ok(app_data) = std::env::var("APPDATA") {
        version_roots.push(
            PathBuf::from(app_data)
                .join("horizon-launcher")
                .join("versions"),
        );
    }
    if let Ok(home) = std::env::var("HOME").or_else(|_| std::env::var("USERPROFILE")) {
        version_roots.push(PathBuf::from(&home).join(".local/share/horizon-launcher/versions"));
        version_roots
            .push(PathBuf::from(&home).join(".local/share/horizon-offline-launcher/versions"));
        version_roots.push(
            PathBuf::from(&home).join("Library/Application Support/horizon-launcher/versions"),
        );
        version_roots.push(PathBuf::from(&home).join("Apps/mors-baritone/versions"));
    }

    let mut candidates: Vec<(bool, String, PathBuf)> = Vec::new();
    for versions in version_roots {
        if let Ok(entries) = std::fs::read_dir(versions) {
            for e in entries.filter_map(|e| e.ok()) {
                let name = e.file_name().to_string_lossy().to_string();
                let p = e.path().join(exe_name);
                if p.is_file() {
                    // Prefer clean vanilla Horizon builds (`!is_mors`) over modded `native-*` builds.
                    let is_clean = !name.starts_with("native-");
                    candidates.push((is_clean, name, p));
                }
            }
        }
    }
    candidates.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    if let Some((_, _, best)) = candidates.pop() {
        return Ok(best);
    }
    Ok(PathBuf::from(exe_name))
}

/// Real CLI client wrapping `horizon-ctl`.
#[derive(Debug, Clone)]
pub struct HorizonCtlCli {
    pub ctl_bin: PathBuf,
    /// Optional explicit Horizon control socket passed via `--socket` (from `HORIZON_SOCKET`).
    pub socket_path: Option<PathBuf>,
}

impl HorizonCtlCli {
    pub fn new() -> CtlResult<Self> {
        let socket_path = std::env::var("HORIZON_SOCKET")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .map(PathBuf::from);
        Ok(Self {
            ctl_bin: find_horizon_ctl()?,
            socket_path,
        })
    }
}

impl CtlClient for HorizonCtlCli {
    fn run_raw(&self, args: &[&str]) -> CtlResult<Value> {
        let mut cmd = Command::new(&self.ctl_bin);
        if let Some(sock) = &self.socket_path {
            cmd.arg("--socket").arg(sock);
        }
        let output = cmd
            .args(args)
            .output()
            .map_err(|e| CtlError(format!("failed to spawn horizon-ctl: {e}")))?;

        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        let payload: Value = stdout
            .lines()
            .last()
            .and_then(|line| serde_json::from_str(line).ok())
            .unwrap_or(Value::Null);

        if !output.status.success() || payload.get("error").is_some() {
            let msg = payload
                .get("error")
                .and_then(|v| v.as_str())
                .map(str::to_string)
                .or({
                    if !stderr.is_empty() {
                        Some(stderr)
                    } else {
                        None
                    }
                })
                .or({
                    if !stdout.is_empty() {
                        Some(stdout)
                    } else {
                        None
                    }
                })
                .unwrap_or_else(|| format!("exit {:?}", output.status.code()));
            return Err(CtlError(msg));
        }
        Ok(payload)
    }
}
