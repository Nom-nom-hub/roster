use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use roster_core::chat::{system_prompt, MODEL_UNREACHABLE_LINE, QUIET_REPLY_LINE};
use roster_core::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn temp_dir(label: &str) -> std::path::PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "roster-v013-{label}-{}-{}-{}",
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

fn new_company() -> std::path::PathBuf {
    let dir = temp_dir("company");
    create_company(&dir, "Acme Studio", "We design brands for small shops.", "Invoices and follow-ups").unwrap();
    dir
}

fn point_at(dir: &std::path::Path, base_url: String) {
    save_settings(
        dir,
        &SettingsInput {
            base_url,
            model: "house-model".to_string(),
            api_key: String::new(),
            spend_cap_usd: 5.0,
            price_in_per_mtok: 0.0,
            price_out_per_mtok: 0.0,
        },
    )
    .unwrap();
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

fn data(value: serde_json::Value) -> String {
    format!("data: {}\n\n", value)
}

fn text_reply(text: &str) -> Vec<String> {
    vec![
        data(serde_json::json!({"choices":[{"delta":{"role":"assistant","content":text}}]})),
        "data: [DONE]\n\n".to_string(),
    ]
}

fn tool_reply(name: &str, arguments: &serde_json::Value) -> Vec<String> {
    let args = arguments.to_string();
    vec![
        data(serde_json::json!({"choices":[{"delta":{"tool_calls":[{"index":0,"id":"call_1","type":"function","function":{"name":name,"arguments":args}}]}}]})),
        "data: [DONE]\n\n".to_string(),
    ]
}

async fn spawn_mock(responses: Vec<Vec<String>>) -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let bodies: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let seen = bodies.clone();
    tokio::spawn(async move {
        for parts in responses {
            let Ok((mut socket, _)) = listener.accept().await else { return; };
            let body = read_full_request(&mut socket).await;
            seen.lock().unwrap().push(body);
            let payload: Vec<u8> = parts.concat().into_bytes();
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                payload.len()
            );
            let _ = socket.write_all(head.as_bytes()).await;
            let _ = socket.write_all(&payload).await;
            let _ = socket.flush().await;
            let _ = socket.shutdown().await;
        }
    });
    (format!("http://{addr}/v1"), bodies)
}

struct Reply {
    status: u16,
    parts: Vec<String>,
    delay_ms: u64,
}

/// Router mock: every request is handled on its own task so a slow hand does
/// not block a fast one. `router` gets the full request text and a call number.
async fn spawn_router_mock(
    router: Arc<dyn Fn(&str, usize) -> Reply + Send + Sync>,
) -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let bodies: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let seen = bodies.clone();
    tokio::spawn(async move {
        let mut call = 0usize;
        loop {
            let Ok((mut socket, _)) = listener.accept().await else { return; };
            call += 1;
            let n = call;
            let bodies = seen.clone();
            let router = router.clone();
            tokio::spawn(async move {
                let body = read_full_request(&mut socket).await;
                bodies.lock().unwrap().push(body.clone());
                let reply = router(&body, n);
                if reply.delay_ms > 0 {
                    tokio::time::sleep(Duration::from_millis(reply.delay_ms)).await;
                }
                if reply.status != 200 {
                    let payload = format!("{{\"error\":{{\"message\":\"mock failure\"}}}}");
                    let head = format!(
                        "HTTP/1.1 {} Error\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        reply.status,
                        payload.len()
                    );
                    let _ = socket.write_all(head.as_bytes()).await;
                    let _ = socket.write_all(payload.as_bytes()).await;
                    let _ = socket.shutdown().await;
                    return;
                }
                let payload: Vec<u8> = reply.parts.concat().into_bytes();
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
    (format!("http://{addr}/v1"), bodies)
}

fn ok(parts: Vec<String>) -> Reply {
    Reply { status: 200, parts, delay_ms: 0 }
}

fn hand_messages(dir: &std::path::Path) -> Vec<Message> {
    load_state(dir)
        .unwrap()
        .messages
        .into_iter()
        .filter(|m| m.role == "hand")
        .collect()
}

/// Every hand answering in a room must open with its own words.
fn openings_unique(messages: &[Message]) -> bool {
    let mut seen: Vec<String> = Vec::new();
    for m in messages {
        let lower = m.content.to_lowercase();
        let first = lower
            .split(|c| c == '.' || c == '!' || c == '?' || c == '\n')
            .next()
            .unwrap_or("")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        if first.is_empty() {
            continue;
        }
        if seen.contains(&first) {
            return false;
        }
        seen.push(first);
    }
    true
}

async fn send_with(dir: &std::path::Path, channel: &str, text: &str, recipients: Option<Vec<i64>>) -> Vec<ChatEvent> {
    // Slow-thinking timing itself is covered in v013_slow_tests.rs; keep the
    // other cases deterministic even on a very slow disk.
    std::env::set_var("ROSTER_SLOW_MS", "60000");
    let events: Arc<Mutex<Vec<ChatEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let sink: EventSink = {
        let events = events.clone();
        Arc::new(move |event| events.lock().unwrap().push(event))
    };
    send_message_with_recipients(
        dir.to_path_buf(),
        channel.to_string(),
        text.to_string(),
        format!("req-{}", COUNTER.fetch_add(1, Ordering::SeqCst)),
        sink,
        CancellationToken::new(),
        recipients,
    )
    .await;
    let list = events.lock().unwrap().clone();
    list
}

async fn hire_four(dir: &std::path::Path) -> Vec<Hand> {
    for (name, pos) in [
        ("Mara Chen", "chief-of-staff"),
        ("Theo Park", "finance"),
        ("June Lin", "support"),
        ("Omar Diaz", "sales"),
    ] {
        hire_hand(dir, name, pos, "").unwrap();
    }
    load_state(dir).unwrap().hands
}

/* ------------------------------------------- 1. addressed to a single hand */

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn addressed_to_one_hand_only_that_hand_replies() {
    let dir = new_company();
    let hands = hire_four(&dir).await;
    let theo = hands.iter().find(|h| h.name == "Theo Park").unwrap().clone();
    let (url, bodies) = spawn_mock(vec![text_reply("I'll check the open invoices and tell you what is unpaid.")]).await;
    point_at(&dir, url);
    send_with(&dir, "general", "@Theo Park can you check the invoice status?", None).await;
    let replies = hand_messages(&dir);
    assert_eq!(replies.len(), 1, "only the addressed hand answers");
    assert_eq!(replies[0].author, "Theo Park");
    assert_eq!(replies[0].hand_id, Some(theo.id));
    assert_eq!(bodies.lock().unwrap().len(), 1, "no other hand was called");
    let _ = std::fs::remove_dir_all(&dir);
}

/* ------------------------------------------- 2. silent second hand */

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn second_hand_that_adds_nothing_is_not_posted() {
    let dir = new_company();
    let _hands = hire_four(&dir).await;
    let (url, bodies) = spawn_mock(vec![
        text_reply("The board is moving; I'll check the open jobs."),
        text_reply("I agree."),
        text_reply("I'll handle the customer tickets today."),
        text_reply("I'll follow up on the sales deals today."),
    ])
    .await;
    point_at(&dir, url);
    send_with(&dir, "general", "@everyone quick check in", None).await;
    let replies = hand_messages(&dir);
    let authors: Vec<&str> = replies.iter().map(|m| m.author.as_str()).collect();
    assert_eq!(authors, vec!["Mara Chen", "Theo Park", "June Lin", "Omar Diaz"], "every addressed hand ends its turn");
    let theo = replies.iter().find(|m| m.author == "Theo Park").unwrap();
    assert_eq!(theo.content, QUIET_REPLY_LINE, "the bare agreement is replaced by one plain line");
    assert!(!replies.iter().any(|m| m.content.trim() == "I agree."));
    assert_eq!(bodies.lock().unwrap().len(), 4, "all four hands still had their turn");
    let _ = std::fs::remove_dir_all(&dir);
}

/* ------------------------------------------- 3. no shared opening sentence */

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn no_two_hands_share_an_opening_sentence_or_voice() {
    let dir = new_company();
    let _hands = hire_four(&dir).await;
    let state = load_state(&dir).unwrap();
    let mara = state.hands.iter().find(|h| h.name == "Mara Chen").unwrap();
    let theo = state.hands.iter().find(|h| h.name == "Theo Park").unwrap();
    let mara_prompt = system_prompt(&dir, mara, "general", &state.hands, false);
    let theo_prompt = system_prompt(&dir, theo, "general", &state.hands, false);
    assert!(mara_prompt.contains("Never open with another hand's words"));
    assert!(theo_prompt.contains("Never open with another hand's words"));
    assert!(mara_prompt.contains("do not restate another hand's line"));
    assert!(mara_prompt.contains("You chair the room"));
    assert!(theo_prompt.contains("Exact and careful"));
    assert_ne!(
        mara_prompt.lines().find(|l| l.starts_with("Your voice:")),
        theo_prompt.lines().find(|l| l.starts_with("Your voice:")),
        "each hand gets its own voice block"
    );

    let (url, _bodies) = spawn_mock(vec![
        text_reply("The board is clear. I'll keep the jobs moving."),
        text_reply("The board is clear. I'll check the invoices next."),
        text_reply("I'll keep the customers calm and reply today."),
        text_reply("I'll push the sales deals forward this week."),
    ])
    .await;
    point_at(&dir, url);
    send_with(&dir, "general", "@everyone quick check in", None).await;
    let replies = hand_messages(&dir);
    assert!(openings_unique(&replies), "two posts must never share an opening sentence: {replies:?}");
    assert_eq!(replies.len(), 4, "every addressed hand ends its turn");
    assert_eq!(replies.iter().filter(|m| m.content == QUIET_REPLY_LINE).count(), 1, "the repeated opening is replaced by one plain line");
    assert_eq!(replies.iter().filter(|m| m.content.contains("The board is clear")).count(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

/* ------------------------------------------- 4. no repeated pending ask */

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn hand_does_not_repeat_a_pending_ask_it_already_made() {
    let dir = new_company();
    let _hands = hire_four(&dir).await;
    let state = load_state(&dir).unwrap();
    let theo = state.hands.iter().find(|h| h.name == "Theo Park").unwrap().clone();
    let conn = open_db(&dir).unwrap();
    request_approval_conn(
        &conn,
        Some(theo.id),
        &theo.name,
        "message",
        "Reply to Northwind",
        Some("Northwind"),
        "We can deliver Friday.",
    )
    .unwrap();
    drop(conn);
    let line = "Card #1 \"Reply to Northwind\" is waiting on you for approval.";
    let (url, bodies) = spawn_mock(vec![
        text_reply(line),
        text_reply(line),
        text_reply("I'll check the supplier orders and shout if one slips."),
    ])
    .await;
    point_at(&dir, url);
    let direct = format!("hand-{}", theo.id);
    send_with(&dir, &direct, "anything for me?", None).await;
    assert_eq!(hand_messages(&dir).len(), 1, "the first ask is posted");
    {
        let conn = open_db(&dir).unwrap();
        let asks = list_owner_asks_conn(&conn, theo.id).unwrap();
        assert!(asks.iter().any(|(key, _)| key == "card:1"), "the ask is tracked: {asks:?}");
    }
    // In a room with another hand, the repeated pending ask stays out of the chat.
    let mara_id = state.hands.iter().find(|h| h.name == "Mara Chen").unwrap().id;
    send_with(&dir, "general", "anything else?", Some(vec![theo.id, mara_id])).await;
    let replies = hand_messages(&dir);
    let authors: Vec<&str> = replies.iter().map(|m| m.author.as_str()).collect();
    assert_eq!(authors, vec!["Theo Park", "Theo Park", "Mara Chen"], "the same pending ask is not posted twice; the room turn ends with one plain line");
    assert_eq!(replies[1].content, QUIET_REPLY_LINE);
    let seen = bodies.lock().unwrap();
    assert_eq!(seen.len(), 3);
    assert!(seen[1].contains("You already told the owner (do not repeat these):"), "the next prompt says not to nag");
    assert!(seen[1].contains("Reply to Northwind"));
    drop(seen);

    // Only the Chief of Staff carries the status list; other hands have the tool.
    let conn = open_db(&dir).unwrap();
    let state = load_state(&dir).unwrap();
    let mara = state.hands.iter().find(|h| h.name == "Mara Chen").unwrap();
    let chief_prompt = system_prompt(&dir, mara, "general", &state.hands, false);
    assert!(chief_prompt.contains("Waiting on the owner:"));
    assert!(chief_prompt.contains("Reply to Northwind"));
    let theo_prompt = system_prompt(&dir, &theo, "general", &state.hands, false);
    assert!(!theo_prompt.contains("Waiting on the owner:"));
    assert!(theo_prompt.contains("waiting_on_owner"));
    let listed = tools::dispatch_tool(&conn, &theo, "waiting_on_owner", &serde_json::json!({})).unwrap();
    assert!(listed.contains("Reply to Northwind"), "the tool shows the pending ask: {listed}");
    let _ = std::fs::remove_dir_all(&dir);
}

/* ------------------------------------------- 5. failing hand does not fail turn */

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn failing_hand_posts_its_own_line_and_the_turn_does_not_fail() {
    let dir = new_company();
    let _hands = hire_four(&dir).await;
    let router: Arc<dyn Fn(&str, usize) -> Reply + Send + Sync> = Arc::new(|body: &str, _n: usize| {
        if body.contains("You are Theo Park") {
            Reply { status: 500, parts: vec![], delay_ms: 0 }
        } else if body.contains("You are Mara Chen") {
            ok(text_reply("The board is clear; I'll keep the jobs moving."))
        } else if body.contains("You are June Lin") {
            ok(text_reply("I'll handle the customer tickets today."))
        } else {
            ok(text_reply("On it, in my own words."))
        }
    });
    let (url, bodies) = spawn_router_mock(router).await;
    point_at(&dir, url);
    let events = send_with(&dir, "general", "@everyone quick check in", None).await;
    let replies = hand_messages(&dir);
    let authors: Vec<&str> = replies.iter().map(|m| m.author.as_str()).collect();
    assert!(authors.contains(&"Mara Chen") && authors.contains(&"June Lin"), "the rest carry on: {authors:?}");
    let theo_msg = replies.iter().find(|m| m.author == "Theo Park").expect("the failing hand posts its own line");
    assert_eq!(theo_msg.content, MODEL_UNREACHABLE_LINE);
    assert!(theo_msg.content.contains("model is unreachable"));
    assert_eq!(replies.iter().filter(|m| m.author == "Theo Park").count(), 1, "the plain line is posted once");
    assert!(
        !events.iter().any(|e| matches!(e, ChatEvent::Error { .. })),
        "one hand failing is not a turn error"
    );
    assert!(matches!(events.last(), Some(ChatEvent::Done { .. })));
    let theo_calls = bodies
        .lock()
        .unwrap()
        .iter()
        .filter(|b| b.contains("You are Theo Park"))
        .count();
    assert_eq!(theo_calls, 2, "the failing hand is retried once before giving up");
    let _ = std::fs::remove_dir_all(&dir);
}

/* ------------------------------------------- 7. no reads on unrelated message */

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn no_board_or_record_read_on_a_message_not_about_them() {
    let dir = new_company();
    let state = hire_hand(&dir, "Jan", "sales", "").unwrap();
    let jan = state.hands[0].clone();
    let (url, bodies) = spawn_mock(vec![
        tool_reply("list_board", &serde_json::json!({})),
        tool_reply("sales_records", &serde_json::json!({})),
        text_reply("I'm good, thanks. What do you need?"),
        tool_reply("sales_records", &serde_json::json!({})),
        text_reply("I'll check the deals and follow up on the quiet ones."),
    ])
    .await;
    point_at(&dir, url);
    let events = send_with(&dir, "general", "hey Jan, how's it going?", Some(vec![jan.id])).await;
    assert!(
        !events.iter().any(|e| matches!(e, ChatEvent::Tool { .. })),
        "no board or record read on a friendly message"
    );
    let bodies_seen = bodies.lock().unwrap();
    assert_eq!(bodies_seen.len(), 3, "the skipped reads still return a short note to the model");
    assert!(bodies_seen[1].contains("Skipped list_board"));
    assert!(bodies_seen[2].contains("Skipped sales_records"));
    drop(bodies_seen);
    let replies = hand_messages(&dir);
    assert_eq!(replies.len(), 1);
    assert_eq!(replies[0].author, "Jan");

    // When the message is about the records, the same read is allowed and shown.
    let events = send_with(&dir, "general", "how are the sales deals looking?", Some(vec![jan.id])).await;
    assert!(
        events.iter().any(|e| matches!(e, ChatEvent::Tool { summary, .. } if summary.contains("sales records"))),
        "a message about the records may read them"
    );
    let replies = hand_messages(&dir);
    assert_eq!(replies.len(), 2);
    assert_eq!(replies[1].author, "Jan");
    let _ = std::fs::remove_dir_all(&dir);
}

/* ------------------------------------------- handbook section */

#[test]
fn handbook_has_how_hands_talk_section_in_plain_words() {
    let dir = new_company();
    let state = load_state(&dir).unwrap();
    let talk: Vec<&Rule> = state.rules.iter().filter(|r| r.source == "How hands talk").collect();
    assert_eq!(talk.len(), HANDS_TALK_RULES.len());
    let text = talk.iter().map(|r| r.text.as_str()).collect::<Vec<_>>().join(" ");
    assert!(text.contains("One owner per topic"));
    assert!(text.contains("Pass work by name"));
    assert!(text.contains("No roll call"));
    assert!(text.contains("Do not repeat what another hand said"));
    let state = hire_hand(&dir, "Mara Chen", "chief-of-staff", "").unwrap();
    let prompt = system_prompt(&dir, &state.hands[0], "general", &state.hands, false);
    assert!(prompt.contains("How hands talk (handbook section):"));
    assert!(prompt.contains("One owner per topic"));
    let _ = std::fs::remove_dir_all(&dir);
}
