//! `horizon-ctl` transport: keeps a persistent `horizon-ctl script --keep-going` pipe open
//! (sub-millisecond latency, zero per-call fork/exec overhead) with automatic respawn on EOF.

use crate::trait_ctl::{CtlClient, CtlError, CtlResult};
use serde_json::Value;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::{Arc, Mutex};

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

struct ScriptPipe {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

impl Drop for ScriptPipe {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn spawn_pipe(ctl_bin: &Path, socket_path: Option<&Path>) -> CtlResult<ScriptPipe> {
    let mut cmd = Command::new(ctl_bin);
    if let Some(sock) = socket_path {
        cmd.arg("--socket").arg(sock);
    }
    let mut child = cmd
        .args(["script", "--keep-going"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| CtlError(format!("failed to spawn horizon-ctl script pipe: {e}")))?;
    let stdin = child
        .stdin
        .take()
        .ok_or_else(|| CtlError("missing horizon-ctl stdin pipe".into()))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| CtlError("missing horizon-ctl stdout pipe".into()))?;
    Ok(ScriptPipe {
        child,
        stdin,
        stdout: BufReader::new(stdout),
    })
}

fn format_script_line(args: &[&str]) -> String {
    let mut out = String::new();
    for (i, a) in args.iter().enumerate() {
        if i > 0 {
            out.push(' ');
        }
        let needs_quote = a.is_empty()
            || a.chars()
                .any(|c| c.is_whitespace() || matches!(c, '"' | '\'' | '#' | '\\'));
        if needs_quote {
            out.push('"');
            for ch in a.chars() {
                if ch == '"' || ch == '\\' {
                    out.push('\\');
                }
                out.push(ch);
            }
            out.push('"');
        } else {
            out.push_str(a);
        }
    }
    out.push('\n');
    out
}

/// Real CLI client wrapping `horizon-ctl` via a persistent `script --keep-going` pipe
/// (with one-shot subprocess fallback if the pipe cannot be opened).
#[derive(Clone)]
pub struct HorizonCtlCli {
    pub ctl_bin: PathBuf,
    /// Optional explicit Horizon control socket passed via `--socket` (from `HORIZON_SOCKET`).
    pub socket_path: Option<PathBuf>,
    pipe: Arc<Mutex<Option<ScriptPipe>>>,
}

impl std::fmt::Debug for HorizonCtlCli {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HorizonCtlCli")
            .field("ctl_bin", &self.ctl_bin)
            .field("socket_path", &self.socket_path)
            .finish()
    }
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
            pipe: Arc::new(Mutex::new(None)),
        })
    }

    fn run_oneshot(&self, args: &[&str]) -> CtlResult<Value> {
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
                .or_else(|| (!stderr.is_empty()).then_some(stderr))
                .or_else(|| (!stdout.is_empty()).then_some(stdout))
                .unwrap_or_else(|| format!("exit {:?}", output.status.code()));
            return Err(CtlError(msg));
        }
        Ok(payload)
    }

    fn run_piped(&self, args: &[&str]) -> Option<CtlResult<Value>> {
        let line = format_script_line(args);
        let mut guard = self.pipe.lock().ok()?;
        for _attempt in 0..2 {
            if guard.is_none() {
                *guard = spawn_pipe(&self.ctl_bin, self.socket_path.as_deref()).ok();
            }
            let Some(p) = guard.as_mut() else {
                return None;
            };
            if p.stdin.write_all(line.as_bytes()).is_err() || p.stdin.flush().is_err() {
                *guard = None;
                continue;
            }
            let mut buf = String::new();
            match p.stdout.read_line(&mut buf) {
                Ok(0) | Err(_) => {
                    *guard = None;
                    continue;
                }
                Ok(_) => {
                    let trimmed = buf.trim();
                    let payload: Value = serde_json::from_str(trimmed).unwrap_or(Value::Null);
                    if let Some(err) = payload.get("error").and_then(|v| v.as_str()) {
                        return Some(Err(CtlError(err.to_string())));
                    }
                    return Some(Ok(payload));
                }
            }
        }
        None
    }
}

impl CtlClient for HorizonCtlCli {
    fn run_raw(&self, args: &[&str]) -> CtlResult<Value> {
        if let Some(res) = self.run_piped(args) {
            return res;
        }
        self.run_oneshot(args)
    }
}
