//! Direct persistent Unix/TCP NDJSON socket client for Horizon's control protocol.
//!
//! Sends plain-text command lines (`state\n`, `blocks x1 y1 z1 x2 y2 z2\n`, etc.) directly over
//! one persistent socket connection and reads one NDJSON object per line (~3–4ms latency, zero
//! `horizon-ctl` subprocess fork/exec overhead).

use crate::client::HorizonClient;
use crate::types::{CtlError, CtlResult};
use serde_json::Value;
use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

const IO_TIMEOUT: Duration = Duration::from_secs(45);
const CONNECT_TIMEOUT: Duration = Duration::from_millis(800);
const BACKOFF_MS: [u64; 3] = [10, 40, 120];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Endpoint {
    Unix(PathBuf),
    Tcp(SocketAddr),
}

impl Endpoint {
    /// Discover Horizon socket from `HORIZON_SOCKET`, `HORIZON_CTL_SOCKET`, or default XDG path.
    pub fn from_env() -> CtlResult<Self> {
        for var in ["HORIZON_SOCKET", "HORIZON_CTL_SOCKET"] {
            if let Ok(val) = std::env::var(var) {
                let trimmed = val.trim();
                if !trimmed.is_empty() {
                    return Self::parse(trimmed);
                }
            }
        }
        let runtime = std::env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| "/run/user/1000".into());
        let control_sock = PathBuf::from(&runtime).join("horizon-control.sock");
        if control_sock.exists() {
            return Ok(Self::Unix(control_sock));
        }
        Ok(Self::Unix(PathBuf::from(runtime).join("horizon.sock")))
    }

    pub fn parse(raw: &str) -> CtlResult<Self> {
        let raw = raw.trim();
        if let Some(p) = raw.strip_prefix("unix:") {
            return Ok(Self::Unix(PathBuf::from(p.trim_start_matches("//"))));
        }
        if raw.starts_with('/') || raw.ends_with(".sock") {
            return Ok(Self::Unix(PathBuf::from(raw)));
        }
        let hp = raw.strip_prefix("tcp://").unwrap_or(raw);
        let addr = hp
            .to_socket_addrs()
            .map_err(|e| CtlError(format!("bad socket endpoint '{raw}': {e}")))?
            .next()
            .ok_or_else(|| CtlError(format!("socket endpoint '{raw}' did not resolve")))?;
        if !addr.ip().is_loopback() {
            return Err(CtlError(format!(
                "refusing non-loopback endpoint '{raw}' (loopback only)"
            )));
        }
        Ok(Self::Tcp(addr))
    }
}

trait Duplex: std::io::Read + Write + Send {}
impl<T: std::io::Read + Write + Send> Duplex for T {}

struct Conn {
    reader: BufReader<Box<dyn Duplex>>,
}

fn open(endpoint: &Endpoint) -> std::io::Result<Conn> {
    let stream: Box<dyn Duplex> = match endpoint {
        Endpoint::Tcp(addr) => {
            let s = TcpStream::connect_timeout(addr, CONNECT_TIMEOUT)?;
            s.set_nodelay(true)?;
            s.set_read_timeout(Some(IO_TIMEOUT))?;
            s.set_write_timeout(Some(IO_TIMEOUT))?;
            Box::new(s)
        }
        #[cfg(unix)]
        Endpoint::Unix(path) => {
            let s = std::os::unix::net::UnixStream::connect(path)?;
            s.set_read_timeout(Some(IO_TIMEOUT))?;
            s.set_write_timeout(Some(IO_TIMEOUT))?;
            Box::new(s)
        }
        #[cfg(not(unix))]
        Endpoint::Unix(_) => {
            return Err(std::io::Error::other("unix sockets unsupported"));
        }
    };
    Ok(Conn {
        reader: BufReader::new(stream),
    })
}

/// Format command tokens into Horizon's line protocol (single-space separated, quoting spaces).
pub fn format_command_line(args: &[&str]) -> String {
    let mut out = String::new();
    for (idx, a) in args.iter().enumerate() {
        if idx > 0 {
            out.push(' ');
        }
        if idx > 0 && (a.contains(' ') || a.contains('\t')) && args[0] != "command" {
            out.push('"');
            out.push_str(&a.replace('"', "\\\""));
            out.push('"');
        } else {
            out.push_str(a);
        }
    }
    out.push('\n');
    out
}

/// Persistent NDJSON socket client with automatic reconnect.
pub struct HorizonSocket {
    endpoint: Endpoint,
    conn: Mutex<Option<Conn>>,
}

impl HorizonSocket {
    pub fn new(endpoint: Endpoint) -> Self {
        Self {
            endpoint,
            conn: Mutex::new(None),
        }
    }

    pub fn from_env() -> CtlResult<Self> {
        Ok(Self::new(Endpoint::from_env()?))
    }

    pub fn endpoint(&self) -> &Endpoint {
        &self.endpoint
    }

    fn exchange(conn: &mut Conn, line: &str) -> std::io::Result<Value> {
        let w = conn.reader.get_mut();
        w.write_all(line.as_bytes())?;
        w.flush()?;
        let mut buf = String::new();
        if conn.reader.read_line(&mut buf)? == 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                "horizon socket closed",
            ));
        }
        serde_json::from_str::<Value>(buf.trim()).map_err(|e| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("bad JSON from horizon: {e}"),
            )
        })
    }
}

impl HorizonClient for HorizonSocket {
    fn run_raw(&self, args: &[&str]) -> CtlResult<Value> {
        if args.is_empty() {
            return Err(CtlError("empty command".into()));
        }
        let line = format_command_line(args);
        let mut guard = self
            .conn
            .lock()
            .map_err(|_| CtlError("socket mutex poisoned".into()))?;
        let mut last_err = String::from("not connected");
        for attempt in 0..=BACKOFF_MS.len() {
            if attempt > 0 {
                std::thread::sleep(Duration::from_millis(BACKOFF_MS[attempt - 1]));
            }
            if guard.is_none() {
                match open(&self.endpoint) {
                    Ok(c) => *guard = Some(c),
                    Err(e) => {
                        last_err = e.to_string();
                        continue;
                    }
                }
            }
            if let Some(conn) = guard.as_mut() {
                match Self::exchange(conn, &line) {
                    Ok(v) => {
                        if let Some(err) = v.get("error").and_then(Value::as_str) {
                            return Err(CtlError(err.to_string()));
                        }
                        return Ok(v);
                    }
                    Err(e) => {
                        last_err = e.to_string();
                        *guard = None;
                    }
                }
            }
        }
        Err(CtlError(format!(
            "horizon socket '{}' failed for '{}': {last_err}",
            line.trim(),
            args[0]
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_unix_and_loopback_endpoints() {
        assert_eq!(
            Endpoint::parse("/run/user/1000/horizon-ws2.sock").ok(),
            Some(Endpoint::Unix(PathBuf::from(
                "/run/user/1000/horizon-ws2.sock"
            )))
        );
        assert!(Endpoint::parse("tcp://127.0.0.1:25565").is_ok());
        assert!(Endpoint::parse("tcp://8.8.8.8:25565").is_err());
        assert_eq!(
            format_command_line(&["command", "locate structure minecraft:fortress"]),
            "command locate structure minecraft:fortress\n"
        );
    }
}
