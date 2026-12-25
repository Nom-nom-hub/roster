/*! v0.1.5 site-claims checks: room routing, live company state from real
records, approval cards, honest check claims, and one- and eight-hand access. */

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use roster_core::chat::{
    pick_responders_with, sanitize_unverified_checks, send_message_with_recipients,
    unverified_check_sources, QUIET_REPLY_LINE,
};
use roster_core::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn temp_dir(label: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "roster-v015-claims-{label}-{}-{}-{}",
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

fn new_company(label: &str) -> PathBuf {
    let dir = temp_dir(label);
    create_company_with_owner(
        &dir,
        "Acme Studio",
        "We design brands for small shops.",
        "Invoices, customer replies and follow-ups",
        "Alex Rivera",
    )
    .unwrap();
    dir
}

fn hire_eight(dir: &Path) -> Vec<Hand> {
    for (name, position) in [
        ("Mara Chen", "chief-of-staff"),
        ("Theo Park", "finance"),
        ("June Lin", "support"),
        ("Omar Diaz", "sales"),
        ("Priya Shah", "ops"),
        ("Luca Rossi", "marketing"),
    ] {
        hire_hand(dir, name, position, "").unwrap();
    }
    for (name, title) in [("Nia Cole", "Developer"), ("Sam Ito", "Researcher")] {
        let role = CustomRoleInput {
            title: title.to_string(),
            dept: "Engineering".to_string(),
            duties: vec![format!("Own {title} work on the board.")],
            tone: "blue".to_string(),
            tools: Vec::new(),
        };
        hire_hand_with_role(dir, name, "", "", Some(&role)).unwrap();
    }
    load_state(dir).unwrap().hands
}

fn hire_one(dir: &Path) -> Hand {
    hire_hand(dir, "Theo Park", "finance", "").unwrap();
    load_state(dir).unwrap().hands.into_iter().next().unwrap()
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
    vec![
        data(serde_json::json!({"choices":[{"delta":{"tool_calls":[{"index":0,"id":"call_1","type":"function","function":{"name":name,"arguments":arguments.to_string()}}]}}]})),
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

fn point_at(dir: &Path, base_url: String) {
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

async fn send_with(dir: &Path, channel: &str, text: &str) -> Vec<ChatEvent> {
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
        format!("req-claims-{}", COUNTER.fetch_add(1, Ordering::SeqCst)),
        sink,
        CancellationToken::new(),
        None,
    )
    .await;
    let list = events.lock().unwrap().clone();
    list
}

fn hand_messages(dir: &Path) -> Vec<Message> {
    load_state(dir)
        .unwrap()
        .messages
        .into_iter()
        .filter(|m| m.role == "hand")
        .collect()
}

/* ------------------------------------------- claim 1: whole room routing */

#[test]
fn plain_message_goes_to_the_room_and_the_right_desk_leads() {
    let dir = new_company("routing");
    let hands = hire_eight(&dir);
    assert_eq!(hands.len(), 8);
    let finance = hands.iter().find(|h| h.position == "finance").unwrap();
    let chief = hands.iter().find(|h| h.position == "chief-of-staff").unwrap();

    // No name: all eight hands get a turn, finance leads on invoices, and the
    // Chief of Staff wraps up last.
    let room = pick_responders_with(&hands, "general", "Can you sort the unpaid invoices today?", None);
    assert_eq!(room.len(), 8, "the whole room gets a turn");
    assert_eq!(room[0].id, finance.id, "the right desk answers first");
    assert_eq!(room.last().unwrap().id, chief.id, "the chief wraps up last");

    // A named message goes to that hand first and only that hand is called.
    let named = pick_responders_with(&hands, "general", "@Theo Park what is unpaid?", None);
    assert_eq!(named.len(), 1);
    assert_eq!(named[0].id, finance.id);

    // A one-hand company answers a plain message with its one hand.
    let solo_dir = new_company("solo-routing");
    let solo = hire_one(&solo_dir);
    let solo_room = pick_responders_with(&load_state(&solo_dir).unwrap().hands, "general", "What is on today?", None);
    assert_eq!(solo_room.len(), 1);
    assert_eq!(solo_room[0].id, solo.id);

    // The room cap is eight, even when the company has more hands.
    let extra_role = CustomRoleInput {
        title: "Intern".to_string(),
        dept: "Team".to_string(),
        duties: vec!["Help where needed.".to_string()],
        tone: "green".to_string(),
        tools: Vec::new(),
    };
    let state = hire_hand_with_role(&dir, "Extra Hand", "", "", Some(&extra_role)).unwrap();
    let nine = state.hands.clone();
    assert_eq!(nine.len(), 9);
    assert_eq!(pick_responders_with(&nine, "general", "hello room", None).len(), 8);
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&solo_dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn room_reply_silences_the_hands_that_add_nothing() {
    let dir = new_company("silence");
    hire_eight(&dir);
    let replies = vec![
        text_reply("I'll sort the invoices and flag what is unpaid."),
        text_reply("I agree."),
        text_reply("I'll keep the customers calm and reply today."),
        text_reply("I'll follow up on the quiet deals this week."),
        text_reply("I'll check the supplier orders and shout if one slips."),
        text_reply("I'll draft the next post and bring it for sign-off."),
        text_reply("I'll build the small site and save it on my machine."),
        text_reply("I'll gather the facts and report back in a line."),
    ];
    let (url, bodies) = spawn_mock(replies).await;
    point_at(&dir, url);
    send_with(&dir, "general", "Can you sort the unpaid invoices today?").await;
    let posted = hand_messages(&dir);
    assert_eq!(bodies.lock().unwrap().len(), 8, "all eight hands had their turn");
    assert_eq!(posted.len(), 8, "every addressed hand ends with a reply or a plain line");
    assert_eq!(posted[0].author, "Theo Park", "finance leads on invoices");
    assert!(!posted.iter().any(|m| m.content.trim() == "I agree."));
    let quiet = posted.iter().find(|m| m.content == QUIET_REPLY_LINE).expect("the hand that agreed still ends its turn");
    assert!(!quiet.author.is_empty());
    assert!(posted.last().unwrap().content.contains("gather the facts"));
    let _ = std::fs::remove_dir_all(&dir);
}

/* ------------------------------------------- claims 2, 3 and 6: real state */

#[test]
fn empty_company_has_clear_zero_state() {
    let dir = new_company("empty");
    let state = load_state(&dir).unwrap();
    assert!(state.hands.is_empty());
    assert!(state.jobs.is_empty());
    assert!(state.approvals.is_empty());
    assert!(state.messages.is_empty());
    assert!(state.finance.invoices.is_empty());
    let org = state.org.expect("org chart state is present");
    assert_eq!(org.hand_count, 0);
    assert!(org.hands.is_empty());
    assert!(org.chief.is_none());
    assert!(org.departments.is_empty());
    assert!(pick_responders_with(&state.hands, "general", "hello?", None).is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn full_company_shows_every_hand_and_real_job_and_approval_counts() {
    let dir = new_company("full");
    let hands = hire_eight(&dir);
    let finance = hands.iter().find(|h| h.position == "finance").unwrap().clone();
    let support = hands.iter().find(|h| h.position == "support").unwrap().clone();

    add_job(&dir, "Chase the unpaid invoices", "List every unpaid invoice and its owner.", finance.id).unwrap();
    add_job(&dir, "Answer the open tickets", "Reply in a calm, short voice.", support.id).unwrap();
    let conn = open_db(&dir).unwrap();
    request_approval_conn(
        &conn,
        Some(finance.id),
        &finance.name,
        "message",
        "Reply to Northwind about invoice 1042",
        Some("Northwind"),
        "Invoice 1042 is 12 days late. We will hold the next order until it is paid.",
    )
    .unwrap();
    drop(conn);

    let state = load_state(&dir).unwrap();
    assert_eq!(state.hands.len(), 8);
    assert_eq!(state.jobs.iter().filter(|j| !j.archived).count(), 2);
    let pending: Vec<_> = state.approvals.iter().filter(|a| a.status == "pending").collect();
    assert_eq!(pending.len(), 1, "the count comes from the real pending card");
    assert_eq!(
        pending[0].content,
        "Invoice 1042 is 12 days late. We will hold the next order until it is paid.",
        "the card keeps its exact text"
    );
    assert_eq!(pending[0].hand_id, Some(finance.id));

    let org = state.org.expect("org chart state is present");
    assert_eq!(org.hand_count, 8);
    assert_eq!(org.hands.len(), 8, "every hand appears in the company page data");
    for hand in &hands {
        let row = org.hands.iter().find(|h| h.id == hand.id).unwrap();
        assert_eq!(row.name, hand.name);
        assert!(row.machine.has_machine, "every hand has a real machine row");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/* ------------------------------------------- claim 4: honest check claims */

#[test]
fn check_claim_sanitizer_flags_only_real_past_claims() {
    assert_eq!(unverified_check_sources("I checked the board.", &[]), vec!["board"]);
    assert_eq!(
        unverified_check_sources("I checked the ledger and looked at the inbox.", &[]),
        vec!["ledger", "inbox"]
    );
    assert!(unverified_check_sources("I did not check the board.", &[]).is_empty());
    assert!(unverified_check_sources("I haven't checked the ledger yet.", &[]).is_empty());
    assert!(unverified_check_sources("I will check the board next.", &[]).is_empty());
    assert!(unverified_check_sources("The board was checked by the team.", &[]).contains(&"board"));
    assert!(unverified_check_sources("I checked the board.", &["board"]).is_empty());
    assert_eq!(
        sanitize_unverified_checks("I checked the board. The team should focus on invoices.", &[]),
        "The team should focus on invoices. I did not check the board just now."
    );
    assert_eq!(
        sanitize_unverified_checks("I checked the ledger and the inbox.", &[]),
        "I did not check the ledger or the inbox just now."
    );
    assert_eq!(
        sanitize_unverified_checks("I checked the ledger. Two invoices are unpaid.", &["ledger"]),
        "I checked the ledger. Two invoices are unpaid."
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn reply_cannot_claim_a_check_when_no_tool_ran() {
    let dir = new_company("unverified");
    let theo = hire_one(&dir);
    let (url, bodies) = spawn_mock(vec![text_reply(
        "I checked the ledger and the inbox. Two invoices are unpaid.",
    )])
    .await;
    point_at(&dir, url);
    send_with(&dir, &format!("hand-{}", theo.id), "How do our finance numbers look?").await;
    let posted = hand_messages(&dir);
    assert_eq!(posted.len(), 1);
    assert_eq!(bodies.lock().unwrap().len(), 1, "no hidden tool round was added");
    let reply = &posted[0].content;
    assert!(!reply.to_lowercase().contains("i checked"), "unverified claim is gone: {reply}");
    assert!(reply.contains("I did not check the ledger or the inbox just now."), "{reply}");
    assert!(
        posted[0].tools.iter().all(|tool| tool.kind != "note" || !tool.label.contains("ledger")),
        "no fake ledger chip: {:?}",
        posted[0].tools
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn reply_can_report_a_check_after_the_real_tool_ran() {
    let dir = new_company("verified");
    let theo = hire_one(&dir);
    let (url, bodies) = spawn_mock(vec![
        tool_reply("finance_records", &serde_json::json!({})),
        text_reply("I checked the ledger. There are no spend entries yet."),
    ])
    .await;
    point_at(&dir, url);
    send_with(&dir, &format!("hand-{}", theo.id), "Check our finance spend for me.").await;
    let posted = hand_messages(&dir);
    assert_eq!(posted.len(), 1);
    assert_eq!(bodies.lock().unwrap().len(), 2, "one real tool round, then the reply");
    assert_eq!(posted[0].content, "I checked the ledger. There are no spend entries yet.");
    assert!(
        posted[0].tools.iter().any(|tool| tool.label.to_lowercase().contains("finance") || tool.kind == "note"),
        "the real tool call leaves a chip: {:?}",
        posted[0].tools
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/* ------------------------------------------- claim 5: one and eight hands */

#[test]
fn handbook_direct_chats_and_folders_work_for_one_and_eight_hands() {
    for count in [1usize, 8usize] {
        let dir = new_company(&format!("access-{count}"));
        let hands = if count == 1 { vec![hire_one(&dir)] } else { hire_eight(&dir) };
        let state = load_state(&dir).unwrap();
        assert_eq!(state.hands.len(), count);
        assert!(!state.rules.is_empty(), "the handbook has starter rules for {count} hand(s)");

        for hand in &hands {
            let next = start_hand_chat(&dir, hand.id).unwrap_or_else(|e| panic!("direct chat for {}: {e}", hand.name));
            let channel_id = format!("hand-{}", hand.id);
            assert!(
                next.channels.iter().any(|c| c.id == channel_id),
                "direct chat channel exists for {} with {count} hand(s)",
                hand.name
            );
            let machine = next
                .machines
                .iter()
                .find(|m| m.hand_id == hand.id)
                .unwrap_or_else(|| panic!("machine view for {} with {count} hand(s)", hand.name));
            assert!(machine.has_machine, "machine row exists for {}", hand.name);
            assert!(Path::new(&machine.path).is_dir(), "folder exists at {}", machine.path);
            assert!(!machine.folder_name.is_empty());
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
