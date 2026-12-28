//! Manual world snapshot & rollback helpers (`minebrain snapshot` / `minebrain rollback`).

use mb_protocol::client::HorizonClient;
use mb_protocol::socket::HorizonSocket;
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

fn saves_dir() -> PathBuf {
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
    PathBuf::from(home).join(".local/share/horizon/saves")
}

fn ckpt_dir() -> PathBuf {
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
    PathBuf::from(home).join(".local/state/horizon-mine/checkpoints")
}

pub fn resolve_world(sock: &HorizonSocket, arg: Option<&str>) -> Result<String, String> {
    if let Some(w) = arg.map(str::trim).filter(|w| !w.is_empty()) {
        return Ok(w.to_string());
    }
    if let Ok(st) = sock.state() {
        if !st.world_name.trim().is_empty() {
            return Ok(st.world_name);
        }
    }
    if let Ok(v) = sock.run_raw(&["worlds"]) {
        if let Some(f) = v
            .get("worlds")
            .and_then(|w| w.as_array())
            .and_then(|a| a.first())
            .and_then(|o| o.get("folder").and_then(|s| s.as_str()))
        {
            return Ok(f.to_string());
        }
    }
    Err("No world specified and Horizon did not report worlds".into())
}

pub fn save_snapshot(sock: &HorizonSocket, world: &str) -> Result<PathBuf, String> {
    let src = saves_dir().join(world);
    if !src.is_dir() {
        return Err(format!("World folder not found: {}", src.display()));
    }
    let _ = sock.run_raw(&["save-all"]);
    let dir = ckpt_dir();
    let _ = std::fs::create_dir_all(&dir);
    let dst = dir.join(format!("manual_{world}"));
    let tmp = dir.join(format!(".tmp_manual_{world}"));
    let _ = std::fs::remove_dir_all(&tmp);
    let ok = Command::new("cp")
        .arg("-a")
        .arg(&src)
        .arg(&tmp)
        .status()
        .is_ok_and(|s| s.success());
    if !ok {
        return Err("Failed to copy world directory".into());
    }
    let _ = std::fs::remove_dir_all(&dst);
    std::fs::rename(&tmp, &dst).map_err(|e| format!("rename failed: {e}"))?;
    Ok(dst)
}

pub fn rollback_snapshot(sock: &HorizonSocket, world: &str) -> Result<(), String> {
    let src = ckpt_dir().join(format!("manual_{world}"));
    if !src.is_dir() {
        return Err(format!("No manual snapshot found at {}", src.display()));
    }
    let dst = saves_dir().join(world);
    if sock
        .run_raw(&["state"])
        .ok()
        .and_then(|v| {
            v.get("screen")
                .and_then(|s| s.as_str())
                .map(|s| s == "dead")
        })
        .unwrap_or(false)
    {
        let _ = sock.run_raw(&["respawn"]);
        std::thread::sleep(Duration::from_millis(800));
    }
    let _ = sock.run_raw(&["pause"]);
    let _ = sock.run_raw(&["click", "save-and-quit-to-title"]);
    std::thread::sleep(Duration::from_millis(2000));

    let tmp = saves_dir().join(format!(".tmp_restore_{world}"));
    let _ = std::fs::remove_dir_all(&tmp);
    let ok = Command::new("cp")
        .arg("-a")
        .arg(&src)
        .arg(&tmp)
        .status()
        .is_ok_and(|s| s.success());
    if !ok {
        return Err("Failed to copy snapshot back to saves".into());
    }
    let _ = std::fs::remove_dir_all(&dst);
    std::fs::rename(&tmp, &dst).map_err(|e| format!("restore rename failed: {e}"))?;
    let _ = sock.run_raw(&["open", world]);
    Ok(())
}
