use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use roster_core::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn temp_dir(label: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "roster-v015-limits-{label}-{}-{}-{}",
        std::process::id(),
        n,
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

async fn read_full_request(socket: &mut tokio::net::TcpStream) -> String {
    let mut data = Vec::new();
    let mut buf = [0u8; 4096];
    let mut header_end = None;
    let mut content_length = 0usize;
    loop {
        let n = match socket.read(&mut buf).await {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        data.extend_from_slice(&buf[..n]);
        if header_end.is_none() {
            if let Some(pos) = data.windows(4).position(|w| w == b"\r\n\r\n") {
                header_end = Some(pos + 4);
                let head = String::from_utf8_lossy(&data[..pos]).to_lowercase();
                for line in head.lines() {
                    if let Some(rest) = line.strip_prefix("content-length:") {
                        content_length = rest.trim().parse().unwrap_or(0);
                    }
                }
            }
        }
        if let Some(end) = header_end {
            if data.len() >= end + content_length {
                break;
            }
        }
    }
    String::from_utf8_lossy(&data).to_string()
}

async fn spawn_mock(responses: Vec<String>) -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let bodies: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let seen = bodies.clone();
    tokio::spawn(async move {
        for text in responses {
            let Ok((mut socket, _)) = listener.accept().await else { return; };
            let body = read_full_request(&mut socket).await;
            seen.lock().unwrap().push(body);
            let payload = format!(
                "data: {}\n\ndata: [DONE]\n\n",
                serde_json::json!({"choices":[{"delta":{"role":"assistant","content":text}}]})
            );
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                payload.len()
            );
            let _ = socket.write_all(head.as_bytes()).await;
            let _ = socket.write_all(payload.as_bytes()).await;
            let _ = socket.flush().await;
            let _ = socket.shutdown().await;
        }
    });
    (format!("http://{addr}/v1"), bodies)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn model_limits_cap_tokens_and_block_calls_past_budget() {
    let dir = temp_dir("company");
    create_company_with_owner(&dir, "Limit Co", "Tests limits.", "Tests.", "Alex Rivera").unwrap();
    let hand = hire_hand_with_role(&dir, "Dev", "", "", Some(&CustomRoleInput {
        title: "Developer".to_string(),
        dept: "Engineering".to_string(),
        duties: vec!["Build small sites.".to_string()],
        tone: "blue".to_string(),
        tools: Vec::new(),
    }))
    .unwrap()
    .hands
    .into_iter()
    .find(|h| h.name == "Dev")
    .unwrap();
    let (url, bodies) = spawn_mock(vec!["First reply with a cap.".to_string()]).await;
    let input = SettingsInput {
        base_url: url,
        model: "cap-model".to_string(),
        api_key: "sk-test".to_string(),
        spend_cap_usd: 5.0,
        price_in_per_mtok: 0.0,
        price_out_per_mtok: 0.0,
    };
    save_settings(&dir, &input).unwrap();

    std::env::set_var("ROSTER_MODEL_MAX_TOKENS", "300");
    std::env::set_var("ROSTER_MODEL_MAX_CALLS", "1");
    std::env::set_var("ROSTER_MODEL_TIMEOUT_MS", "1500");
    roster_core::provider::reset_model_call_count();

    let run = async |text: &str| -> Vec<ChatEvent> {
        let events: Arc<Mutex<Vec<ChatEvent>>> = Arc::new(Mutex::new(Vec::new()));
        let sink: EventSink = {
            let events = events.clone();
            Arc::new(move |event| events.lock().unwrap().push(event))
        };
        send_message_with_driver(
            dir.clone(),
            format!("hand-{}", hand.id),
            text.to_string(),
            format!("req-{}", COUNTER.fetch_add(1, Ordering::SeqCst)),
            sink,
            CancellationToken::new(),
            None,
            None,
        )
        .await;
        let list = events.lock().unwrap().clone();
        list
    };

    let first = run("say hello").await;
    assert!(!first.iter().any(|e| matches!(e, ChatEvent::Error { .. })), "{first:?}");
    assert_eq!(roster_core::provider::model_call_count(), 1);
    let seen = bodies.lock().unwrap().clone();
    assert_eq!(seen.len(), 1);
    assert!(seen[0].contains("\"max_tokens\":300"), "max_tokens must be capped: {}", seen[0]);

    // A second call is blocked locally and never reaches the provider.
    let started = std::time::Instant::now();
    let second = run("say hello again").await;
    assert!(
        started.elapsed() < std::time::Duration::from_secs(5),
        "blocked call must not wait on the network (took {:?})",
        started.elapsed()
    );
    assert_eq!(roster_core::provider::model_call_count(), 1, "blocked call must not use a slot");
    assert_eq!(bodies.lock().unwrap().len(), 1, "provider must not receive a call past the budget");
    assert!(second.iter().any(|e| matches!(e, ChatEvent::TurnEnd { .. })), "{second:?}");
    let state = load_state(&dir).unwrap();
    let last = state.messages.iter().rev().find(|m| m.role == "hand").unwrap();
    assert_eq!(last.content, roster_core::chat::MODEL_FAILED_LINE);

    std::env::remove_var("ROSTER_MODEL_MAX_TOKENS");
    std::env::remove_var("ROSTER_MODEL_MAX_CALLS");
    std::env::remove_var("ROSTER_MODEL_TIMEOUT_MS");
}
