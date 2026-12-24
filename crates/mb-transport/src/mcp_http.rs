//! Optional client for an external Minecraft MCP server (JSON-RPC over HTTP, bearer auth).
//!
//! Mine-Brain talks to such a server purely over HTTP; no third-party code is bundled.
//! Tool names used: `getGameState`, `getBlocksAround`, `gotoXYZ`, `mineBlock`, `bridgeTo`,
//! `buildBlocks`. Response shapes are interpreted leniently, so verify against your server.

use crate::trait_ctl::{CtlClient, CtlError, CtlResult};
use mb_core::types::BlockPos;
use serde_json::{Value, json};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

/// Default endpoint (loopback only).
pub const DEFAULT_MCP_URL: &str = "http://127.0.0.1:25350/mcp";
/// Environment variable holding the bearer token.
pub const MCP_TOKEN_ENV: &str = "MINEBRAIN_MCP_TOKEN";

const BREAK_RETRIES: usize = 3;
/// Refuse to start mining with a tool at or below this remaining durability.
const MIN_TOOL_DURABILITY: i32 = 5;

/// HTTP MCP client mapped onto [`CtlClient`].
pub struct McpHttp {
    url: String,
    token: String,
    agent: ureq::Agent,
    next_id: AtomicU64,
}

/// True when the URL host is loopback.
fn is_loopback_url(url: &str) -> bool {
    let rest = url.split("://").nth(1).unwrap_or(url);
    let host = rest.split(['/', '?']).next().unwrap_or("");
    let host = host.rsplit_once(':').map_or(host, |(h, _)| h);
    matches!(
        host.trim_matches(['[', ']']),
        "127.0.0.1" | "localhost" | "::1"
    )
}

impl McpHttp {
    /// Build a client. A non-empty bearer token is mandatory; non-loopback URLs trigger a warning.
    pub fn new(url: &str, token: &str) -> CtlResult<Self> {
        if token.trim().is_empty() {
            return Err(CtlError(format!(
                "MCP bearer token required (set {MCP_TOKEN_ENV})"
            )));
        }
        if !is_loopback_url(url) {
            eprintln!(
                "WARNING: MCP endpoint '{url}' is not loopback; traffic and token are exposed"
            );
        }
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_global(Some(Duration::from_secs(60)))
            .build()
            .into();
        Ok(Self {
            url: url.to_string(),
            token: token.trim().to_string(),
            agent,
            next_id: AtomicU64::new(1),
        })
    }

    /// Build from `MINEBRAIN_MCP_URL` (default loopback) and `MINEBRAIN_MCP_TOKEN`.
    pub fn from_env() -> CtlResult<Self> {
        let url = std::env::var("MINEBRAIN_MCP_URL").unwrap_or_else(|_| DEFAULT_MCP_URL.into());
        let token = std::env::var(MCP_TOKEN_ENV).unwrap_or_default();
        Self::new(&url, &token)
    }

    /// Invoke an MCP tool and return its structured (or JSON-text) result.
    pub fn call_tool(&self, name: &str, arguments: Value) -> CtlResult<Value> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let body = json!({
            "jsonrpc": "2.0", "id": id, "method": "tools/call",
            "params": { "name": name, "arguments": arguments }
        });
        let mut resp = self
            .agent
            .post(&self.url)
            .header("Authorization", &format!("Bearer {}", self.token))
            .send_json(&body)
            .map_err(|e| CtlError(format!("mcp http: {e}")))?;
        let v: Value = resp
            .body_mut()
            .read_json()
            .map_err(|e| CtlError(format!("mcp json: {e}")))?;
        if let Some(err) = v.get("error") {
            let msg = err
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("error");
            return Err(CtlError(format!("mcp {name}: {msg}")));
        }
        let result = v.get("result").cloned().unwrap_or(Value::Null);
        let text = result
            .pointer("/content/0/text")
            .and_then(Value::as_str)
            .map(str::to_string);
        if result.get("isError").and_then(Value::as_bool) == Some(true) {
            return Err(CtlError(format!(
                "mcp {name}: {}",
                text.unwrap_or_default()
            )));
        }
        if let Some(sc) = result.get("structuredContent") {
            return Ok(sc.clone());
        }
        Ok(match text {
            Some(t) => serde_json::from_str(&t).unwrap_or_else(|_| json!({ "text": t })),
            None => result,
        })
    }

    /// Bridge to a target position (`bridgeTo`).
    pub fn bridge_to(&self, pos: BlockPos) -> CtlResult<Value> {
        self.call_tool("bridgeTo", json!({"x": pos.x, "y": pos.y, "z": pos.z}))
    }

    /// Place blocks from a server-defined spec (`buildBlocks`).
    pub fn build_blocks(&self, spec: Value) -> CtlResult<Value> {
        self.call_tool("buildBlocks", spec)
    }

    fn coords(args: &[&str]) -> CtlResult<Value> {
        let n = |i: usize| -> CtlResult<i64> {
            args.get(i)
                .and_then(|s| s.parse::<f64>().ok())
                .map(|f| f.floor() as i64)
                .ok_or_else(|| CtlError(format!("missing coordinate #{i} for '{}'", args[0])))
        };
        Ok(json!({"x": n(1)?, "y": n(2)?, "z": n(3)?}))
    }

    fn block_name(v: &Value) -> String {
        v.get("block")
            .or_else(|| v.pointer("/blocks/0/name"))
            .or_else(|| v.pointer("/blocks/0/block"))
            .and_then(Value::as_str)
            .unwrap_or("air")
            .to_string()
    }

    fn is_air(name: &str) -> bool {
        let n = name.trim_start_matches("minecraft:");
        matches!(n, "air" | "cave_air" | "void_air" | "water" | "lava")
    }
}

impl CtlClient for McpHttp {
    fn run_raw(&self, args: &[&str]) -> CtlResult<Value> {
        let Some(cmd) = args.first() else {
            return Err(CtlError("empty command".into()));
        };
        match *cmd {
            "state" | "inventory" | "screen" | "messages" | "entities" => {
                self.call_tool("getGameState", json!({}))
            }
            "block" => {
                let mut a = Self::coords(args)?;
                a["radius"] = json!(0);
                let v = self.call_tool("getBlocksAround", a)?;
                Ok(json!({ "block": Self::block_name(&v) }))
            }
            "find-block" => {
                let name = args.get(1).copied().unwrap_or("");
                let radius = args
                    .get(2)
                    .and_then(|s| s.parse::<i32>().ok())
                    .unwrap_or(16);
                self.call_tool("getBlocksAround", json!({"block": name, "radius": radius}))
            }
            "goto" => self.call_tool("gotoXYZ", Self::coords(args)?),
            "break" => self.call_tool("mineBlock", Self::coords(args)?),
            other => Err(CtlError(format!(
                "'{other}' is not supported over MCP HTTP"
            ))),
        }
    }

    /// Guarded mining: refuse nearly broken tools, and re-check the block (retrying up to 3 times)
    /// because the server may report success before the block is actually gone.
    fn break_block(&self, pos: BlockPos) -> CtlResult<Value> {
        if let (Ok(st), Ok((slots, _, _))) = (self.state(), self.inventory())
            && let Some(held) = st.held.as_deref()
            && let Some(left) = slots
                .iter()
                .find(|s| s.item == held)
                .and_then(|s| s.remaining_durability)
            && left <= MIN_TOOL_DURABILITY
        {
            return Err(CtlError(format!(
                "tool '{held}' nearly broken ({left} uses left); swap tools before mining"
            )));
        }
        let mut last = Value::Null;
        for _ in 0..BREAK_RETRIES {
            last = self.run_raw(&[
                "break",
                &pos.x.to_string(),
                &pos.y.to_string(),
                &pos.z.to_string(),
            ])?;
            if Self::is_air(&self.block(pos)?) {
                return Ok(last);
            }
        }
        let _ = last;
        Err(CtlError(format!(
            "block at ({},{},{}) still present after {BREAK_RETRIES} mine attempts",
            pos.x, pos.y, pos.z
        )))
    }
}
