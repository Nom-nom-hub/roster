//! v0.1.7 service check: a direct message sent through the local service wakes
//! the hand once, replies in the same chat and does not wake it again later.

use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use roster_service::{read_pointer, run, ServiceClient};
use serde_json::{json, Value};

static NEXT: AtomicU64 = AtomicU64::new(0);

fn temp_dir(label: &str) -> PathBuf {
    let n = NEXT.fetch_add(1, Ordering::SeqCst);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("roster-v017-svc-{label}-{}-{nanos}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn start_service(folder: &Path) -> ServiceClient {
    std::env::set_var("ROSTER_SERVICE_TICK_MS", "50");
    let f = folder.to_path_buf();
    thread::spawn(move || {
        let _ = run(f);
    });
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        if let Ok(client) = ServiceClient::from_folder(folder) {
            if client.health().is_ok() {
                return client;
            }
        }
        if Instant::now() > deadline {
            panic!("the local service did not answer health in time");
        }
        thread::sleep(Duration::from_millis(30));
    }
}

fn stop_service(client: &ServiceClient) {
    let _ = client.shutdown();
    let deadline = Instant::now() + Duration::from_secs(8);
    while Instant::now() < deadline {
        if client.health().is_err() && read_pointer(&client.folder).is_err() {
            return;
        }
        thread::sleep(Duration::from_millis(30));
    }
}

/// A tiny scripted model server: one reply, and it counts every call it gets.
fn spawn_scripted_model(requests: Arc<AtomicU64>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut socket) = stream else { return; };
            let requests = requests.clone();
            thread::spawn(move || {
                let mut raw = Vec::new();
                let mut buf = [0u8; 4096];
                let mut header_end = None;
                let mut content_length = 0usize;
                loop {
                    let n = match socket.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => n,
                    };
                    raw.extend_from_slice(&buf[..n]);
                    if header_end.is_none() {
                        if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                            header_end = Some(pos + 4);
                            let head = String::from_utf8_lossy(&raw[..pos]).to_lowercase();
                            for line in head.lines() {
                                if let Some(rest) = line.strip_prefix("content-length:") {
                                    content_length = rest.trim().parse().unwrap_or(0);
                                }
                            }
                        }
                    }
                    if let Some(end) = header_end {
                        if raw.len() >= end + content_length {
                            break;
                        }
                    }
                }
                requests.fetch_add(1, Ordering::SeqCst);
                let payload = concat!(
                    "data: {\"choices\":[{\"delta\":{\"role\":\"assistant\",\"content\":\"Hi, here is my answer.\"}}]}\n\n",
                    "data: [DONE]\n\n"
                );
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    payload.len()
                );
                let _ = socket.write_all(head.as_bytes());
                let _ = socket.write_all(payload.as_bytes());
                let _ = socket.flush();
                let _ = socket.shutdown(std::net::Shutdown::Both);
            });
        }
    });
    format!("http://{addr}/v1")
}

fn messages(state: &Value, role: &str) -> Vec<Value> {
    state
        .get("messages")
        .and_then(|v| v.as_array())
        .map(|list| {
            list.iter()
                .filter(|m| m.get("role").and_then(|v| v.as_str()) == Some(role))
                .cloned()
                .collect()
        })
        .unwrap_or_default()
}

#[test]
fn direct_message_wakes_the_hand_once_through_the_local_service() {
    let folder = temp_dir("dm");
    let client = start_service(&folder);
    let requests = Arc::new(AtomicU64::new(0));
    let url = spawn_scripted_model(requests.clone());
    client
        .rpc(
            "create_company",
            json!({
                "input": {
                    "folder": folder.to_string_lossy(),
                    "name": "Acme Studio",
                    "does": "We design brands.",
                    "offPlate": "Invoices",
                    "ownerName": "Alex Rivera"
                }
            }),
        )
        .unwrap();
    let hired = client
        .rpc("hire_hand", json!({ "name": "Mara Chen", "position": "ops", "model": "" }))
        .unwrap();
    let hand_id = hired.pointer("/hands/0/id").and_then(|v| v.as_i64()).unwrap();
    client
        .rpc(
            "save_settings",
            json!({
                "input": {
                    "baseUrl": url,
                    "apiKey": "",
                    "model": "mock-model",
                    "spendCapUsd": 5.0,
                    "priceInPerMtok": 0.0,
                    "priceOutPerMtok": 0.0
                }
            }),
        )
        .unwrap();

    let channel = format!("hand-{hand_id}");
    let mut events: Vec<Value> = Vec::new();
    client
        .send_message(
            &json!({ "requestId": "r-dm", "channel": channel, "text": "Hello Mara, how are you?" }),
            |event| events.push(serde_json::from_str(&event.to_string()).unwrap_or(Value::Null)),
        )
        .unwrap();

    assert_eq!(requests.load(Ordering::SeqCst), 1, "the direct message wakes the hand once, with no second nudge");
    assert!(events.iter().any(|e| e.get("type").and_then(|v| v.as_str()) == Some("turnStart")));
    assert!(events.iter().any(|e| e.get("type").and_then(|v| v.as_str()) == Some("turnEnd")));
    assert!(events.iter().any(|e| e.get("type").and_then(|v| v.as_str()) == Some("done")));
    assert!(!events.iter().any(|e| e.get("type").and_then(|v| v.as_str()) == Some("error")));

    let state = client.rpc("load_state", json!({})).unwrap();
    let owners = messages(&state, "user");
    let replies = messages(&state, "hand");
    assert_eq!(owners.len(), 1, "the owner message is kept once");
    assert_eq!(owners[0].get("channel").and_then(|v| v.as_str()), Some(channel.as_str()));
    assert_eq!(replies.len(), 1, "one message, one reply");
    assert_eq!(replies[0].get("channel").and_then(|v| v.as_str()), Some(channel.as_str()));
    assert_eq!(replies[0].get("content").and_then(|v| v.as_str()), Some("Hi, here is my answer."));

    // Nothing wakes the hand again after the reply lands.
    thread::sleep(Duration::from_millis(300));
    assert_eq!(requests.load(Ordering::SeqCst), 1, "the reply landing does not start another turn");
    let state = client.rpc("load_state", json!({})).unwrap();
    assert_eq!(messages(&state, "hand").len(), 1, "no duplicate reply");

    stop_service(&client);
    fs::remove_dir_all(&folder).ok();
}
