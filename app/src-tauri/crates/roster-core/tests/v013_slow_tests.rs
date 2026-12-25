use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use roster_core::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn new_company() -> std::path::PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "roster-v013-slow-{}-{}-{}",
        std::process::id(),
        n,
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    create_company(&dir, "Acme Studio", "We design brands for small shops.", "Invoices and follow-ups").unwrap();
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

fn text_payload(text: &str) -> Vec<u8> {
    let value = serde_json::json!({"choices":[{"delta":{"role":"assistant","content":text}}]});
    format!("data: {}\n\ndata: [DONE]\n\n", value).into_bytes()
}

/// A slow hand must show "still thinking" while the others still post.
/// This test runs in its own binary so the short slow threshold cannot affect
/// the other v0.0.13 tests.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn slow_hand_shows_thinking_and_others_still_post() {
    let dir = new_company();
    let dir_wait = dir.clone();
    for (name, pos) in [
        ("Mara Chen", "chief-of-staff"),
        ("Theo Park", "finance"),
        ("June Lin", "support"),
        ("Omar Diaz", "sales"),
    ] {
        hire_hand(&dir, name, pos, "").unwrap();
    }
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let seen: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let seen_task = seen.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else { return; };
            let bodies = seen_task.clone();
            let dir_task = dir_wait.clone();
            tokio::spawn(async move {
                let body = read_full_request(&mut socket).await;
                bodies.lock().unwrap().push(body.clone());
                if body.contains("You are Mara Chen") {
                    // Wait until the fast hands have really posted, so a slow
                    // Windows runner cannot reorder the replies.
                    for _ in 0..200 {
                        let ready = load_state(&dir_task)
                            .map(|s| {
                                let mut theo = false;
                                let mut june = false;
                                for m in s.messages.iter().filter(|m| m.role == "hand") {
                                    if m.author == "Theo Park" {
                                        theo = true;
                                    }
                                    if m.author == "June Lin" {
                                        june = true;
                                    }
                                }
                                theo && june
                            })
                            .unwrap_or(false);
                        if ready {
                            break;
                        }
                        tokio::time::sleep(Duration::from_millis(50)).await;
                    }
                    tokio::time::sleep(Duration::from_millis(200)).await;
                }
                let (text, _) = if body.contains("You are Mara Chen") {
                    ("The board is clear; I'll keep the jobs moving.", true)
                } else if body.contains("You are Theo Park") {
                    ("I'll check the invoices and flag what is unpaid.", false)
                } else if body.contains("You are June Lin") {
                    ("I'll handle the customer tickets today.", false)
                } else {
                    ("I'll push the sales deals forward this week.", false)
                };
                let payload = text_payload(text);
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    payload.len()
                );
                let _ = socket.write_all(head.as_bytes()).await;
                let _ = socket.write_all(&payload).await;
                let _ = socket.flush().await;
                let _ = socket.shutdown().await;
            });
        }
    });
    save_settings(
        &dir,
        &SettingsInput {
            base_url: format!("http://{addr}/v1"),
            model: "house-model".to_string(),
            api_key: String::new(),
            spend_cap_usd: 5.0,
            price_in_per_mtok: 0.0,
            price_out_per_mtok: 0.0,
        },
    )
    .unwrap();
    std::env::set_var("ROSTER_SLOW_MS", "150");
    let events: Arc<Mutex<Vec<ChatEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let sink: EventSink = {
        let events = events.clone();
        Arc::new(move |event| events.lock().unwrap().push(event))
    };
    send_message_with_recipients(
        dir.clone(),
        "general".to_string(),
        "@everyone quick check in".to_string(),
        "req-slow".to_string(),
        sink,
        CancellationToken::new(),
        None,
    )
    .await;
    std::env::remove_var("ROSTER_SLOW_MS");
    let list = events.lock().unwrap().clone();
    assert!(
        list.iter().any(|e| matches!(e, ChatEvent::StillThinking { hand_name, .. } if hand_name == "Mara Chen")),
        "the slow hand shows still thinking while the room waits"
    );
    let state = load_state(&dir).unwrap();
    let replies: Vec<Message> = state.messages.into_iter().filter(|m| m.role == "hand").collect();
    let authors: Vec<&str> = replies.iter().map(|m| m.author.as_str()).collect();
    assert!(authors.contains(&"Theo Park") && authors.contains(&"June Lin"), "the others still post: {authors:?}");
    assert!(authors.contains(&"Mara Chen"), "the slow hand posts when it finally answers");
    let mara_at = replies.iter().position(|m| m.author == "Mara Chen").unwrap();
    let theo_at = replies.iter().position(|m| m.author == "Theo Park").unwrap();
    assert!(theo_at < mara_at, "the fast hand posts before the slow hand finishes");
    assert!(!list.iter().any(|e| matches!(e, ChatEvent::Error { .. })), "a slow hand is not an error");
    assert!(matches!(list.last(), Some(ChatEvent::Done { .. })));
    let _ = std::fs::remove_dir_all(&dir);
}
