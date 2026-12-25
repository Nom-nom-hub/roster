/*! v0.1.1 bug-fix round: reply failures, long replies, inbox wake, handoffs,
 * shared job thread, board cleanup and the handbook look section. */

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use roster_core::chat::{
    hand_tool_names, max_tool_rounds, split_reply, system_prompt, FAILURE_LINE, MAX_MESSAGE_CHARS, MODEL_UNREACHABLE_LINE,
};
use roster_core::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn temp_dir(label: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "roster-v011r-{label}-{}-{}-{}",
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

fn hire_role(dir: &std::path::Path, name: &str, title: &str, dept: &str, duties: &[&str]) -> Hand {
    let role = CustomRoleInput {
        title: title.to_string(),
        dept: dept.to_string(),
        duties: duties.iter().map(|d| d.to_string()).collect(),
        tone: "blue".to_string(),
        tools: Vec::new(),
    };
    let state = hire_hand_with_role(dir, name, "", "", Some(&role)).unwrap();
    state.hands.into_iter().find(|h| h.name == name).unwrap()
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
                    let payload = "{\"error\":{\"message\":\"mock failure\"}}";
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

async fn send_with(dir: &std::path::Path, channel: &str, text: &str, recipients: Option<Vec<i64>>) -> Vec<ChatEvent> {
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

fn hand_messages(dir: &std::path::Path) -> Vec<Message> {
    load_state(dir)
        .unwrap()
        .messages
        .into_iter()
        .filter(|m| m.role == "hand")
        .collect()
}

/* ------------------------------------------- 1. reply failures */

#[test]
fn tool_round_cap_defaults_to_35_and_env_override_still_works() {
    std::env::remove_var("ROSTER_MODEL_MAX_TOOL_ROUNDS");
    assert_eq!(max_tool_rounds(), 35, "default tool-round cap is high (about 35)");
    std::env::set_var("ROSTER_MODEL_MAX_TOOL_ROUNDS", "25");
    assert_eq!(max_tool_rounds(), 25, "the env override still lowers the cap");
    std::env::remove_var("ROSTER_MODEL_MAX_TOOL_ROUNDS");
    assert_eq!(max_tool_rounds(), 35);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn more_than_six_tool_rounds_finish_with_a_whole_reply() {
    let dir = new_company();
    let hand = hire_role(&dir, "Maya Chen", "Chief of Staff", "Leadership", &["Keep the board tidy."]);
    let mut responses: Vec<Vec<String>> = Vec::new();
    for i in 1..=8 {
        responses.push(tool_reply("add_job", &serde_json::json!({"title": format!("Task {i}")})));
    }
    responses.push(text_reply("Added all eight jobs to the board."));
    let (url, bodies) = spawn_mock(responses).await;
    point_at(&dir, url);
    let channel = format!("hand-{}", hand.id);
    let events = send_with(&dir, &channel, "Please add eight jobs to the board.", None).await;
    assert_eq!(bodies.lock().unwrap().len(), 9, "eight tool rounds then one final reply");
    let jobs = load_state(&dir).unwrap().jobs;
    assert_eq!(jobs.iter().filter(|j| j.title.starts_with("Task ")).count(), 8);
    let replies = hand_messages(&dir);
    assert_eq!(replies.len(), 1);
    assert_eq!(replies[0].content, "Added all eight jobs to the board.");
    assert!(!events.iter().any(|e| matches!(e, ChatEvent::Error { .. })));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn failed_reply_retries_once_then_posts_one_plain_line() {
    let dir = new_company();
    let hand = hire_role(&dir, "Maya Chen", "Chief of Staff", "Leadership", &["Keep the board tidy."]);
    let router: Arc<dyn Fn(&str, usize) -> Reply + Send + Sync> = Arc::new(|_body, _n| Reply {
        status: 500,
        parts: vec![],
        delay_ms: 0,
    });
    let (url, bodies) = spawn_router_mock(router).await;
    point_at(&dir, url);
    let channel = format!("hand-{}", hand.id);
    let events = send_with(&dir, &channel, "Give me a summary of the week.", None).await;
    assert_eq!(bodies.lock().unwrap().len(), 2, "one silent retry");
    let replies = hand_messages(&dir);
    assert_eq!(replies.len(), 1, "the plain line is posted once");
    assert_eq!(replies[0].content, MODEL_UNREACHABLE_LINE);
    assert!(MODEL_UNREACHABLE_LINE.contains("model is unreachable"));
    assert!(
        !events.iter().any(|e| matches!(e, ChatEvent::Error { .. })),
        "no raw error bubble in chat"
    );
    assert!(events.iter().any(|e| matches!(e, ChatEvent::TurnEnd { .. })));
    assert!(matches!(events.last(), Some(ChatEvent::Done { .. })));
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn same_tool_call_failing_twice_in_a_row_stops_early_and_never_shows_raw_error() {
    let dir = new_company();
    let hand = hire_role(&dir, "Maya Chen", "Chief of Staff", "Leadership", &["Keep the board tidy."]);
    let router: Arc<dyn Fn(&str, usize) -> Reply + Send + Sync> = Arc::new(|_body, _n| {
        ok(tool_reply("move_job", &serde_json::json!({"job": "999", "status": "done"})))
    });
    let (url, bodies) = spawn_router_mock(router).await;
    point_at(&dir, url);
    let channel = format!("hand-{}", hand.id);
    let events = send_with(&dir, &channel, "Move job 999 to done.", None).await;
    let calls = bodies.lock().unwrap().len();
    assert_eq!(calls, 4, "two failed calls stop the turn; one silent retry does the same: got {calls}");
    let replies = hand_messages(&dir);
    assert_eq!(replies.len(), 1, "one plain line only: {:?}", replies.iter().map(|m| m.content.clone()).collect::<Vec<_>>());
    assert_eq!(replies[0].content, FAILURE_LINE);
    let state = load_state(&dir).unwrap();
    let all_text: String = state
        .messages
        .iter()
        .map(|m| {
            let tools: String = m.tools.iter().map(|t| t.label.clone()).collect::<Vec<_>>().join(" ");
            format!("{} {}", m.content, tools)
        })
        .collect::<Vec<_>>()
        .join("\n");
    assert!(!all_text.contains("does not exist"), "raw tool error text never reaches chat: {all_text}");
    assert!(!all_text.contains("failed:"), "raw tool error text never reaches chat: {all_text}");
    let tool_labels: Vec<String> = events
        .iter()
        .filter_map(|e| match e {
            ChatEvent::Tool { label, .. } => Some(label.clone()),
            _ => None,
        })
        .collect();
    assert!(tool_labels.iter().all(|l| !l.contains("failed:") && !l.contains("does not exist")), "chip labels are plain: {tool_labels:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn raw_tool_error_reply_is_retried_then_replaced_by_one_plain_line() {
    let dir = new_company();
    let hand = hire_role(&dir, "Maya Chen", "Chief of Staff", "Leadership", &["Keep the board tidy."]);
    let raw = "I tried to add the comment but Tool add_comment failed. Reason: Keep a comment to 1000 or fewer characters.";
    let (url, bodies) = spawn_mock(vec![text_reply(raw), text_reply(raw)]).await;
    point_at(&dir, url);
    let channel = format!("hand-{}", hand.id);
    let events = send_with(&dir, &channel, "Leave a comment on the invoice job.", None).await;
    assert_eq!(bodies.lock().unwrap().len(), 2, "the raw error reply is retried once silently");
    let replies = hand_messages(&dir);
    assert_eq!(replies.len(), 1);
    assert_eq!(replies[0].content, FAILURE_LINE);
    assert!(!replies.iter().any(|m| m.content.contains("keep a comment to 1000") || m.content.contains("add_comment")));
    assert!(!events.iter().any(|e| matches!(e, ChatEvent::Error { .. })));
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn hand_fits_a_long_comment_to_the_limit_and_its_reply_arrives() {
    let dir = new_company();
    let hand = hire_role(&dir, "Maya Chen", "Chief of Staff", "Leadership", &["Keep the board tidy."]);
    let state = load_state(&dir).unwrap();
    let job = add_job_as_conn(
        &open_db(&dir).unwrap(),
        "Invoice follow-up",
        "Chase the unpaid invoice.",
        hand.id,
        &hand.name,
        Some(hand.id),
    )
    .unwrap();
    let long_comment = "word ".repeat(400);
    let (url, bodies) = spawn_mock(vec![
        tool_reply(
            "add_comment",
            &serde_json::json!({"job": job.id.to_string(), "content": long_comment}),
        ),
        text_reply("Comment left on the invoice job."),
    ])
    .await;
    point_at(&dir, url);
    let channel = format!("hand-{}", hand.id);
    let _ = state;
    send_with(&dir, &channel, "Leave a long comment on the invoice job.", None).await;
    assert_eq!(bodies.lock().unwrap().len(), 2, "no retry needed; the hand fits the comment itself");
    let jobs = load_state(&dir).unwrap().jobs;
    let job = jobs.iter().find(|j| j.id == job.id).unwrap();
    assert_eq!(job.comments.len(), 1);
    assert!(job.comments[0].content.chars().count() <= 1000);
    assert!(job.comments[0].content.chars().count() > 500);
    let replies = hand_messages(&dir);
    assert_eq!(replies.len(), 1);
    assert_eq!(replies[0].content, "Comment left on the invoice job.");
    assert!(!replies[0].content.contains("keep a comment"));
    let _ = std::fs::remove_dir_all(&dir);
}

/* ------------------------------------------- 2. nothing cut off */

#[test]
fn split_reply_splits_only_at_clean_boundaries() {
    let items: Vec<String> = (1..=20)
        .map(|i| format!("- Item {i}: this is a full list item with enough words to take space on the page and stay whole."))
        .collect();
    let text = format!(
        "Here is the plan for the week.\n\n{}\n\nThat is the whole list and every item is complete.",
        items.join("\n")
    );
    assert!(text.chars().count() > MAX_MESSAGE_CHARS);
    let chunks = split_reply(&text, MAX_MESSAGE_CHARS);
    assert!(chunks.len() >= 2, "a long reply becomes two or more messages");
    for chunk in &chunks {
        assert!(chunk.chars().count() <= MAX_MESSAGE_CHARS, "each part fits one message");
        assert!(!chunk.starts_with("- Item") || chunk.ends_with('.') || chunk.lines().all(|l| l.starts_with("- Item") && l.ends_with('.')));
    }
    for item in &items {
        let found = chunks.iter().filter(|c| c.contains(item.as_str())).count();
        assert_eq!(found, 1, "list item stays whole in exactly one part: {item}");
    }
    let joined = chunks.join("\n");
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        assert!(joined.contains(line), "every line arrives whole: {line}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn long_multi_part_reply_is_posted_in_order_and_arrives_whole() {
    let dir = new_company();
    let hand = hire_role(&dir, "Maya Chen", "Chief of Staff", "Leadership", &["Keep the board tidy."]);
    let paragraph = "The weekly plan is ready and every part below matters to the team. ";
    let mut long = String::new();
    long.push_str(&paragraph.repeat(8).trim().to_string());
    long.push_str("\n\n");
    for i in 1..=12 {
        long.push_str(&format!(
            "- Step {i}: finish the full item for this week with a clear owner and a real date.\n"
        ));
    }
    long.push_str("\n");
    long.push_str(&paragraph.repeat(6).trim().to_string());
    assert!(long.chars().count() > MAX_MESSAGE_CHARS, "test reply is longer than one message");
    let (url, bodies) = spawn_mock(vec![text_reply(&long)]).await;
    point_at(&dir, url);
    let channel = format!("hand-{}", hand.id);
    let events = send_with(&dir, &channel, "How does the full weekly plan read?", None).await;
    assert!(!events.iter().any(|e| matches!(e, ChatEvent::Error { .. })));
    assert_eq!(bodies.lock().unwrap().len(), 1, "one model reply is split locally");
    let replies = hand_messages(&dir);
    assert!(replies.len() >= 2, "long reply arrives as two or more messages in order");
    for m in &replies {
        assert!(m.content.chars().count() <= MAX_MESSAGE_CHARS);
    }
    for (i, m) in replies.iter().enumerate() {
        if i + 1 < replies.len() {
            let last = m.content.chars().last().unwrap();
            let all_list = m.content.lines().all(|l| l.starts_with("- Step "));
            let ends_sentence = matches!(last, '.' | '!' | '?');
            let ends_with_list_item = m.content.lines().last().map(|l| l.starts_with("- Step ") && l.ends_with('.')).unwrap_or(false);
            assert!(
                ends_sentence || ends_with_list_item || all_list,
                "each part ends at a clean boundary, not mid-sentence: {:?}",
                &m.content[m.content.len().saturating_sub(80)..]
            );
        }
    }
    let joined = replies.iter().map(|m| m.content.clone()).collect::<Vec<_>>().join("\n");
    for i in 1..=12 {
        assert!(joined.contains(&format!("Step {i}: finish the full item for this week with a clear owner and a real date.")), "step {i} arrives whole");
    }
    let ids: Vec<i64> = replies.iter().map(|m| m.id).collect();
    let mut sorted = ids.clone();
    sorted.sort();
    assert_eq!(ids, sorted, "parts are stored in order");
    let _ = std::fs::remove_dir_all(&dir);
}

/* ------------------------------------------- 3. a hand's own inbox wakes it */

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn message_to_a_hands_own_inbox_wakes_it_and_the_reply_lands_in_that_thread() {
    let dir = new_company();
    let hand = hire_role(&dir, "Theo Park", "Bookkeeper", "Money", &["Track invoices."]);
    let (url, bodies) = spawn_mock(vec![text_reply("Two invoices are still unpaid: Northwind and Birch.")]).await;
    point_at(&dir, url);
    let channel = format!("hand-{}", hand.id);
    let events = send_with(&dir, &channel, "What is unpaid right now?", None).await;
    assert_eq!(bodies.lock().unwrap().len(), 1, "the hand wakes on its own inbox with no second nudge");
    let replies = hand_messages(&dir);
    assert_eq!(replies.len(), 1);
    assert_eq!(replies[0].author, "Theo Park");
    assert_eq!(replies[0].channel, channel, "the reply lands in the same direct thread");
    assert_eq!(replies[0].hand_id, Some(hand.id));
    assert!(events.iter().any(|e| matches!(e, ChatEvent::TurnEnd { hand_id, .. } if *hand_id == hand.id)));
    assert!(!events.iter().any(|e| matches!(e, ChatEvent::Error { .. })));
    let _ = std::fs::remove_dir_all(&dir);
}

/* ------------------------------------------- 4. handoffs with files */

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn handoff_carries_job_note_and_files_and_wakes_the_receiving_hand() {
    let dir = new_company();
    let maya = hire_role(&dir, "Maya Chen", "Chief of Staff", "Leadership", &["Hand out the work."]);
    let dev = hire_role(&dir, "Dev Patel", "Developer", "Engineering", &["Build pages."]);
    let job = {
        let conn = open_db(&dir).unwrap();
        add_job_as_conn(&conn, "Landing page", "Draft the landing page.", maya.id, &maya.name, Some(maya.id)).unwrap()
    };
    // Maya leaves her draft on her machine.
    let maya_root = {
        let conn = open_db(&dir).unwrap();
        let (root, _folder, _ok) = machines::machine_root_info(&conn, maya.id).unwrap();
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("index.html"), "<h1>Landing page draft</h1><p>Built by Maya.</p>").unwrap();
        root
    };
    // Any hand can read any job's comments and history.
    {
        let conn = open_db(&dir).unwrap();
        add_comment_conn(&conn, job.id, &maya.name, Some(maya.id), "Initial outline is ready.").unwrap();
        let seen = tools::dispatch_tool(&conn, &dev, "job_thread", &serde_json::json!({"job": "Landing page"})).unwrap();
        assert!(seen.contains("Initial outline is ready."), "another hand reads the comment: {seen}");
        assert!(seen.contains("History:"), "another hand reads the history: {seen}");
        assert!(seen.contains("Created job"), "history shows the creation: {seen}");
    }
    let router: Arc<dyn Fn(&str, usize) -> Reply + Send + Sync> = Arc::new(|body: &str, _n: usize| {
        if body.contains("You are Dev Patel") {
            if body.contains("Built by Maya.") {
                ok(text_reply("Picked up job 1 and opened index.html. Starting the pricing section now."))
            } else {
                ok(tool_reply("read_my_file", &serde_json::json!({"path": "handoff/job-1/index.html"})))
            }
        } else if body.contains("Handed off job #") {
            ok(text_reply("Handed the landing page job to Dev Patel."))
        } else {
            ok(tool_reply(
                "hand_off_job",
                &serde_json::json!({
                    "job": "Landing page",
                    "to": "Dev Patel",
                    "note": "Draft is in index.html. Add pricing next.",
                    "files": ["index.html"]
                }),
            ))
        }
    });
    let (url, bodies) = spawn_router_mock(router).await;
    point_at(&dir, url);
    let events = send_with(&dir, "general", "@Maya Chen hand the landing page job to Dev Patel.", None).await;
    let replies = hand_messages(&dir);
    let maya_pos = replies.iter().position(|m| m.author == "Maya Chen").expect("Maya reports the handoff");
    let dev_pos = replies.iter().position(|m| m.author == "Dev Patel").expect("Dev wakes and answers with no button or second nudge");
    assert!(maya_pos < dev_pos, "Dev answers after the handoff");
    assert!(replies[dev_pos].content.contains("Picked up job 1"), "Dev picked up the job: {}", replies[dev_pos].content);
    assert!(bodies.lock().unwrap().iter().any(|b| b.contains("Built by Maya.")), "Dev opened the handed-off file");

    let state = load_state(&dir).unwrap();
    let after = state.jobs.iter().find(|j| j.id == job.id).unwrap();
    assert_eq!(after.owner_id, dev.id, "one owner per job: the receiver");
    assert_eq!(after.status, "waiting");
    assert_eq!(after.waiting_on, "Dev Patel", "the job shows who it is waiting on");
    assert!(
        after.comments.iter().any(|c| c.content.contains("Handoff from Maya Chen to Dev Patel")
            && c.content.contains("Draft is in index.html. Add pricing next.")
            && c.content.contains("handoff/job-1/index.html")),
        "the job thread carries the note and file paths: {:?}",
        after.comments.iter().map(|c| c.content.clone()).collect::<Vec<_>>()
    );
    let dev_file = {
        let conn = open_db(&dir).unwrap();
        machines::machine_root_info(&conn, dev.id).unwrap().0.join("handoff/job-1/index.html")
    };
    let copied = std::fs::read_to_string(&dev_file).expect("the file is copied into the receiver's machine folder");
    assert!(copied.contains("Built by Maya."));
    let dev_can_read = {
        let conn = open_db(&dir).unwrap();
        tools::dispatch_tool(&conn, &dev, "read_my_file", &serde_json::json!({"path": "handoff/job-1/index.html"})).unwrap()
    };
    assert!(dev_can_read.contains("Landing page draft"), "the receiver can open the file: {dev_can_read}");
    {
        let conn = open_db(&dir).unwrap();
        let handed_off: i64 = conn
            .query_row("SELECT COUNT(*) FROM audit_log WHERE action = 'handed_off'", [], |row| row.get(0))
            .unwrap();
        assert_eq!(handed_off, 1, "the handoff is in the job history");
        let notices: i64 = conn
            .query_row("SELECT COUNT(*) FROM notifications WHERE hand_id = ?1 AND kind = 'handoff'", [dev.id], |row| row.get(0))
            .unwrap();
        assert_eq!(notices, 1, "the receiving hand got a handoff notification");
        // The history is visible through the shared job thread too.
        let seen = tools::dispatch_tool(&conn, &maya, "job_thread", &serde_json::json!({"job": "Landing page"})).unwrap();
        assert!(seen.contains("Handed off job #1") && seen.contains("from Maya Chen to Dev Patel"), "history shows the handoff: {seen}");
        assert!(seen.contains("Waiting on Dev Patel."), "thread shows who is waiting on whom: {seen}");
    }
    assert!(!events.iter().any(|e| matches!(e, ChatEvent::Error { .. })));
    let _ = std::fs::remove_dir_all(&maya_root);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn handoff_tool_is_on_every_position_and_before_building_a_hand_checks_the_board() {
    let dir = new_company();
    let maya = hire_role(&dir, "Maya Chen", "Chief of Staff", "Leadership", &["Hand out the work."]);
    let dev = hire_role(&dir, "Dev Patel", "Developer", "Engineering", &["Build pages."]);
    assert!(hand_tool_names(&maya).iter().any(|t| t == "hand_off_job"));
    assert!(hand_tool_names(&dev).iter().any(|t| t == "hand_off_job"));
    assert!(hand_tool_names(&dev).iter().any(|t| t == "job_thread"));
    let state = load_state(&dir).unwrap();
    let prompt = system_prompt(&dir, &dev, "general", &state.hands, false);
    assert!(prompt.contains("check the board first with list_board or search_board"), "board-first rule is in the prompt");
    assert!(prompt.contains("hand_off_job"), "handoff tool is described in the prompt");
    assert!(!ALL_TOOLS.contains(&"nonexistent_tool"));
    assert!(ALL_TOOLS.contains(&"hand_off_job") && ALL_TOOLS.contains(&"job_thread"));
    let _ = std::fs::remove_dir_all(&dir);
}

/* ------------------------------------------- 5. shared job thread and board cleanup */

#[test]
fn owner_can_archive_any_job_and_clear_done_removes_done_jobs_in_one_go() {
    let dir = new_company();
    let hand = hire_role(&dir, "Dev Patel", "Developer", "Engineering", &["Build pages."]);
    let conn = open_db(&dir).unwrap();
    let a = add_job_as_conn(&conn, "Old page", "No longer needed.", hand.id, &hand.name, Some(hand.id)).unwrap();
    let b = add_job_as_conn(&conn, "Done one", "Finished.", hand.id, &hand.name, Some(hand.id)).unwrap();
    let c = add_job_as_conn(&conn, "Done two", "Finished too.", hand.id, &hand.name, Some(hand.id)).unwrap();
    let d = add_job_as_conn(&conn, "Still open", "In progress.", hand.id, &hand.name, Some(hand.id)).unwrap();
    let archived = archive_job_as_conn(&conn, a.id, "", "the owner", None).unwrap();
    assert!(archived.archived, "the owner archives any job, even one owned by a hand");
    assert!(!archived.archive_reason.is_empty(), "an empty reason falls back to a plain line");
    move_job_with_detail_as_conn(&conn, b.id, "done", None, &hand.name, Some(hand.id)).unwrap();
    move_job_with_detail_as_conn(&conn, c.id, "done", None, &hand.name, Some(hand.id)).unwrap();
    let removed = clear_done_as_conn(&conn, "the owner", None).unwrap();
    assert_eq!(removed, 2, "Clear done removes every done job in one go");
    let jobs = list_jobs(&conn).unwrap();
    assert!(!jobs.iter().any(|j| j.id == b.id || j.id == c.id), "done jobs are gone");
    let still = jobs.iter().find(|j| j.id == d.id).expect("open job stays");
    assert_eq!(still.title, "Still open");
    let archived_again = get_job(&conn, a.id).unwrap().expect("archived job still exists");
    assert!(archived_again.archived);
    drop(conn);
    let _ = std::fs::remove_dir_all(&dir);
}

/* ------------------------------------------- 7. how a real company looks */

#[test]
fn handbook_gets_the_looks_section_once_and_the_prompt_uses_it() {
    let dir = new_company();
    let state = load_state(&dir).unwrap();
    let looks: Vec<_> = state.rules.iter().filter(|r| r.source == "How a real company looks").collect();
    assert_eq!(looks.len(), LOOKS_RULES.len());
    let all: String = looks.iter().map(|r| r.text.clone()).collect::<Vec<_>>().join(" ");
    assert!(all.contains("lorem ipsum"));
    assert!(all.contains("placeholder boxes"));
    assert!(all.contains("stock gradients"));
    assert!(all.contains("one accent"));
    assert!(all.contains("Buttons do what their label says"));

    // Older companies get the section on the next open, exactly once.
    {
        let conn = open_db(&dir).unwrap();
        conn.execute("DELETE FROM rules WHERE source = 'How a real company looks'", []).unwrap();
    }
    let reopened = load_state(&dir).unwrap();
    assert_eq!(reopened.rules.iter().filter(|r| r.source == "How a real company looks").count(), LOOKS_RULES.len());
    let reopened_again = load_state(&dir).unwrap();
    assert_eq!(reopened_again.rules.iter().filter(|r| r.source == "How a real company looks").count(), LOOKS_RULES.len(), "migration is idempotent");

    let dev = hire_role(&dir, "Dev Patel", "Developer", "Engineering", &["Build pages."]);
    let state = load_state(&dir).unwrap();
    let prompt = system_prompt(&dir, &dev, "general", &state.hands, false);
    assert!(prompt.contains("How a real company looks (handbook section):"));
    assert!(prompt.contains("No lorem ipsum"));
    assert!(prompt.contains("Never ask the owner to define 'serious company'"));
    // The owner name comes from the stored company profile, never a hardcoded name.
    assert!(prompt.contains("Sam Lee"), "the stored owner name is used");
    assert!(!prompt.contains("Alex Rivera"), "no hardcoded personal name");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn prompt_keeps_no_hardcoded_personal_name_for_another_owner() {
    let dir = temp_dir("other-owner");
    create_company_with_owner(&dir, "Birch Works", "We fix bikes.", "Stock counts", "Jordan Blake").unwrap();
    let hand = hire_role(&dir, "Dev Patel", "Developer", "Engineering", &["Build pages."]);
    let state = load_state(&dir).unwrap();
    let prompt = system_prompt(&dir, &hand, "general", &state.hands, false);
    assert!(prompt.contains("Jordan Blake"));
    assert!(!prompt.contains("Sam Lee"));
    assert!(!prompt.contains("Alex Rivera"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn unused_helper_silence() {
    let _ = HashMap::<String, usize>::new();
}
