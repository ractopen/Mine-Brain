//! Persistent localhost socket transport (NDJSON) with auto-reconnect, plus CLI fallback.
//!
//! Wire format: one JSON object per line.
//! Request:  `{"id": <u64>, "args": ["state"]}`
//! Response: `{"id": <u64>, ...payload}` or `{"id": <u64>, "error": "message"}`

use crate::horizon_cli::HorizonCtlCli;
use crate::trait_ctl::{CtlClient, CtlError, CtlResult};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

/// Environment variable holding the endpoint: `tcp://127.0.0.1:PORT` or `unix:/path/to.sock`.
pub const SOCKET_ENV: &str = "HORIZON_CTL_SOCKET";

const IO_TIMEOUT: Duration = Duration::from_secs(120);
const CONNECT_TIMEOUT: Duration = Duration::from_millis(500);
const BACKOFF_MS: [u64; 3] = [5, 25, 125];

/// Where the persistent connection goes. TCP endpoints must be loopback.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Endpoint {
    Tcp(SocketAddr),
    Unix(PathBuf),
}

impl Endpoint {
    /// Parse `tcp://host:port`, `unix:/path`, or a bare `host:port`.
    pub fn parse(raw: &str) -> CtlResult<Self> {
        let raw = raw.trim();
        if let Some(path) = raw.strip_prefix("unix:") {
            if cfg!(unix) {
                return Ok(Self::Unix(PathBuf::from(path.trim_start_matches("//"))));
            }
            return Err(CtlError(
                "unix sockets are unsupported on this platform".into(),
            ));
        }
        let hostport = raw.strip_prefix("tcp://").unwrap_or(raw);
        let addr = hostport
            .to_socket_addrs()
            .map_err(|e| CtlError(format!("bad socket endpoint '{raw}': {e}")))?
            .next()
            .ok_or_else(|| CtlError(format!("socket endpoint '{raw}' did not resolve")))?;
        if !addr.ip().is_loopback() {
            return Err(CtlError(format!(
                "refusing non-loopback socket endpoint '{raw}' (loopback only)"
            )));
        }
        Ok(Self::Tcp(addr))
    }

    /// Read the endpoint from [`SOCKET_ENV`], if set.
    pub fn from_env() -> Option<CtlResult<Self>> {
        std::env::var(SOCKET_ENV).ok().map(|v| Self::parse(&v))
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

/// Persistent NDJSON client. Reconnects with backoff when the connection drops.
pub struct HorizonSocket {
    endpoint: Endpoint,
    conn: Mutex<Option<Conn>>,
    next_id: AtomicU64,
}

impl HorizonSocket {
    /// Create a client; the connection is opened lazily on the first call.
    pub fn new(endpoint: Endpoint) -> Self {
        Self {
            endpoint,
            conn: Mutex::new(None),
            next_id: AtomicU64::new(1),
        }
    }

    /// Eagerly verify that the endpoint accepts connections.
    pub fn probe(&self) -> CtlResult<()> {
        open(&self.endpoint)
            .map(|_| ())
            .map_err(|e| CtlError(format!("socket connect failed: {e}")))
    }

    fn exchange(conn: &mut Conn, id: u64, args: &[&str]) -> std::io::Result<Value> {
        let mut line = json!({ "id": id, "args": args }).to_string();
        line.push('\n');
        let w = conn.reader.get_mut();
        w.write_all(line.as_bytes())?;
        w.flush()?;
        loop {
            let mut buf = String::new();
            if conn.reader.read_line(&mut buf)? == 0 {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::UnexpectedEof,
                    "socket closed",
                ));
            }
            let Ok(v) = serde_json::from_str::<Value>(buf.trim()) else {
                continue;
            };
            // Skip stale responses from earlier timed-out requests.
            match v.get("id").and_then(Value::as_u64) {
                Some(got) if got != id => continue,
                _ => return Ok(v),
            }
        }
    }
}

impl CtlClient for HorizonSocket {
    fn run_raw(&self, args: &[&str]) -> CtlResult<Value> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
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
                        last_err = format!("connect: {e}");
                        continue;
                    }
                }
            }
            let Some(conn) = guard.as_mut() else { continue };
            match Self::exchange(conn, id, args) {
                Ok(mut v) => {
                    if let Some(err) = v.get("error").and_then(Value::as_str) {
                        return Err(CtlError(err.to_string()));
                    }
                    if let Some(obj) = v.as_object_mut() {
                        obj.remove("id");
                    }
                    return Ok(v);
                }
                Err(e) => {
                    last_err = format!("io: {e}");
                    *guard = None;
                }
            }
        }
        Err(CtlError(format!("socket transport failed: {last_err}")))
    }
}

/// Socket-first client that falls back to the `horizon-ctl` subprocess when the socket is down.
pub struct FallbackCtl {
    socket: HorizonSocket,
    cli: HorizonCtlCli,
}

impl FallbackCtl {
    pub fn new(socket: HorizonSocket, cli: HorizonCtlCli) -> Self {
        Self { socket, cli }
    }
}

impl CtlClient for FallbackCtl {
    fn run_raw(&self, args: &[&str]) -> CtlResult<Value> {
        match self.socket.run_raw(args) {
            Err(e) if e.0.starts_with("socket transport failed") => self.cli.run_raw(args),
            other => other,
        }
    }
}

/// Boxed client chosen at startup: socket (with CLI fallback) when `HORIZON_CTL_SOCKET` is set,
/// otherwise the `horizon-ctl` subprocess.
pub struct AnyCtl(Box<dyn CtlClient>);

impl AnyCtl {
    /// Select a backend from the environment.
    pub fn from_env() -> CtlResult<Self> {
        match Endpoint::from_env() {
            Some(endpoint) => {
                let socket = HorizonSocket::new(endpoint?);
                Ok(match HorizonCtlCli::new() {
                    Ok(cli) => Self(Box::new(FallbackCtl::new(socket, cli))),
                    Err(_) => Self(Box::new(socket)),
                })
            }
            None => Ok(Self(Box::new(HorizonCtlCli::new()?))),
        }
    }
}

impl AnyCtl {
    /// Wrap any `CtlClient` implementation (e.g. a native physics motor wrapper).
    pub fn from_boxed(inner: Box<dyn CtlClient>) -> Self {
        Self(inner)
    }

    /// `horizon-ctl` subprocess backend.
    pub fn cli() -> CtlResult<Self> {
        Ok(Self(Box::new(HorizonCtlCli::new()?)))
    }

    /// Persistent socket backend (requires `HORIZON_CTL_SOCKET`), with CLI fallback when available.
    pub fn socket() -> CtlResult<Self> {
        match Endpoint::from_env() {
            Some(_) => Self::from_env(),
            None => Err(CtlError(format!("--backend socket requires {SOCKET_ENV}"))),
        }
    }

    /// External MCP HTTP backend (`MINEBRAIN_MCP_URL`, `MINEBRAIN_MCP_TOKEN`).
    pub fn mcp() -> CtlResult<Self> {
        Ok(Self(Box::new(crate::McpHttp::from_env()?)))
    }

    /// Placeholder client whose every call fails; for commands that need no game connection.
    pub fn unavailable() -> Result<Self, String> {
        Ok(Self(Box::new(Unavailable)))
    }
}

struct Unavailable;

impl CtlClient for Unavailable {
    fn run_raw(&self, _args: &[&str]) -> CtlResult<Value> {
        Err(CtlError("no game backend is available".into()))
    }
}

impl CtlClient for AnyCtl {
    fn run_raw(&self, args: &[&str]) -> CtlResult<Value> {
        self.0.run_raw(args)
    }
}
