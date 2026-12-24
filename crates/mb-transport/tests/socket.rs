use mb_transport::{CtlClient, Endpoint, HorizonSocket};
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::thread;
use std::time::Instant;

/// Mock Horizon server: answers each NDJSON request; drops each connection after `per_conn` requests.
fn spawn_server(per_conn: usize) -> std::net::SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let addr = listener.local_addr().expect("addr");
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let _ = stream.set_nodelay(true);
            let mut writer = stream.try_clone().expect("clone");
            let mut reader = BufReader::new(stream);
            for _ in 0..per_conn {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 {
                    break;
                }
                let req: serde_json::Value = serde_json::from_str(line.trim()).expect("json");
                let id = req["id"].clone();
                let first = req["args"][0].as_str().unwrap_or("").to_string();
                let resp = if first == "boom" {
                    serde_json::json!({"id": id, "error": "kaboom"})
                } else {
                    serde_json::json!({"id": id, "echo": first, "player": {"health": 20.0}})
                };
                let _ = writeln!(writer, "{resp}");
            }
        }
    });
    addr
}

#[test]
fn round_trip_is_fast_and_ids_are_stripped() {
    let addr = spawn_server(usize::MAX);
    let sock = HorizonSocket::new(Endpoint::Tcp(addr));
    sock.probe().expect("probe");
    let first = sock.run_raw(&["state"]).expect("call");
    assert_eq!(first["echo"], "state");
    assert!(first.get("id").is_none());

    let n = 200;
    let t = Instant::now();
    for _ in 0..n {
        sock.run_raw(&["state"]).expect("call");
    }
    let avg = t.elapsed() / n;
    assert!(avg.as_micros() < 2000, "avg round trip {avg:?} >= 2ms");
}

#[test]
fn error_payload_becomes_ctl_error() {
    let addr = spawn_server(usize::MAX);
    let sock = HorizonSocket::new(Endpoint::Tcp(addr));
    let err = sock.run_raw(&["boom"]).expect_err("must fail");
    assert_eq!(err.0, "kaboom");
}

#[test]
fn reconnects_after_server_drops_connection() {
    let addr = spawn_server(1);
    let sock = HorizonSocket::new(Endpoint::Tcp(addr));
    for _ in 0..5 {
        assert_eq!(sock.run_raw(&["state"]).expect("call")["echo"], "state");
    }
}

#[test]
fn default_methods_work_over_socket() {
    let addr = spawn_server(usize::MAX);
    let sock = HorizonSocket::new(Endpoint::Tcp(addr));
    let st = sock.state().expect("state");
    assert!((st.health - 20.0).abs() < f64::EPSILON);
}

#[test]
fn unreachable_endpoint_reports_failure() {
    let addr = {
        let l = TcpListener::bind("127.0.0.1:0").expect("bind");
        l.local_addr().expect("addr")
    };
    let sock = HorizonSocket::new(Endpoint::Tcp(addr));
    let err = sock.run_raw(&["state"]).expect_err("must fail");
    assert!(err.0.starts_with("socket transport failed"));
}

#[test]
fn endpoint_parsing_enforces_loopback() {
    assert!(matches!(
        Endpoint::parse("tcp://127.0.0.1:9000"),
        Ok(Endpoint::Tcp(_))
    ));
    assert!(Endpoint::parse("tcp://8.8.8.8:9000").is_err());
    assert!(Endpoint::parse("garbage").is_err());
}
