use mb_core::types::BlockPos;
use mb_transport::{CtlClient, McpHttp};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::thread;

type Log = Arc<Mutex<Vec<(String, Value, String)>>>;

/// Minimal keep-alive HTTP/1.1 JSON-RPC server. `handler(tool, args, call_no)` returns the tool result text.
fn spawn_mcp(handler: impl Fn(&str, &Value, usize) -> Value + Send + 'static) -> (String, Log) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let url = format!("http://{}/mcp", listener.local_addr().expect("addr"));
    let log: Log = Arc::default();
    let log2 = log.clone();
    thread::spawn(move || {
        let mut n = 0usize;
        for stream in listener.incoming().flatten() {
            let mut writer = stream.try_clone().expect("clone");
            let mut reader = BufReader::new(stream);
            loop {
                let mut len = 0usize;
                let mut auth = String::new();
                let mut first = String::new();
                if reader.read_line(&mut first).unwrap_or(0) == 0 {
                    break;
                }
                loop {
                    let mut h = String::new();
                    if reader.read_line(&mut h).unwrap_or(0) == 0 || h.trim().is_empty() {
                        break;
                    }
                    let lower = h.to_ascii_lowercase();
                    if let Some(v) = lower.strip_prefix("content-length:") {
                        len = v.trim().parse().unwrap_or(0);
                    }
                    if lower.starts_with("authorization:") {
                        auth = h
                            .split_once(':')
                            .map(|x| x.1.trim().to_string())
                            .unwrap_or_default();
                    }
                }
                let mut body = vec![0u8; len];
                if reader.read_exact(&mut body).is_err() {
                    break;
                }
                let req: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
                let tool = req["params"]["name"].as_str().unwrap_or("").to_string();
                let args = req["params"]["arguments"].clone();
                n += 1;
                let result = handler(&tool, &args, n);
                log2.lock().expect("log").push((tool, args, auth));
                let resp = json!({"jsonrpc":"2.0","id":req["id"],"result":{
                    "content":[{"type":"text","text":result.to_string()}]}})
                .to_string();
                let out = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{resp}",
                    resp.len()
                );
                if writer.write_all(out.as_bytes()).is_err() {
                    break;
                }
            }
        }
    });
    (url, log)
}

#[test]
fn token_is_required_and_sent_as_bearer() {
    assert!(McpHttp::new("http://127.0.0.1:1/mcp", "  ").is_err());
    let (url, log) = spawn_mcp(|_, _, _| json!({"player": {"health": 18.0}}));
    let c = McpHttp::new(&url, "s3cret").expect("client");
    let st = c.state().expect("state");
    assert!((st.health - 18.0).abs() < f64::EPSILON);
    let log = log.lock().expect("log");
    assert_eq!(log[0].0, "getGameState");
    assert_eq!(log[0].2, "Bearer s3cret");
}

#[test]
fn goto_and_block_map_to_tools() {
    let (url, log) = spawn_mcp(|tool, _, _| match tool {
        "getBlocksAround" => json!({"block": "minecraft:stone"}),
        _ => json!({"ok": true}),
    });
    let c = McpHttp::new(&url, "t").expect("client");
    c.goto(BlockPos { x: 1, y: 64, z: -3 }, 1.0, true, 30)
        .expect("goto");
    assert_eq!(
        c.block(BlockPos { x: 0, y: 0, z: 0 }).expect("block"),
        "stone"
    );
    c.bridge_to(BlockPos { x: 5, y: 64, z: 5 }).expect("bridge");
    let log = log.lock().expect("log");
    assert_eq!(log[0].0, "gotoXYZ");
    assert_eq!(log[0].1, json!({"x": 1, "y": 64, "z": -3}));
    assert_eq!(log[2].0, "bridgeTo");
}

#[test]
fn break_retries_until_block_is_gone() {
    let (url, log) = spawn_mcp(|tool, _, _| match tool {
        "getBlocksAround" => json!({"block": "stone"}),
        _ => json!({"player": {"health": 20.0}}),
    });
    let c = McpHttp::new(&url, "t").expect("client");
    let err = c
        .break_block(BlockPos { x: 1, y: 2, z: 3 })
        .expect_err("block never disappears");
    assert!(err.0.contains("still present after 3"));
    let mines = log
        .lock()
        .expect("log")
        .iter()
        .filter(|e| e.0 == "mineBlock")
        .count();
    assert_eq!(mines, 3);
}

#[test]
fn break_succeeds_when_block_becomes_air() {
    let (url, log) = spawn_mcp(|tool, _, _| match tool {
        "getBlocksAround" => json!({"block": "air"}),
        _ => json!({"player": {"health": 20.0}}),
    });
    let c = McpHttp::new(&url, "t").expect("client");
    c.break_block(BlockPos { x: 1, y: 2, z: 3 }).expect("break");
    let mines = log
        .lock()
        .expect("log")
        .iter()
        .filter(|e| e.0 == "mineBlock")
        .count();
    assert_eq!(mines, 1);
}

#[test]
fn unsupported_commands_error_cleanly() {
    let (url, _) = spawn_mcp(|_, _, _| json!({}));
    let c = McpHttp::new(&url, "t").expect("client");
    assert!(c.run_raw(&["respawn"]).is_err());
}
