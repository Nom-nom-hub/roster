/*! v0.1.7 checks: a direct message to a hand's own inbox wakes that hand once,
 * writes the reply into the same chat, queues while the hand is busy, and says
 * plainly when a turn fails so the owner can retry. */

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use roster_core::chat::{system_prompt, FAILURE_LINE, MODEL_UNREACHABLE_LINE};
use roster_core::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn temp_dir(label: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "roster-v017-{label}-{}-{}-{}",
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

fn new_company() -> PathBuf {
    let dir = temp_dir("company");
    create_company_with_owner(
        &dir,
        "Acme Studio",
        "We design brands.",
        "Invoices and follow-ups",
        "Sam Lee",
    )
    .unwrap();
    dir
}

fn point_at(dir: &std::path::Path, url: String) {
    let state = load_state(dir).unwrap();
    let output = SettingsInput {
        base_url: url,
        api_key: String::new(),
        model: state.settings.model.clone(),
        spend_cap_usd: 5.0,
        price_in_per_mtok: 0.0,
        price_out_per_mtok: 0.0,
    };
    save_settings(dir, &output).unwrap();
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

#[derive(Clone)]
struct MockReply {
    status: u16,
    text: String,
    delay_ms: u64,
}

impl MockReply {
    fn ok(text: &str) -> Self {
        MockReply { status: 200, text: text.to_string(), delay_ms: 0 }
    }
    fn ok_after(text: &str, delay_ms: u64) -> Self {
        MockReply { status: 200, text: text.to_string(), delay_ms }
    }
    fn fail() -> Self {
        MockReply { status: 500, text: String::new(), delay_ms: 0 }
    }
}

#[derive(Default)]
struct MockLog {
    bodies: Vec<String>,
    active: usize,
    max_active: usize,
    started: Vec<Instant>,
    finished: Vec<Instant>,
}

async fn spawn_model(
    pick: Arc<dyn Fn(&str, usize) -> MockReply + Send + Sync>,
) -> (String, Arc<Mutex<MockLog>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let log: Arc<Mutex<MockLog>> = Arc::new(Mutex::new(MockLog::default()));
    let seen = log.clone();
    tokio::spawn(async move {
        let mut call = 0usize;
        loop {
            let Ok((mut socket, _)) = listener.accept().await else { return; };
            call += 1;
            let n = call;
            let pick = pick.clone();
            let seen = seen.clone();
            tokio::spawn(async move {
                let body = read_full_request(&mut socket).await;
                {
                    let mut l = seen.lock().unwrap();
                    l.bodies.push(body.clone());
                    l.active += 1;
                    l.max_active = l.max_active.max(l.active);
                    l.started.push(Instant::now());
                }
                let reply = pick(&body, n);
                if reply.delay_ms > 0 {
                    tokio::time::sleep(Duration::from_millis(reply.delay_ms)).await;
                }
                if reply.status != 200 {
                    let payload = "{\"error\":{\"message\":\"mock failure\"}}";
                    let head = format!(
                        "HTTP/1.1 {} Error\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        reply.status,
                        payload.len()
                    );
                    let _ = socket.write_all(head.as_bytes()).await;
                    let _ = socket.write_all(payload.as_bytes()).await;
                } else {
                    let payload = format!(
                        "data: {}\n\ndata: [DONE]\n\n",
                        serde_json::json!({"choices":[{"delta":{"role":"assistant","content": reply.text}}]})
                    );
                    let head = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        payload.len()
                    );
                    let _ = socket.write_all(head.as_bytes()).await;
                    let _ = socket.write_all(payload.as_bytes()).await;
                }
                let _ = socket.flush().await;
                let _ = socket.shutdown().await;
                let mut l = seen.lock().unwrap();
                l.active -= 1;
                l.finished.push(Instant::now());
            });
        }
    });
    (format!("http://{addr}/v1"), log)
}

async fn send_with(dir: &std::path::Path, channel: &str, text: &str) -> Vec<ChatEvent> {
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
        format!("req-v017-{}", COUNTER.fetch_add(1, Ordering::SeqCst)),
        sink,
        CancellationToken::new(),
        None,
    )
    .await;
    let list = events.lock().unwrap().clone();
    list
}

fn hand_messages(dir: &std::path::Path) -> Vec<Message> {
    load_state(dir)
        .unwrap()
        .messages
        .into_iter()
        .filter(|m| m.role == "hand")
        .collect()
}

fn user_messages(dir: &std::path::Path) -> Vec<Message> {
    load_state(dir)
        .unwrap()
        .messages
        .into_iter()
        .filter(|m| m.role == "user")
        .collect()
}

async fn wait_for_first_model_call(log: &Arc<Mutex<MockLog>>) {
    for _ in 0..500 {
        if !log.lock().unwrap().bodies.is_empty() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the model call did not start in time");
}

/* ------------------------------------------- 1. own inbox wakes the hand */

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn direct_message_wakes_hand_once_and_replies_in_the_same_chat() {
    let dir = new_company();
    let hand = hire_hand(&dir, "Mara Chen", "ops", "").unwrap().hands[0].clone();
    let (url, log) = spawn_model(Arc::new(|_, _| MockReply::ok("The order for Northwind ships today."))).await;
    point_at(&dir, url);
    let channel = format!("hand-{}", hand.id);
    let events = send_with(&dir, &channel, "What is shipping today?").await;

    let log_now = log.lock().unwrap();
    assert_eq!(log_now.bodies.len(), 1, "the direct message wakes the hand with no second nudge");
    assert_eq!(log_now.max_active, 1, "one turn at a time for the hand");
    drop(log_now);

    let replies = hand_messages(&dir);
    assert_eq!(replies.len(), 1, "one message, one reply");
    assert_eq!(replies[0].author, "Mara Chen");
    assert_eq!(replies[0].channel, channel, "the reply lands in the same direct chat");
    assert_eq!(replies[0].hand_id, Some(hand.id));
    assert_eq!(replies[0].content, "The order for Northwind ships today.");
    let owners = user_messages(&dir);
    assert_eq!(owners.len(), 1, "the owner message stays once");
    assert_eq!(owners[0].channel, channel);

    let starts = events.iter().filter(|e| matches!(e, ChatEvent::TurnStart { hand_id, .. } if *hand_id == hand.id)).count();
    let ends = events.iter().filter(|e| matches!(e, ChatEvent::TurnEnd { hand_id, .. } if *hand_id == hand.id)).count();
    assert_eq!(starts, 1, "exactly one turn start");
    assert_eq!(ends, 1, "exactly one turn end");
    assert!(!events.iter().any(|e| matches!(e, ChatEvent::Error { .. })));
    assert!(matches!(events.last(), Some(ChatEvent::Done { .. })));

    // Nothing wakes the hand again when the reply lands.
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(log.lock().unwrap().bodies.len(), 1, "the reply landing does not start another turn");
    assert_eq!(hand_messages(&dir).len(), 1, "no duplicate reply");
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn direct_reply_that_is_a_short_agreement_is_still_posted() {
    let dir = new_company();
    let hand = hire_hand(&dir, "Mara Chen", "ops", "").unwrap().hands[0].clone();
    let (url, log) = spawn_model(Arc::new(|body, _| {
        if body.contains("Thanks, that is all") {
            MockReply::ok("Yes.")
        } else {
            MockReply::ok("Sounds good.")
        }
    }))
    .await;
    point_at(&dir, url);
    let channel = format!("hand-{}", hand.id);
    let first = send_with(&dir, &channel, "Can you take the shift today?").await;
    assert!(!first.iter().any(|e| matches!(e, ChatEvent::Error { .. })));
    let replies = hand_messages(&dir);
    assert_eq!(replies.len(), 1, "a short direct reply is posted, not dropped as room noise");
    assert_eq!(replies[0].content, "Sounds good.");

    let _ = send_with(&dir, &channel, "Thanks, that is all.").await;
    let replies = hand_messages(&dir);
    assert_eq!(replies.len(), 2, "each direct message gets its own reply");
    assert_eq!(replies[0].content, "Sounds good.");
    assert_eq!(replies[1].content, "Yes.");
    assert_eq!(log.lock().unwrap().bodies.len(), 2, "one model call per direct message");
    assert!(!replies.iter().any(|m| m.content == FAILURE_LINE), "no failure line for a normal reply");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn direct_inbox_prompt_tells_the_hand_the_message_is_for_it() {
    let dir = new_company();
    let state = hire_hand(&dir, "Mara Chen", "ops", "").unwrap();
    let hand = &state.hands[0];
    let direct = system_prompt(&dir, hand, &format!("hand-{}", hand.id), &state.hands, false);
    assert!(
        direct.contains("Every owner message here is for you"),
        "the direct prompt says the inbox message is for this hand: {direct}"
    );
    assert!(
        !direct.contains("answer when you are named"),
        "the direct prompt must not tell the hand to wait until it is named"
    );
    let general = system_prompt(&dir, hand, "general", &state.hands, false);
    assert!(general.contains("You are in # general."), "room prompt still names the room");
    assert!(general.contains("answer when you are named"), "room prompt still asks hands to wait for a name");
    let _ = std::fs::remove_dir_all(&dir);
}

/* ------------------------------------------- 2. busy hand queues the message */

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn direct_message_while_hand_is_busy_in_a_room_waits_for_its_turn() {
    let dir = new_company();
    let hand = hire_hand(&dir, "Mara Chen", "ops", "").unwrap().hands[0].clone();
    let (url, log) = spawn_model(Arc::new(|body, _| {
        if body.contains("about apples") {
            MockReply::ok_after("The apples are in the back room.", 700)
        } else {
            MockReply::ok_after("Hello from your inbox.", 10)
        }
    }))
    .await;
    point_at(&dir, url);

    let folder = dir.clone();
    let general = tokio::spawn(async move {
        send_with(&folder, "general", "What about apples?").await
    });
    wait_for_first_model_call(&log).await;

    let channel = format!("hand-{}", hand.id);
    let dm_events = send_with(&dir, &channel, "Hello from my inbox.").await;
    let _general_events = general.await.unwrap();

    let l = log.lock().unwrap();
    assert_eq!(l.bodies.len(), 2, "both messages reach the model once");
    assert!(l.bodies[0].contains("What about apples"));
    assert!(l.bodies[1].contains("Hello from my inbox"));
    assert_eq!(l.max_active, 1, "the hand never runs two turns at once");
    assert!(
        l.finished[0] <= l.started[1],
        "the queued direct turn starts after the busy turn ends"
    );
    drop(l);

    assert!(
        dm_events.iter().any(|e| matches!(e, ChatEvent::Queued { hand_id, .. } if *hand_id == hand.id)),
        "the chat is told plainly that the message is queued: {dm_events:?}"
    );
    assert!(
        dm_events.iter().any(|e| matches!(e, ChatEvent::TurnStart { hand_id, .. } if *hand_id == hand.id)),
        "the queued message still wakes the hand when its turn starts"
    );

    let replies = hand_messages(&dir);
    assert_eq!(replies.len(), 2, "one reply per owner message");
    let general_reply = replies.iter().find(|m| m.channel == "general").expect("room reply");
    let direct_reply = replies.iter().find(|m| m.channel == channel).expect("direct reply");
    assert_eq!(general_reply.content, "The apples are in the back room.");
    assert_eq!(direct_reply.content, "Hello from your inbox.");
    assert!(general_reply.id < direct_reply.id, "the direct reply lands after the room turn ends");
    assert_eq!(user_messages(&dir).len(), 2);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn second_direct_message_while_hand_is_answering_is_queued_and_gets_its_own_reply() {
    let dir = new_company();
    let hand = hire_hand(&dir, "Mara Chen", "ops", "").unwrap().hands[0].clone();
    let (url, log) = spawn_model(Arc::new(|body, _| {
        if body.contains("second question") {
            MockReply::ok_after("Answer two is ready.", 10)
        } else {
            MockReply::ok_after("Answer one is ready.", 600)
        }
    }))
    .await;
    point_at(&dir, url);
    let channel = format!("hand-{}", hand.id);

    let folder = dir.clone();
    let ch = channel.clone();
    let first = tokio::spawn(async move { send_with(&folder, &ch, "first question").await });
    wait_for_first_model_call(&log).await;
    let second_events = send_with(&dir, &channel, "second question").await;
    let first_events = first.await.unwrap();

    let l = log.lock().unwrap();
    assert_eq!(l.bodies.len(), 2, "each direct message gets one model call");
    assert!(l.bodies[0].contains("first question"));
    assert!(l.bodies[1].contains("second question"));
    assert_eq!(l.max_active, 1, "no double turn for the same hand");
    assert!(l.finished[0] <= l.started[1], "the second direct turn starts when the first ends");
    drop(l);

    assert!(!first_events.iter().any(|e| matches!(e, ChatEvent::Queued { .. })));
    assert!(second_events.iter().any(|e| matches!(e, ChatEvent::Queued { hand_id, .. } if *hand_id == hand.id)));

    let replies = hand_messages(&dir);
    assert_eq!(replies.len(), 2, "two messages, two replies, no merge and no duplicate");
    assert_eq!(replies[0].content, "Answer one is ready.");
    assert_eq!(replies[1].content, "Answer two is ready.");
    assert!(replies.iter().all(|m| m.channel == channel));
    assert_eq!(user_messages(&dir).len(), 2);
    let _ = std::fs::remove_dir_all(&dir);
}

/* ------------------------------------------- 3. failure is plain and retryable */

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn failed_direct_turn_says_so_once_keeps_the_message_and_retry_works() {
    let dir = new_company();
    let hand = hire_hand(&dir, "Mara Chen", "ops", "").unwrap().hands[0].clone();
    let (url, log) = spawn_model(Arc::new(|_, call| {
        if call <= 2 {
            MockReply::fail()
        } else {
            MockReply::ok("Back again with your answer.")
        }
    }))
    .await;
    point_at(&dir, url);
    let channel = format!("hand-{}", hand.id);

    let events = send_with(&dir, &channel, "What is my invoice total?").await;
    assert_eq!(log.lock().unwrap().bodies.len(), 2, "one silent retry, then give up");
    let replies = hand_messages(&dir);
    assert_eq!(replies.len(), 1, "one plain line says the turn failed");
    assert_eq!(replies[0].content, MODEL_UNREACHABLE_LINE);
    assert_eq!(replies[0].channel, channel);
    let owners = user_messages(&dir);
    assert_eq!(owners.len(), 1, "the owner message stays in the chat for retry");
    assert_eq!(owners[0].content, "What is my invoice total?");
    assert!(!events.iter().any(|e| matches!(e, ChatEvent::Error { .. })), "no raw error bubble");
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(hand_messages(&dir).len(), 1, "the failure line is posted once, not twice");

    // The owner sends the same message again from the chat: it wakes the hand and lands.
    let _ = send_with(&dir, &channel, "What is my invoice total?").await;
    let replies = hand_messages(&dir);
    assert_eq!(replies.len(), 2, "the retry gets a real reply");
    assert_eq!(replies[0].content, MODEL_UNREACHABLE_LINE);
    assert_eq!(replies[1].content, "Back again with your answer.");
    assert!(replies.iter().all(|m| m.channel == channel));
    assert_eq!(log.lock().unwrap().bodies.len(), 3);
    let owners = user_messages(&dir);
    assert_eq!(owners.len(), 2, "the old message stays and the retry adds the new one");
    let _ = std::fs::remove_dir_all(&dir);
}
