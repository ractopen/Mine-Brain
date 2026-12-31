//! Shared atomic world snapshot & rollback helpers for `mb-brain` and `mb-cli`.

use crate::client::HorizonClient;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

fn home_sub(sub: &str) -> PathBuf {
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
    PathBuf::from(home).join(sub)
}

pub fn saves_dir() -> PathBuf {
    home_sub(".local/share/horizon/saves")
}

pub fn ckpt_dir() -> PathBuf {
    home_sub(".local/state/horizon-mine/checkpoints")
}

pub fn resolve_world(ctl: &dyn HorizonClient, arg: Option<&str>) -> Result<String, String> {
    if let Some(w) = arg.map(str::trim).filter(|w| !w.is_empty()) {
        return Ok(w.to_string());
    }
    if let Ok(st) = ctl.state() {
        if !st.world_name.trim().is_empty() && st.world_name != "default" {
            return Ok(st.world_name);
        }
    }
    if let Ok(v) = ctl.run_raw(&["worlds"]) {
        if let Some(f) = v
            .get("worlds")
            .and_then(Value::as_array)
            .and_then(|a| a.first())
            .and_then(|o| o.get("folder").and_then(Value::as_str))
        {
            return Ok(f.to_string());
        }
    }
    Err("No world specified and Horizon did not report worlds".into())
}

fn atomic_copy_dir(src: &Path, dst: &Path, tmp: &Path) -> Result<(), String> {
    let _ = std::fs::remove_dir_all(tmp);
    let ok = Command::new("cp")
        .arg("-a")
        .arg(src)
        .arg(tmp)
        .status()
        .is_ok_and(|s| s.success());
    if !ok {
        let _ = std::fs::remove_dir_all(tmp);
        return Err(format!(
            "Failed to copy {} to {}",
            src.display(),
            tmp.display()
        ));
    }
    let _ = std::fs::remove_dir_all(dst);
    std::fs::rename(tmp, dst).map_err(|e| format!("atomic rename failed: {e}"))
}

pub fn save_world_snapshot(
    ctl: &dyn HorizonClient,
    world: &str,
    tag: &str,
) -> Result<PathBuf, String> {
    let (saves, ckpts) = (saves_dir(), ckpt_dir());
    let src = saves.join(world);
    if !src.is_dir() {
        return Err(format!("World folder not found: {}", src.display()));
    }
    ctl.run_raw(&["save-all"])
        .map_err(|e| format!("save-all failed: {e}"))?;
    std::thread::sleep(Duration::from_millis(250));
    let _ = std::fs::create_dir_all(&ckpts);
    let t = tag.trim();
    let name = if t.is_empty() {
        format!("manual_{world}")
    } else if t.contains(world) {
        t.to_string()
    } else {
        format!("{t}_{world}")
    };
    let dst = ckpts.join(&name);
    let tmp = ckpts.join(format!(".tmp_{name}"));
    atomic_copy_dir(&src, &dst, &tmp)?;
    Ok(dst)
}

pub fn rollback_world_snapshot(
    ctl: &dyn HorizonClient,
    world: &str,
    ckpt_name: &str,
) -> Result<(), String> {
    let (saves, ckpts) = (saves_dir(), ckpt_dir());
    let direct = ckpts.join(ckpt_name);
    let src = if direct.is_dir() || ckpt_name.contains(world) {
        direct
    } else {
        ckpts.join(format!("{ckpt_name}_{world}"))
    };
    if !src.is_dir() {
        return Err(format!("No snapshot found at {}", src.display()));
    }
    if ctl.state().is_ok_and(|s| s.is_dead()) {
        let _ = ctl.respawn();
        std::thread::sleep(Duration::from_millis(800));
    }
    let _ = ctl.run_raw(&["pause"]);
    let _ = ctl.run_raw(&["click", "save-and-quit-to-title"]);
    std::thread::sleep(Duration::from_millis(2000));
    let dst = saves.join(world);
    let tmp = saves.join(format!(".tmp_restore_{world}"));
    atomic_copy_dir(&src, &dst, &tmp)?;
    for _ in 0..3 {
        match ctl.run_raw(&["open", world]) {
            Err(e) if e.0.contains("already open") => std::thread::sleep(Duration::from_secs(2)),
            _ => break,
        }
    }
    Ok(())
}
